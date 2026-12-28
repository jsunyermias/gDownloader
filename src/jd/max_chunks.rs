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

//! The chunk limit that a download has of its own.
//!
//! JDownloader's RemoteAPI can't set it, but its scripts can. So this adds one for a
//! moment, which JDownloader runs by itself, and removes it.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::settings::event_scripter_settings::{INTERFACE, SCRIPTS_KEY, STORAGE};
use super::JdApi;

/// That of the script, by which it's found again.
const NAME: &str = "gJDownloader: max. chunks";
/// How often JDownloader runs it while it's there, in ms.
const INTERVAL: i64 = 1000;
/// For how long it does something, in ms, in case it couldn't be removed.
const VALID_FOR: i64 = 30_000;
/// For how long to wait for JDownloader to run it.
const PATIENCE: Duration = Duration::from_secs(8);

/// Sets that of a link, or of all those of a package. They follow the general setting
/// with 0. It counts from the next time they start. Blocking.
pub fn set_max_chunks(api: &JdApi, is_link: bool, uuid: i64, chunks: i64) -> anyhow::Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());

    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut scripts = other_scripts(api)?;
    scripts.push(json!({
        "id": now,
        "enabled": true,
        "name": NAME,
        "script": script(is_link, uuid, chunks, now + VALID_FOR),
        "eventTrigger": "INTERVAL",
        "eventTriggerSettings": {"interval": INTERVAL, "isSynchronous": false},
    }));
    let run = write(api, scripts).and_then(|()| wait_for_run(api, now));
    // Whatever happened.
    let removed = other_scripts(api).and_then(|scripts| write(api, scripts));
    run.and(removed)
}

fn script(is_link: bool, uuid: i64, chunks: i64, until: i64) -> String {
    let links = if is_link {
        format!("[getDownloadLinkByUUID({uuid})]")
    } else {
        format!("getDownloadPackageByUUID({uuid}).getDownloadLinks()")
    };
    format!(
        "if (new Date().getTime() < {until}) {{ var links = {links}; \
         for (var i = 0; i < links.length; i++) {{ \
         if (links[i]) links[i].setProperty(\"CHUNKS\", {chunks}); }} }}"
    )
}

/// As JDownloader has them, not to lose anything of the user's.
fn other_scripts(api: &JdApi) -> anyhow::Result<Vec<Value>> {
    match api.get_config_with_storage(INTERFACE, STORAGE, SCRIPTS_KEY)? {
        Value::Null => Ok(Vec::new()),
        Value::Array(mut scripts) => {
            scripts.retain(|script| script.get("name").and_then(Value::as_str) != Some(NAME));
            Ok(scripts)
        }
        other => anyhow::bail!("unexpected scripts: {other}"),
    }
}

fn write(api: &JdApi, scripts: Vec<Value>) -> anyhow::Result<()> {
    let written = api.set_config_with_storage(INTERFACE, STORAGE, SCRIPTS_KEY, &scripts.into())?;
    anyhow::ensure!(written, "JDownloader didn't take the scripts");
    Ok(())
}

/// Until JDownloader starts it for the second time, so the first one is done.
fn wait_for_run(api: &JdApi, id: i64) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut first = None;
    while start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(150));
        let scripts = api.get_config_with_storage(INTERFACE, STORAGE, SCRIPTS_KEY)?;
        let script = scripts.as_array().and_then(|scripts| {
            scripts.iter().find(|script| script.get("id").and_then(Value::as_i64) == Some(id))
        });
        let last = script.and_then(|script| script.pointer("/eventTriggerSettings/lastFire")?.as_i64());
        match (first, last) {
            (None, Some(_)) => first = last,
            (Some(_), Some(_)) if first != last => return Ok(()),
            _ => {}
        }
    }
    anyhow::bail!("JDownloader didn't run the script: is its Event Scripter enabled?")
}
