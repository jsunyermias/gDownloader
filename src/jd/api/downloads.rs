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

use crate::jd::connection::both;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use serde_json::Value;

use super::JdApi;

/// Snapshot of JDownloader's global download/toolbar state, from
/// `/toolbar/getStatus`. Backs the main toolbar's start/pause/stop
/// enabled-state and its clipboard/auto-reconnect/premium toggle states.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToolbarStatus {
    pub running: bool,
    pub pause: bool,
    pub auto_reconnect: bool,
    pub clipboard_monitored: bool,
    pub use_premium_accounts: bool,
}

impl JdApi {
    /// Starts the global download queue via `/toolbar/startDownloads`.
    pub fn start_all_downloads(&self) -> Result<bool> {
        self.call("toolbar/startDownloads", &[])
            .map(|v| v.as_bool().unwrap_or(false))
    }

    /// Stops the global download queue via `/toolbar/stopDownloads`.
    pub fn stop_all_downloads(&self) -> Result<bool> {
        self.call("toolbar/stopDownloads", &[])
            .map(|v| v.as_bool().unwrap_or(false))
    }

    /// Toggles the pause state via `/toolbar/togglePauseDownloads`.
    pub fn toggle_pause_downloads(&self) -> Result<bool> {
        self.call("toolbar/togglePauseDownloads", &[])
            .map(|v| v.as_bool().unwrap_or(false))
    }

    /// Reads JDownloader's global toolbar/download state via
    /// `/toolbar/getStatus`.
    pub fn get_toolbar_status(&self) -> Result<ToolbarStatus> {
        let v = self.call("toolbar/getStatus", &[])?;
        let get_bool = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
        Ok(ToolbarStatus {
            running: get_bool("running"),
            pause: get_bool("pause"),
            auto_reconnect: get_bool("reconnect"),
            clipboard_monitored: get_bool("clipboard"),
            use_premium_accounts: get_bool("premium"),
        })
    }

    /// Reorders download packages via `/downloadsV2/movePackages`: moves
    /// `package_ids` to just after `after_dest_package_id`, or to the very
    /// top of the list when `after_dest_package_id <= 0`.
    pub fn move_download_packages(&self, package_ids: &[i64], after_dest_package_id: i64) -> Result<()> {
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call(
            "downloadsV2/movePackages",
            &[&package_ids_json, &after_dest_package_id.to_string()],
        )?;
        Ok(())
    }

