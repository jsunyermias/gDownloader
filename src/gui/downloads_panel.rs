use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::cells::row_columns::{
    fit_columns, Columns, RowSize, PERCENT_CHARS, STATUS_SPACING,
};
use crate::gui::cells::row_progress::{set_row_progress, setup_view, RowState};
use crate::gui::file_hash;
use crate::gui::notifications::{CompletionWatch, LinkProgress};
use crate::gui::package_info::{
    is_editing, show_package_info, ArchiveOptions, Detail, DetailValue, PackageActions, PackageExtras, PackageInfo, Source,
    SavedDetails,
};
use crate::gui::downloads_search::{DownloadsSearch, Filters};
use crate::gui::downloads_sort::{DownloadsSort, Sorters};
use crate::gui::row_drag::Move;
use crate::gui::package_tree::{
    append_expander_column, build_name_column, mark_blocks, row_emblem, set_row_name, sync_store_keep_expanded, LiveCells,
    tree_item, PackageTree,
};
use crate::jd::{GeneralSettings, GraphicalUserInterfaceSettings, JdApi, LinkgrabberSettings};

#[derive(Clone, Debug)]
pub struct DownloadRow {
    pub uuid: String,
    pub package_uuid: i64,
    pub package_name: String,
    pub name: String,
    pub url: String,
    pub priority: String,
    pub file_type_icon: gio::Icon,
    /// Where it comes from.
    pub host: String,
    /// `None` if it hasn't been checked.
    pub online: Option<bool>,
    /// Ready to show, empty when unknown.
    pub added_text: String,
    /// The same, in milliseconds, 0 when unknown.
    pub added: i64,
    pub finished_text: String,
    pub bytes_total: i64,
    pub bytes_loaded: i64,
    pub size_text: String,
    /// See `progress_of`.
    pub progress: f64,
    pub progress_text: String,
    pub state: RowState,
    pub status: String,
    pub status_icon: gio::Icon,
    /// True when the status icon key actually resolved to a real image.
    /// JDownloader hands out an opaque `"kc.<hash>"` key (a server-composited
    /// progress icon) while a link is actively downloading, so this needs
    /// fetching before it resolves — included in `PartialEq` so the row
    /// rebinds once that fetch completes, even if `status` text itself
    /// didn't change meanwhile.
    pub has_status_icon: bool,
    /// Transferring data right now, as opposed to connecting, waiting,
    /// extracting...
    pub downloading: bool,
    pub speed_text: String,
    /// JDownloader's estimate of the time left, empty when unknown.
    pub eta_text: String,
    pub save_to: String,
    pub comment: String,
    pub skipped: bool,
    pub running: bool,
    pub finished: bool,
    pub enabled: bool,
    pub show_progress: bool,
    /// `(current, total)` bytes from `advancedStatus.PluginProgress` when
    /// its `id` is `"EXTRACTION"` — JDownloader reuses `DownloadLink`'s
    /// progress bar for the archive-extraction phase too
    /// (`ProgressColumn`/`ExtractionProgress`, verified against the SVN),
    /// with `current`/`total` counting decompressed bytes rather than
    /// downloaded ones. `None` outside that phase, in which case the
    /// Progress column falls back to `bytes_loaded`/`bytes_total` as usual.
    pub extraction_progress: Option<(i64, i64)>,
    /// See [`show_hash`].
    pub hash: String,
    pub hash_status: file_hash::Status,
    /// Separated by commas.
    pub tags: String,
    pub download_password: String,
}

impl DownloadRow {
    /// The speed to show instead of the status, while downloading.
    fn shown_speed(&self) -> Option<&str> {
        self.downloading.then_some(self.speed_text.as_str())
    }
}

impl PartialEq for DownloadRow {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
            && self.package_uuid == other.package_uuid
            && self.package_name == other.package_name
            && self.name == other.name
            && self.url == other.url
            && self.host == other.host
            && self.online == other.online
            && self.added_text == other.added_text
            && self.finished_text == other.finished_text
            && self.priority == other.priority
            && self.bytes_total == other.bytes_total
            && self.bytes_loaded == other.bytes_loaded
            && self.size_text == other.size_text
            && self.state == other.state
            && self.status == other.status
            && self.has_status_icon == other.has_status_icon
            && self.downloading == other.downloading
            && self.speed_text == other.speed_text
            && self.eta_text == other.eta_text
            && self.save_to == other.save_to
            && self.comment == other.comment
            && self.skipped == other.skipped
            && self.running == other.running
            && self.finished == other.finished
            && self.enabled == other.enabled
            && self.show_progress == other.show_progress
            && self.extraction_progress == other.extraction_progress
            && self.hash == other.hash
            && self.hash_status == other.hash_status
            && self.tags == other.tags
            && self.download_password == other.download_password
    }
}

/// A package (group) row: the collapsible parent of a set of [`DownloadRow`]s
/// in the downloads tree, mirroring JDownloader's package rows.
#[derive(Clone, Debug)]
pub struct PackageRow {
    pub uuid: i64,
    pub name: String,
    pub save_to: String,
    pub child_count: i64,
    pub bytes_total: i64,
    pub bytes_loaded: i64,
    pub size_text: String,
    /// See `progress_of`.
    pub progress: f64,
    pub progress_text: String,
    pub state: RowState,
    pub status: String,
    pub status_icon: gio::Icon,
    /// True when the status icon key actually resolved to a real image (see
    /// `DownloadRow::has_status_icon`).
    pub has_status_icon: bool,
    /// Transferring data right now, as opposed to connecting, waiting,
    /// extracting...
    pub downloading: bool,
    pub speed_text: String,
    /// JDownloader's estimate of the time left, empty when unknown.
    pub eta_text: String,
    pub enabled: bool,
    pub finished: bool,
    pub running: bool,
    pub comment: String,
    /// Where its links come from.
    pub hosts: Vec<String>,
    pub priority: String,
    pub running_count: i64,
    /// Without mirrors.
    pub finished_file_count: i64,
    pub file_count: i64,
    /// How many of its links are known to be available, and how many not.
    pub online_count: i64,
    pub offline_count: i64,
    /// When the first link was added and, once all are finished, when the last
    /// one was. Ready to show, empty when unknown.
    pub added_text: String,
    /// The same, in milliseconds, 0 when unknown.
    pub added: i64,
    pub finished_text: String,
    /// Sum of `(current, total)` across the package's children currently
    /// mid-extraction (see [`DownloadRow::extraction_progress`]) — JD has no
    /// package-level equivalent over the API, so this is our own
    /// aggregation, computed in `JdApi::query_downloads`. `None` when no
    /// child is extracting, in which case the Progress column falls back to
    /// `bytes_loaded`/`bytes_total` as usual.
    pub extraction_progress: Option<(i64, i64)>,
}

impl PackageRow {
    /// The speed to show instead of the status, while downloading.
    fn shown_speed(&self) -> Option<&str> {
        self.downloading.then_some(self.speed_text.as_str())
    }
}

impl PartialEq for PackageRow {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
            && self.name == other.name
            && self.save_to == other.save_to
            && self.child_count == other.child_count
            && self.bytes_total == other.bytes_total
            && self.bytes_loaded == other.bytes_loaded
            && self.size_text == other.size_text
            && self.state == other.state
            && self.status == other.status
            && self.has_status_icon == other.has_status_icon
            && self.downloading == other.downloading
            && self.speed_text == other.speed_text
            && self.eta_text == other.eta_text
            && self.enabled == other.enabled
            && self.finished == other.finished
            && self.running == other.running
            && self.comment == other.comment
            && self.hosts == other.hosts
            && self.priority == other.priority
            && self.running_count == other.running_count
            && self.finished_file_count == other.finished_file_count
            && self.file_count == other.file_count
            && self.online_count == other.online_count
            && self.offline_count == other.offline_count
            && self.added_text == other.added_text
            && self.finished_text == other.finished_text
            && self.extraction_progress == other.extraction_progress
    }
}

pub struct DownloadsPanel {
    /// Header-bar button opening this view's options popover.
    pub view_options: crate::gui::menus::Toggles,
    pub widget: gtk4::Box,
    /// Top-level store of packages. Each package's children live in their
    /// own store, held in `child_stores`, lazily attached by the
    /// `TreeListModel`'s create function.
    pub store: gio::ListStore,
    pub child_stores: Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    pub selection: gtk4::MultiSelection,
    pub search: Rc<DownloadsSearch>,
    pub sort: Rc<DownloadsSort>,
    rows: crate::gui::row_click::RowFinder,
    pub view: gtk4::ColumnView,
    pub overview: Rc<crate::gui::overview_panel::OverviewPanel>,
    /// Those of each column, for `start_refresh` to repaint the rows that
    /// change in place.
    live_cells: Vec<LiveCells>,
    /// To call when some row changes in place.
    on_rows_changed: Rc<dyn Fn()>,
    /// Whether JDownloader's global download speed cap is on — read by the
    /// Speed column to color its text red, mirroring `SpeedColumn`. Updated
    /// by `start_refresh`'s poll.
    speed_limited: Rc<Cell<bool>>,
    refresh: Refresh,
}

/// The links of each package.
pub(crate) type ChildStores = Rc<RefCell<HashMap<i64, gio::ListStore>>>;

/// Updates the table without waiting for the next periodic refresh. Does
/// nothing until `start_refresh`.
#[derive(Clone, Default)]
struct Refresh(Rc<RefCell<Option<Rc<dyn Fn()>>>>);

impl Refresh {
    fn now(&self) {
        let refresh = self.0.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
    }
}

/// Keys identifying each Overview stat, passed to
/// `overview_panel::OverviewPanel::set_value`.
const OVERVIEW_PACKAGES: &str = "packages";
const OVERVIEW_LINKS: &str = "links";
const OVERVIEW_SIZE: &str = "size";
const OVERVIEW_SPEED: &str = "speed";
const OVERVIEW_LOADED: &str = "loaded";
const OVERVIEW_REMAINING: &str = "remaining";
const OVERVIEW_ETA: &str = "eta";
const OVERVIEW_RUNNING: &str = "running";
const OVERVIEW_FINISHED: &str = "finished";
const OVERVIEW_SKIPPED: &str = "skipped";
const OVERVIEW_FAILED: &str = "failed";

/// Overview stats and their JDownloader `GraphicalUserInterfaceSettings`
/// visibility flags (JDownloader's own key names, reused verbatim), in
/// `DownloadOverview.createDataEntries()`'s declaration order — that order
/// drives the 2-row grid packing (see `overview_panel::relayout`). Defaults
/// mirror JDownloader's `@DefaultBooleanValue` on each `is...Visible()`.
fn overview_field_defs() -> Vec<crate::gui::overview_panel::OverviewFieldDef> {
    use crate::gui::overview_panel::OverviewFieldDef;
    vec![
        OverviewFieldDef::new(
            OVERVIEW_PACKAGES,
            "OverviewPanelDownloadPackageCountVisible",
            tr!("Packages").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_LINKS,
            "OverviewPanelDownloadLinkCountVisible",
            tr!("Links").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_SIZE,
            "OverviewPanelDownloadTotalBytesVisible",
            tr!("Size").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_SPEED,
            "OverviewPanelDownloadSpeedVisible",
            tr!("Speed").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_LOADED,
            "OverviewPanelDownloadBytesLoadedVisible",
            tr!("Loaded").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_REMAINING,
            "OverviewPanelDownloadBytesRemainingVisible",
            tr!("Remaining").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_ETA,
            "OverviewPanelDownloadETAVisible",
            tr!("ETA").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_RUNNING,
            "OverviewPanelDownloadRunningDownloadsCountVisible",
            tr!("Running downloads").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_FINISHED,
            "OverviewPanelDownloadLinksFinishedCountVisible",
            tr!("Finished downloads").to_string(),
            false,
        ),
        OverviewFieldDef::new(
            OVERVIEW_SKIPPED,
            "OverviewPanelDownloadLinksSkippedCountVisible",
            tr!("Skipped downloads").to_string(),
            false,
        ),
        OverviewFieldDef::new(
            OVERVIEW_FAILED,
            "OverviewPanelDownloadLinksFailedCountVisible",
            tr!("Failed downloads").to_string(),
            false,
        ),
    ]
}

