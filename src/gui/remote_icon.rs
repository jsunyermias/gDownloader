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

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use anyhow::{Context, Result};
use gtk4::gio;
use gtk4::glib::prelude::*;
use serde_json::Value;

use crate::gui::jd_icon;
use crate::jd::{find_jar, JdApi};

/// Caches icons resolved from opaque JDownloader icon keys (e.g.
/// `"kc.<hash>"` — server-side composited icons with no bundled PNG
/// equivalent), fetched via `/contentV2/getIcon`. JDownloader hands these
/// out anywhere it can't describe an icon with a plain theme filename: a
/// link's variant icon (`variant/iconKey`), and potentially others.
///
/// Most of them are just a generic theme icon, alone or merged with a
/// favicon. Those are shown as their symbolic equivalent (see
/// [`SYMBOLIC_KEYS`]); only the rest are cached as PNG files here.
fn cache_dir() -> Result<PathBuf> {
    if crate::jd::connection::is_remote() {
        let dir = gtk4::glib::user_cache_dir().join("gdownloader/remote-artwork");
        fs::create_dir_all(&dir)?;
        return Ok(dir);
    }
    let jar = find_jar().context("JDownloader.jar not found")?;
    let dir = jar
        .parent()
        .context("JDownloader.jar has no parent directory")?
        .join("themes")
        .join("standard")
        .join("org")
        .join("jdownloader")
        .join("images")
        .join("remote-artwork");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Opaque key -> plain theme key it stands for, filled in by [`fetch`].
static SYMBOLIC_KEYS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Finds the first generic theme icon in an icon description (see
/// `JdApi::fetch_icon_description`).
fn symbolic_key(description: &Value) -> Option<&str> {
    match description {
        Value::Array(nodes) => nodes.iter().find_map(symbolic_key),
        Value::Object(node) => node
            .get("key")
            .and_then(Value::as_str)
            .filter(|key| jd_icon::symbolic_name(key).is_some())
            .or_else(|| node.get("rsc").and_then(symbolic_key)),
        _ => None,
    }
}

fn sanitize(key: &str) -> String {
    key.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' })
        .collect()
}

fn cache_path(key: &str) -> Result<PathBuf> {
    Ok(cache_dir()?.join(format!("{}.png", sanitize(key))))
}

pub fn cached(key: &str) -> Option<PathBuf> {
    cache_path(key).ok().filter(|p| p.exists())
}

/// Resolves an icon key, either from gDownloader's bundled/JD-theme icons
/// (when it's a plain filename) or from this module's fetch cache (when
/// it's an opaque key that had to be fetched via [`fetch`]).
pub fn resolve(key: &str) -> Option<gio::Icon> {
    if key.is_empty() {
        return None;
    }
    if jd_icon::symbolic_name(key).is_some() {
        return Some(jd_icon::resolve(key));
    }
    if let Some(plain) = SYMBOLIC_KEYS.lock().unwrap().get(key) {
        return Some(jd_icon::resolve(plain));
    }
    let path = jd_icon::resolve_path(key).or_else(|| cached(key))?;
    Some(gio::FileIcon::new(&gio::File::for_path(&path)).upcast::<gio::Icon>())
}

/// Makes an opaque key resolvable: looks up what it's made of via
/// `/contentV2/getIconDescription` and remembers its symbolic equivalent, or
/// failing that downloads its artwork via `/contentV2/getIcon`.
pub fn fetch(api: &JdApi, key: &str) -> Result<()> {
    if let Ok(description) = api.fetch_icon_description(key) {
        if let Some(plain) = symbolic_key(&description) {
            SYMBOLIC_KEYS.lock().unwrap().insert(key.to_string(), plain.to_string());
            return Ok(());
        }
    }
    let bytes = api.fetch_icon(key, 32)?;
    fs::write(cache_path(key)?, &bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_symbolic_key_in_merged_icon() {
        let merged = serde_json::json!({"cls": "ColMerge", "rsc": [{"cls": "Favit", "rsc": [
            {"cls": "tld", "key": "127.0.0.1"},
            {"prps": {"width": 16, "height": 16}, "key": "false"},
        ]}]});
        assert_eq!(symbolic_key(&merged), Some("false"));
        assert_eq!(symbolic_key(&serde_json::json!({"key": "video"})), Some("video"));
        assert_eq!(symbolic_key(&serde_json::json!({"cls": "tld", "key": "example.com"})), None);
    }
}