    /// Moves links via `/downloadsV2/moveLinks` to just after `after_link_id` in
    /// `package_id`, or to its start when `after_link_id <= 0`.
    pub fn move_download_links(&self, link_ids: &[i64], after_link_id: i64, package_id: i64) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        self.call(
            "downloadsV2/moveLinks",
            &[&link_ids_json, &after_link_id.to_string(), &package_id.to_string()],
        )?;
        Ok(())
    }

    /// Queries downloads via `/downloadsV2/queryLinks` and `/downloadsV2/queryPackages`.
    ///
    /// Returns `(packages, links)`: `packages` are returned as-is (each with
    /// its own aggregate `bytesTotal`/`bytesLoaded`/`status`/etc., used for
    /// the package-level rows in the tree); `links` are merged with their
    /// package's `saveTo`/`name` to populate `downloadPath`/`packageName`.
    pub fn query_downloads(&self) -> Result<(Vec<Value>, Vec<Value>)> {
        let (links, packages) = both(|| self.query_downloads_links(), || self.query_downloads_packages());
        let (links, mut packages) = (links?, packages?);

        let mut save_to_by_package: HashMap<u64, String> = HashMap::new();
        let mut name_by_package: HashMap<u64, String> = HashMap::new();
        for pkg in &packages {
            let uuid = pkg.get("uuid").and_then(Value::as_u64).unwrap_or(0);
            if let Some(save_to) = pkg.get("saveTo").and_then(Value::as_str) {
                save_to_by_package.insert(uuid, save_to.to_string());
            }
            if let Some(name) = pkg.get("name").and_then(Value::as_str) {
                name_by_package.insert(uuid, name.to_string());
            }
        }

        // JDownloader has no package-level equivalent of a link's own
        // `advancedStatus.PluginProgress` (verified against the SVN: the
        // real client's package-row extraction progress is a GUI-only trick
        // over the same children's `DownloadLink`s, not something the API
        // exposes) — so it's aggregated here instead, by summing the
        // `current`/`total` of whichever children are mid-extraction
        // (`id: "EXTRACTION"`) into each package.
        let mut extraction_progress_by_package: HashMap<u64, (i64, i64)> = HashMap::new();
        // Same for whether any child is actually transferring data, as
        // opposed to connecting, waiting, extracting...
        let mut downloading_packages: HashSet<u64> = HashSet::new();
        // And for when its first child was added and the last one finished.
        let mut dates_by_package: HashMap<u64, (Option<i64>, Option<i64>)> = HashMap::new();
        // And its children themselves, for what the API only tells of links.
        let mut links_by_package: HashMap<u64, Vec<&Value>> = HashMap::new();
        for link in &links {
            let Some(package_uuid) = link.get("packageUUID").and_then(Value::as_u64) else {
                continue;
            };
            links_by_package.entry(package_uuid).or_default().push(link);
            let date = |key: &str| link.get(key).and_then(Value::as_i64).filter(|date| *date > 0);
            let (added, finished) = dates_by_package.entry(package_uuid).or_default();
            *added = [*added, date("addedDate")].into_iter().flatten().min();
            *finished = (*finished).max(date("finishedDate"));
            let Some(progress) = link.pointer("/advancedStatus/PluginProgress") else {
                continue;
            };
            match progress.get("id").and_then(Value::as_str) {
                Some("EXTRACTION") => {}
                Some("DOWNLOAD") => {
                    downloading_packages.insert(package_uuid);
                    continue;
                }
                _ => continue,
            }
            let current = progress.get("current").and_then(Value::as_i64).unwrap_or(0);
            let total = progress.get("total").and_then(Value::as_i64).unwrap_or(0);
            let entry = extraction_progress_by_package.entry(package_uuid).or_insert((0, 0));
            entry.0 += current;
            entry.1 += total;
        }
        for pkg in &mut packages {
            let uuid = pkg.get("uuid").and_then(Value::as_u64).unwrap_or(0);
            if let Some((current, total)) = extraction_progress_by_package.get(&uuid) {
                pkg["extractionCurrent"] = Value::from(*current);
                pkg["extractionTotal"] = Value::from(*total);
            }
            let (added, finished) = dates_by_package.get(&uuid).copied().unwrap_or_default();
            pkg["addedDate"] = Value::from(added);
            pkg["downloading"] = Value::from(downloading_packages.contains(&uuid));
            let links = links_by_package.get(&uuid).map(Vec::as_slice).unwrap_or_default();
            let count = |pointer: &str, value: Value| {
                links.iter().filter(|link| link.pointer(pointer) == Some(&value)).count()
            };
            let (finished_files, files) = count_files(links);
            pkg["finishedFileCount"] = Value::from(finished_files);
            pkg["fileCount"] = Value::from(files);
            // Not the package's own `finished`, which is false when disabled.
            pkg["finishedDate"] = Value::from(finished.filter(|_| finished_files == files));
            pkg["runningCount"] = Value::from(count("/running", Value::from(true)));
            pkg["onlineCount"] =
                Value::from(count("/advancedStatus/AvailableStatus/id", Value::from("TRUE")));
            pkg["offlineCount"] =
                Value::from(count("/advancedStatus/AvailableStatus/id", Value::from("FALSE")));
        }

        let mut result = Vec::new();
        for link in &links {
            let package_uuid = link.get("packageUUID").and_then(Value::as_u64);
            let download_path = package_uuid
                .and_then(|u| save_to_by_package.get(&u))
                .cloned()
                .unwrap_or_default();
            let package_name = package_uuid
                .and_then(|u| name_by_package.get(&u))
                .cloned()
                .unwrap_or_default();
            let mut link = link.clone();
            link["downloadPath"] = Value::String(download_path);
            link["packageName"] = Value::String(package_name);
            result.push(link);
        }
        Ok((packages, result))
    }

    /// Queries download packages via `/downloadsV2/queryPackages`, including
    /// aggregate fields (size/progress/status/etc.) for the package-level
    /// rows of the downloads tree.
    pub fn query_downloads_packages(&self) -> Result<Vec<Value>> {
        let params = serde_json::json!({
            "startAt": 0,
            "maxResults": -1,
            "packageUUIDs": [],
            "childCount": true,
            "hosts": true,
            "bytesTotal": true,
            "bytesLoaded": true,
            "comment": true,
            "enabled": true,
            "eta": true,
            "priority": true,
            "finished": true,
            "running": true,
            "speed": true,
            "status": true,
            "saveTo": true
        });
        match self.get_v2("downloadsV2/queryPackages", "queryParams", params)? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(vec![]),
        }
    }

    /// Removes the given links via `/downloadsV2/cleanup`, optionally also
    /// recycling or permanently deleting their downloaded files.
    ///
    /// `mode` is one of JDownloader's `DeleteFileOptions` enum names:
    /// `"REMOVE_LINKS_ONLY"`, `"REMOVE_LINKS_AND_RECYCLE_FILES"`, or
    /// `"REMOVE_LINKS_AND_DELETE_FILES"`. Always passes `action=DELETE_ALL`
    /// with `selectionType=SELECTED` so the server deletes exactly the given
    /// `link_ids` instead of applying a smart filter (JDownloader's other
    /// `action` values like `DELETE_FINISHED` ignore the explicit id list).
    pub fn cleanup_downloads(&self, link_ids: &[i64], mode: &str) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let action_json = serde_json::to_string("DELETE_ALL")?;
        let mode_json = serde_json::to_string(mode)?;
        let selection_type_json = serde_json::to_string("SELECTED")?;
        self.call(
            "downloadsV2/cleanup",
            &[
                &link_ids_json,
                "[]",
                &action_json,
                &mode_json,
                &selection_type_json,
            ],
        )?;
        Ok(())
    }

    /// Renames a single link via `/downloadsV2/renameLink`.
    pub fn rename_download_link(&self, link_id: i64, new_name: &str) -> Result<()> {
        let new_name_json = serde_json::to_string(new_name)?;
        self.call("downloadsV2/renameLink", &[&link_id.to_string(), &new_name_json])?;
        Ok(())
    }

    /// Renames a package via `/downloadsV2/renamePackage`.
    pub fn rename_download_package(&self, package_id: i64, new_name: &str) -> Result<()> {
        let new_name_json = serde_json::to_string(new_name)?;
        self.call(
            "downloadsV2/renamePackage",
            &[&package_id.to_string(), &new_name_json],
        )?;
        Ok(())
    }

    /// Moves links to a new package that downloads to `directory`, via
    /// `/downloadsV2/movetoNewPackage`. Packages left empty are removed.
    pub fn move_downloads_to_new_package(&self, link_ids: &[i64], name: &str, directory: &str) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let name_json = serde_json::to_string(name)?;
        let directory_json = serde_json::to_string(directory)?;
        self.call("downloadsV2/movetoNewPackage", &[&link_ids_json, "[]", &name_json, &directory_json])?;
        Ok(())
    }

    /// Splits packages into one for each hoster that their links come from, via
    /// `/downloadsV2/splitPackageByHoster`.
    pub fn split_download_packages(&self, package_ids: &[i64]) -> Result<()> {
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call("downloadsV2/splitPackageByHoster", &["[]", &package_ids_json])?;
        Ok(())
    }

    /// The link that the downloads stop after, if any, via `/downloadsV2/getStopMark`.
    /// JDownloader removes the mark once it gets there.
    pub fn stop_mark(&self) -> Result<Option<i64>> {
        // It's -1 without one, and 0 if its link was removed.
        Ok(self.call("downloadsV2/getStopMark", &[])?.as_i64().filter(|link| *link > 0))
    }

    /// Changes [`Self::stop_mark`], via `/downloadsV2/setStopMark` or
    /// `/downloadsV2/removeStopMark`. It isn't given packages, as it only takes their first link.
    pub fn set_stop_mark(&self, link_id: Option<i64>) -> Result<()> {
        match link_id {
            Some(link_id) => self.call("downloadsV2/setStopMark", &[&link_id.to_string(), "-1"])?,
            None => self.call("downloadsV2/removeStopMark", &[])?,
        };
        Ok(())
    }

    /// Deletes what was downloaded of the given links, to download them again from the
    /// start, via `/downloadsV2/resetLinks`.
    pub fn reset_downloads(&self, link_ids: &[i64]) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        self.call("downloadsV2/resetLinks", &[&link_ids_json, "[]"])?;
        Ok(())
    }

    /// Lets failed links be downloaded again, keeping what they have, via
    /// `/downloadsV2/resumeLinks`.
    pub fn resume_downloads(&self, link_ids: &[i64]) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        self.call("downloadsV2/resumeLinks", &[&link_ids_json, "[]"])?;
        Ok(())
    }

    /// Starts checking again whether links, and those of packages, are online, via
    /// `/downloadsV2/startOnlineStatusCheck`. It doesn't wait for the result.
    pub fn check_downloads_availability(&self, link_ids: &[i64], package_ids: &[i64]) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call("downloadsV2/startOnlineStatusCheck", &[&link_ids_json, &package_ids_json])?;
        Ok(())
    }

    /// Enables or disables the given links, and packages with all their links, via
    /// `/downloadsV2/setEnabled`.
    pub fn set_downloads_enabled(&self, enabled: bool, link_ids: &[i64], package_ids: &[i64]) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call("downloadsV2/setEnabled", &[&enabled.to_string(), &link_ids_json, &package_ids_json])?;
        Ok(())
    }

    /// Downloads the given links, and those of the packages, right now, whatever the limit
    /// of simultaneous downloads is, via `/downloadcontroller/forceDownload`.
    pub fn force_downloads(&self, link_ids: &[i64], package_ids: &[i64]) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call("downloadcontroller/forceDownload", &[&link_ids_json, &package_ids_json])?;
        Ok(())
    }

    /// Sets the password to download the given links, and those of the packages, via
    /// `/downloadsV2/setDownloadPassword`.
    pub fn set_download_password(&self, link_ids: &[i64], package_ids: &[i64], password: &str) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        let password_json = serde_json::to_string(password)?;
        self.call("downloadsV2/setDownloadPassword", &[&link_ids_json, &package_ids_json, &password_json])?;
        Ok(())
    }

    /// Sets the comment on the given links/packages via `/downloadsV2/setComment`.
    pub fn set_download_comment(
        &self,
        link_ids: &[i64],
        package_ids: &[i64],
        all_package_links: bool,
        comment: &str,
    ) -> Result<()> {
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        let comment_json = serde_json::to_string(comment)?;
        self.call(
            "downloadsV2/setComment",
            &[
                &link_ids_json,
                &package_ids_json,
                &all_package_links.to_string(),
                &comment_json,
            ],
        )?;
        Ok(())
    }

    /// Sets the priority of the given links/packages via `/downloadsV2/setPriority`.
    ///
    /// `priority` is one of JDownloader's `Priority` enum names: `"HIGHEST"`,
    /// `"HIGHER"`, `"HIGH"`, `"DEFAULT"`, `"LOW"`, `"LOWER"`, `"LOWEST"`.
    pub fn set_download_priority(
        &self,
        link_ids: &[i64],
        package_ids: &[i64],
        priority: &str,
    ) -> Result<()> {
        let priority_json = serde_json::to_string(priority)?;
        let link_ids_json = serde_json::to_string(link_ids)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call(
            "downloadsV2/setPriority",
            &[&priority_json, &link_ids_json, &package_ids_json],
        )?;
        Ok(())
    }

    /// Sets the download directory of the given packages via
    /// `/downloadsV2/setDownloadDirectory`. This is package-scoped only.
    pub fn set_download_directory(&self, directory: &str, package_ids: &[i64]) -> Result<()> {
        let directory_json = serde_json::to_string(directory)?;
        let package_ids_json = serde_json::to_string(package_ids)?;
        self.call(
            "downloadsV2/setDownloadDirectory",
            &[&directory_json, &package_ids_json],
        )?;
        Ok(())
    }

    /// Queries download links via `/downloadsV2/queryLinks`.
    pub fn query_downloads_links(&self) -> Result<Vec<Value>> {
        let params = serde_json::json!({
            "startAt": 0,
            "maxResults": -1,
            "packageUUIDs": [],
            "linkUUIDs": [],
            "jobUUIDs": [],
            "host": true,
            "name": true,
            "comment": true,
            "bytesTotal": true,
            "bytesLoaded": true,
            "status": true,
            "advancedStatus": true,
            "finished": true,
            "running": true,
            "enabled": true,
            "speed": true,
            "url": true,
            "uuid": true,
            "priority": true,
            "password": true,
            "eta": true,
            "skipped": true,
            "jobUUID": false,
            "addedDate": true,
            "finishedDate": true,
            "extractionStatus": false
        });
        match self.get_v2("downloadsV2/queryLinks", "queryParams", params)? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(vec![]),
        }
    }
}

/// How many of the files of a package are finished, and how many there are.
/// Links with the same name are mirrors of one file: JDownloader downloads just
/// one of them, and tells them apart the same way for the size of the package.
fn count_files(links: &[&Value]) -> (usize, usize) {
    let mut files: HashMap<&str, bool> = HashMap::new();
    for link in links {
        let name = link.get("name").and_then(Value::as_str).unwrap_or_default();
        let finished = link.get("finished").and_then(Value::as_bool).unwrap_or(false);
        *files.entry(name).or_default() |= finished;
    }
    (files.values().filter(|finished| **finished).count(), files.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_count_as_one_file() {
        let link = |name: &str, finished: bool| serde_json::json!({ "name": name, "finished": finished });
        let links = [link("a", false), link("a", true), link("b", false), link("c", true)];
        assert_eq!(count_files(&links.iter().collect::<Vec<_>>()), (2, 3));
        assert_eq!(count_files(&[]), (0, 0));
    }
}
