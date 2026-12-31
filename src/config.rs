// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! gDownloader's own local settings, for preferences JDownloader's config API
//! has no equivalent key for (e.g. the package tree's expand/collapse state,
//! which JD stores as a `Property` on its own `FilePackage`/`CrawledPackage`
//! objects — not reachable through the engine API). Stored as a
//! JSON file, separate from JDownloader's own config.
//!
//! Package UUIDs are stable across JDownloader restarts (they're persisted
//! as part of its own download-list/linkcollector save files), so keying
//! per-package state by uuid here survives gDownloader restarts too, as
//! long as the same JDownloader download list is loaded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{Map, Value};

/// Still named after the program this is a fork of, for what's there to be found.
fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("gdownloader").join("config.json"))
}

/// To read them: if they can't be, they count as empty.
fn load() -> Value {
    let saved = config_path().and_then(|path| std::fs::read(path).ok());
    let saved = saved.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    // So callers can rely on the root being one.
    saved.filter(Value::is_object).unwrap_or_else(|| Value::Object(Default::default()))
}

/// What's in a file that is going to be replaced, `None` if there's nothing to keep. It's an error if it
/// can't be read, for it not to be lost. If it's spoiled a copy of it is left, as otherwise nothing could
/// be saved anymore.
fn existing(path: &Path) -> anyhow::Result<Option<Value>> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        bytes => bytes?,
    };
    let value = serde_json::from_slice(&bytes).ok();
    if value.is_none() && !bytes.is_empty() {
        let mut copy = path.as_os_str().to_owned();
        copy.push(".broken");
        replace(Path::new(&copy), &bytes)?;
        log::warn!("a file of settings was spoiled: a copy of it has been left");
    }
    Ok(value)
}

// A background extension update and the UI can change unrelated keys at once.
static SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn replace(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use gtk4::glib::{file_set_contents_full, FileSetContentsFlags};
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    file_set_contents_full(path, bytes, FileSetContentsFlags::CONSISTENT, 0o600)?;
    Ok(())
}

/// Changes them all at once, or none.
fn change_at(path: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> anyhow::Result<()> {
    let _guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = match existing(path)? {
        Some(Value::Object(root)) => root,
        _ => Map::new(),
    };
    change(&mut root);
    replace(path, format!("{:#}", Value::Object(root)).as_bytes())
}

fn try_change(change: impl FnOnce(&mut Map<String, Value>)) -> anyhow::Result<()> {
    change_at(&config_path().context("no directory for the settings")?, change)
}

fn change(change: impl FnOnce(&mut Map<String, Value>)) {
    if let Err(e) = try_change(change) {
        log::warn!("Could not save settings: {e}");
    }
}

/// Reads a file of ours other than the settings, empty if there's none.
pub fn read_file<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    let text = config_path().and_then(|path| std::fs::read_to_string(path.with_file_name(name)).ok());
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Apply an edit to the current file, even if an earlier read for display failed.
/// Return the new contents only after the replacement has succeeded.
pub fn update_file<T>(name: &str, change: impl FnOnce(&mut T)) -> anyhow::Result<T>
where
    T: serde::de::DeserializeOwned + serde::Serialize + Default,
{
    let path = config_path().context("no directory for the settings")?.with_file_name(name);
    update_file_at(&path, change)
}

fn update_file_at<T>(path: &Path, change: impl FnOnce(&mut T)) -> anyhow::Result<T>
where
    T: serde::de::DeserializeOwned + serde::Serialize + Default,
{
    let _guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut value = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
        Err(e) => return Err(e.into()),
    };
    change(&mut value);
    replace(path, &serde_json::to_vec(&value)?)?;
    Ok(value)
}

/// Writes a file of ours other than the settings.
pub fn write_file(name: &str, content: &impl serde::Serialize) {
    let Some(path) = config_path().map(|path| path.with_file_name(name)) else {
        return;
    };
    let write = || -> anyhow::Result<()> {
        existing(&path)?;
        replace(&path, &serde_json::to_vec(content)?)
    };
    if let Err(e) = write() {
        log::warn!("{name} couldn't be saved: {e}");
    }
}

/// Reads a text stored under `key`.
pub fn get_string(key: &str) -> Option<String> {
    load().get(key)?.as_str().map(str::to_string)
}

/// Persists a text under `key`.
pub fn set_string(key: &str, value: &str) {
    change(|root| {
        root.insert(key.to_string(), value.into());
    });
}