/// Maps an overview stat key to its JDownloader config key.
fn overview_cfg_key(field: &str) -> Option<&'static str> {
    overview_field_defs().into_iter().find(|d| d.key == field).map(|d| d.cfg_key)
}

fn overview_actions(gui_settings: GraphicalUserInterfaceSettings) -> crate::gui::overview_panel::OverviewActions {
    crate::gui::overview_panel::OverviewActions {
        set_field_visible: Box::new(move |field, visible| {
            let Some(cfg_key) = overview_cfg_key(field) else {
                return;
            };
            let gui_settings = gui_settings.clone();
            crate::gui::spawn::api_fire(move || {
                let _ = gui_settings.set_flag(cfg_key, visible);
            });
        }),
    }
}

/// How far a row's download or extraction is: 0.0-1.0.
fn progress_of(extraction: Option<(i64, i64)>, bytes_total: i64, bytes_loaded: i64) -> f64 {
    let (current, total) = extraction.unwrap_or((bytes_loaded, bytes_total));
    if total > 0 {
        (current as f64 / total as f64).clamp(0.0, 1.0)
    } else {
        // Also "finished" links of 0 bytes, which is how JDownloader reports
        // files that failed before their size was known.
        0.0
    }
}

/// What the Size column shows: downloaded / total.
fn loaded_of_total(bytes_loaded: i64, bytes_total: i64) -> String {
    format!("{} / {}", format_size_jd(bytes_loaded), format_size_jd(bytes_total))
}

fn percent_text(fraction: f64) -> String {
    // Rounded down, as 100% means finished.
    format!("{}%", (fraction * 100.0 + 1e-9).floor())
}

/// `paused` is whether JDownloader as a whole is paused, which keeps its
/// links running at a crawl.
fn link_state(link: &Value, paused: bool) -> RowState {
    let extraction_failed = link
        .pointer("/advancedStatus/ExtractionStatus/id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.starts_with("ERROR"));
    if !get_bool_at(link, "enabled") {
        RowState::Disabled
    } else if is_failed_link(link) || extraction_failed {
        RowState::Failed
    } else if get_bool_at(link, "running") {
        if paused { RowState::Paused } else { RowState::Active }
    } else if get_bool_at(link, "finished") {
        RowState::Finished
    } else {
        RowState::Paused
    }
}

/// Adds the hash the file should have to its row, which tells if it isn't the one.
fn show_hash(link: &mut DownloadRow) {
    (link.hash, link.hash_status) = file_hash::of(&link.uuid);
    if link.hash_status == file_hash::Status::Differs && link.state == RowState::Finished {
        link.state = RowState::Failed;
        link.status = tr!("Wrong hash").to_string();
        link.status_icon = crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_ERROR);
    }
}

/// A package's state from its links': any failure shows, then any activity. The
/// disabled ones only count if all are.
fn package_state(links: impl Iterator<Item = RowState>) -> RowState {
    let rank = |state: &RowState| match state {
        RowState::Failed => 4,
        RowState::Active => 3,
        RowState::Paused => 2,
        RowState::Finished => 1,
        RowState::Disabled => 0,
    };
    links.max_by_key(rank).unwrap_or(RowState::Paused)
}

/// Tells a row's status through the emblem on its icon, colored by its state.
/// `transferring` is whether it shows its speed in place of `status`. Rows
/// with nothing to tell, such as links yet to be started, get no emblem.
fn update_emblem(
    emblem: &gtk4::Image,
    state: RowState,
    status: &str,
    status_icon: &gio::Icon,
    transferring: bool,
) {
    emblem.set_visible(transferring || !status.is_empty());
    let icon = match (transferring, state) {
        (true, RowState::Paused) => gio::ThemedIcon::new("media-playback-pause-symbolic").upcast(),
        (true, _) => gio::ThemedIcon::new("go-down-symbolic").upcast(),
        (false, _) => crate::gui::jd_icon::for_emblem(status_icon),
    };
    emblem.set_from_gicon(&icon);
}

/// Like JDownloader's column for packages.
fn availability(pkg: &PackageRow) -> DetailValue {
    use crate::gui::icon_key::{ICON_ERROR, ICON_OK, ICON_QUESTION, ICON_TRUE_ORANGE};

    let total = pkg.child_count;
    let (text, icon, class) = match (pkg.online_count, pkg.offline_count) {
        (0, 0) => (tr!("Not checked").to_string(), ICON_QUESTION, "dimmed"),
        (online, _) if online == total => (tr!("Online").to_string(), ICON_OK, "success"),
        (_, offline) if offline == total => (tr!("Offline").to_string(), ICON_ERROR, "error"),
        (online, _) => (tr!("{}/{} online", online, total).to_string(), ICON_TRUE_ORANGE, "warning"),
    };
    DetailValue { text, icon: Some((crate::gui::jd_icon::resolve(icon), class)) }
}

fn hoster(api: &Arc<JdApi>, host: &str) -> DetailValue {
    crate::gui::favicon::request(api, host);
    let icon = crate::gui::jd_icon::resolve_or(host, crate::gui::icon_key::ICON_BROWSE);
    DetailValue { text: host.to_string(), icon: Some((icon, "")) }
}

/// See [`show_package_info`].
fn link_info(api: &Arc<JdApi>, link: &DownloadRow) -> PackageInfo {
    use crate::gui::icon_key::{ICON_ERROR, ICON_OK, ICON_QUESTION};

    let (text, icon, class) = match link.online {
        None => (tr!("Not checked").to_string(), ICON_QUESTION, "dimmed"),
        Some(true) => (tr!("Online").to_string(), ICON_OK, "success"),
        Some(false) => (tr!("Offline").to_string(), ICON_ERROR, "error"),
    };
    let availability = DetailValue { text, icon: Some((crate::gui::jd_icon::resolve(icon), class)) };
    PackageInfo {
        uuid: link.uuid.parse().unwrap_or(0),
        name: link.name.clone(),
        url: link.url.clone(),
        hash: link.hash.clone(),
        hash_status: link.hash_status.clone(),
        tags: link.tags.clone(),
        download_password: link.download_password.clone(),
        priority: link.priority.clone(),
        comment: link.comment.clone(),
        enabled: link.enabled,
        hosters: Some(link.host.as_str())
            .filter(|host| !host.is_empty())
            .map(|host| hoster(api, host))
            .into_iter()
            .collect(),
        details: vec![
            Detail { label: tr!("Availability").to_string(), values: vec![availability] },
        ],
        added: link.added_text.clone(),
        finished: link.finished_text.clone(),
        ..Default::default()
    }
}

/// See [`show_package_info`].
fn package_info(api: &Arc<JdApi>, pkg: &PackageRow) -> PackageInfo {
    let hosts = pkg.hosts.iter().map(|host| hoster(api, host));
    PackageInfo {
        uuid: pkg.uuid,
        name: pkg.name.clone(),
        save_to: pkg.save_to.clone(),
        priority: pkg.priority.clone(),
        comment: pkg.comment.clone(),
        enabled: pkg.state != RowState::Disabled,
        hosters: hosts.collect(),
        details: vec![
            Detail { label: tr!("Availability").to_string(), values: vec![availability(pkg)] },
        ],
        added: pkg.added_text.clone(),
        finished: pkg.finished_text.clone(),
        ..Default::default()
    }
}

fn archive_ids(api: &JdApi, package: i64) -> anyhow::Result<Vec<String>> {
    let archives = api.get_archive_info(&[], &[package])?;
    Ok(archives.iter().map(|archive| get_str_at(archive, "archiveId")).collect())
}

fn archive_settings(api: &JdApi, id: &str) -> anyhow::Result<Value> {
    Ok(api.get_archive_settings(&[id])?.into_iter().next().unwrap_or_default())
}

