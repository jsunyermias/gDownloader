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
use std::path::PathBuf;

use serde_json::Value;

/// Still named after the program this is a fork of, for what's there to be found.
fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("gdownloader").join("config.json"))
}

fn load() -> Value {
    let Some(path) = config_path() else {
        return Value::Object(Default::default());
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Value::Object(Default::default());
    };
    // Anything but an object (corrupt or hand-edited file) counts as empty,
    // so callers can rely on the root being one.
    serde_json::from_str(&text)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Default::default()))
}

// A background extension update and the UI can change unrelated keys at once.
static SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn replace(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    use gtk4::glib::{file_set_contents_full, FileSetContentsFlags};
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    file_set_contents_full(path, bytes, FileSetContentsFlags::CONSISTENT, 0o600)?;
    Ok(())
}

fn try_save(value: &Value) -> anyhow::Result<()> {
    let path = config_path().ok_or_else(|| anyhow::anyhow!("no directory for the settings"))?;
    replace(&path, format!("{value:#}").as_bytes())
}

fn save(value: &Value) {
    if let Err(e) = try_save(value) {
        log::warn!("Could not save settings: {e}");
    }
}

/// Reads a file of ours other than the settings, empty if there's none.
pub fn read_file<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    let text = config_path().and_then(|path| std::fs::read_to_string(path.with_file_name(name)).ok());
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Writes a file of ours other than the settings.
pub fn write_file(name: &str, content: &impl serde::Serialize) {
    let Some(path) = config_path().map(|path| path.with_file_name(name)) else {
        return;
    };
    let write = || -> anyhow::Result<()> { replace(&path, &serde_json::to_vec(content)?) };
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
    if let Err(e) = try_set_string(key, value) {
        log::warn!("Could not save settings: {e}");
    }
}

/// The same, for what can't go on without it.
pub fn try_set_string(key: &str, value: &str) -> anyhow::Result<()> {
    let _guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = load();
    root[key] = Value::from(value);
    try_save(&root)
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
    let _guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = load();
    let obj = root
        .as_object_mut()
        .expect("config root is always a JSON object");
    let section_obj = obj
        .entry(section.to_string())
        .or_insert_with(|| Value::Object(Default::default()));
    if let Some(section_obj) = section_obj.as_object_mut() {
        section_obj.insert(key.to_string(), Value::Bool(value));
    }
    save(&root);
}

/// Forgets one of those that [`set_bool_entry`] saves.
pub fn remove_entry(section: &str, key: &str) {
    let _guard = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    let mut root = load();
    if let Some(section) = root.get_mut(section).and_then(Value::as_object_mut) {
        section.remove(key);
    }
    save(&root);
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
}
