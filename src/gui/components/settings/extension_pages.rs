use std::path::Path;
use std::sync::Arc;

use super::extraction::extraction_page;
use super::folder_watch::folder_watch_page;
use super::scheduler::scheduler_page;
use super::scripts::scripts_page;
use super::shutdown::shutdown_page;
use crate::jd::{JdApi, INTERNAL_JD_PORT};

/// The settings of an extension, if there are any here. `home` is the folder of JDownloader.
pub fn extension_page(id: &str, home: Option<&Path>) -> Option<adw::PreferencesPage> {
    let api = Arc::new(JdApi::new(format!("http://localhost:{INTERNAL_JD_PORT}")));
    Some(match id.rsplit('.').next()? {
        "ExtractionExtension" => extraction_page(&api),
        "EventScripterExtension" => scripts_page(&api),
        "FolderWatchExtension" => folder_watch_page(&api, home),
        "SchedulerExtension" => scheduler_page(&api),
        "ShutdownExtension" => shutdown_page(&api),
        _ => return None,
    })
}