fn archive_passwords(settings: &Value) -> Vec<String> {
    let passwords = settings.get("passwords").and_then(Value::as_array);
    passwords.into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

/// Blocking.
fn package_extras(api: &Arc<JdApi>, package: i64) -> PackageExtras {
    let archive = || -> anyhow::Result<Option<ArchiveOptions>> {
        let mut ids = archive_ids(api, package)?;
        if ids.is_empty() {
            return Ok(None);
        }
        // They come in any order.
        ids.sort();
        let settings: Vec<Value> =
            ids.iter().map(|id| archive_settings(api, id)).collect::<anyhow::Result<_>>()?;
        let password = settings
            .iter()
            .flat_map(archive_passwords)
            .chain(settings.iter().map(|settings| get_str_at(settings, "finalPassword")))
            .find(|password| !password.is_empty());
        let auto_extract: Vec<Option<bool>> = settings
            .iter()
            .map(|settings| settings.get("autoExtract").and_then(Value::as_bool))
            .collect();
        let auto_extract = if auto_extract.contains(&Some(false)) {
            false
        } else if auto_extract.contains(&None) {
            LinkgrabberSettings::new(api.clone()).get_auto_extraction_enabled()?
        } else {
            true
        };
        Ok(Some(ArchiveOptions { password: password.unwrap_or_default(), auto_extract }))
    };
    let archive = archive().unwrap_or_else(|e| {
        log::debug!("reading the archives of package {}: {}", package, e);
        None
    });
    let saved = crate::jd::saved_downloads::saved_package(package).unwrap_or_default();
    let chunks: Vec<i64> = saved
        .max_chunks
        .iter()
        .filter_map(|own| {
            own.or_else(|| {
                let general = GeneralSettings::new(api.clone()).get_max_chunks_per_file();
                general.ok().map(i64::from)
            })
        })
        .collect();
    let max_chunks = match (chunks.iter().min(), chunks.iter().max()) {
        (Some(min), Some(max)) if min == max => max.to_string(),
        (Some(min), Some(max)) => format!("{min}–{max}"),
        _ => String::new(),
    };
    PackageExtras { archive, max_chunks }
}

/// Blocking.
fn saved_details(package: i64) -> SavedDetails {
    let saved = crate::jd::saved_downloads::saved_package(package).unwrap_or_default();
    SavedDetails {
        modified: saved.modified.map(format_date).unwrap_or_default(),
        // At least a second, for it isn't zero.
        duration: saved.duration.map(|ms| format_seconds((ms / 1000).max(1))).unwrap_or_default(),
    }
}

/// See [`PackageActions::set_archive`]. Blocking.
fn set_archive(
    api: &JdApi,
    package: i64,
    password: Option<String>,
    auto_extract: Option<bool>,
) -> anyhow::Result<()> {
    for id in archive_ids(api, package)? {
        let mut settings = serde_json::Map::new();
        if let Some(password) = &password {
            // JDownloader tries several, and may have others of its own.
            let mut passwords = archive_passwords(&archive_settings(api, &id)?);
            passwords.splice(..passwords.len().min(1), None);
            passwords.retain(|other| other != password);
            if !password.is_empty() {
                passwords.insert(0, password.clone());
            }
            settings.insert("passwords".to_string(), passwords.into());
        }
        if let Some(auto_extract) = auto_extract {
            settings.insert("autoExtract".to_string(), auto_extract.into());
        }
        api.set_archive_settings(&id, settings.into())?;
    }
    Ok(())
}

/// Edits a package or link, given its id and the new value.
pub(crate) fn action(
    api: &Arc<JdApi>,
    call: fn(&JdApi, i64, &str) -> anyhow::Result<()>,
) -> Box<dyn Fn(i64, String)> {
    let api = api.clone();
    Box::new(move |id, value| {
        let api = api.clone();
        crate::gui::spawn::api_fire(move || {
            if let Err(e) = call(&api, id, &value) {
                log::warn!("editing {}: {}", id, e);
            }
        });
    })
}

/// Enables or disables a package or link, given its id.
fn enable_action(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    call: fn(&JdApi, bool, i64) -> anyhow::Result<()>,
) -> Option<Box<dyn Fn(i64, bool)>> {
    let (api, refresh) = (api.clone(), refresh.clone());
    Some(Box::new(move |id, enabled| {
        let (api, refresh) = (api.clone(), refresh.clone());
        crate::gui::spawn::api_call(
            move || {
                if let Err(e) = call(&api, enabled, id) {
                    log::warn!("enabling {}: {}", id, e);
                }
            },
            move |_| refresh.now(),
        );
    }))
}

fn link_actions(api: &Arc<JdApi>, refresh: &Refresh, remove: impl Fn(i64) + 'static) -> PackageActions {
    PackageActions {
        set_enabled: enable_action(api, refresh, |api, enabled, link| {
            api.set_downloads_enabled(enabled, &[link], &[])
        }),
        remove: Some(Box::new(remove)),
        set_hash: {
            let refresh = refresh.clone();
            Box::new(move |link, hash| {
                file_hash::set(&link.to_string(), &hash);
                refresh.now();
            })
        },
        set_tags: {
            let refresh = refresh.clone();
            Box::new(move |link, tags| {
                crate::gui::link_tags::set(&link.to_string(), &tags);
                refresh.now();
            })
        },
        set_download_password: action(api, |api, link, password| api.set_download_password(&[link], password)),
        ..PackageActions::new(
            action(api, |api, link, name| api.rename_download_link(link, name)),
            // It's the package's.
            Box::new(|_, _| {}),
            action(api, |api, link, priority| api.set_download_priority(&[link], &[], priority)),
            action(api, |api, link, comment| api.set_download_comment(&[link], &[], false, comment)),
        )
    }
}

fn package_actions(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    remove: impl Fn(i64) + 'static,
) -> PackageActions {
    PackageActions {
        set_name: action(api, |api, package, name| api.rename_download_package(package, name)),
        set_directory: action(api, |api, package, dir| api.set_download_directory(dir, &[package])),
        set_priority: action(api, |api, package, priority| {
            api.set_download_priority(&[], &[package], priority)
        }),
        set_archive: {
            let api = api.clone();
            Box::new(move |package, password, auto_extract| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    if let Err(e) = set_archive(&api, package, password, auto_extract) {
                        log::warn!("editing the archives of package {}: {}", package, e);
                    }
                });
            })
        },
        extract: {
            let (api, refresh) = (api.clone(), refresh.clone());
            Box::new(move |package, on_started| {
                let (api, refresh) = (api.clone(), refresh.clone());
                crate::gui::spawn::api_call(
                    move || {
                        api.start_extraction_now(&[], &[package]).unwrap_or_else(|e| {
                            log::warn!("extracting package {}: {}", package, e);
                            false
                        })
                    },
                    move |started| {
                        refresh.now();
                        on_started(started);
                    },
                );
            })
        },
        set_enabled: enable_action(api, refresh, |api, enabled, package| {
            api.set_downloads_enabled(enabled, &[], &[package])
        }),
        remove: Some(Box::new(remove)),
        load_saved: Box::new(|package, on_loaded| {
            crate::gui::spawn::api_call(move || saved_details(package), on_loaded);
        }),
        load_extras: {
            let api = api.clone();
            Box::new(move |package, on_loaded| {
                let api = api.clone();
                crate::gui::spawn::api_call(move || package_extras(&api, package), on_loaded);
            })
        },
        set_comment: action(api, |api, package, comment| {
            api.set_download_comment(&[], &[package], false, comment)
        }),
        set_hash: Box::new(|_, _| {}),
        set_tags: Box::new(|_, _| {}),
        set_download_password: Box::new(|_, _| {}),
    }
}

/// The title of the list, with how many packages and links there are, including
/// those that the filter hides, after what selects them all, and before the bar to
/// search them, `cleanup` and the buttons to filter and sort them.
fn packages_heading(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    cleanup: &gtk4::MenuButton,
    store: &gio::ListStore,
    search: &Rc<DownloadsSearch>,
    sort: &DownloadsSort,
) -> gtk4::Box {
    let title = gtk4::Label::new(None);
    title.add_css_class("title-4");
    title.set_xalign(0.0);
    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    heading.add_css_class("list-heading");
    heading.append(&crate::gui::cells::selection_circle::select_all(view, selection));
    heading.append(&title);
    heading.append(&search.bar);
    // As apart as those of the header bar, which they are in line with.
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    cleanup.set_valign(gtk4::Align::Center);
    buttons.append(cleanup);
    buttons.append(&search.filter_button);
    buttons.append(&sort.button);
    heading.append(&buttons);
    let update = {
        let (heading, store) = (heading.downgrade(), store.clone());
        let search = Rc::downgrade(search);
        move || {
            let Some((heading, search)) = heading.upgrade().zip(search.upgrade()) else {
                return;
            };
            let count = search.count_links();
            let links = tr!("{} link" | "{} links" % count, count);
            title.set_text(&format!("{} • {} ({})", tr!("Packages"), store.n_items(), links));
            // There's a message instead of the list then.
            heading.set_visible(store.n_items() > 0);
        }
    };
    update();
    search.connect_count_changed(update.clone());
    // For the packages that are removed from here.
    store.connect_items_changed(move |_, _, _, _| update());
    heading
}

/// The links that are removed at once from the menu to clean up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cleanup {
    Finished,
    Failed,
    Disabled,
    Offline,
    All,
}

impl Cleanup {
    const EVERY: [Self; 5] = [Self::Finished, Self::Failed, Self::Disabled, Self::Offline, Self::All];

    fn title(self) -> String {
        match self {
            Self::Finished => tr!("Delete finished"),
            Self::Failed => tr!("Delete failed"),
            Self::Disabled => tr!("Delete disabled"),
            Self::Offline => tr!("Delete offline"),
            Self::All => tr!("Delete All"),
        }
        .to_string()
    }

    /// `state` tells the disabled ones apart from the rest, so none of those is
    /// also finished or failed.
    fn includes(self, state: RowState, online: Option<bool>) -> bool {
        match self {
            Self::Finished => state == RowState::Finished,
            Self::Failed => state == RowState::Failed,
            Self::Disabled => state == RowState::Disabled,
            Self::Offline => online == Some(false),
            Self::All => true,
        }
    }
}

/// Those to clean up, as (uuid, bytes loaded), other than what the filter hides.
fn cleanup_rows(
    links: Cleanup,
    child_stores: &ChildStores,
    search: &DownloadsSearch,
) -> Vec<(String, i64)> {
    let mut rows = Vec::new();
    for store in child_stores.borrow().values() {
        for link in store.iter::<glib::BoxedAnyObject>().flatten().filter(|link| search.is_shown(link)) {
            let link = link.borrow::<DownloadRow>();
            if links.includes(link.state, link.online) {
                rows.push((link.uuid.clone(), link.bytes_loaded));
            }
        }
    }
    rows
}

/// The button with the menu to clean up the list. `count` tells how many links
/// there are of each kind, and `remove` removes them, once confirmed.
fn cleanup_button(
    count: impl Fn(Cleanup) -> usize + 'static,
    remove: impl Fn(Cleanup) + 'static,
) -> gtk4::MenuButton {
    let button = gtk4::MenuButton::new();
    button.set_icon_name("user-trash-full-symbolic");
    button.set_tooltip_text(Some(tr!("Clean Up").as_ref()));
    button.add_css_class("flat");
    let remove = Rc::new(remove);
    let group = gio::SimpleActionGroup::new();
    let actions = Cleanup::EVERY.map(|links| {
        let action = gio::SimpleAction::new(&format!("{links:?}").to_lowercase(), None);
        let remove = remove.clone();
        action.connect_activate(move |_, _| remove(links));
        group.add_action(&action);
        (links, action)
    });
    button.insert_action_group("cleanup", Some(&group));
    // Each time it opens, for the numbers to be right.
    button.set_create_popup_func(move |button| {
        let (some, all) = (gio::Menu::new(), gio::Menu::new());
        for (links, action) in &actions {
            let count = count(*links);
            action.set_enabled(count > 0);
            let section = if *links == Cleanup::All { &all } else { &some };
            let title = format!("{} ({})", links.title(), count);
            section.append(Some(&title), Some(&format!("cleanup.{}", action.name())));
        }
        let menu = gio::Menu::new();
        menu.append_section(None, &some);
        menu.append_section(None, &all);
        button.set_menu_model(Some(&menu));
        if let Some(popover) = button.popover() {
            // Not to go past the edge of the window.
            popover.set_halign(gtk4::Align::End);
        }
    });
    button
}

/// Shows a message in place of `table` while the filter leaves nothing in it.
fn with_no_results(
    table: &impl IsA<gtk4::Widget>,
    store: &gio::ListStore,
    shown: &gio::ListModel,
    search: &Rc<DownloadsSearch>,
) -> gtk4::Stack {
    let clear = gtk4::Button::with_label(tr!("Clear Filters").as_ref());
    clear.set_halign(gtk4::Align::Center);
    clear.add_css_class("pill");
    clear.connect_clicked({
        let search = Rc::downgrade(search);
        move |_| {
            if let Some(search) = search.upgrade() {
                search.clear_filters();
            }
        }
    });
    let message = adw::StatusPage::new();
    message.set_icon_name(Some("edit-find-symbolic"));
    message.set_title(tr!("No Results Found").as_ref());
    message.set_child(Some(&clear));
    let stack = gtk4::Stack::new();
    stack.add_named(table, Some("table"));
    stack.add_named(&message, Some("message"));
    shown.connect_items_changed({
        let (stack, store) = (stack.downgrade(), store.clone());
        move |shown, _, _, _| {
            if let Some(stack) = stack.upgrade() {
                let none = shown.n_items() == 0 && store.n_items() > 0;
                stack.set_visible_child_name(if none { "message" } else { "table" });
            }
        }
    });
    stack
}

