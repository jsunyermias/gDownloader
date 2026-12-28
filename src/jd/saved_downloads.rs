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

#[derive(Clone, Debug, Default)]
pub struct SavedLink {
    /// How long it took to download, once finished.
    pub duration: Option<i64>,
    /// The chunk limit it has of its own, `None` if it follows the general setting.
    pub max_chunks: Option<i64>,
    /// The id of the format that was chosen, if there were several.
    pub variant: Option<String>,
}

#[derive(Default)]
struct SavedList {
    packages: HashMap<i64, SavedPackage>,
    links: HashMap<i64, SavedLink>,
}

/// Reads a package from the latest list. Blocking.
pub fn saved_package(uuid: i64) -> Option<SavedPackage> {
    from_latest(|list| list.packages.get(&uuid).cloned())
}

/// The same with a link.
pub fn saved_link(uuid: i64) -> Option<SavedLink> {
    from_latest(|list| list.links.get(&uuid).cloned())
}

fn from_latest<T>(get: impl FnOnce(&SavedList) -> Option<T>) -> Option<T> {
    static LATEST: Mutex<Option<(PathBuf, SavedList)>> = Mutex::new(None);

    let cfg = super::find_jar()?.parent()?.join("cfg");
    let path = latest_list(&cfg)?;
    let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    if latest.as_ref().is_none_or(|(read, _)| *read != path) {
        match read_list(&path) {
            Ok(list) => *latest = Some((path, list)),
            // Perhaps half written: the previous one is good enough until the
            // next time.
            Err(e) => log::debug!("reading {}: {:#}", path.display(), e),
        }
    }
    get(&latest.as_ref()?.1)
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

fn read_list(path: &Path) -> anyhow::Result<SavedList> {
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
    let saved_links = links
        .values()
        .flatten()
        .filter_map(|link| {
            let duration = span(link).map(|(start, end)| end - start).filter(|time| *time > 0);
            Some((link.get("uid")?.as_i64()?, SavedLink { duration, max_chunks: own_chunks(link), variant: variant(link) }))
        })
        .collect();
    let packages = packages
        .into_iter()
        .filter_map(|(name, package)| {
            let links = links.get(&name).map(Vec::as_slice).unwrap_or_default();
            let modified = package.get("modified").and_then(Value::as_i64).filter(|date| *date > 0);
            let saved =
                SavedPackage { modified, duration: duration(links), max_chunks: max_chunks(links) };
            Some((package.get("uid")?.as_i64()?, saved))
        })
        .collect();
    Ok(SavedList { packages, links: saved_links })
}

/// The time during which at least one of the links was downloading, `None` if
/// any is still to finish.
fn duration(links: &[Value]) -> Option<i64> {
    let mut spans = links
        .iter()
        .filter(|link| link.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .map(span)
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

/// When a link started and finished downloading, if it has.
fn span(link: &Value) -> Option<(i64, i64)> {
    let get = |key: &str| link.get("properties")?.get(key)?.as_i64();
    let (time, end) = (get("DOWNLOADTIME")?, get("FINISHTIME")?);
    Some((end - time, end))
}

fn max_chunks(links: &[Value]) -> BTreeSet<Option<i64>> {
    links.iter().map(own_chunks).collect()
}

fn variant(link: &Value) -> Option<String> {
    let properties = link.get("properties")?;
    // YouTube has its own.
    let variant = ["YT_VARIANT", "VARIANT"].iter().find_map(|key| properties.get(key)?.as_str())?;
    Some(variant.to_string())
}

fn own_chunks(link: &Value) -> Option<i64> {
    link.pointer("/properties/CHUNKS")?.as_i64().filter(|chunks| *chunks > 0)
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
