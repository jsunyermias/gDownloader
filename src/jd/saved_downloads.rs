//! What JDownloader stores about the downloads on disk but doesn't expose over
//! its API: `cfg/downloadList<n>.zip`, which it writes shortly after any
//! change. Each entry is a JSON document, `<package>` for packages and
//! `<package>_<link>` for links.

use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Context;
use serde_json::Value;

/// Times are in milliseconds, as everywhere in the file.
#[derive(Clone, Debug, Default)]
pub struct SavedPackage {
    pub modified: Option<i64>,
    /// How long it took to download, once every link has finished.
    pub duration: Option<i64>,
    /// The chunk limits its links have of their own, `None` for those which
    /// follow the general setting. Without repetitions.
    pub max_chunks: BTreeSet<Option<i64>>,
}

/// Reads a package from the latest list. Blocking.
pub fn saved_package(uuid: i64) -> Option<SavedPackage> {
    static LATEST: Mutex<Option<(PathBuf, HashMap<i64, SavedPackage>)>> = Mutex::new(None);

    let cfg = super::find_jar()?.parent()?.join("cfg");
    let path = latest_list(&cfg)?;
    let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    if latest.as_ref().is_none_or(|(read, _)| *read != path) {
        match read_list(&path) {
            Ok(packages) => *latest = Some((path, packages)),
            // Perhaps half written: the previous one is good enough until the
            // next time.
            Err(e) => log::debug!("reading {}: {:#}", path.display(), e),
        }
    }
    latest.as_ref()?.1.get(&uuid).cloned()
}

fn latest_list(cfg: &Path) -> Option<PathBuf> {
    std::fs::read_dir(cfg)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let number = name.to_str()?.strip_prefix("downloadList")?.strip_suffix(".zip")?;
            Some((number.parse::<u64>().ok()?, entry.path()))
        })
        .max()
        .map(|(_, path)| path)
}

fn read_list(path: &Path) -> anyhow::Result<HashMap<i64, SavedPackage>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut packages: HashMap<String, Value> = HashMap::new();
    let mut links: HashMap<String, Vec<Value>> = HashMap::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let name = file.name().to_string();
        let mut json = String::new();
        file.read_to_string(&mut json)?;
        let value = serde_json::from_str(&json).with_context(|| name.clone())?;
        match name.split_once('_') {
            Some((package, _)) => links.entry(package.to_string()).or_default().push(value),
            None => {
                packages.insert(name, value);
            }
        }
    }
    Ok(packages
        .into_iter()
        .filter_map(|(name, package)| {
            let links = links.get(&name).map(Vec::as_slice).unwrap_or_default();
            let modified = package.get("modified").and_then(Value::as_i64).filter(|date| *date > 0);
            let saved =
                SavedPackage { modified, duration: duration(links), max_chunks: max_chunks(links) };
            Some((package.get("uid")?.as_i64()?, saved))
        })
        .collect())
}

/// The time during which at least one of the links was downloading, `None` if
/// any is still to finish.
fn duration(links: &[Value]) -> Option<i64> {
    let mut spans = links
        .iter()
        .filter(|link| link.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .map(|link| {
            let get = |key: &str| link.get("properties")?.get(key)?.as_i64();
            let (time, end) = (get("DOWNLOADTIME")?, get("FINISHTIME")?);
            Some((end - time, end))
        })
        .collect::<Option<Vec<_>>>()?;
    spans.sort_unstable();
    let mut total = 0;
    let mut covered = i64::MIN;
    for (start, end) in spans {
        total += (end - start.max(covered)).max(0);
        covered = covered.max(end);
    }
    (total > 0).then_some(total)
}

fn max_chunks(links: &[Value]) -> BTreeSet<Option<i64>> {
    links
        .iter()
        .map(|link| link.pointer("/properties/CHUNKS")?.as_i64().filter(|chunks| *chunks > 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn link(time: i64, end: i64) -> Value {
        json!({"properties": {"DOWNLOADTIME": time, "FINISHTIME": end}})
    }

    #[test]
    fn simultaneous_downloads_count_once() {
        assert_eq!(duration(&[link(40, 100), link(40, 120), link(10, 200)]), Some(70));
    }

    #[test]
    fn unfinished_packages_have_no_duration() {
        let pending = json!({"properties": {"DOWNLOADTIME": 40}});
        assert_eq!(duration(&[link(40, 100), pending]), None);
        assert_eq!(duration(&[]), None);
    }

    #[test]
    fn links_may_have_their_own_chunk_limit() {
        let limited = json!({"properties": {"CHUNKS": 4}});
        let default = json!({"properties": {"CHUNKS": 0}});
        let limits = max_chunks(&[limited.clone(), limited, default, link(1, 2)]);
        assert_eq!(limits, BTreeSet::from([None, Some(4)]));
    }
}