impl DownloadsPanel {
    pub fn build(
        api: Arc<JdApi>,
        gui_settings: GraphicalUserInterfaceSettings,
    ) -> Self {
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        page.set_vexpand(true);
        page.set_hexpand(true);

        let (filters, sorters) = (Filters::default(), Sorters::default());
        let tree = PackageTree::build::<PackageRow>(
            "downloads",
            |p| p.uuid,
            Some((filters.packages.clone().upcast(), filters.links.clone().upcast())),
            Some((sorters.packages.clone().upcast(), sorters.links.clone().upcast())),
        );
        let sort = DownloadsSort::build(&tree.selection, sorters);
        let (store, child_stores) = (tree.store.clone(), tree.child_stores.clone());
        let (expanded_state, selection) = (tree.expanded_state.clone(), tree.selection.clone());

        let view = gtk4::ColumnView::new(Some(selection.clone()));
        let refresh = Refresh::default();
        let remove = |remove: fn(&Arc<JdApi>, &gtk4::MultiSelection, &gio::ListStore, &ChildStores, &gtk4::ColumnView, i64)| {
            let (api, selection) = (api.clone(), selection.clone());
            let (store, child_stores) = (store.clone(), child_stores.clone());
            let view = view.downgrade();
            move |id| {
                if let Some(view) = view.upgrade() {
                    remove(&api, &selection, &store, &child_stores, &view, id);
                }
            }
        };
        let details = show_package_info(
            &view,
            &selection,
            Source {
                id_of: Box::new(|row| {
                    if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                        return Some(pkg.uuid);
                    }
                    row.try_borrow::<DownloadRow>().ok()?.uuid.parse().ok()
                }),
                package: {
                    let api = api.clone();
                    Box::new(move |row| Some(package_info(&api, &*row.try_borrow::<PackageRow>().ok()?)))
                },
                package_actions: package_actions(&api, &refresh, remove(remove_package)),
                link: {
                    let api = api.clone();
                    Box::new(move |row| Some(link_info(&api, &*row.try_borrow::<DownloadRow>().ok()?)))
                },
                link_actions: link_actions(&api, &refresh, remove(remove_link)),
                are_downloads: true,
            },
        );
        view.set_vexpand(true);
        view.set_hexpand(true);
        view.set_show_column_separators(false);