/// The same with several, for what can't go on without them: either all are saved or none is.
pub fn try_set_strings(entries: &[(&str, &str)]) -> anyhow::Result<()> {
    try_change(|root| root.extend(entries.iter().map(|(key, value)| (key.to_string(), Value::from(*value)))))
}

pub fn get_bool(key: &str) -> Option<bool> {
    load().get(key).and_then(Value::as_bool)
}

pub fn set_bool(key: &str, value: bool) {
    change(|root| {
        root.insert(key.to_string(), value.into());
    });
}

/// Reads a `{key: value}` boolean map stored under `section` (e.g.
/// `"downloads_columns"` or `"linkgrabber"`).
pub fn get_bool_map(section: &str) -> HashMap<String, bool> {
    load()
        .get(section)
        .and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Persists a single boolean value under `section`/`key`.
pub fn set_bool_entry(section: &str, key: &str, value: bool) {
    change(|root| {
        let section = root.entry(section).or_insert_with(|| Value::Object(Default::default()));
        if let Some(section) = section.as_object_mut() {
            section.insert(key.to_string(), Value::Bool(value));
        }
    });
}

/// Forgets one of those that [`set_bool_entry`] saves.
pub fn remove_entry(section: &str, key: &str) {
    change(|root| {
        if let Some(section) = root.get_mut(section).and_then(Value::as_object_mut) {
            section.remove(key);
        }
    });
}

/// Reads a `{uuid: expanded}` map stored under `section` (e.g. `"downloads"`
/// or `"linkgrabber"`), for restoring package tree expand/collapse state.
pub fn get_expanded_map(section: &str) -> HashMap<i64, bool> {
    get_bool_map(section)
        .into_iter()
        .filter_map(|(k, v)| Some((k.parse().ok()?, v)))
        .collect()
}

/// Persists a single package's expand/collapse state under `section`.
pub fn set_expanded(section: &str, uuid: i64, expanded: bool) {
    set_bool_entry(section, &uuid.to_string(), expanded);
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn edits_preserve_tags_after_a_read_error() -> anyhow::Result<()> {
        use std::{collections::HashMap, fs};
        type Tags = HashMap<String, Vec<String>>;
        let dir = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        let path = dir.join("tags.json");
        let edit = |id: &str| super::update_file_at(&path, |tags: &mut Tags| {
            tags.insert(id.to_string(), vec!["tag".to_string()]);
        });
        edit("1")?;
        let backup = dir.join("original");
        fs::rename(&path, &backup)?;
        fs::create_dir(&path)?;
        assert!(edit("2").is_err());
        fs::remove_dir(&path)?;
        fs::rename(backup, &path)?;
        let saved = edit("3")?;
        assert_eq!(saved["1"], ["tag"]);
        assert_eq!(saved["3"], ["tag"]);
        assert_eq!(serde_json::from_slice::<Tags>(&fs::read(&path)?)?, saved);
        fs::write(&path, b"invalid")?;
        assert!(edit("4").is_err());
        assert_eq!(fs::read(&path)?, b"invalid");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn settings_are_replaced_privately() {
        let dir = std::env::temp_dir().join(format!("gjd-settings-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("config.json");
        super::replace(&file, b"{}").unwrap();
        let old = dir.join("old");
        std::fs::hard_link(&file, &old).unwrap();
        super::replace(&file, br#"{"enabled":true}"#).unwrap();
        assert_eq!(std::fs::read(old).unwrap(), b"{}");
        assert_eq!(std::fs::read(&file).unwrap(), br#"{"enabled":true}"#);
        assert_eq!(std::fs::metadata(file).unwrap().permissions().mode() & 0o077, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn what_was_saved_is_not_lost() {
        let dir = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        let file = dir.join("config.json");
        let set = |key: &'static str| super::change_at(&file, |root| drop(root.insert(key.into(), true.into())));
        let read = || std::fs::read_to_string(&file).unwrap();
        // The first time.
        set("a").unwrap();
        set("b").unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&read()).unwrap(), serde_json::json!({"a": true, "b": true}));
        // It can be written, but not read.
        let before = read();
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o200)).unwrap();
        if std::fs::read(&file).is_err() {
            assert!(set("c").is_err());
        }
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o600)).unwrap();
        assert_eq!(read(), before);
        // It's spoiled.
        std::fs::write(&file, "{\"a\": tr").unwrap();
        set("c").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("config.json.broken")).unwrap(), "{\"a\": tr");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&read()).unwrap(), serde_json::json!({"c": true}));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