        // Text column showing `pkg_accessor(&PackageRow)` for package rows
        // (depth 0) and `link_accessor(&DownloadRow)` for link rows (depth 1).
        let dual_text_col = |pkg_accessor: fn(&PackageRow) -> &str,
                             link_accessor: fn(&DownloadRow) -> &str,
                             align: gtk4::Align,
                             title: &str|
         -> (gtk4::ColumnViewColumn, LiveCells) {
            let live = LiveCells::default();
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let label = gtk4::Label::new(None);
                label.set_halign(align);
                label.add_css_class("numeric");
                list_item.set_child(Some(&label));
            });
            factory.connect_bind({
                let live = live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    let Some((_, row)) = tree_item(list_item) else {
                        return;
                    };
                    let Some(label) = list_item.child().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    live.bind(list_item, row, move |row| {
                        if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                            label.set_text(pkg_accessor(&pkg));
                        } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                            label.set_text(link_accessor(&link));
                        }
                    });
                }
            });
            factory.connect_unbind({
                let live = live.clone();
                move |_, list_item| live.unbind(list_item.downcast_ref().unwrap())
            });
            let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
            (col, live)
        };
        let mut live_cells: Vec<LiveCells> = Vec::new();
        // Set by `start_refresh`'s poll; only the speed figure reads it.
        let speed_limited: Rc<Cell<bool>> = Rc::new(Cell::new(false));

        // Name: TreeExpander (package/link indentation) +
        // file/package icon + label.
        let name_col = {
            let col = build_name_column::<PackageRow, DownloadRow>(
                tr!("Name").as_ref(),
                200,
                "downloads",
                expanded_state.clone(),
                |p| p.uuid,
                |p| &p.name,
                (|r| &r.file_type_icon, |r| &r.name),
            );
            // The progress bar behind each row and the emblem on its icon.
            // The bar hangs from the name
            // column because it's the only one that can't be hidden.
            let row_live = LiveCells::default();
            if let Some(factory) = col.factory().and_downcast::<gtk4::SignalListItemFactory>() {
                factory.connect_bind({
                    let (row_live, details) = (row_live.clone(), details.clone());
                    move |_, list_item| {
                        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                        let Some((_, row)) = tree_item(list_item) else {
                            return;
                        };
                        let Some(emblem) = row_emblem(list_item) else {
                            return;
                        };
                        let item = list_item.clone();
                        let details = details.clone();
                        row_live.bind(list_item, row, move |row| {
                            if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                                set_row_name(&item, &pkg.name, Some((pkg.finished_file_count, pkg.file_count)));
                                details.show_name(&item, false, pkg.uuid, &pkg.name);
                                set_row_progress(&item, pkg.progress, pkg.state);
                                update_emblem(&emblem, pkg.state, &pkg.status, &pkg.status_icon, pkg.downloading);
                            } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                                set_row_name(&item, &link.name, None);
                                details.show_name(&item, true, link.uuid.parse().unwrap_or(0), &link.name);
                                set_row_progress(&item, link.progress, link.state);
                                update_emblem(&emblem, link.state, &link.status, &link.status_icon, link.downloading);
                            }
                        });
                    }
                });
                factory.connect_unbind({
                    let row_live = row_live.clone();
                    let details = details.clone();
                    move |_, list_item| {
                        let list_item = list_item.downcast_ref().unwrap();
                        row_live.unbind(list_item);
                        details.forget_name(list_item);
                    }
                });
            }
            live_cells.push(row_live);
            view.append_column(&col);
            mark_blocks(&view, &col);
            crate::gui::cells::selection_circle::add_to(&selection, &col);
            col
        };

        let (size_col, size_live) = dual_text_col(
            |p| &p.size_text,
            |r| &r.size_text,
            gtk4::Align::End,
            tr!("Size").as_ref(),
        );
        view.append_column(&size_col);
        live_cells.push(size_live);

        // Status: progress + text. `status` as returned by the API is already
        // the exact label JDownloader's own column would show, for both links
        // and packages (its icon is the row's emblem, see `update_emblem`). While downloading, the current
        // speed takes the place of the text.
        let status_col = {
            let status_live = LiveCells::default();
            // The speed turns red whenever a global speed limit is on,
            // regardless of any row's actual speed, as in JDownloader's own
            // `SpeedColumn`.
            let speed_limited = speed_limited.clone();
            let update = move |(percent, running, label): &(gtk4::Label, gtk4::Label, gtk4::Label),
                               progress: &str,
                               running_count: i64,
                               status: &str,
                               speed: Option<&str>| {
                fn set_class(widget: &impl IsA<gtk4::Widget>, class: &str, on: bool) {
                    if on {
                        widget.add_css_class(class);
                    } else {
                        widget.remove_css_class(class);
                    }
                }
                percent.set_text(progress);
                running.set_text(&format!("({running_count})"));
                running.set_visible(running_count > 0);
                label.set_text(speed.unwrap_or(status));
                label.set_tooltip_text(Some(status));
                set_class(label, "numeric", speed.is_some());
                set_class(label, "error", speed.is_some() && speed_limited.get());
            };
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, STATUS_SPACING);
                let label = gtk4::Label::new(None);
                label.set_xalign(0.0);
                label.set_hexpand(true);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                label.set_has_tooltip(true);
                let percent = gtk4::Label::new(None);
                percent.add_css_class("progress-percent");
                percent.add_css_class("numeric");
                percent.set_valign(gtk4::Align::Center);
                // As wide as "100%" in every row.
                percent.set_width_chars(PERCENT_CHARS);
                // How many links of a package are being downloaded.
                let running = gtk4::Label::new(None);
                running.add_css_class("running-count");
                running.add_css_class("numeric");
                running.set_tooltip_text(Some(tr!("Running downloads").as_ref()));
                running.set_visible(false);
                hbox.append(&percent);
                hbox.append(&running);
                hbox.append(&label);
                list_item.set_child(Some(&hbox));
            });
            factory.connect_bind({
                let status_live = status_live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    let Some((_, row)) = tree_item(list_item) else {
                        return;
                    };
                    let Some(hbox) = list_item.child().and_downcast::<gtk4::Box>() else {
                        return;
                    };
                    let Some(percent) = hbox.first_child().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    let Some(running) = percent.next_sibling().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    let Some(label) = running.next_sibling().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    let widgets = (percent, running, label);
                    let update = update.clone();
                    status_live.bind(list_item, row, move |row| {
                        if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                            update(&widgets, &pkg.progress_text, pkg.running_count, &pkg.status, pkg.shown_speed());
                        } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                            update(&widgets, &link.progress_text, 0, &link.status, link.shown_speed());
                        }
                    });
                }
            });
            factory.connect_unbind({
                let status_live = status_live.clone();
                move |_, list_item| status_live.unbind(list_item.downcast_ref().unwrap())
            });
            let col = gtk4::ColumnViewColumn::new(Some(tr!("Status").as_ref()), Some(factory));
            col.set_resizable(false);
            view.append_column(&col);
            live_cells.push(status_live);
            col
        };

        let (eta_col, eta_live) = dual_text_col(
            |p| &p.eta_text,
            |r| &r.eta_text,
            gtk4::Align::Center,
            tr!("ETA").as_ref(),
        );
        view.append_column(&eta_col);
        live_cells.push(eta_live);
        let expander_col = append_expander_column(&view, &details.sections);

        let table_scroll = gtk4::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .build();
        let search = DownloadsSearch::build(&view, &name_col, &tree, filters, &sort);
        let fit_columns = fit_columns(
            &view,
            &table_scroll,
            Columns {
                name: name_col.clone(),
                size: size_col,
                status: status_col,
                eta: eta_col,
                expander: expander_col,
            },
            |row| {
                let obj = row.item().and_downcast::<glib::BoxedAnyObject>()?;
                if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                    return Some(RowSize { text: pkg.size_text.clone(), downloading: pkg.downloading });
                }
                let link = obj.try_borrow::<DownloadRow>().ok()?;
                Some(RowSize { text: link.size_text.clone(), downloading: link.downloading })
            },
            {
                let set_bar = setup_view(&view);
                let search = Rc::downgrade(&search);
                move |widths| {
                    set_bar(widths.bar, widths.bar_end);
                    if let Some(search) = search.upgrade() {
                        search.set_width(widths.name);
                    }
                }
            },
        );
        let on_rows_changed: Rc<dyn Fn()> = Rc::new({
            let update_details = details.update.clone();
            move || {
                fit_columns();
                update_details();
            }
        });

        let table = crate::gui::row_drag::enable(
            &view,
            &table_scroll,
            &name_col,
            |row| {
                let obj = row.item().and_downcast::<glib::BoxedAnyObject>()?;
                if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                    return Some(pkg.uuid);
                }
                let link = obj.try_borrow::<DownloadRow>().ok()?;
                link.uuid.parse().ok()
            },
            {
                let sort = sort.clone();
                move || !sort.is_sorted()
            },
            {
                let (api, refresh) = (api.clone(), refresh.clone());
                let (store, child_stores) = (store.clone(), child_stores.clone());
                let (view, selection) = (view.downgrade(), selection.clone());
                move |place| {
                    if let Some(view) = view.upgrade() {
                        move_row(&view, &selection, &store, &child_stores, place);
                    }
                    let (api, refresh) = (api.clone(), refresh.clone());
                    crate::gui::spawn::api_call(
                        move || match place.package {
                            Some(package) => api.move_download_links(&[place.id], place.after, package),
                            None => api.move_download_packages(&[place.id], place.after),
                        },
                        move |result| {
                            if let Err(e) = result {
                                log::warn!("move by dragging failed: {}", e);
                            }
                            refresh.now();
                        },
                    );
                }
            },
        );
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let cleanup = cleanup_button(
            {
                let (child_stores, search) = (child_stores.clone(), search.clone());
                move |links| cleanup_rows(links, &child_stores, &search).len()
            },
            {
                let (api, selection) = (api.clone(), selection.clone());
                let (store, child_stores) = (store.clone(), child_stores.clone());
                let (view, search) = (view.downgrade(), search.clone());
                move |links| {
                    if let Some(view) = view.upgrade() {
                        let rows = cleanup_rows(links, &child_stores, &search);
                        let what = Removed::Cleanup(links);
                        remove_links(&api, &selection, &store, &child_stores, &view, rows, 0, what);
                    }
                }
            },
        );
        list.append(&packages_heading(&view, &tree.selection, &cleanup, &store, &search, &sort));
        list.append(&crate::gui::package_tree::with_empty_state(
            &with_no_results(&table, &store, &tree.shown, &search),
            &store,
            crate::gui::icon_key::ICON_DOWNLOAD,
            tr!("No Downloads").as_ref(),
        ));
        page.append(&list);

        let rows = crate::gui::row_click::RowFinder::new(&view, &name_col);
        crate::gui::row_click::enable(&view, &rows, move |row| details.sections.toggle(row));

        // Overview
        let overview = Rc::new(crate::gui::overview_panel::OverviewPanel::build(
            overview_field_defs(),
            overview_actions(gui_settings.clone()),
        ));
        page.append(&overview.widget);
        crate::gui::overview_panel::restore_field_visibility(
            overview.clone(),
            {
                let gui_settings = gui_settings.clone();
                move || gui_settings.is_ready()
            },
            {
                let gui_settings = gui_settings.clone();
                move || {
                    overview_field_defs()
                        .into_iter()
                        .map(|d| {
                            let visible = gui_settings.get_flag(d.cfg_key, d.default_visible).unwrap_or(d.default_visible);
                            (d.key, visible)
                        })
                        .collect()
                }
            },
        );

        // Ctrl+V / Ctrl+Shift+V "Paste Links" shortcuts (JDownloader's own
        // `PasteLinksAction` accelerators), active while the download table
        // itself has focus — attached to `view` rather than the whole
        // panel so it doesn't steal normal Ctrl+V paste from the search
        // entry or any other text field.
        let paste_shortcut_controller = gtk4::EventControllerKey::new();
        paste_shortcut_controller.connect_key_pressed({
            let api = api.clone();
            move |_, key, _, modifier| {
                if key == gtk4::gdk::Key::v && modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK) {
                    let deep = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                    crate::gui::link_grabber_panel::paste_links(api.clone(), deep);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        view.add_controller(paste_shortcut_controller);

        // View options, shown in the main menu while this view is current.
        let view_options = crate::gui::menus::Toggles::new("downloads-view");
        let overview_check =
            view_options.add(&view_options.menu, "overview", tr!("Overview").as_ref());

        // Overview panel visibility: not shown anywhere else, so
        // a plain one-time load is enough.
        let loading_settings = Rc::new(Cell::new(true));
        crate::gui::spawn::api_call(
            {
                let gui_settings = gui_settings.clone();
                move || {
                    gui_settings.get_flag("DownloadTabOverviewVisible", true).unwrap_or(true)
                }
            },
            {
                let loading_settings = loading_settings.clone();
                let overview_check = overview_check.clone();
                let overview = overview.clone();
                move |overview_visible| {
                    overview_check.set_active(overview_visible);
                    overview.widget.set_visible(overview_visible);
                    loading_settings.set(false);
                }
            },
        );
        overview_check.connect_toggled({
            let gui_settings = gui_settings.clone();
            let loading_settings = loading_settings.clone();
            let overview = overview.clone();
            move |btn| {
                let value = btn.is_active();
                overview.widget.set_visible(value);
                if loading_settings.get() {
                    return;
                }
                let gui_settings = gui_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = gui_settings.set_flag("DownloadTabOverviewVisible", value);
                });
            }
        });

        Self {
            widget: page,
            view_options,
            store,
            child_stores,
            selection,
            search,
            sort,
            rows,
            view,
            overview,
            live_cells,
            on_rows_changed,
            speed_limited,
            refresh,
        }
    }

    /// Starts the periodic refresh loop (every 2 s).
    ///
    /// Fetches downloads from JDownloader, updates the package/link tree, and
    /// fires a notification when all active downloads complete.
    pub fn start_refresh(
        &self,
        api: Arc<JdApi>,
        window: adw::ApplicationWindow,
        app: adw::Application,
        toast_overlay: adw::ToastOverlay,
    ) {
        let view = self.view.clone();
        let store = self.store.clone();
        let child_stores = self.child_stores.clone();
        let selection = self.selection.clone();
        let overview = self.overview.clone();
        let live_cells = self.live_cells.clone();
        let on_rows_changed = self.on_rows_changed.clone();
        let speed_limited = self.speed_limited.clone();
        let (search, sort) = (self.search.clone(), self.sort.clone());
        let completion = Rc::new(RefCell::new(CompletionWatch::default()));
        let icon_fetching: Arc<Mutex<std::collections::HashSet<String>>> =
            Arc::new(Mutex::new(std::collections::HashSet::new()));

        // How many were started, and which one the table shows.
        let (started_count, shown) = (Cell::new(0u64), Rc::new(Cell::new(0u64)));
        let after_check = self.refresh.clone();
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            let number = started_count.get() + 1;
            started_count.set(number);
            let shown = shown.clone();
            let api = api.clone();
            let view = view.clone();
            let store = store.clone();
            let child_stores = child_stores.clone();
            let selection = selection.clone();
            let overview = overview.clone();
            let live_cells = live_cells.clone();
            let on_rows_changed = on_rows_changed.clone();
            let speed_limited = speed_limited.clone();
            let (search, sort) = (search.clone(), sort.clone());
            let completion = completion.clone();
            let icon_fetching = icon_fetching.clone();
            let window = window.clone();
            let app = app.clone();
            let toast_overlay = toast_overlay.clone();
            let refresh = after_check.clone();

            let (tx, rx) = async_channel::bounded::<(Vec<Value>, Vec<Value>, bool, bool, bool)>(1);
            let api_fetch = api.clone();
            std::thread::spawn(move || {
                if let Ok((packages, links)) = api_fetch.query_downloads() {
                    let limit_enabled = GeneralSettings::new(api_fetch.clone())
                        .get_download_speed_limit_enabled()
                        .unwrap_or(false);
                    let status = api_fetch.get_toolbar_status().ok();
                    let paused = status.as_ref().is_some_and(|status| status.pause);
                    let started = status.is_none_or(|status| status.running);
                    let _ = tx.try_send((packages, links, limit_enabled, paused, started));
                }
            });

            glib::MainContext::default().spawn_local(async move {
                if let Ok((packages_json, links_json, limit_enabled, paused, started)) = rx.recv().await {
                    // They may take more or less.
                    if number < shown.replace(number.max(shown.get())) {
                        return;
                    }
                    speed_limited.set(limit_enabled);
                    update_overview_values(&overview, packages_json.len(), &links_json);
                    let new_links: Vec<DownloadRow> = links_json
                        .iter()
                        .map(|link| row_from_json(link, link_state(link, paused)))
                        .map(|mut link| {
                            let on_checked = {
                                let (window, app) = (window.clone(), app.clone());
                                let (toast_overlay, refresh) = (toast_overlay.clone(), refresh.clone());
                                let name = link.name.clone();
                                move |status| {
                                    if status == file_hash::Status::Differs {
                                        let title = tr!("The file is not the expected one");
                                        super::notifications::send(&window, &app, &toast_overlay, title.as_ref(), &name);
                                    }
                                    refresh.now();
                                }
                            };
                            let file = std::path::Path::new(&link.save_to).join(&link.name);
                            file_hash::check(&link.uuid, file, link.finished, on_checked);
                            show_hash(&mut link);
                            link.tags = crate::gui::link_tags::of(&link.uuid);
                            link
                        })
                        .collect();
                    let mut states: HashMap<i64, Vec<RowState>> = HashMap::new();
                    for row in &new_links {
                        states.entry(row.package_uuid).or_default().push(row.state);
                    }
                    let new_packages: Vec<PackageRow> = packages_json
                        .iter()
                        .map(|pkg| {
                            let uuid = get_num_at(pkg, "uuid").unwrap_or(0);
                            let links = states.remove(&uuid).unwrap_or_default();
                            package_row_from_json(pkg, package_state(links.into_iter()))
                        })
                        .collect();

                    // Trigger fetches for status icon keys that couldn't be
                    // resolved locally: JDownloader hands out an opaque
                    // `"kc.<hash>"` key (a server-composited progress/merged
                    // icon) for `statusIconKey` whenever a link or package
                    // is actively downloading, with no bundled PNG
                    // equivalent — see `remote_icon`.
                    for key in packages_json
                        .iter()
                        .chain(links_json.iter())
                        .filter_map(|v| v.get("statusIconKey").and_then(Value::as_str))
                    {
                        if key.is_empty()
                            || crate::gui::remote_icon::resolve(key).is_some()
                            || icon_fetching.lock().unwrap().contains(key)
                        {
                            continue;
                        }
                        icon_fetching.lock().unwrap().insert(key.to_string());
                        let key = key.to_string();
                        let api = api.clone();
                        let icon_fetching = icon_fetching.clone();
                        std::thread::spawn(move || {
                            if let Err(e) = crate::gui::remote_icon::fetch(&api, &key) {
                                log::warn!("status icon for {}: {}", key, e);
                            }
                            icon_fetching.lock().unwrap().remove(&key);
                        });
                    }

                    // "All downloads complete" notification.
                    let progress: Vec<_> = new_links
                        .iter()
                        .map(|link| LinkProgress {
                            uuid: &link.uuid,
                            running: link.running,
                            finished: link.finished,
                            pending: link.enabled
                                && !link.finished
                                && !link.skipped
                                && link.state != RowState::Failed,
                        })
                        .collect();
                    let completed = completion.borrow_mut().update(&progress, started);
                    if let Some(count) = completed {
                        super::notifications::send(
                            &window,
                            &app,
                            &toast_overlay,
                            tr!("Downloads complete").as_ref(),
                            tr!("One file downloaded successfully"
                                | "{n} files downloaded successfully" % count)
                                .as_ref(),
                        );
                    }

                    // Capture the current selection (by identity) before
                    // touching any store, since positions inside a child
                    // store aren't the same coordinate space as the
                    // flattened tree the selection model exposes.
                    let selected = SelectedIds::of(&selection);

                    let mut links_by_package: HashMap<i64, Vec<DownloadRow>> = HashMap::new();
                    for row in new_links {
                        links_by_package.entry(row.package_uuid).or_default().push(row);
                    }

                    // Changing the row with the keyboard focus (if the user had
                    // clicked it) destroys its widget, and GTK doesn't reassign
                    // the focus on its own, so without this the Delete shortcut
                    // would silently stop receiving events.
                    // Not while the user is editing a package, though.
                    let had_focus = view.root().and_then(|r| r.focus()).is_some_and(|f| {
                        (f == *view.upcast_ref::<gtk4::Widget>() || f.is_ancestor(&view)) && !is_editing(&f)
                    });

                    // Always in place: replacing a row makes GTK lay the list
                    // out again, which would collapse the package, drop the
                    // selection of its links and swallow the click the user
                    // may be making on its details.
                    let some_changed = Cell::new(false);
                    let repaint = |row: &glib::BoxedAnyObject| {
                        for live in &live_cells {
                            live.update(row);
                        }
                        some_changed.set(true);
                    };
                    sync_store_keep_expanded(&store, new_packages, |p| p.uuid, |_, _| true, repaint);

                    // Drop child stores for packages that no longer exist.
                    let current_uuids: std::collections::HashSet<i64> =
                        links_by_package.keys().copied().collect();
                    child_stores
                        .borrow_mut()
                        .retain(|uuid, _| current_uuids.contains(uuid));

                    for (package_uuid, links) in links_by_package {
                        let child_store = child_stores
                            .borrow_mut()
                            .entry(package_uuid)
                            .or_insert_with(|| {
                                gio::ListStore::builder()
                                    .item_type(glib::BoxedAnyObject::static_type())
                                    .build()
                            })
                            .clone();
                        sync_store_keep_expanded(
                            &child_store,
                            links,
                            |link| link.uuid.clone(),
                            // The icon for the type of file is only set on bind.
                            |old, new| old.name == new.name,
                            repaint,
                        );
                    }
                    if some_changed.get() {
                        on_rows_changed();
                    }

                    // Moving a row that's being edited would lose what was written.
                    if !view.root().and_then(|root| root.focus()).is_some_and(|focus| is_editing(&focus)) {
                        sort.rows_changed();
                    }
                    search.rows_changed();
                    selected.restore(&selection);

                    if had_focus {
                        focus_list(&view);
                    }
                }
            });
        });
        self.refresh.0.replace(Some(refresh.clone()));
        glib::source::timeout_add_local(Duration::from_secs(2), move || {
            refresh();
            glib::ControlFlow::Continue
        });
    }

    /// All package uuids, top-to-bottom in the order JDownloader returned
    /// them (== the order shown, since [`sync_store`] never reorders items
    /// on its own). Used by the toolbar's move actions to compute a target
    /// package for `movePackages`'s `afterDestPackageId`.
    pub fn all_package_uuids(&self) -> Vec<i64> {
        (0..self.store.n_items())
            .filter_map(|pos| {
                self.store
                    .item(pos)
                    .and_downcast::<glib::BoxedAnyObject>()
                    .map(|obj| obj.borrow::<PackageRow>().uuid)
            })
            .collect()
    }

    /// Currently selected package uuids (depth-0 tree rows only), in
    /// top-to-bottom order.
    pub fn selected_package_uuids(&self) -> Vec<i64> {
        let bitset = self.selection.selection();
        (0..bitset.size())
            .filter_map(|i| {
                let pos = bitset.nth(i as u32);
                let tree_row = self.selection.item(pos).and_downcast::<gtk4::TreeListRow>()?;
                if tree_row.depth() != 0 {
                    return None;
                }
                let obj = tree_row.item()?.downcast::<glib::BoxedAnyObject>().ok()?;
                let uuid = obj.borrow::<PackageRow>().uuid;
                Some(uuid)
            })
            .collect()
    }
}

/// Walks the flattened tree and collects `(uuid, bytes_loaded)` for every
/// row that should be removed for the current selection: individually
/// selected link rows, plus (mirroring JDownloader) every link belonging to
/// a selected package row, since deleting a package deletes all files
/// inside it, other than those the filter hides.
fn selected_rows(
    selection: &gtk4::MultiSelection,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    search: &DownloadsSearch,
) -> Vec<(String, i64)> {
    let bitset = selection.selection();
    let stores = child_stores.borrow();
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::new();
    let mut push = |uuid: String, bytes_loaded: i64| {
        if seen.insert(uuid.clone()) {
            rows.push((uuid, bytes_loaded));
        }
    };
    for i in 0..bitset.size() {
        let pos = bitset.nth(i as u32);
        let Some(tree_row) = selection.item(pos).and_downcast::<gtk4::TreeListRow>() else {
            continue;
        };
        if tree_row.depth() == 0 {
            let Some(obj) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            let package_uuid = obj.borrow::<PackageRow>().uuid;
            if let Some(store) = stores.get(&package_uuid) {
                for child in store.iter::<glib::BoxedAnyObject>().flatten() {
                    if search.is_shown(&child) {
                        let row = child.borrow::<DownloadRow>();
                        push(row.uuid.clone(), row.bytes_loaded);
                    }
                }
            }
        } else if let Some(obj) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() {
            let row = obj.borrow::<DownloadRow>();
            push(row.uuid.clone(), row.bytes_loaded);
        }
    }
    rows
}

/// Selected link/package ids for archive-related actions
/// (`extraction/startExtractionNow`, `extraction/getArchiveInfo`, etc.),
/// which take `linkIds`/`packageIds` separately rather than always
/// resolving a package down to its children: a selected package row
/// contributes its own uuid to `package_ids` (letting JDownloader resolve
/// its archives itself), while a selected link row contributes its uuid,
/// parsed back to the `i64` it always was (see `row_from_json`), to
/// `link_ids`.
pub(crate) fn selected_archive_ids(
    selection: &gtk4::MultiSelection,
) -> (Vec<i64>, Vec<i64>) {
    let bitset = selection.selection();
    let mut link_ids = Vec::new();
    let mut package_ids = Vec::new();
    for i in 0..bitset.size() {
        let pos = bitset.nth(i as u32);
        let Some(tree_row) = selection.item(pos).and_downcast::<gtk4::TreeListRow>() else {
            continue;
        };
        let Some(obj) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() else {
            continue;
        };
        if tree_row.depth() == 0 {
            package_ids.push(obj.borrow::<PackageRow>().uuid);
        } else if let Ok(id) = obj.borrow::<DownloadRow>().uuid.parse::<i64>() {
            link_ids.push(id);
        }
    }
    (link_ids, package_ids)
}

/// Removes link rows matching `uuids` from whichever per-package child store
/// currently holds them.
fn remove_rows_by_uuid(
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    uuids: &std::collections::HashSet<String>,
) {
    for store in child_stores.borrow().values() {
        let mut pos = store.n_items();
        while pos > 0 {
            pos -= 1;
            if let Some(obj) = store.item(pos).and_downcast::<glib::BoxedAnyObject>() {
                if uuids.contains(&obj.borrow::<DownloadRow>().uuid) {
                    store.remove(pos);
                }
            }
        }
    }
}

/// Removes from the top-level store any package whose child store is now
/// empty, so a package that was fully deleted disappears immediately
/// instead of lingering as an empty row until the next periodic refresh.
fn prune_empty_packages(
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
) {
    let mut pos = store.n_items();
    while pos > 0 {
        pos -= 1;
        if let Some(obj) = store.item(pos).and_downcast::<glib::BoxedAnyObject>() {
            let uuid = obj.borrow::<PackageRow>().uuid;
            let empty = child_stores
                .borrow()
                .get(&uuid)
                .is_some_and(|s| s.n_items() == 0);
            if empty {
                store.remove(pos);
                child_stores.borrow_mut().remove(&uuid);
            }
        }
    }
}

/// Gives `view` the keyboard focus, on the row that had it last, unless one
/// has it already.
pub(crate) fn focus_list(view: &gtk4::ColumnView) {
    // Rows that were just added can't keep it until they are on the screen,
    // which they are by the second frame.
    let frame = Cell::new(0);
    view.add_tick_callback(move |view, _| {
        frame.set(frame.get() + 1);
        if frame.get() < 2 {
            return glib::ControlFlow::Continue;
        }
        let is_on_a_row = || {
            view.root().and_then(|root| root.focus()).is_some_and(|focus| {
                focus != *view.upcast_ref::<gtk4::Widget>()
                    && focus.is_ancestor(view)
                    && focus.is_mapped()
            })
        };
        if !is_on_a_row() {
            view.grab_focus();
        }
        // The item at the end that isn't a row (see `package_info`), which may
        // be the one at the position that had it, doesn't take it.
        let rows = view.model().map_or(0, |model| model.n_items().saturating_sub(1));
        if rows > 0 && !is_on_a_row() {
            view.scroll_to(rows - 1, None, gtk4::ListScrollFlags::FOCUS, None);
        }
        glib::ControlFlow::Break
    });
}

/// Selects and focuses the flattened-tree row at `pos` (clamped to the last
/// row once items have been removed), so after deleting a selection the row
/// that slid up to fill its place ends up selected and focused — mirroring
/// how most file managers handle "delete the selected item(s)".
pub fn select_and_focus_row(view: &gtk4::ColumnView, selection: &gtk4::MultiSelection, pos: u32) {
    let n = selection.n_items();
    if n == 0 {
        return;
    }
    let mut target = pos.min(n - 1);
    // The downloads table ends with an item that isn't a row.
    if !selection.item(target).is_some_and(|item| item.is::<gtk4::TreeListRow>()) {
        target = target.saturating_sub(1);
    }
    selection.select_item(target, true);
    view.scroll_to(target, None, gtk4::ListScrollFlags::SELECT, None);
    focus_list(view);
}

/// What's selected, to select it again once its rows have been replaced.
pub(crate) struct SelectedIds {
    packages: HashSet<i64>,
    links: HashSet<String>,
}

impl SelectedIds {
    pub(crate) fn of(selection: &gtk4::MultiSelection) -> Self {
        let mut ids = Self { packages: HashSet::new(), links: HashSet::new() };
        let bitset = selection.selection();
        for i in 0..bitset.size() {
            let row = selection.item(bitset.nth(i as u32)).and_downcast::<gtk4::TreeListRow>();
            let Some(item) = row.and_then(|row| row.item()).and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            if let Ok(package) = item.try_borrow::<PackageRow>() {
                ids.packages.insert(package.uuid);
            } else if let Ok(link) = item.try_borrow::<DownloadRow>() {
                ids.links.insert(link.uuid.clone());
            };
        }
        ids
    }

    pub(crate) fn restore(&self, selection: &gtk4::MultiSelection) {
        if self.packages.is_empty() && self.links.is_empty() {
            return;
        }
        for pos in 0..selection.n_items() {
            let row = selection.item(pos).and_downcast::<gtk4::TreeListRow>();
            let Some(item) = row.and_then(|row| row.item()).and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            let matches = if let Ok(package) = item.try_borrow::<PackageRow>() {
                self.packages.contains(&package.uuid)
            } else if let Ok(link) = item.try_borrow::<DownloadRow>() {
                self.links.contains(&link.uuid)
            } else {
                false
            };
            if matches {
                selection.select_item(pos, false);
            }
        }
    }
}

/// Selects only the row at a point of the view, unless it's already selected, for
/// a menu to act on it. Returns what selects what was selected before, to call
/// once the menu is closed.
pub fn select_for_menu(panel: &DownloadsPanel, x: f64, y: f64) -> Option<impl Fn()> {
    let row = panel.rows.row_at(x, y)?;
    let is_selected = |row: &gtk4::TreeListRow| panel.selection.is_selected(row.position());
    if is_selected(&row) || row.parent().is_some_and(|package| is_selected(&package)) {
        return None;
    }
    let before = SelectedIds::of(&panel.selection);
    panel.selection.select_item(row.position(), true);
    let selection = panel.selection.clone();
    Some(move || {
        selection.unselect_all();
        before.restore(&selection);
    })
}

/// Moves the row of a package or link, without waiting for JDownloader to.
fn move_row(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    place: Move,
) {
    let store = match place.package {
        Some(package) => child_stores.borrow().get(&package).cloned(),
        None => Some(store.clone()),
    };
    let Some(store) = store else {
        return;
    };
    let id_of = |item: &glib::BoxedAnyObject| {
        if let Ok(package) = item.try_borrow::<PackageRow>() {
            return Some(package.uuid);
        }
        item.try_borrow::<DownloadRow>().ok()?.uuid.parse().ok()
    };
    let position_of =
        |id: i64| store.iter::<glib::BoxedAnyObject>().flatten().position(|item| id_of(&item) == Some(id));
    let Some(item) = position_of(place.id).and_then(|pos| store.item(pos as u32)) else {
        return;
    };
    let row_of_item = || {
        (0..selection.n_items())
            .filter_map(|pos| selection.item(pos).and_downcast::<gtk4::TreeListRow>())
            .find(|row| row.item().as_ref() == Some(&item))
    };
    let was_expanded = row_of_item().is_some_and(|row| row.is_expanded());
    let selected = SelectedIds::of(selection);
    // Otherwise it would go from the row that is taken out to some other, and
    // the list would scroll to it.
    if let Some(root) = view.root() {
        if root.focus().is_some_and(|focus| focus.is_ancestor(view)) {
            root.set_focus(None::<&gtk4::Widget>);
        }
    }
    if let Some(pos) = position_of(place.id) {
        store.remove(pos as u32);
    }
    let pos = position_of(place.after).map_or(0, |pos| pos + 1);
    store.insert(pos as u32, &item);
    if let Some(row) = row_of_item() {
        row.set_expanded(was_expanded);
        selected.restore(selection);
        // Once the list knows where it is.
        let view = view.clone();
        glib::idle_add_local_once(move || focus_row(&view, row.position()));
    }
}

/// Like [`select_and_focus_row`], but without selecting it.
fn focus_row(view: &gtk4::ColumnView, pos: u32) {
    // The last item isn't a row.
    let rows = view.model().map_or(0, |model| model.n_items().saturating_sub(1));
    if rows > 0 {
        view.scroll_to(pos.min(rows - 1), None, gtk4::ListScrollFlags::FOCUS, None);
        focus_list(view);
    }
}

/// `DeleteFileOptions` enum names, as used by JDownloader's `/downloadsV2/cleanup`.
const MODE_REMOVE_LINKS_ONLY: &str = "REMOVE_LINKS_ONLY";
const MODE_RECYCLE_FILES: &str = "REMOVE_LINKS_AND_RECYCLE_FILES";
const MODE_DELETE_FILES: &str = "REMOVE_LINKS_AND_DELETE_FILES";

/// Config key for the "Don't show this again" checkbox on this dialog
/// (mirrors JDownloader's per-dialog dont-show-again registry).
const SKIP_CONFIRM_KEY: &str = "skip_confirm_downloads_remove";
/// The same for the button of a package.
const SKIP_CONFIRM_PACKAGE_KEY: &str = "skip_confirm_package_remove";

/// What's being removed, to tell it when asking.
enum Removed<'a> {
    Selected,
    /// The name of a whole package.
    Package(&'a str),
    Cleanup(Cleanup),
}

/// Asks before removing downloads: a summary of what will be removed, plus
/// (only when some data was already downloaded) whether to also recycle or
/// permanently delete the files on disk. Calls `on_confirm` with the chosen
/// delete mode.
fn confirm_remove(
    parent: &impl IsA<gtk4::Widget>,
    link_count: usize,
    bytes_loaded: i64,
    local_file_count: usize,
    links_left: usize,
    what: Removed,
    on_confirm: impl FnOnce(&'static str) + 'static,
) {
    let (skip_key, heading) = match &what {
        Removed::Package(name) => (Some(SKIP_CONFIRM_PACKAGE_KEY), tr!("Delete the Package “{}”?", name)),
        Removed::Selected => (Some(SKIP_CONFIRM_KEY), tr!("Delete Selected Downloads?")),
        // It would take a single click to empty the list.
        Removed::Cleanup(_) => (None, tr!("Clean Up Downloads?")),
    };
    let mut body = tr!("{n} link remaining" | "{n} links remaining" % links_left).to_string();
    match what {
        Removed::Package(_) => {}
        Removed::Selected => {
            let what = tr!("Delete selected link" | "Delete selected links" % link_count);
            body = format!("{what} — {body}");
        }
        Removed::Cleanup(links) => {
            let count = tr!("{} link" | "{} links" % link_count, link_count);
            body = format!("{}: {} — {}", links.title(), count, body);
        }
    }
    if local_file_count > 0 {
        body.push('\n');
        body.push_str(&tr!(
            "{n} file ({}) on disk" | "{n} files ({}) on disk" % local_file_count,
            format_size_jd(bytes_loaded)
        ));
    }
    let choices = if bytes_loaded > 0 {
        vec![
            tr!("Keep all downloaded files - just remove links from JDownloader").to_string(),
            tr!("Move downloaded files to Trash & remove links from JDownloader").to_string(),
            tr!("Delete downloaded files permanently from disk & remove links from JDownloader")
                .to_string(),
        ]
    } else {
        Vec::new()
    };
    crate::gui::dialogs::confirm(
        parent,
        skip_key,
        heading.as_ref(),
        &body,
        &choices,
        move |choice| {
            on_confirm(match choice {
                1 => MODE_RECYCLE_FILES,
                2 => MODE_DELETE_FILES,
                _ => MODE_REMOVE_LINKS_ONLY,
            })
        },
    );
}

/// Removes the selected downloads from the list, mirroring JDownloader's
/// "Remove"/"Delete" action: prompts for confirmation (as JDownloader does)
/// and, depending on the chosen mode, either only detaches the entries from
/// the list or also recycles/permanently deletes the downloaded files.
pub fn remove_selected(
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    view: &gtk4::ColumnView,
    search: &DownloadsSearch,
) {
    let rows = selected_rows(selection, child_stores, search);
    // Lowest flattened-tree position among the rows about to be removed:
    // once they're gone, the row that slides up into this position is the
    // one immediately below the deleted selection.
    let focus_pos = selection.selection().minimum();
    remove_links(api, selection, store, child_stores, view, rows, focus_pos, Removed::Selected);
}

/// Like [`remove_selected`], but for a whole package, whether it's selected or
/// not.
fn remove_package(
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    view: &gtk4::ColumnView,
    package: i64,
) {
    let position_and_name = (0..selection.n_items()).find_map(|pos| {
        let row = selection.item(pos).and_downcast::<gtk4::TreeListRow>()?;
        let item = row.item().and_downcast::<glib::BoxedAnyObject>()?;
        let row = item.try_borrow::<PackageRow>().ok().filter(|row| row.uuid == package)?;
        Some((pos, row.name.clone()))
    });
    let Some((position, name)) = position_and_name else {
        return;
    };
    let links = child_stores.borrow().get(&package).cloned();
    let rows = links
        .iter()
        .flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten())
        .map(|link| {
            let link = link.borrow::<DownloadRow>();
            (link.uuid.clone(), link.bytes_loaded)
        })
        .collect();
    remove_links(api, selection, store, child_stores, view, rows, position, Removed::Package(&name));
}

/// The same for a link.
fn remove_link(
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &ChildStores,
    view: &gtk4::ColumnView,
    link: i64,
) {
    let link = link.to_string();
    let found = (0..selection.n_items()).find_map(|pos| {
        let row = selection.item(pos).and_downcast::<gtk4::TreeListRow>()?;
        let item = row.item().and_downcast::<glib::BoxedAnyObject>()?;
        let row = item.try_borrow::<DownloadRow>().ok().filter(|row| row.uuid == link)?;
        Some((pos, row.bytes_loaded))
    });
    if let Some((position, bytes_loaded)) = found {
        remove_links(api, selection, store, child_stores, view, vec![(link, bytes_loaded)], position, Removed::Selected);
    }
}

/// Asks before removing `rows`, as (uuid, bytes loaded), and then moves the focus
/// to what's at `focus_pos`, leaving nothing selected.
#[allow(clippy::too_many_arguments)]
fn remove_links(
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    view: &gtk4::ColumnView,
    rows: Vec<(String, i64)>,
    focus_pos: u32,
    what: Removed,
) {
    if rows.is_empty() {
        return;
    }
    let link_count = rows.len();
    let bytes_loaded: i64 = rows.iter().map(|(_, bytes)| *bytes).sum();
    let local_file_count = rows.iter().filter(|(_, bytes)| *bytes > 0).count();
    let links_left: usize = child_stores
        .borrow()
        .values()
        .map(|s| s.n_items() as usize)
        .sum::<usize>()
        - link_count;
    let uuids: std::collections::HashSet<String> =
        rows.into_iter().map(|(uuid, _)| uuid).collect();

    let api = api.clone();
    let store = store.clone();
    let child_stores = child_stores.clone();
    let selection = selection.clone();
    let view = view.clone();
    confirm_remove(
        &view.clone(),
        link_count,
        bytes_loaded,
        local_file_count,
        links_left,
        what,
        move |mode| {
            let ids: Vec<i64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
            crate::gui::spawn::api_call(
                move || {
                    let _ = api.cleanup_downloads(&ids, mode);
                },
                move |_| {
                    remove_rows_by_uuid(&child_stores, &uuids);
                    prune_empty_packages(&store, &child_stores);
                    selection.unselect_all();
                    focus_row(&view, focus_pos);
                },
            );
        },
    );
}

/// Picks a file-type icon key (video/audio/image/document/archive/generic)
/// from a file name's extension. Shared with `link_grabber_panel.rs`.
pub(crate) fn file_type_icon_key(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "wmv" | "mpeg" | "mpg" | "ts" | "m4v"
        | "3gp" => crate::gui::icon_key::ICON_VIDEO,
        "mp3" | "flac" | "wav" | "ogg" | "aac" | "m4a" | "wma" | "opus" | "ac3" | "dts"
        | "mka" => crate::gui::icon_key::ICON_AUDIO,
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "svg" | "webp" | "tiff" | "ico" | "raw"
        | "cr2" | "nef" => crate::gui::icon_key::ICON_IMAGE,
        "pdf" | "doc" | "docx" | "txt" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods"
        | "odp" | "rtf" | "csv" | "html" | "htm" | "xml" | "json" => {
            crate::gui::icon_key::ICON_DOCUMENT
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "tgz" | "tbz" | "lz" => {
            crate::gui::icon_key::ICON_RAR
        }
        _ => crate::gui::icon_key::ICON_FILE,
    }
}

/// Shared JSON pointer-based getters for both link and package payloads.
pub(crate) fn get_str_at(value: &Value, key: &str) -> String {
    value
        .pointer(&format!("/{}", key))
        .or_else(|| value.pointer(&format!("/infoMap/{}", key)))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

pub(crate) fn get_num_at(value: &Value, key: &str) -> Option<i64> {
    value
        .pointer(&format!("/{}", key))
        .or_else(|| value.pointer(&format!("/infoMap/{}", key)))
        .and_then(Value::as_i64)
}

pub(crate) fn get_bool_at(value: &Value, key: &str) -> bool {
    value
        .pointer(&format!("/{}", key))
        .or_else(|| value.pointer(&format!("/infoMap/{}", key)))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// A link is "failed" once JDownloader has attached a `FinalLinkState` that
/// isn't one of the `FINISHED*` variants — mirrors
/// `org.jdownloader.plugins.FinalLinkState.isFailed()` (`!isFinished()`).
fn is_failed_link(link: &Value) -> bool {
    link.pointer("/advancedStatus/FinalLinkState/id")
        .and_then(Value::as_str)
        .map(|id| !id.starts_with("FINISHED"))
        .unwrap_or(false)
}

/// Recomputes every Overview stat from the flat list of download links (the
/// same aggregation JDownloader's `AggregatedNumbers` does over its
/// `SelectionInfo`), and pushes the results into `overview`.
fn update_overview_values(overview: &crate::gui::overview_panel::OverviewPanel, packages_len: usize, links_json: &[Value]) {
    let mut bytes_total: i64 = 0;
    let mut bytes_loaded: i64 = 0;
    let mut speed: i64 = 0;
    let mut running = 0i64;
    let mut finished = 0i64;
    let mut skipped = 0i64;
    let mut failed = 0i64;
    for link in links_json {
        bytes_total += get_num_at(link, "bytesTotal").unwrap_or(0);
        bytes_loaded += get_num_at(link, "bytesLoaded").unwrap_or(0);
        if get_bool_at(link, "running") {
            running += 1;
            speed += get_num_at(link, "speed").unwrap_or(0);
        }
        if get_bool_at(link, "finished") {
            finished += 1;
        }
        if get_bool_at(link, "skipped") {
            skipped += 1;
        }
        if is_failed_link(link) {
            failed += 1;
        }
    }
    let remaining = (bytes_total - bytes_loaded).max(0);
    let eta = if speed > 0 {
        format_seconds(remaining / speed)
    } else {
        String::from("-")
    };

    overview.set_value(OVERVIEW_PACKAGES, &packages_len.to_string());
    overview.set_value(OVERVIEW_LINKS, &links_json.len().to_string());
    overview.set_value(OVERVIEW_SIZE, &format_size_jd(bytes_total));
    overview.set_value(OVERVIEW_SPEED, &format!("{}/s", format_size_jd(speed)));
    overview.set_value(OVERVIEW_LOADED, &format_size_jd(bytes_loaded));
    overview.set_value(OVERVIEW_REMAINING, &format_size_jd(remaining));
    overview.set_value(OVERVIEW_ETA, &eta);
    overview.set_value(OVERVIEW_RUNNING, &running.to_string());
    overview.set_value(OVERVIEW_FINISHED, &finished.to_string());
    overview.set_value(OVERVIEW_SKIPPED, &skipped.to_string());
    overview.set_value(OVERVIEW_FAILED, &failed.to_string());
}

fn format_seconds(seconds: i64) -> String {
    if seconds < 0 {
        return String::new();
    }
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

/// `millis` is a Unix time. In the short format of the user's locale.
fn format_date(millis: i64) -> String {
    glib::DateTime::from_unix_local(millis / 1000)
        .and_then(|date| date.format("%x %R"))
        .map(String::from)
        .unwrap_or_default()
}

fn package_row_from_json(pkg: &Value, state: RowState) -> PackageRow {
    let uuid = get_num_at(pkg, "uuid").unwrap_or(0);
    let name = get_str_at(pkg, "name");
    let save_to = get_str_at(pkg, "saveTo");
    let child_count = get_num_at(pkg, "childCount").unwrap_or(0);
    let bytes_total = get_num_at(pkg, "bytesTotal").unwrap_or(0);
    let bytes_loaded = get_num_at(pkg, "bytesLoaded").unwrap_or(0);
    let running = get_bool_at(pkg, "running");
    let status = get_str_at(pkg, "status");
    let status_icon_key = get_str_at(pkg, "statusIconKey");
    let status_icon_resolved = crate::gui::remote_icon::resolve(&status_icon_key);
    let has_status_icon = status_icon_resolved.is_some();
    let speed_text = if running {
        // Unknown for a moment when a download starts.
        format!("{}/s", format_size_jd(get_num_at(pkg, "speed").unwrap_or(0)))
    } else {
        String::new()
    };
    let extraction_progress =
        get_num_at(pkg, "extractionCurrent").zip(get_num_at(pkg, "extractionTotal"));
    let progress = progress_of(extraction_progress, bytes_total, bytes_loaded);
    let size_text = loaded_of_total(bytes_loaded, bytes_total);
    PackageRow {
        uuid,
        name,
        save_to,
        child_count,
        bytes_total,
        bytes_loaded,
        size_text,
        progress,
        progress_text: percent_text(progress),
        state,
        status,
        status_icon: status_icon_resolved
            .unwrap_or_else(|| crate::gui::jd_icon::resolve(&status_icon_key)),
        has_status_icon,
        downloading: running && get_bool_at(pkg, "downloading"),
        speed_text,
        eta_text: get_num_at(pkg, "eta").map(format_seconds).unwrap_or_default(),
        enabled: get_bool_at(pkg, "enabled"),
        finished: get_bool_at(pkg, "finished"),
        running,
        comment: get_str_at(pkg, "comment"),
        hosts: pkg
            .get("hosts")
            .and_then(Value::as_array)
            .map(|hosts| hosts.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default(),
        priority: get_str_at(pkg, "priority"),
        running_count: get_num_at(pkg, "runningCount").unwrap_or(0),
        finished_file_count: get_num_at(pkg, "finishedFileCount").unwrap_or(0),
        file_count: get_num_at(pkg, "fileCount").unwrap_or(0),
        online_count: get_num_at(pkg, "onlineCount").unwrap_or(0),
        offline_count: get_num_at(pkg, "offlineCount").unwrap_or(0),
        added_text: get_num_at(pkg, "addedDate").map(format_date).unwrap_or_default(),
        added: get_num_at(pkg, "addedDate").unwrap_or(0),
        finished_text: get_num_at(pkg, "finishedDate").map(format_date).unwrap_or_default(),
        extraction_progress,
    }
}

fn row_from_json(link: &Value, state: RowState) -> DownloadRow {
    let get_str = |key: &str| get_str_at(link, key);
    let get_num = |key: &str| get_num_at(link, key);
    let get_bool = |key: &str| get_bool_at(link, key);
    let name = get_str("name");
    let uuid = get_num("uuid").map(|n| n.to_string()).unwrap_or_default();
    let package_uuid = get_num("packageUUID").unwrap_or(0);
    let package_name = get_str("packageName");
    let url = get_str("url");
    let priority = {
        let p = get_str("priority");
        if p.is_empty() { "DEFAULT".to_string() } else { p }
    };
    let bytes_total = get_num("bytesTotal").unwrap_or(0);
    let bytes_loaded = get_num("bytesLoaded").unwrap_or(0);
    let size_text = loaded_of_total(bytes_loaded, bytes_total);
    let status = get_str("status");
    let status_icon_key = get_str("statusIconKey");
    let status_icon_resolved = crate::gui::remote_icon::resolve(&status_icon_key);
    let has_status_icon = status_icon_resolved.is_some();
    let running = get_bool("running");
    let speed_text = if running {
        // Unknown for a moment when a download starts.
        format!("{}/s", format_size_jd(get_num("speed").unwrap_or(0)))
    } else {
        String::new()
    };
    let eta_text = get_num("eta").map(format_seconds).unwrap_or_default();
    let save_to = get_str("downloadPath");
    let comment = get_str("comment");
    let skipped = get_bool("skipped");
    let finished = get_bool("finished");
    let enabled = get_bool("enabled");
    let show_progress = link
        .get("advancedStatus")
        .and_then(Value::as_object)
        .map(|adv| {
            let priority = [
                "PluginProgress",
                "ConditionalSkipReason",
                "SkipReason",
                "FinalLinkState",
                "ExtractionStatus",
                "SingleDownloadController",
                "AvailableStatus",
                "LinkCrawlerRetry",
            ];
            match priority.iter().copied().find(|k| adv.contains_key(*k)) {
                Some("PluginProgress") => true,
                Some("SingleDownloadController") => true,
                Some("ConditionalSkipReason") => true,
                Some("ExtractionStatus") => adv
                    .get("ExtractionStatus")
                    .and_then(|v| v.get("id"))
                    .and_then(Value::as_str)
                    == Some("RUNNING"),
                _ => false,
            }
        })
        .unwrap_or(false);

    // JDownloader reuses the link's own `PluginProgress` for the
    // extraction phase too (`ExtractionProgress`, tagged `id: "EXTRACTION"`
    // — verified against the SVN's `ProgressColumn`/`DownloadLinkArchiveFile`),
    // with `current`/`total` counting decompressed bytes rather than
    // downloaded ones; `id: "DOWNLOAD"` is the ordinary download-progress
    // case, already covered by `bytes_loaded`/`bytes_total`.
    let extraction_progress = link
        .pointer("/advancedStatus/PluginProgress")
        .filter(|p| p.get("id").and_then(Value::as_str) == Some("EXTRACTION"))
        .and_then(|p| p.get("current").and_then(Value::as_i64).zip(p.get("total").and_then(Value::as_i64)));

    let progress = progress_of(extraction_progress, bytes_total, bytes_loaded);

    let available = link.pointer("/advancedStatus/AvailableStatus/id").and_then(Value::as_str);
    let date = |key: &str| get_num(key).filter(|date| *date > 0).map(format_date).unwrap_or_default();

    DownloadRow {
        host: get_str("host"),
        online: match available {
            Some("TRUE") => Some(true),
            Some("FALSE") => Some(false),
            _ => None,
        },
        added_text: date("addedDate"),
        added: get_num("addedDate").unwrap_or(0),
        finished_text: date("finishedDate"),
        uuid,
        package_uuid,
        package_name,
        name: name.clone(),
        url,
        priority,
        file_type_icon: crate::gui::jd_icon::resolve(file_type_icon_key(&name)),
        bytes_total,
        bytes_loaded,
        size_text,
        progress,
        progress_text: percent_text(progress),
        state,
        status,
        status_icon: status_icon_resolved
            .unwrap_or_else(|| crate::gui::jd_icon::resolve(&status_icon_key)),
        has_status_icon,
        downloading: running
            && link.pointer("/advancedStatus/PluginProgress/id").and_then(Value::as_str)
                == Some("DOWNLOAD"),
        speed_text,
        eta_text,
        save_to,
        comment,
        skipped,
        running,
        finished,
        enabled,
        show_progress,
        extraction_progress,
        hash: String::new(),
        hash_status: Default::default(),
        tags: String::new(),
        download_password: get_str("downloadPassword"),
    }
}

/// Formats a byte count the same way JDownloader's SizeFormatter does.
pub(crate) fn format_size_jd(bytes: i64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let abs = bytes.abs();
    let (value, unit) = if abs >= 1024i64.pow(4) {
        (bytes as f64 / 1024f64.powi(4), "TiB")
    } else if abs >= 1024i64.pow(3) {
        (bytes as f64 / 1024f64.powi(3), "GiB")
    } else if abs >= 1024i64.pow(2) {
        (bytes as f64 / 1024f64.powi(2), "MiB")
    } else if abs >= 1024 {
        (bytes as f64 / 1024f64, "KiB")
    } else {
        return format!("{} B", bytes);
    };
    format!("{} {}", format_float(value), unit)
}

fn format_float(value: f64) -> String {
    let s = format!("{:.2}", value);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
