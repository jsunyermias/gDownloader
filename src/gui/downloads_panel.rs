use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::cells::row_columns::{
    fit_columns, Columns, ALL_FIGURES,
};
use crate::gui::cells::package_parts::{self, Parts};
use crate::gui::cells::row_progress::{set_row_progress, setup_view, RowState, SELECTING};
use crate::gui::busy;
use crate::gui::capabilities;
use crate::gui::file_hash;
use crate::gui::keep_awake::KeepAwake;
use crate::gui::events::{lack_of_space, AnswerWatch, ChangeWatch, CompletionWatch, LinkProgress, NewsWatch};
use crate::gui::notifications::{list_names, Button, Kind, Notifier};
use crate::gui::priority::{priority_icons, priority_name, PRIORITIES};
use crate::gui::details_panel::{Details, Item, Source};
use crate::gui::package_info::{
    ArchiveOptions, DetailValue, PackageActions, PackageExtras, PackageInfo, SavedDetails, SetDirectory,
};
use crate::gui::link_grabber_panel::check_action;
use crate::gui::list_search::{ListSearch, Filters};
use crate::gui::list_sort::{ListSort, Sorters};
use crate::gui::row_drag::Move;
use crate::gui::package_tree::{
    add_second_line, append_expander_column, build_name_column, mark_blocks, row_emblem, set_row_name,
    show_second_line, sync_store_keep_expanded, tree_item, LiveCells, PackageTree, SecondLine,
};
use crate::gui::spawn::Unchanged;
use crate::jd::api::direct::remote;
use crate::jd::connection::both;
use crate::jd::{GeneralSettings, JdApi, LinkgrabberSettings};

/// Which of the two lists of packages something is for. Both have the same rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Downloads,
    Collector,
}

/// What a link downloads, when its hoster lets the user choose, such as "1080p".
#[derive(Clone, Debug)]
pub struct Variant {
    pub id: String,
    pub name: String,
    /// `None` until it's known.
    pub icon: Option<gio::Icon>,
}

impl PartialEq for Variant {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.name == other.name && self.icon.is_some() == other.icon.is_some()
    }
}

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
    /// Only in the Link Collector: it was checked, but its hoster doesn't tell.
    pub uncheckable: bool,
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
    /// Only in the Link Collector, and of the links that have several.
    pub variant: Option<Variant>,
    /// The downloads stop after it.
    pub has_stop_mark: bool,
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
            && self.has_stop_mark == other.has_stop_mark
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
            && self.downloading == other.downloading
            && self.speed_text == other.speed_text
            && self.eta_text == other.eta_text
            && self.save_to == other.save_to
            && self.comment == other.comment
            && self.skipped == other.skipped
            && self.running == other.running
            && self.finished == other.finished
            && self.enabled == other.enabled
            && self.variant == other.variant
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
    /// Where its links come from, and how many from each place.
    pub hosts: Vec<(String, usize)>,
    /// Those of all its links, separated by commas.
    pub tags: String,
    /// That of its links, `None` if they have different ones.
    pub download_password: Option<String>,
    pub priority: String,
    pub parts: Parts,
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
    /// Whether the downloads stop after one of its links.
    pub has_stop_mark: bool,
}

impl PackageRow {
    /// Takes from its links what JDownloader only has in them.
    pub(crate) fn set_links(&mut self, links: &[&DownloadRow]) {
        let mut hosts: BTreeMap<&str, usize> = BTreeMap::new();
        for link in links.iter().filter(|link| !link.host.is_empty()) {
            *hosts.entry(link.host.as_str()).or_default() += 1;
        }
        self.hosts = hosts.into_iter().map(|(host, count)| (host.to_string(), count)).collect();
        self.has_stop_mark = links.iter().any(|link| link.has_stop_mark);
        // It's of the extraction meanwhile.
        let has_parts = self.extraction_progress.is_none()
            && !matches!(self.state, RowState::Finished | RowState::Disabled | RowState::Waiting);
        self.parts = if has_parts {
            Parts::new(links.iter().map(|link| package_parts::File {
                name: &link.name,
                size: link.bytes_total,
                progress: if link.finished { 1.0 } else { link.progress },
                state: link.state,
            }))
        } else {
            Parts::default()
        };
        self.tags = crate::gui::link_tags::joined(links.iter().map(|link| link.tags.as_str()));
        let first = links.first().map(|link| link.download_password.clone()).unwrap_or_default();
        self.download_password = links.iter().all(|link| link.download_password == first).then_some(first);
    }

    /// The speed to show instead of the status, while downloading.
    fn shown_speed(&self) -> Option<&str> {
        self.downloading.then_some(self.speed_text.as_str())
    }
}

impl PartialEq for PackageRow {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
            && self.has_stop_mark == other.has_stop_mark
            && self.name == other.name
            && self.save_to == other.save_to
            && self.child_count == other.child_count
            && self.bytes_total == other.bytes_total
            && self.bytes_loaded == other.bytes_loaded
            && self.size_text == other.size_text
            && self.state == other.state
            && self.status == other.status
            && self.downloading == other.downloading
            && self.speed_text == other.speed_text
            && self.eta_text == other.eta_text
            && self.enabled == other.enabled
            && self.finished == other.finished
            && self.running == other.running
            && self.comment == other.comment
            && self.hosts == other.hosts
            && self.priority == other.priority
            && self.parts == other.parts
            && self.finished_file_count == other.finished_file_count
            && self.file_count == other.file_count
            && self.online_count == other.online_count
            && self.tags == other.tags
            && self.download_password == other.download_password
            && self.offline_count == other.offline_count
            && self.added_text == other.added_text
            && self.finished_text == other.finished_text
            && self.extraction_progress == other.extraction_progress
    }
}

pub struct DownloadsPanel {
    pub details: Rc<Details>,
    pub widget: gtk4::Box,
    /// Top-level store of packages. Each package's children live in their
    /// own store, held in `child_stores`, lazily attached by the
    /// `TreeListModel`'s create function.
    pub store: gio::ListStore,
    pub child_stores: Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    pub selection: gtk4::MultiSelection,
    /// Shows the circles to select rows.
    pub select: gtk4::ToggleButton,
    pub search: Rc<ListSearch>,
    pub rows: crate::gui::row_click::RowFinder,
    pub view: gtk4::ColumnView,
    pub(crate) shown: Rc<ShownRows>,
    /// Whether JDownloader's global download speed cap is on — read by the
    /// Speed column to color its text red, mirroring `SpeedColumn`. Updated
    /// by `start_refresh`'s poll.
    speed_limited: Rc<Cell<bool>>,
    pub(crate) refresh: Refresh,
}

/// The links of each package.
pub(crate) type ChildStores = Rc<RefCell<HashMap<i64, gio::ListStore>>>;

/// Updates the table without waiting for the next periodic refresh. Does
/// nothing until `start_refresh`.
#[derive(Clone, Default)]
pub(crate) struct Refresh(pub Rc<RefCell<Option<Rc<dyn Fn()>>>>);

impl Refresh {
    pub fn now(&self) {
        let refresh = self.0.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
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
/// How much of a download there is, or just its size if it isn't halfway nor `running`.
fn loaded_of_total(loaded: i64, total: i64, running: bool) -> String {
    let is_whole = loaded >= total || loaded == 0 && !running;
    if is_whole && total > 0 {
        return short_size(total);
    }
    let (divisor, unit) = size_unit(total.max(loaded));
    let decimals = short_decimals(total.max(loaded) as f64 / divisor, unit);
    // Always with as many decimals, for it to be steady.
    let amount = match loaded {
        0 => "0".to_string(),
        loaded => localized(&format!("{:.decimals$}", loaded as f64 / divisor)),
    };
    tr!("{} of {}", amount, short_size(total)).to_string()
}

/// With a single decimal at most, for the figures that change all the time.
fn short_size(bytes: i64) -> String {
    let (divisor, unit) = size_unit(bytes);
    let value = bytes as f64 / divisor;
    let text = format!("{:.*}", short_decimals(value, unit), value);
    format!("{} {unit}", localized(text.trim_end_matches(".0")))
}

fn short_decimals(value: f64, unit: &str) -> usize {
    usize::from(unit != "B" && (value < 10.0 || value < 100.0 && matches!(unit, "GiB" | "TiB")))
}

/// How long is left, in its two largest units at most.
fn time_left(seconds: i64) -> String {
    let (minutes, hours) = (seconds / 60, seconds / 3600);
    match seconds {
        ..0 => String::new(),
        0..60 => tr!("{} s", seconds).to_string(),
        60..3600 => tr!("{} min", minutes).to_string(),
        3600..86400 => tr!("{} h {} min", hours, minutes % 60).to_string(),
        _ => tr!("{} d {} h", hours / 24, hours % 24).to_string(),
    }
}

fn percent_text(fraction: f64) -> String {
    // Rounded down, as 100% means finished.
    tr!("{}%", (fraction * 100.0 + 1e-9).floor()).to_string()
}

/// `paused` is whether JDownloader as a whole is paused, which keeps its
/// links running at a crawl.
fn link_state(link: &Value, paused: bool) -> RowState {
    if !get_bool_at(link, "enabled") {
        RowState::Disabled
    } else if is_failed_link(link) || is_not_extracted(link) {
        RowState::Failed
    } else if get_bool_at(link, "running") {
        if paused { RowState::Paused } else { RowState::Active }
    } else if get_bool_at(link, "finished") {
        RowState::Finished
    } else if get_num_at(link, "bytesLoaded").unwrap_or(0) > 0 {
        RowState::Stopped
    } else {
        RowState::Waiting
    }
}

/// For [`PackageActions::set_hash`]. A link keeps its id from when it's collected.
pub(crate) fn set_link_hash(refresh: &Refresh) -> Box<dyn Fn(i64, String)> {
    let refresh = refresh.clone();
    Box::new(move |link, hash| {
        file_hash::set(&link.to_string(), &hash);
        refresh.now();
    })
}

/// Adds the hash the file should have to its row, which tells if it isn't the one.
fn show_hash(link: &mut DownloadRow) {
    (link.hash, link.hash_status) = file_hash::of(&link.uuid);
    if link.hash_status == file_hash::Status::Differs && link.state == RowState::Finished {
        link.state = RowState::Failed;
        link.status = tr!("Wrong hash").to_string();
    }
}

/// A package's state from its links': any failure shows, then any activity. The
/// disabled ones only count if all are.
fn package_state(links: impl Iterator<Item = RowState>) -> RowState {
    let rank = |state: &RowState| match state {
        RowState::Failed => 6,
        RowState::Active => 5,
        RowState::Paused => 4,
        RowState::Stopped => 3,
        RowState::Waiting => 2,
        RowState::Finished => 1,
        RowState::Disabled => 0,
    };
    let mut any_finished = false;
    let state = links.inspect(|state| any_finished |= *state == RowState::Finished).max_by_key(rank);
    match state {
        // It was started, though none of the links that are left were.
        Some(RowState::Waiting) if any_finished => RowState::Stopped,
        state => state.unwrap_or(RowState::Waiting),
    }
}

/// Tells the priority of a row through the emblem on its icon, which has the color of
/// its state. There's none for the default one.
fn show_priority(emblem: &gtk4::Image, priority: &str) {
    let position = PRIORITIES.iter().position(|key| *key == priority && *key != "DEFAULT");
    emblem.set_visible(position.is_some());
    if let Some(position) = position {
        emblem.set_from_gicon(&crate::gui::jd_icon::resolve(priority_icons()[position]));
        emblem.set_tooltip_text(Some(&format!("{}: {}", tr!("Priority"), priority_name(priority))));
    }
}

/// Tells whether links are available: how many of the `total` are known to be, and
/// how many not. Like JDownloader's column for packages.
pub(crate) fn availability(online: i64, offline: i64, total: i64) -> DetailValue {
    use crate::gui::icon_key::{ICON_ERROR, ICON_OK, ICON_QUESTION, ICON_TRUE_ORANGE};

    let (text, icon, class) = match (online, offline) {
        (0, 0) => (tr!("Not checked").to_string(), ICON_QUESTION, "dimmed"),
        (online, _) if online == total => (tr!("Online").to_string(), ICON_OK, "success"),
        (_, offline) if offline == total => (tr!("Offline").to_string(), ICON_ERROR, "error"),
        // The rest haven't been checked.
        (online, 0) => (tr!("{}/{} online", online, total).to_string(), ICON_QUESTION, "dimmed"),
        (online, _) => (tr!("{}/{} online", online, total).to_string(), ICON_TRUE_ORANGE, "warning"),
    };
    DetailValue { text, icon: Some((crate::gui::jd_icon::resolve(icon), class)), hoster_links: None }
}

/// The same for a single link.
pub(crate) fn link_availability(online: Option<bool>) -> DetailValue {
    availability((online == Some(true)).into(), (online == Some(false)).into(), 1)
}

/// `count` is how many links of a package come from it.
pub(crate) fn hoster(api: &Arc<JdApi>, host: &str, count: usize) -> DetailValue {
    crate::gui::favicon::request(api, host);
    let icon = crate::gui::favicon::icon(host);
    DetailValue { text: host.to_string(), icon: Some((icon, "")), hoster_links: Some(count) }
}

/// See [`Source`].
pub(crate) fn link_info(api: &Arc<JdApi>, link: &DownloadRow) -> PackageInfo {
    PackageInfo {
        uuid: link.uuid.parse().unwrap_or(0),
        name: link.name.clone(),
        url: link.url.clone(),
        path: Some(std::path::Path::new(&link.save_to))
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(&link.name))
            .unwrap_or_default(),
        save_to: link.save_to.clone(),
        package: link.package_uuid,
        variant: link.variant.clone(),
        hash: link.hash.clone(),
        hash_status: link.hash_status.clone(),
        tags: link.tags.clone(),
        download_password: link.download_password.clone(),
        priority: link.priority.clone(),
        comment: link.comment.clone(),
        enabled: link.enabled,
        hosters: Some(link.host.as_str())
            .filter(|host| !host.is_empty())
            .map(|host| hoster(api, host, 1))
            .into_iter()
            .collect(),
        availability: link_availability(link.online).text,
        summary: summary(&[&link.size_text, link.shown_speed().unwrap_or(&link.status), &link.eta_text]),
        progress: shown_progress(link.progress, link.state),
        added: link.added_text.clone(),
        finished: link.finished_text.clone(),
        ..Default::default()
    }
}

/// The parts of a line, without the empty ones.
pub(crate) fn summary(parts: &[&str]) -> String {
    parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

/// How much of it there is to show, unless it's finished.
fn shown_progress(progress: f64, state: RowState) -> Option<f64> {
    (state != RowState::Finished).then_some(progress)
}

/// See [`Source`].
pub(crate) fn package_info(api: &Arc<JdApi>, pkg: &PackageRow) -> PackageInfo {
    let hosts = pkg.hosts.iter().map(|(host, count)| hoster(api, host, *count));
    PackageInfo {
        uuid: pkg.uuid,
        name: pkg.name.clone(),
        save_to: pkg.save_to.clone(),
        path: pkg.save_to.clone().into(),
        tags: pkg.tags.clone(),
        download_password: pkg.download_password.clone().unwrap_or_default(),
        several_passwords: pkg.download_password.is_none(),
        priority: pkg.priority.clone(),
        comment: pkg.comment.clone(),
        enabled: pkg.state != RowState::Disabled,
        hosters: hosts.collect(),
        availability: availability(pkg.online_count, pkg.offline_count, pkg.child_count).text,
        summary: summary(&[&pkg.size_text, pkg.shown_speed().unwrap_or(&pkg.status), &pkg.eta_text]),
        progress: shown_progress(pkg.progress, pkg.state),
        parts: pkg.parts.clone(),
        added: pkg.added_text.clone(),
        finished: pkg.finished_text.clone(),
        ..Default::default()
    }
}

/// Those in a package, or that a link is part of.
fn archive_ids(api: &JdApi, item: Item) -> anyhow::Result<Vec<String>> {
    let (links, packages) = item.ids();
    let archives = api.get_archive_info(&links, &packages)?;
    Ok(archives.iter().map(|archive| get_str_at(archive, "archiveId")).collect())
}

fn archive_settings(api: &JdApi, id: &str) -> anyhow::Result<Value> {
    Ok(api.get_archive_settings(&[id])?.into_iter().next().unwrap_or_default())
}

fn archive_passwords(settings: &Value) -> Vec<String> {
    let passwords = settings.get("passwords").and_then(Value::as_array);
    passwords.into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn first_password(settings: &[Value]) -> Option<String> {
    settings
        .iter()
        .flat_map(archive_passwords)
        .chain(settings.iter().map(|settings| get_str_at(settings, "finalPassword")))
        .find(|password| !password.is_empty())
}

/// The password of some archives, given their ids. Empty if there's none. Blocking.
pub(crate) fn password_of_archives(api: &JdApi, ids: &[String]) -> anyhow::Result<String> {
    let settings: Vec<Value> = ids.iter().map(|id| archive_settings(api, id)).collect::<anyhow::Result<_>>()?;
    Ok(first_password(&settings).unwrap_or_default())
}

/// How the archives of a package or link are extracted, `None` if it has none or if JDownloader
/// doesn't extract. Blocking.
pub(crate) fn archive_options(api: &Arc<JdApi>, item: Item) -> Option<ArchiveOptions> {
    capabilities::refresh(api);
    if !capabilities::extracts() {
        return None;
    }
    let archive = || -> anyhow::Result<Option<ArchiveOptions>> {
        let mut ids = archive_ids(api, item)?;
        if ids.is_empty() {
            return Ok(None);
        }
        // They come in any order.
        ids.sort();
        let settings: Vec<Value> =
            ids.iter().map(|id| archive_settings(api, id)).collect::<anyhow::Result<_>>()?;
        let password = first_password(&settings);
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
    archive().unwrap_or_else(|e| {
        log::debug!("reading the archives of {:?}: {}", item, e);
        None
    })
}

/// Blocking.
fn package_extras(api: &Arc<JdApi>, package: i64, links: &[i64]) -> PackageExtras {
    let archive = archive_options(api, Item { is_link: false, uuid: package });
    PackageExtras { archive, max_chunks: chunk_limits(api, links), ..Default::default() }
}

/// The lowest and highest chunk limits of `links`. Blocking.
pub(crate) fn chunk_limits(api: &Arc<JdApi>, links: &[i64]) -> Option<(i64, i64)> {
    let own = crate::jd::saved_downloads::max_chunks(links);
    let general = || GeneralSettings::new(api.clone()).get_max_chunks_per_file().ok().map(i64::from);
    let limits: Vec<i64> = own.into_iter().filter_map(|own| own.or_else(general)).collect();
    limits.iter().min().copied().zip(limits.iter().max().copied())
}

/// For [`PackageActions::set_max_chunks`]. `links_of` tells which links change.
pub(crate) fn max_chunks_action(
    api: &Arc<JdApi>,
    is_link: bool,
    links_of: impl Fn(i64) -> Vec<i64> + 'static,
) -> Option<Box<dyn Fn(i64, i64, Box<dyn FnOnce(bool)>)>> {
    let api = api.clone();
    Some(Box::new(move |uuid, chunks, on_set| {
        let (api, links) = (api.clone(), links_of(uuid));
        let set = move || {
            // With the same as the general setting, they follow it.
            let general = GeneralSettings::new(api.clone()).get_max_chunks_per_file()?;
            let own = Some(chunks).filter(|chunks| *chunks != i64::from(general));
            crate::jd::max_chunks::set_max_chunks(&api, is_link, uuid, own.unwrap_or(0))?;
            crate::jd::saved_downloads::chunks_changed(&links, own);
            anyhow::Ok(())
        };
        let set = move || set().inspect_err(|e| log::warn!("setting the chunks of {}: {:#}", uuid, e)).is_ok();
        crate::gui::spawn::api_call(set, on_set);
    }))
}

/// The ids of the links of a package, also of those that the filter hides.
fn link_ids(child_stores: &ChildStores, package: i64) -> Vec<i64> {
    let links = child_stores.borrow().get(&package).cloned();
    let links = links.iter().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten());
    links.filter_map(|link| link.borrow::<DownloadRow>().uuid.parse().ok()).collect()
}

/// Blocking.
fn saved_details(package: i64) -> SavedDetails {
    let saved = crate::jd::saved_downloads::saved_package(package).unwrap_or_default();
    SavedDetails {
        modified: saved.modified.map(format_date).unwrap_or_default(),
        duration: duration_text(saved.duration),
    }
}

/// Empty if unknown.
fn duration_text(ms: Option<i64>) -> String {
    // At least a second, for it isn't zero.
    ms.map(|ms| format_seconds((ms / 1000).max(1))).unwrap_or_default()
}

/// See [`PackageActions::set_archive`]. Blocking.
fn set_archive(
    api: &JdApi,
    item: Item,
    password: Option<String>,
    auto_extract: Option<bool>,
) -> anyhow::Result<()> {
    set_archives(api, &archive_ids(api, item)?, password, auto_extract)
}

/// The same with the ids of the archives. Blocking.
pub(crate) fn set_archives(
    api: &JdApi,
    ids: &[String],
    password: Option<String>,
    auto_extract: Option<bool>,
) -> anyhow::Result<()> {
    for id in ids {
        let mut settings = serde_json::Map::new();
        if let Some(password) = &password {
            // JDownloader tries several, and may have others of its own.
            let mut passwords = archive_passwords(&archive_settings(api, id)?);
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
        api.set_archive_settings(id, settings.into())?;
    }
    Ok(())
}

/// Those of [`PackageActions`] about the archives.
pub(crate) struct ArchiveActions {
    pub set_archive: Box<dyn Fn(i64, Option<String>, Option<bool>)>,
    pub extract: Box<dyn Fn(i64, Box<dyn FnOnce(bool)>)>,
}

/// For links if `is_link`, or else for packages.
pub(crate) fn archive_actions(api: &Arc<JdApi>, refresh: &Refresh, is_link: bool) -> ArchiveActions {
    // How many changes to the archives are yet to reach JDownloader.
    let saving = Arc::new(AtomicUsize::new(0));
    ArchiveActions {
        set_archive: {
            let (api, saving) = (api.clone(), saving.clone());
            Box::new(move |uuid, password, auto_extract| {
                let (api, saving) = (api.clone(), saving.clone());
                saving.fetch_add(1, Ordering::SeqCst);
                crate::gui::spawn::api_fire(move || {
                    let item = Item { is_link, uuid };
                    if let Err(e) = set_archive(&api, item, password, auto_extract) {
                        crate::gui::spawn::failed("editing the archives", e);
                    }
                    saving.fetch_sub(1, Ordering::SeqCst);
                });
            })
        },
        extract: {
            let (api, refresh) = (api.clone(), refresh.clone());
            Box::new(move |uuid, on_started| {
                let (api, refresh, saving) = (api.clone(), refresh.clone(), saving.clone());
                crate::gui::spawn::api_call(
                    move || {
                        // To use the password that has just been written.
                        let start = Instant::now();
                        while saving.load(Ordering::SeqCst) > 0 && start.elapsed() < Duration::from_secs(10) {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        let item = Item { is_link, uuid };
                        let (links, packages) = item.ids();
                        api.start_extraction_now(&links, &packages).unwrap_or_else(|e| {
                            log::warn!("extracting {:?}: {}", item, e);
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
    }
}

/// Edits a package or link, given its id and the new value.
pub(crate) fn action(
    api: &Arc<JdApi>,
    call: fn(&JdApi, i64, &str) -> anyhow::Result<()>,
) -> Box<dyn Fn(i64, String)> {
    let api = api.clone();
    Box::new(move |id, value| {
        let api = api.clone();
        crate::gui::spawn::api_save("editing a package or a link", move || call(&api, id, &value));
    })
}

/// Changes where a package or link is saved.
pub(crate) fn directory_action(list: ListKind, api: &Arc<JdApi>, refresh: &Refresh, is_link: bool) -> SetDirectory {
    let (api, refresh) = (api.clone(), refresh.clone());
    Box::new(move |parent, id, folder, on_done| {
        let (links, packages) = if is_link { (vec![id], Vec::new()) } else { (Vec::new(), vec![id]) };
        crate::gui::save_to::change(parent, list, &api, &refresh, links, packages, folder, on_done);
    })
}

/// Enables or disables a package or link, given its id.
pub(crate) fn enable_action(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    call: fn(&JdApi, bool, i64) -> anyhow::Result<()>,
) -> Box<dyn Fn(i64, bool)> {
    let (api, refresh) = (api.clone(), refresh.clone());
    Box::new(move |id, enabled| {
        let (api, refresh) = (api.clone(), refresh.clone());
        crate::gui::spawn::api_call(
            move || {
                if let Err(e) = call(&api, enabled, id) {
                    log::warn!("enabling {}: {}", id, e);
                }
            },
            move |_| refresh.now(),
        );
    })
}

fn link_actions(api: &Arc<JdApi>, refresh: &Refresh, remove: impl Fn(i64) + 'static) -> PackageActions {
    let ArchiveActions { set_archive, extract } = archive_actions(api, refresh, true);
    PackageActions {
        set_archive,
        extract,
        set_enabled: enable_action(api, refresh, |api, enabled, link| {
            api.set_downloads_enabled(enabled, &[link], &[])
        }),
        check: check_action(api, refresh, |api, link| api.check_downloads_availability(&[link], &[])),
        set_max_chunks: max_chunks_action(api, true, |link| vec![link]),
        remove: Some(Box::new(remove)),
        load_extras: {
            let api = api.clone();
            Box::new(move |link, on_loaded| {
                let api = api.clone();
                let load = move || {
                    let archive = archive_options(&api, Item { is_link: true, uuid: link });
                    let saved = crate::jd::saved_downloads::saved_link(link).unwrap_or_default();
                    PackageExtras {
                        archive,
                        max_chunks: chunk_limits(&api, &[link]),
                        duration: duration_text(saved.duration),
                        variant: saved.variant.unwrap_or_default(),
                    }
                };
                crate::gui::spawn::api_call(load, on_loaded);
            })
        },
        set_hash: set_link_hash(refresh),
        set_tags: set_link_tags(refresh),
        set_download_password: action(api, |api, link, password| api.set_download_password(&[link], &[], password)),
        ..PackageActions::new(
            action(api, |api, link, name| api.rename_download_link(link, name)),
            directory_action(ListKind::Downloads, api, refresh, true),
            action(api, |api, link, priority| api.set_download_priority(&[link], &[], priority)),
            action(api, |api, link, comment| api.set_download_comment(&[link], &[], false, comment)),
        )
    }
}

pub(crate) fn set_link_tags(refresh: &Refresh) -> Box<dyn Fn(i64, String)> {
    let refresh = refresh.clone();
    Box::new(move |link, tags| {
        crate::gui::link_tags::set(&link.to_string(), &tags);
        refresh.now();
    })
}

/// Sets the tags of the links of a package, also of those that the filter hides.
pub(crate) fn set_package_tags(refresh: &Refresh, child_stores: &ChildStores) -> Box<dyn Fn(i64, String)> {
    let (refresh, child_stores) = (refresh.clone(), child_stores.clone());
    Box::new(move |package, tags| {
        let Some(links) = child_stores.borrow().get(&package).cloned() else {
            return;
        };
        let (mut ids, mut before) = (Vec::new(), Vec::new());
        for link in links.iter::<glib::BoxedAnyObject>().flatten() {
            let link = link.borrow::<DownloadRow>();
            ids.push(link.uuid.clone());
            before.push(link.tags.clone());
        }
        let before = crate::gui::link_tags::joined(before.iter().map(String::as_str));
        crate::gui::link_tags::set_joined(&ids, &before, &tags);
        refresh.now();
    })
}

fn package_actions(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    child_stores: &ChildStores,
    remove: impl Fn(i64) + 'static,
) -> PackageActions {
    let ArchiveActions { set_archive, extract } = archive_actions(api, refresh, false);
    PackageActions {
        media_buttons: None,
        add: None,
        links: None,
        check: check_action(api, refresh, |api, package| api.check_downloads_availability(&[], &[package])),
        set_name: action(api, |api, package, name| api.rename_download_package(package, name)),
        set_directory: directory_action(ListKind::Downloads, api, refresh, false),
        set_priority: action(api, |api, package, priority| {
            api.set_download_priority(&[], &[package], priority)
        }),
        set_archive,
        extract,
        set_enabled: enable_action(api, refresh, |api, enabled, package| {
            api.set_downloads_enabled(enabled, &[], &[package])
        }),
        set_max_chunks: {
            let child_stores = child_stores.clone();
            max_chunks_action(api, false, move |package| link_ids(&child_stores, package))
        },
        start: None,
        remove: Some(Box::new(remove)),
        load_saved: Box::new(|package, on_loaded| {
            crate::gui::spawn::api_call(move || saved_details(package), on_loaded);
        }),
        load_extras: {
            let (api, child_stores) = (api.clone(), child_stores.clone());
            Box::new(move |package, on_loaded| {
                let (api, links) = (api.clone(), link_ids(&child_stores, package));
                crate::gui::spawn::api_call(move || package_extras(&api, package, &links), on_loaded);
            })
        },
        set_comment: action(api, |api, package, comment| {
            api.set_download_comment(&[], &[package], false, comment)
        }),
        set_hash: Box::new(|_, _| {}),
        set_tags: set_package_tags(refresh, child_stores),
        set_download_password: action(api, |api, package, password| {
            api.set_download_password(&[], &[package], password)
        }),
    }
}

/// Which package or link `row` is.
pub(crate) fn id_of(row: &glib::BoxedAnyObject) -> Option<Item> {
    if let Ok(package) = row.try_borrow::<PackageRow>() {
        return Some(Item { is_link: false, uuid: package.uuid });
    }
    let link = row.try_borrow::<DownloadRow>().ok()?;
    Some(Item { is_link: true, uuid: link.uuid.parse().ok()? })
}

/// For [`Source::find`]. Also finds those that the filter hides.
pub(crate) fn find_row(
    store: &gio::ListStore,
    child_stores: &ChildStores,
) -> Box<dyn Fn(Item) -> Option<glib::BoxedAnyObject>> {
    let (store, child_stores) = (store.clone(), child_stores.clone());
    Box::new(move |item| {
        let find = |rows: &gio::ListStore| {
            rows.iter::<glib::BoxedAnyObject>().flatten().find(|row| id_of(row) == Some(item))
        };
        if item.is_link { child_stores.borrow().values().find_map(find) } else { find(&store) }
    })
}

/// What clicks on the rows of `view` do. One shows the details of the row or, while
/// selecting, selects it. Two expand or collapse a package instead, and select a link, which
/// starts selecting through `select`.
pub(crate) fn enable_clicks(
    view: &gtk4::ColumnView,
    rows: &crate::gui::row_click::RowFinder,
    selection: &gtk4::MultiSelection,
    details: &Rc<Details>,
    select: &gtk4::ToggleButton,
) {
    /// How long to wait for a second click before the details move the list.
    const WAIT: std::time::Duration = std::time::Duration::from_millis(250);
    let waiting: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    // What a second click goes back to.
    let shown_before: Rc<Cell<Option<Item>>> = Rc::default();
    let selected_before: Rc<RefCell<Option<gtk4::Bitset>>> = Rc::default();
    let toggle = {
        let selection = selection.clone();
        move |row: &gtk4::TreeListRow| crate::gui::cells::selection_circle::toggle(&selection, row)
    };
    let on_click = {
        let (select, details, toggle) = (select.clone(), details.clone(), toggle.clone());
        let (waiting, shown_before) = (waiting.clone(), shown_before.clone());
        let (selection, selected_before) = (selection.clone(), selected_before.clone());
        move |row: &gtk4::TreeListRow| {
            if let Some(source) = waiting.take() {
                source.remove();
            }
            if select.is_active() {
                // A copy, as what it has changes.
                selected_before.replace(Some(selection.selection().copy()));
                toggle(row);
                return;
            }
            let are_visible = details.widget.is_mapped();
            shown_before.set(details.shown().filter(|_| are_visible));
            if are_visible {
                details.open(row);
                return;
            }
            let (row, details, done) = (row.clone(), details.clone(), waiting.clone());
            waiting.replace(Some(glib::timeout_add_local_once(WAIT, move || {
                done.take();
                details.open(&row);
            })));
        }
    };
    let on_double_click = {
        let (select, details, selection) = (select.clone(), details.clone(), selection.clone());
        move |row: &gtk4::TreeListRow| {
            let is_package = row.is_expandable();
            if select.is_active() {
                // The first click already selected it.
                if let Some(before) = selected_before.take().filter(|_| is_package) {
                    let all = gtk4::Bitset::new_range(0, selection.n_items());
                    selection.set_selection(&before, &all);
                    row.set_expanded(!row.is_expanded());
                }
                return;
            }
            match waiting.take() {
                Some(source) => source.remove(),
                None => details.show(shown_before.get()),
            }
            if is_package {
                row.set_expanded(!row.is_expanded());
                return;
            }
            select.set_active(true);
            toggle(row);
        }
    };
    crate::gui::row_click::enable(view, rows, on_click, on_double_click);
}

/// The title of the list, with how many packages and links there are, including
/// those that the filter hides, after what selects them all, and before the bar to
/// search them, `select`, which shows the circles to select them, `cleanup` and the
/// buttons to filter and sort them.
pub(crate) fn packages_heading(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    cleanup: &gtk4::MenuButton,
    store: &gio::ListStore,
    search: &Rc<ListSearch>,
    sort: &ListSort,
    select: &gtk4::ToggleButton,
    on_selecting: impl Fn() + 'static,
) -> gtk4::Box {
    let title = gtk4::Label::new(Some(tr!("Packages").as_ref()));
    title.add_css_class("title-4");
    title.set_xalign(0.0);
    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    heading.add_css_class("list-heading");
    let select_all = crate::gui::cells::selection_circle::select_all(view, selection);
    let select_all = gtk4::Revealer::builder()
        .child(&select_all)
        .transition_type(gtk4::RevealerTransitionType::SlideRight)
        .transition_duration(200)
        .build();
    heading.append(&select_all);
    select.set_icon_name("selection-mode-symbolic");
    select.set_tooltip_text(Some(tr!("Select").as_ref()));
    select.add_css_class("flat");
    select.set_valign(gtk4::Align::Center);
    select.connect_toggled({
        let (view, selection) = (view.downgrade(), selection.downgrade());
        move |select| {
            let Some((view, selection)) = view.upgrade().zip(selection.upgrade()) else {
                return;
            };
            select_all.set_reveal_child(select.is_active());
            if select.is_active() {
                view.add_css_class(SELECTING);
            } else {
                view.remove_css_class(SELECTING);
                selection.unselect_all();
            }
            on_selecting();
        }
    });
    // Such as with Ctrl or Shift.
    selection.connect_selection_changed({
        let select = select.downgrade();
        move |selection, _, _| {
            if SELECTED_FOR_MENU.get() || selection.selection().is_empty() {
                return;
            }
            let Some(select) = select.upgrade() else {
                return;
            };
            if GOING_WITH_KEYS.get() && !select.is_active() {
                selection.unselect_all();
            } else {
                select.set_active(true);
            }
        }
    });
    go_with_keys(view);
    heading.append(&title);
    // As apart as those of the header bar, which they are in line with.
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    cleanup.set_valign(gtk4::Align::Center);
    buttons.append(select);
    buttons.append(cleanup);
    buttons.append(&search.filter_button);
    buttons.append(&sort.button);
    heading.append(&buttons);
    let lines = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    lines.append(&heading);
    search.place_in(&heading);
    // There's a message instead of the list when it's empty.
    lines.set_visible(store.n_items() > 0);
    let shown = lines.downgrade();
    store.connect_items_changed(move |store, _, _, _| {
        if let Some(heading) = shown.upgrade() {
            heading.set_visible(store.n_items() > 0);
        }
    });
    lines
}

/// The keys that go through the list don't start selecting. GTK selects each row that they go to,
/// and there's no other way to go a page further, or to extend later the selection from there.
fn go_with_keys(view: &gtk4::ColumnView) {
    use gtk4::gdk::{Key, ModifierType};

    /// The class for the row with the focus to be always seen: GTK hides it after some seconds.
    const BY_KEYBOARD: &str = "by-keyboard";
    let keys = gtk4::EventControllerKey::new();
    // Before the list does it.
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, modifiers| {
        let goes = matches!(
            key,
            Key::Up | Key::KP_Up | Key::Down | Key::KP_Down | Key::Left | Key::KP_Left | Key::Right | Key::KP_Right
                | Key::Home | Key::KP_Home | Key::End | Key::KP_End
                | Key::Page_Up | Key::KP_Page_Up | Key::Page_Down | Key::KP_Page_Down
        );
        if let Some(view) = keys.widget().filter(|_| goes) {
            view.add_css_class(BY_KEYBOARD);
        }
        // With these it's to select.
        if goes && !modifiers.intersects(ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK) {
            GOING_WITH_KEYS.set(true);
            // It's done with the key by then.
            glib::idle_add_local_full(glib::Priority::HIGH, || {
                GOING_WITH_KEYS.set(false);
                glib::ControlFlow::Break
            });
        } else {
            GOING_WITH_KEYS.set(false);
        }
        glib::Propagation::Proceed
    });
    view.add_controller(keys);
    let click = gtk4::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk4::PropagationPhase::Capture);
    click.connect_pressed(|click, _, _, _| {
        if let Some(view) = click.widget() {
            view.remove_css_class(BY_KEYBOARD);
        }
    });
    view.add_controller(click);
}

/// The links that are removed at once from the menu to clean up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cleanup {
    Finished,
    Failed,
    Disabled,
    Offline,
    All,
}

impl Cleanup {
    /// Those that make sense in a list.
    pub(crate) fn every(list: ListKind) -> &'static [Self] {
        match list {
            ListKind::Downloads => &[Self::Finished, Self::Failed, Self::Disabled, Self::Offline, Self::All],
            ListKind::Collector => &[Self::Disabled, Self::Offline, Self::All],
        }
    }

    pub(crate) fn title(self) -> String {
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

/// Those to clean up, as (uuid, bytes loaded), other than what the filter hides. Only
/// from `packages`, if given.
pub(crate) fn cleanup_rows(
    links: Cleanup,
    child_stores: &ChildStores,
    search: &ListSearch,
    packages: Option<&[i64]>,
) -> Vec<(String, i64)> {
    let mut rows = Vec::new();
    let child_stores = child_stores.borrow();
    let stores = child_stores.iter().filter(|(id, _)| packages.is_none_or(|packages| packages.contains(id)));
    for (_, store) in stores {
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
pub(crate) fn cleanup_button(
    list: ListKind,
    count: impl Fn(Cleanup) -> usize + 'static,
    remove: impl Fn(Cleanup) + 'static,
) -> gtk4::MenuButton {
    let button = gtk4::MenuButton::new();
    button.set_icon_name("user-trash-full-symbolic");
    button.set_tooltip_text(Some(tr!("Clean Up").as_ref()));
    button.add_css_class("flat");
    let remove = Rc::new(remove);
    let group = gio::SimpleActionGroup::new();
    let actions: Vec<_> = Cleanup::every(list).iter().map(|&links| {
        let action = gio::SimpleAction::new(&format!("{links:?}").to_lowercase(), None);
        let remove = remove.clone();
        action.connect_activate(move |_, _| remove(links));
        group.add_action(&action);
        (links, action)
    }).collect();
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
pub(crate) fn with_no_results(
    table: &impl IsA<gtk4::Widget>,
    store: &gio::ListStore,
    shown: &gio::ListModel,
    search: &Rc<ListSearch>,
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

/// A column of figures: `pkg_accessor` gives those of the packages, and
/// `link_accessor` those of the links.
pub(crate) fn text_column(
    pkg_accessor: fn(&PackageRow) -> &str,
    link_accessor: fn(&DownloadRow) -> &str,
    align: gtk4::Align,
    title: &str,
) -> (gtk4::ColumnViewColumn, LiveCells) {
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
}

/// What's told of a download at the end of its row.
struct Figures<'a> {
    state: RowState,
    progress: f64,
    percent: &'a str,
    size: &'a str,
    /// The exact label that JDownloader's own column shows, for both links and packages.
    status: &'a str,
    /// Takes the place of the status, with the time left.
    speed: Option<&'a str>,
    eta: &'a str,
    has_stop_mark: bool,
}

/// The widgets of a cell of [`figures_column`].
#[derive(Clone)]
struct FiguresCell {
    stop_mark: gtk4::Image,
    failed: gtk4::Image,
    text: gtk4::Label,
    finished: gtk4::Image,
    size: gtk4::Label,
    percent: gtk4::Label,
}

impl FiguresCell {
    fn build() -> (Self, gtk4::Box) {
        let icon = |name: &str, class: &str| {
            let icon = gtk4::Image::from_icon_name(name);
            icon.add_css_class(class);
            icon
        };
        let cell = Self {
            stop_mark: icon("gdl-stop-sign-symbolic", "warning"),
            failed: icon("dialog-warning-symbolic", "error"),
            text: gtk4::Label::builder().ellipsize(gtk4::pango::EllipsizeMode::End).build(),
            finished: icon("object-select-symbolic", "success"),
            size: gtk4::Label::builder().css_classes(["numeric", "dimmed"]).build(),
            // As wide as "100 %" in every row.
            percent: gtk4::Label::builder()
                .css_classes(["numeric", "progress-percent"])
                .width_chars(5)
                .xalign(1.0)
                .build(),
        };
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        widget.set_halign(gtk4::Align::End);
        cell.stop_mark.set_tooltip_text(Some(tr!("The downloads stop after this one").as_ref()));
        widget.append(&cell.stop_mark);
        widget.append(&cell.failed);
        widget.append(&cell.text);
        widget.append(&cell.finished);
        widget.append(&cell.size);
        widget.append(&cell.percent);
        (cell, widget)
    }

    /// That of a widget built by [`FiguresCell::build`].
    fn of(widget: &gtk4::Widget) -> Option<Self> {
        let stop_mark = widget.first_child().and_downcast::<gtk4::Image>()?;
        let failed = stop_mark.next_sibling().and_downcast::<gtk4::Image>()?;
        let text = failed.next_sibling().and_downcast::<gtk4::Label>()?;
        let finished = text.next_sibling().and_downcast::<gtk4::Image>()?;
        let size = finished.next_sibling().and_downcast::<gtk4::Label>()?;
        let percent = size.next_sibling().and_downcast::<gtk4::Label>()?;
        Some(Self { stop_mark, failed, text, finished, size, percent })
    }

    /// `speed_limited` is whether there's a global limit, which turns the speed red
    /// regardless of that of the row, as in JDownloader's own `SpeedColumn`.
    fn show(&self, figures: &Figures, speed_limited: bool, room: i32) {
        let (is_finished, has_failed) =
            (figures.state == RowState::Finished, figures.state == RowState::Failed);
        let is_disabled = figures.state == RowState::Disabled;
        self.stop_mark.set_visible(figures.has_stop_mark);
        self.failed.set_visible(has_failed);
        self.finished.set_visible(is_finished);
        let text = match figures.speed {
            Some(speed) => summary(&[speed, figures.eta]),
            None if figures.status.is_empty() && is_disabled => tr!("Disabled").to_string(),
            None => figures.status.to_string(),
        };
        self.text.set_text(&text);
        self.text.set_visible(!text.is_empty());
        self.text.set_tooltip_text(Some(figures.status).filter(|status| !status.is_empty()));
        self.text.set_css_classes(match figures.speed {
            Some(_) if speed_limited => &["numeric", "error"],
            Some(_) => &["numeric"],
            None if has_failed => &["caption", "error"],
            None if is_finished || is_disabled => &["caption", "dimmed"],
            None => &["caption"],
        });
        self.size.set_text(figures.size);
        // The percentage tells more if there's no space for both.
        let is_running = matches!(figures.state, RowState::Active | RowState::Paused);
        let has_percent = !is_finished && (figures.progress > 0.0 || is_running);
        self.size.set_visible(room >= ALL_FIGURES || !has_percent && text.is_empty());
        self.percent.set_text(figures.percent);
        self.percent.set_visible(has_percent);
    }

    fn show_row(&self, row: &glib::BoxedAnyObject, speed_limited: bool, room: i32) {
        let show = |figures: Figures| self.show(&figures, speed_limited, room);
        if let Ok(pkg) = row.try_borrow::<PackageRow>() {
            show(Figures {
                state: pkg.state,
                progress: pkg.progress,
                percent: &pkg.progress_text,
                size: &pkg.size_text,
                status: &pkg.status,
                speed: pkg.shown_speed(),
                eta: &pkg.eta_text,
                has_stop_mark: pkg.has_stop_mark,
            });
        } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
            show(Figures {
                state: link.state,
                progress: link.progress,
                percent: &link.progress_text,
                size: &link.size_text,
                status: &link.status,
                speed: link.shown_speed(),
                eta: &link.eta_text,
                has_stop_mark: link.has_stop_mark,
            });
        }
    }
}

/// The figures of a row below its name.
fn figures_line(speed_limited: &Rc<Cell<bool>>) -> SecondLine {
    let speed_limited = speed_limited.clone();
    SecondLine {
        is_on: Rc::default(),
        build: Box::new(|| FiguresCell::build().1.upcast()),
        show: Box::new(move |widget, row| {
            if let Some(cell) = FiguresCell::of(widget) {
                cell.show_row(row, speed_limited.get(), ALL_FIGURES);
            }
        }),
    }
}

/// The column with the [`Figures`] of each row. `room` is its width.
fn figures_column(
    speed_limited: &Rc<Cell<bool>>,
    room: &Rc<Cell<i32>>,
) -> (gtk4::ColumnViewColumn, LiveCells) {
    let live = LiveCells::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        list_item.set_child(Some(&FiguresCell::build().1));
    });
    factory.connect_bind({
        let (live, speed_limited, room) = (live.clone(), speed_limited.clone(), room.clone());
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let Some(((_, row), cell)) = tree_item(list_item).zip(list_item.child().and_then(|cell| FiguresCell::of(&cell))) else {
                return;
            };
            let (speed_limited, room) = (speed_limited.clone(), room.clone());
            live.bind(list_item, row, move |row| cell.show_row(row, speed_limited.get(), room.get()));
        }
    });
    factory.connect_unbind({
        let live = live.clone();
        move |_, list_item| live.unbind(list_item.downcast_ref().unwrap())
    });
    (gtk4::ColumnViewColumn::new(Some(tr!("Status").as_ref()), Some(factory)), live)
}

/// The first column: what selects each row, its icon and its name, and the progress
/// bar behind the others. `count` gives what's after the name of a package, and `line`
/// what's below it in narrow windows.
pub(crate) fn name_column(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
    config_key: &'static str,
    details: &Rc<Details>,
    count: fn(&PackageRow) -> String,
    line: SecondLine,
) -> (gtk4::ColumnViewColumn, LiveCells) {
    let col = build_name_column::<PackageRow, DownloadRow>(
        tr!("Name").as_ref(),
        200,
        config_key,
        expanded_state,
        |p| p.uuid,
        |p| &p.name,
        (|r| &r.file_type_icon, |r| &r.name),
    );
    // The progress bar behind each row and the emblem on its icon.
    // The bar hangs from the name
    // column because it's the only one that can't be hidden.
    let row_live = LiveCells::default();
    let line = Rc::new(line);
    if let Some(factory) = col.factory().and_downcast::<gtk4::SignalListItemFactory>() {
        factory.connect_setup({
            let line = line.clone();
            move |_, list_item| add_second_line(list_item.downcast_ref().unwrap(), &(line.build)())
        });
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
                let (details, line) = (details.clone(), line.clone());
                let is_live = Cell::new(false);
                row_live.bind(list_item, row, move |row| {
                    let is_live = is_live.replace(true);
                    if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                        set_row_name(&item, &pkg.name, Some((&count(&pkg), &pkg.parts.missing)));
                        let is_shown = details.shown() == Some(Item { is_link: false, uuid: pkg.uuid });
                        set_row_progress(&item, pkg.progress, &pkg.parts.image, pkg.state, is_shown, is_live);
                        show_priority(&emblem, &pkg.priority);
                    } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                        set_row_name(&item, &link.name, None);
                        let uuid = link.uuid.parse().unwrap_or(0);
                        let is_shown = details.shown() == Some(Item { is_link: true, uuid });
                        set_row_progress(&item, link.progress, "", link.state, is_shown, is_live);
                        show_priority(&emblem, &link.priority);
                    }
                    show_second_line(&item, &line, row);
                });
            }
        });
        factory.connect_unbind({
            let row_live = row_live.clone();
            move |_, list_item| row_live.unbind(list_item.downcast_ref().unwrap())
        });
    }
    details.connect_shown({
        let row_live = row_live.clone();
        move || row_live.update_all()
    });
    view.append_column(&col);
    mark_blocks(view, &col);
    crate::gui::cells::selection_circle::add_to(view, selection, &col);
    (col, row_live)
}

/// For `fit_columns`.
pub(crate) fn row_size(row: &gtk4::TreeListRow) -> Option<String> {
    let obj = row.item().and_downcast::<glib::BoxedAnyObject>()?;
    if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
        return Some(pkg.size_text.clone());
    }
    let link = obj.try_borrow::<DownloadRow>().ok()?;
    Some(link.size_text.clone())
}

/// Moves some packages or links and, if it's told to, gives them the focus.
pub(crate) type Mover = Rc<dyn Fn(Move, bool)>;

/// What moves the rows of `view`, and calls `on_move` for JDownloader to move them too.
pub(crate) fn mover(view: &gtk4::ColumnView, tree: &PackageTree, on_move: impl Fn(Move) + 'static) -> Mover {
    let (selection, store, child_stores) =
        (tree.selection.clone(), tree.store.clone(), tree.child_stores.clone());
    let view = view.downgrade();
    Rc::new(move |place, focus| {
        if let Some(view) = view.upgrade() {
            move_rows(&view, &selection, &store, &child_stores, &place, focus);
        }
        on_move(place);
    })
}

/// Lets the user drag the rows of `view`, which is in `scroll`, unless the list is
/// sorted. Returns what to show in place of `scroll`.
pub(crate) fn enable_moving(
    view: &gtk4::ColumnView,
    scroll: &gtk4::ScrolledWindow,
    name_col: &gtk4::ColumnViewColumn,
    sort: &Rc<ListSort>,
    mover: &Mover,
) -> gtk4::Overlay {
    let (sort, mover) = (sort.clone(), mover.clone());
    crate::gui::row_drag::enable(
        view,
        scroll,
        name_col,
        |row| {
            let obj = row.item().and_downcast::<glib::BoxedAnyObject>()?;
            if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                return Some(pkg.uuid);
            }
            let link = obj.try_borrow::<DownloadRow>().ok()?;
            link.uuid.parse().ok()
        },
        move || !sort.is_sorted(),
        move |place| mover(place, true),
    )
}

/// The one that `id` goes after when it's moved one place, or 0 if it goes first.
fn after_step(siblings: &[i64], id: i64, up: bool) -> Option<i64> {
    let pos = siblings.iter().position(|sibling| *sibling == id)?;
    if up {
        let above = pos.checked_sub(1)?;
        return Some(above.checked_sub(1).map_or(0, |before| siblings[before]));
    }
    siblings.get(pos + 1).copied()
}

/// The rows of a list, to replace them with what JDownloader says from time to time.
pub(crate) struct ShownRows {
    pub view: gtk4::ColumnView,
    pub selection: gtk4::MultiSelection,
    pub store: gio::ListStore,
    pub child_stores: ChildStores,
    /// Those of each column, to repaint the rows that change in place.
    pub live_cells: Vec<LiveCells>,
    /// To call when some row changes in place.
    pub on_changed: Rc<dyn Fn()>,
    pub search: Rc<ListSearch>,
    pub sort: Rc<ListSort>,
    pub mover: Mover,
}

impl ShownRows {
    /// Where `item` goes one place up, or down, among those that show. `None` if it's at
    /// the end, or if the list is sorted.
    pub fn next_place(&self, item: Item, up: bool) -> Option<Move> {
        if self.sort.is_sorted() {
            return None;
        }
        let (package, siblings) = if item.is_link {
            let child_stores = self.child_stores.borrow();
            child_stores.iter().find_map(|(package, links)| {
                let shown = links.iter::<glib::BoxedAnyObject>().flatten().filter(|link| self.search.is_shown(link));
                let ids: Vec<i64> =
                    shown.filter_map(|link| link.try_borrow::<DownloadRow>().ok()?.uuid.parse().ok()).collect();
                ids.contains(&item.uuid).then_some((Some(*package), ids))
            })?
        } else {
            let rows = (0..self.selection.n_items())
                .filter_map(|pos| self.selection.item(pos).and_downcast::<gtk4::TreeListRow>());
            let packages = rows.filter_map(|row| row.item().and_downcast::<glib::BoxedAnyObject>());
            let ids = packages.filter_map(|package| Some(package.try_borrow::<PackageRow>().ok()?.uuid));
            (None, ids.collect())
        };
        let after = after_step(&siblings, item.uuid, up)?;
        Some(Move { ids: vec![item.uuid], after, package })
    }

    pub fn set(&self, packages: Vec<PackageRow>, links: Vec<DownloadRow>) {
        // Capture the current selection (by identity) before
        // touching any store, since positions inside a child
        // store aren't the same coordinate space as the
        // flattened tree the selection model exposes.
        let selected = SelectedIds::of(&self.selection);

        let mut links_by_package: HashMap<i64, Vec<DownloadRow>> = HashMap::new();
        for row in links {
            links_by_package.entry(row.package_uuid).or_default().push(row);
        }

        // Changing the row with the keyboard focus (if the user had
        // clicked it) destroys its widget, and GTK doesn't reassign
        // the focus on its own, so without this the Delete shortcut
        // would silently stop receiving events.
        // Only if it's on the screen, for the list not to scroll to it.
        let had_focus = has_visible_focus(&self.view);

        // Always in place: replacing a row makes GTK lay the list
        // out again, which would collapse the package, drop the
        // selection of its links and swallow the click the user
        // may be making on its details.
        let some_changed = Cell::new(false);
        let repaint = |row: &glib::BoxedAnyObject| {
            for live in &self.live_cells {
                live.update(row);
            }
            some_changed.set(true);
        };
        sync_store_keep_expanded(&self.store, packages, |p| p.uuid, |_, _| true, repaint);

        // Drop child stores for packages that no longer exist.
        let current_uuids: std::collections::HashSet<i64> =
            links_by_package.keys().copied().collect();
        self.child_stores
            .borrow_mut()
            .retain(|uuid, _| current_uuids.contains(uuid));

        for (package_uuid, links) in links_by_package {
            let child_store = self.child_stores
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
            (self.on_changed)();
        }

        self.sort.rows_changed();
        self.search.rows_changed();
        selected.restore(&self.selection);

        if had_focus {
            recover_focus(&self.view);
        }
    }

    /// Repaints all the rows on screen, for what isn't in them, such as the icons of
    /// the hosters.
    pub fn repaint(&self) {
        for live in &self.live_cells {
            live.update_all();
        }
        // The details have them too.
        (self.on_changed)();
    }

    /// All package uuids, top-to-bottom in the order JDownloader returned
    /// them (== the order shown, unless the
    /// list is sorted). Used by the toolbar's move actions to compute a target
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

impl DownloadsPanel {
    pub fn build(api: Arc<JdApi>) -> Self {
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        page.set_vexpand(true);
        page.set_hexpand(true);

        let (filters, sorters) = (Filters::default(), Sorters::default());
        let tree = PackageTree::build::<PackageRow>(
            "downloads",
            |p| p.uuid,
            (filters.packages.clone().upcast(), filters.links.clone().upcast()),
            (sorters.packages.clone().upcast(), sorters.links.clone().upcast()),
        );
        let sort = ListSort::build(ListKind::Downloads, &tree.selection, sorters);
        let (store, child_stores) = (tree.store.clone(), tree.child_stores.clone());
        let (expanded_state, selection) = (tree.expanded_state.clone(), tree.selection.clone());

        let view = gtk4::ColumnView::new(Some(selection.clone()));
        let refresh = Refresh::default();
        let remove = |remove: fn(ListKind, &Arc<JdApi>, &gtk4::MultiSelection, &gio::ListStore, &ChildStores, &gtk4::ColumnView, i64)| {
            let (api, selection) = (api.clone(), selection.clone());
            let (store, child_stores) = (store.clone(), child_stores.clone());
            let view = view.downgrade();
            move |id| {
                if let Some(view) = view.upgrade() {
                    remove(ListKind::Downloads, &api, &selection, &store, &child_stores, &view, id);
                }
            }
        };
        let details = Details::new(Source {
                id_of,
                find: find_row(&store, &child_stores),
                package: {
                    let api = api.clone();
                    Box::new(move |row| Some(package_info(&api, &*row.try_borrow::<PackageRow>().ok()?)))
                },
                package_actions: package_actions(&api, &refresh, &child_stores, remove(remove_package)),
                link: {
                    let api = api.clone();
                    Box::new(move |row| Some(link_info(&api, &*row.try_borrow::<DownloadRow>().ok()?)))
                },
                link_actions: link_actions(&api, &refresh, remove(remove_link)),
                list: ListKind::Downloads,
        });
        view.set_vexpand(true);
        view.set_hexpand(true);
        view.set_show_column_separators(false);

        let mut live_cells: Vec<LiveCells> = Vec::new();
        // Set by `start_refresh`'s poll; only the speed figure reads it.
        let speed_limited: Rc<Cell<bool>> = Rc::new(Cell::new(false));

        let line = figures_line(&speed_limited);
        let two_lines = line.is_on.clone();
        let (name_col, name_live) = name_column(
            &view,
            &selection,
            expanded_state,
            "downloads",
            &details,
            |pkg| format!("({}/{})", pkg.finished_file_count, pkg.file_count),
            line,
        );
        live_cells.push(name_live.clone());

        // The width of the figures, which not all may fit in.
        let room = Rc::new(Cell::new(0));
        let (status_col, status_live) = figures_column(&speed_limited, &room);
        view.append_column(&status_col);
        live_cells.push(status_live.clone());
        let expander_col = append_expander_column(&view);

        let table_scroll = gtk4::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .build();
        let search = ListSearch::build(ListKind::Downloads, &view, &name_col, &tree, filters, &sort);
        setup_view(&view);
        let fit_columns = fit_columns(
            &view,
            &table_scroll,
            Columns {
                name: name_col.clone(),
                size: None,
                status: status_col,
                expander: expander_col,
            },
            |_| None,
            {
                let search = Rc::downgrade(&search);
                move |widths| {
                    if room.replace(widths.status) != widths.status {
                        status_live.update_all();
                    }
                    if two_lines.replace(widths.two_lines) != widths.two_lines {
                        name_live.update_all();
                    }
                    if let Some(search) = search.upgrade() {
                        search.set_width(widths.name);
                    }
                }
            },
        );
        let on_rows_changed: Rc<dyn Fn()> = Rc::new({
            let (details, fit_columns) = (details.clone(), fit_columns.clone());
            move || {
                fit_columns();
                details.update();
            }
        });

        let mover = mover(&view, &tree, {
            let (api, refresh) = (api.clone(), refresh.clone());
            move |place| {
                let (api, refresh) = (api.clone(), refresh.clone());
                crate::gui::spawn::api_call(
                    move || match place.package {
                        Some(package) => api.move_download_links(&place.ids, place.after, package),
                        None => api.move_download_packages(&place.ids, place.after),
                    },
                    move |result| {
                        if let Err(e) = result {
                            log::warn!("move failed: {}", e);
                        }
                        refresh.now();
                    },
                );
            }
        });
        let table = enable_moving(&view, &table_scroll, &name_col, &sort, &mover);
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let cleanup = cleanup_button(
            ListKind::Downloads,
            {
                let (child_stores, search) = (child_stores.clone(), search.clone());
                move |links| cleanup_rows(links, &child_stores, &search, None).len()
            },
            {
                let (api, selection) = (api.clone(), selection.clone());
                let (store, child_stores) = (store.clone(), child_stores.clone());
                let (view, search) = (view.downgrade(), search.clone());
                move |links| {
                    if let Some(view) = view.upgrade() {
                        let rows = cleanup_rows(links, &child_stores, &search, None);
                        let what = Removed::Cleanup(links, None);
                        remove_links(ListKind::Downloads, &api, &selection, &store, &child_stores, &view, rows, 0, what);
                    }
                }
            },
        );
        let select = gtk4::ToggleButton::new();
        list.append(&packages_heading(&view, &tree.selection, &cleanup, &store, &search, &sort, &select, move || fit_columns()));
        list.append(&crate::gui::package_tree::with_empty_state(
            &with_no_results(&table, &store, &tree.shown, &search),
            &store,
            crate::gui::icon_key::ICON_DOWNLOAD,
            tr!("No Downloads").as_ref(),
        ));
        page.append(&list);

        let rows = crate::gui::row_click::RowFinder::new(&view, &name_col);
        enable_clicks(&view, &rows, &selection, &details, &select);

        crate::gui::link_grabber_panel::enable_paste(&view, &api);

        let shown = Rc::new(ShownRows {
            view: view.clone(),
            selection: selection.clone(),
            store: store.clone(),
            child_stores: child_stores.clone(),
            live_cells,
            on_changed: on_rows_changed,
            search: search.clone(),
            sort: sort.clone(),
            mover,
        });
        crate::gui::favicon::connect_changed({
            let shown = Rc::downgrade(&shown);
            move || {
                if let Some(shown) = shown.upgrade() {
                    shown.repaint();
                }
            }
        });

        Self {
            widget: page,
            store,
            child_stores,
            selection,
            select,
            search,
            rows,
            view,
            shown,
            speed_limited,
            refresh,
            details,
        }
    }

    /// Starts the periodic refresh loop (every 2 s).
    ///
    /// Fetches downloads from JDownloader, updates the package/link tree, and
    /// fires a notification when all active downloads complete. `on_speed` is given
    /// that of all the downloads each time, or `None` while there are none.
    pub fn start_refresh(
        &self,
        api: Arc<JdApi>,
        app: &adw::Application,
        notifier: Notifier,
        on_speed: impl Fn(Option<&str>) + 'static,
    ) {
        let on_speed = Rc::new(on_speed);
        let rows = self.shown.clone();
        let speed_limited = self.speed_limited.clone();
        let watches = Rc::new(RefCell::new(DownloadWatches::default()));
        // The JDownloader that they watch.
        let watched = Rc::new(Cell::new(remote::choice()));
        let keep_awake = Rc::new(KeepAwake::new(app));

        // How many were started, and which one the table shows.
        let (started_count, shown) = (Cell::new(0u64), Rc::new(Cell::new(0u64)));
        let after_check = self.refresh.clone();
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            let number = started_count.get() + 1;
            started_count.set(number);
            let shown = shown.clone();
            let api = api.clone();
            let rows = rows.clone();
            let speed_limited = speed_limited.clone();
            let on_speed = on_speed.clone();
            let keep_awake = keep_awake.clone();
            let watches = watches.clone();
            let watched = watched.clone();
            let asked = Unchanged::since_now();
            let notifier = notifier.clone();
            let refresh = after_check.clone();

            let (tx, rx) = async_channel::bounded(1);
            let tracked = file_hash::tracked();
            let api_fetch = api.clone();
            std::thread::spawn(move || {
                let settings = GeneralSettings::new(api_fetch.clone());
                let (lists, (limit_enabled, (stop_mark, status))) = both(
                    || api_fetch.query_downloads(),
                    || {
                        both(
                            || settings.get_download_speed_limit_enabled().unwrap_or(false),
                            || both(|| api_fetch.stop_mark().ok().flatten(), || api_fetch.get_toolbar_status().ok()),
                        )
                    },
                );
                if let Ok((packages, links)) = lists {
                    let paused = status.as_ref().is_some_and(|status| status.pause);
                    let is_running = status.as_ref().is_some_and(|status| status.running);
                    let started = status.is_none_or(|status| status.running);
                    // Read metadata off the GTK thread, only for finished files with an expected hash.
                    let mut versions = HashMap::new();
                    if !tracked.is_empty() {
                        for link in &links {
                            if !get_bool_at(link, "finished") {
                                continue;
                            }
                            let Some(id) = get_num_at(link, "uuid") else { continue };
                            let id = id.to_string();
                            if tracked.contains(&id) {
                                let file = std::path::Path::new(&get_str_at(link, "downloadPath"))
                                    .join(get_str_at(link, "name"));
                                versions.insert(id, file_hash::version(&file));
                            }
                        }
                    }
                    let _ = tx.try_send((
                        packages, links, stop_mark, limit_enabled, paused, started, is_running, versions,
                    ));
                }
            });

            glib::MainContext::default().spawn_local(async move {
                let fetched = rx.recv().await;
                if !asked.is_current() {
                    return;
                }
                // What is in another one isn't news.
                if watched.replace(remote::choice()) != remote::choice() {
                    watches.take();
                }
                if fetched.is_err() && number >= shown.get() {
                    // JDownloader doesn't answer.
                    keep_awake.update(false);
                    on_speed(None);
                }
                if watches.borrow_mut().answers.update(fetched.is_ok(), Instant::now()) {
                    let actions: &[Button] = if crate::jd::connection::is_remote() {
                        &[]
                    } else {
                        &[Button::RestartJDownloader]
                    };
                    notifier.send(Kind::Unreachable, &Kind::Unreachable.title(), "", actions);
                }
                if let Ok((packages_json, links_json, stop_mark, limit_enabled, paused, started, is_running, mut versions))
                    = fetched
                {
                    // They may take more or less.
                    if number < shown.replace(number.max(shown.get())) {
                        return;
                    }
                    speed_limited.set(limit_enabled);
                    on_speed(total_speed(&links_json).as_deref());
                    let stop_mark = stop_mark.map(|link| link.to_string());
                    let new_links: Vec<DownloadRow> = links_json
                        .iter()
                        .map(|link| row_from_json(link, link_state(link, paused)))
                        .map(|mut link| {
                            let on_checked = {
                                let (notifier, refresh) = (notifier.clone(), refresh.clone());
                                let (name, file) = (link.name.clone(), std::path::Path::new(&link.save_to).join(&link.name));
                                let ids = ids_of(&[&link]);
                                move |status| {
                                    if status == file_hash::Status::Differs {
                                        let buttons = [Button::DownloadAgain(ids.clone()), Button::Browse(file.clone())];
                                        notifier.send(Kind::Corrupt, &Kind::Corrupt.title(), &name, &buttons);
                                    }
                                    refresh.now();
                                }
                            };
                            let file = std::path::Path::new(&link.save_to).join(&link.name);
                            let current = versions.remove(&link.uuid);
                            file_hash::check(&link.uuid, file, link.finished, current, on_checked);
                            show_hash(&mut link);
                            link.tags = crate::gui::link_tags::of(&link.uuid);
                            link.has_stop_mark = stop_mark.as_ref() == Some(&link.uuid);
                            link
                        })
                        .collect();
                    let mut links_of: HashMap<i64, Vec<&DownloadRow>> = HashMap::new();
                    for row in &new_links {
                        links_of.entry(row.package_uuid).or_default().push(row);
                    }
                    let new_packages: Vec<PackageRow> = packages_json
                        .iter()
                        .map(|pkg| {
                            let uuid = get_num_at(pkg, "uuid").unwrap_or(0);
                            let links = links_of.remove(&uuid).unwrap_or_default();
                            let state = package_state(links.iter().map(|link| link.state));
                            let mut row = package_row_from_json(pkg, state);
                            row.set_links(&links);
                            row
                        })
                        .collect();

                    // Those that wait for their turn, or to try again, count too.
                    let is_extracting = new_links.iter().any(|link| link.extraction_progress.is_some());
                    keep_awake.update(is_running || is_extracting);

                    watches.borrow_mut().tell(&notifier, &links_json, &new_links, started, is_running);
                    look_for_space(&watches, &notifier, &new_links, is_running);

                    rows.set(new_packages, new_links);
                    busy::updated(busy::Part::Downloads);
                }
            });
        });
        self.refresh.0.replace(Some(refresh.clone()));
        busy::on_refresh(busy::Part::Downloads, refresh.clone());
        glib::source::timeout_add_local(Duration::from_secs(2), move || {
            if !crate::jd::connection::is_crowded() {
                refresh();
            }
            glib::ControlFlow::Continue
        });
    }
}

/// The speed of all the links that are being downloaded, if there's any.
fn total_speed(links: &[Value]) -> Option<String> {
    let running = links.iter().filter(|link| get_bool_at(link, "running"));
    let total = running.map(|link| get_num_at(link, "speed").unwrap_or(0).max(0)).reduce(|total, speed| total + speed)?;
    Some(format!("{}/s", short_size(total)))
}

/// Walks the flattened tree and collects `(uuid, bytes_loaded)` for every
/// row that should be removed for the current selection: individually
/// selected link rows, plus (mirroring JDownloader) every link belonging to
/// a selected package row, since deleting a package deletes all files
/// inside it, other than those the filter hides.
pub(crate) fn selected_rows(
    selection: &gtk4::MultiSelection,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    search: &ListSearch,
) -> Vec<(String, i64)> {
    rows_at(&selection.selection(), selection, child_stores, search)
}

/// The same for the rows at some positions.
fn rows_at(
    bitset: &gtk4::Bitset,
    selection: &gtk4::MultiSelection,
    child_stores: &ChildStores,
    search: &ListSearch,
) -> Vec<(String, i64)> {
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

/// Whether the keyboard focus is on a row of `view` that's on the screen, other
/// than to edit it.
pub(crate) fn has_visible_focus(view: &gtk4::ColumnView) -> bool {
    let Some(focus) = view.root().and_then(|root| root.focus()) else {
        return false;
    };
    let Some(place) = focus.compute_bounds(view).filter(|_| focus.is_ancestor(view)) else {
        return false;
    };
    let visible = place.y() < view.height() as f32 && place.y() + place.height() > 0.0;
    visible && focus.is_mapped()
}

/// Like [`focus_list`], once some rows have been replaced, but only if the focus was
/// lost with them. While the user scrolls, the row that has it may just leave the
/// screen, and going back to it would make the list jump.
pub(crate) fn recover_focus(view: &gtk4::ColumnView) {
    let frame = Cell::new(0);
    view.add_tick_callback(move |view, _| {
        frame.set(frame.get() + 1);
        if frame.get() < 2 {
            return glib::ControlFlow::Continue;
        }
        if view.root().is_some_and(|root| root.focus().is_none()) {
            focus_list(view);
        }
        glib::ControlFlow::Break
    });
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
        let rows = view.model().map_or(0, |model| model.n_items());
        if rows > 0 && !is_on_a_row() {
            view.scroll_to(rows - 1, None, gtk4::ListScrollFlags::FOCUS, None);
        }
        glib::ControlFlow::Break
    });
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

thread_local! {
    /// Whether what's selected is only for the menu that is open.
    static SELECTED_FOR_MENU: Cell<bool> = const { Cell::new(false) };
    /// Whether what's selected is only for a key having gone there.
    static GOING_WITH_KEYS: Cell<bool> = const { Cell::new(false) };
}

/// Selects only the row at a point of the view, unless it's already selected, for
/// a menu to act on it. Returns what selects what was selected before, to call
/// once the menu is closed.
pub fn select_for_menu(
    rows: &crate::gui::row_click::RowFinder,
    selection: &gtk4::MultiSelection,
    x: f64,
    y: f64,
) -> Option<impl Fn()> {
    let row = rows.row_at(x, y)?;
    let is_selected = |row: &gtk4::TreeListRow| selection.is_selected(row.position());
    if is_selected(&row) || row.parent().is_some_and(|package| is_selected(&package)) {
        return None;
    }
    let before = SelectedIds::of(selection);
    SELECTED_FOR_MENU.set(true);
    selection.select_item(row.position(), true);
    let selection = selection.clone();
    Some(move || {
        selection.unselect_all();
        before.restore(&selection);
        SELECTED_FOR_MENU.set(false);
    })
}

/// Moves the rows of some packages or links, without waiting for JDownloader to, and
/// shows them.
fn move_rows(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    place: &Move,
    focus: bool,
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
    let row_of = |item: &glib::Object| {
        (0..selection.n_items())
            .filter_map(|pos| selection.item(pos).and_downcast::<gtk4::TreeListRow>())
            .find(|row| row.item().as_ref() == Some(item))
    };
    // With whether they were expanded.
    let items: Vec<(glib::Object, bool)> = place
        .ids
        .iter()
        .filter_map(|id| store.item(position_of(*id)? as u32))
        .map(|item| {
            let is_expanded = row_of(&item).is_some_and(|row| row.is_expanded());
            (item, is_expanded)
        })
        .collect();
    let selected = SelectedIds::of(selection);
    // Otherwise it would go from the row that is taken out to some other, and
    // the list would scroll to it.
    if let Some(root) = view.root() {
        if root.focus().is_some_and(|focus| focus.is_ancestor(view)) {
            root.set_focus(None::<&gtk4::Widget>);
        }
    }
    for id in &place.ids {
        if let Some(pos) = position_of(*id) {
            store.remove(pos as u32);
        }
    }
    let pos = position_of(place.after).map_or(0, |pos| pos + 1);
    let moved: Vec<glib::Object> = items.iter().map(|(item, _)| item.clone()).collect();
    store.splice(pos as u32, 0, &moved);
    for (item, was_expanded) in &items {
        if let Some(row) = row_of(item) {
            row.set_expanded(*was_expanded);
        }
    }
    selected.restore(selection);
    if let Some(row) = moved.first().and_then(row_of) {
        // Once the list knows where it is.
        let view = view.clone();
        glib::idle_add_local_once(move || {
            if focus {
                focus_row(&view, row.position());
            } else if row.position() < view.model().map_or(0, |model| model.n_items()) {
                view.scroll_to(row.position(), None, gtk4::ListScrollFlags::NONE, None);
            }
        });
    }
}

/// Gives the focus to the row at `pos`, or to the last one if there are fewer, without
/// selecting it.
fn focus_row(view: &gtk4::ColumnView, pos: u32) {
    let Some(model) = view.model().filter(|model| model.n_items() > 0) else {
        return;
    };
    let pos = pos.min(model.n_items() - 1);
    view.scroll_to(pos, None, gtk4::ListScrollFlags::FOCUS, None);
    focus_list(view);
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
/// Those of the Link Collector.
const SKIP_CONFIRM_COLLECTOR_KEY: &str = "skip_confirm_linkgrabber_remove";
const SKIP_CONFIRM_COLLECTOR_PACKAGE_KEY: &str = "skip_confirm_linkgrabber_package_remove";

/// What's being removed, to tell it when asking.
pub(crate) enum Removed<'a> {
    Selected,
    /// The name of a whole package.
    Package(&'a str),
    /// With the name of the package, if it's only in one.
    Cleanup(Cleanup, Option<&'a str>),
}

/// Asks before removing downloads: a summary of what will be removed, plus
/// (only when some data was already downloaded) whether to also recycle or
/// permanently delete the files on disk. Calls `on_confirm` with the chosen
/// delete mode.
fn confirm_remove(
    list: ListKind,
    parent: &impl IsA<gtk4::Widget>,
    link_count: usize,
    bytes_loaded: i64,
    local_file_count: usize,
    links_left: usize,
    what: Removed,
    on_confirm: impl FnOnce(&'static str) + 'static,
) {
    let in_collector = list == ListKind::Collector;
    let (skip_key, heading) = match &what {
        Removed::Package(name) => (
            Some(if in_collector { SKIP_CONFIRM_COLLECTOR_PACKAGE_KEY } else { SKIP_CONFIRM_PACKAGE_KEY }),
            tr!("Delete the Package “{}”?", name),
        ),
        Removed::Selected if in_collector => (Some(SKIP_CONFIRM_COLLECTOR_KEY), tr!("Delete Selected Links?")),
        Removed::Selected => (Some(SKIP_CONFIRM_KEY), tr!("Delete Selected Downloads?")),
        // It would take a single click to empty the list.
        Removed::Cleanup(..) if in_collector => (None, tr!("Are you sure?")),
        Removed::Cleanup(..) => (None, tr!("Clean Up Downloads?")),
    };
    let mut body = tr!("{n} link remaining" | "{n} links remaining" % links_left).to_string();
    match what {
        Removed::Package(_) => {}
        Removed::Selected => {
            let what = tr!("Delete selected link" | "Delete selected links" % link_count);
            body = format!("{what} — {body}");
        }
        Removed::Cleanup(links, package) => {
            let count = tr!("{} link" | "{} links" % link_count, link_count);
            body = format!("{}: {} — {}", links.title(), count, body);
            if let Some(package) = package {
                body = format!("“{package}”\n{body}");
            }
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
/// the list or also recycles/permanently deletes the downloaded files. If there's nothing
/// selected, it's the row of `finder` with the focus.
pub fn remove_selected(
    list: ListKind,
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    view: &gtk4::ColumnView,
    search: &ListSearch,
    finder: &crate::gui::row_click::RowFinder,
) {
    let mut chosen = selection.selection();
    let mut package = None;
    if chosen.is_empty() {
        let Some(focused) = finder.focused() else {
            return;
        };
        chosen = gtk4::Bitset::new_range(focused.position(), 1);
        // Its name is told, as it isn't marked as the selected ones.
        let item = focused.item().and_downcast::<glib::BoxedAnyObject>();
        package = item.and_then(|item| Some(item.try_borrow::<PackageRow>().ok()?.name.clone()));
    }
    let rows = rows_at(&chosen, selection, child_stores, search);
    // Lowest flattened-tree position among the rows about to be removed:
    // once they're gone, the row that slides up into this position is the
    // one immediately below the deleted selection.
    let focus_pos = chosen.minimum();
    let what = package.as_deref().map_or(Removed::Selected, Removed::Package);
    remove_links(list, api, selection, store, child_stores, view, rows, focus_pos, what);
}

/// Like [`remove_selected`], but for a whole package, whether it's selected or
/// not.
pub(crate) fn remove_package(
    list: ListKind,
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
    remove_links(list, api, selection, store, child_stores, view, rows, position, Removed::Package(&name));
}

/// The same for a link.
pub(crate) fn remove_link(
    list: ListKind,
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
        remove_links(list, api, selection, store, child_stores, view, vec![(link, bytes_loaded)], position, Removed::Selected);
    }
}

/// Asks before removing `rows`, as (uuid, bytes loaded), and then moves the focus
/// to what's at `focus_pos`, leaving nothing selected.
pub(crate) fn remove_links(
    list: ListKind,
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
        list,
        &view.clone(),
        link_count,
        bytes_loaded,
        local_file_count,
        links_left,
        what,
        move |mode| {
            let ids: Vec<i64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
            crate::gui::spawn::api_call(
                move || match list {
                    ListKind::Downloads => api.cleanup_downloads(&ids, mode),
                    ListKind::Collector => api.remove_linkgrabber_links(&ids),
                },
                move |result| {
                    // They are still there.
                    if let Err(e) = result {
                        crate::gui::spawn::failed("removing links", format!("{e:#}"));
                        return;
                    }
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

/// What the notifications of the downloads are told from.
#[derive(Default)]
struct DownloadWatches {
    answers: AnswerWatch,
    running: ChangeWatch,
    completion: CompletionWatch,
    finished: NewsWatch,
    finished_packages: NewsWatch,
    failed: NewsWatch,
    captcha_skipped: NewsWatch,
    extracted: NewsWatch,
    not_extracted: NewsWatch,
    lacks_space: bool,
    space_checked: Option<Instant>,
}

impl DownloadWatches {
    /// `json` has the same `links`. `started` is whether they go on, and `is_running` whether
    /// it's certain.
    fn tell(&mut self, notifier: &Notifier, json: &[Value], links: &[DownloadRow], started: bool, is_running: bool) {
        let is_pending = |link: &DownloadRow| {
            link.enabled && !link.finished && !link.skipped && link.state != RowState::Failed
        };
        let progress: Vec<_> = links
            .iter()
            .map(|link| LinkProgress {
                uuid: &link.uuid,
                running: link.running,
                finished: link.finished,
                pending: is_pending(link),
            })
            .collect();
        let rows_of = |uuids: &[String]| -> Vec<&DownloadRow> {
            links.iter().filter(|link| uuids.contains(&link.uuid)).collect()
        };
        let that_are = |is: fn(&Value) -> bool| {
            json.iter().zip(links).filter(move |(json, _)| is(json)).map(|(_, link)| link.uuid.as_str())
        };

        match self.running.update(is_running) {
            Some(true) => notifier.send(Kind::Started, &Kind::Started.title(), "", &[Button::Stop]),
            // Otherwise it's because there are no more.
            Some(false) if links.iter().any(is_pending) => {
                notifier.send(Kind::Stopped, &Kind::Stopped.title(), "", &[Button::Start]);
            }
            _ => {}
        }

        // All of them are updated, but only the one that says the most is told.
        let completed = self.completion.update(&progress, started);
        let files = self.finished.update(links.iter().filter(|link| link.finished).map(|link| link.uuid.as_str()));
        let mut unfinished: HashSet<i64> = HashSet::new();
        let mut names: BTreeMap<String, &DownloadRow> = BTreeMap::new();
        for link in links.iter().filter(|link| link.enabled) {
            if !link.finished {
                unfinished.insert(link.package_uuid);
            }
            names.entry(link.package_uuid.to_string()).or_insert(link);
        }
        names.retain(|_, link| !unfinished.contains(&link.package_uuid));
        let packages = self.finished_packages.update(names.keys().map(String::as_str));
        let packages: Vec<&DownloadRow> = packages.iter().filter_map(|uuid| names.get(uuid).copied()).collect();
        if let Some(finished) = completed.filter(|_| Kind::Complete.is_enabled()) {
            tell_of_files(notifier, Kind::Complete, &rows_of(&finished));
        } else if !packages.is_empty() && Kind::PackageComplete.is_enabled() {
            let names: Vec<String> = packages.iter().map(|link| link.package_name.clone()).collect();
            let folder = folder_of(&packages).map(Button::Browse);
            notifier.send(Kind::PackageComplete, &Kind::PackageComplete.title(), &list_names(&names), folder.as_slice());
        } else {
            tell_of_files(notifier, Kind::FileComplete, &rows_of(&files));
        }

        let failed = rows_of(&self.failed.update(that_are(is_failed_link)));
        tell_of_failures(notifier, Kind::Failed, tr!("Download failed").as_ref(), &failed);
        let mut skipped = rows_of(&self.captcha_skipped.update(that_are(is_skipped_by_captcha)));
        skipped.retain(|link| {
            let package: Vec<&DownloadRow> = links.iter().filter(|other| other.package_uuid == link.package_uuid).collect();
            !link.uuid.parse().is_ok_and(|uuid| crate::gui::captchas::was_offered(uuid, &link.host, &ids_of(&package)))
        });
        tell_of_captchas(notifier, &skipped);
        crate::gui::captchas::retain_waiting(
            links.iter().filter(|link| !link.downloading && !link.finished && !link.skipped && link.state != RowState::Failed)
                .filter_map(|link| link.uuid.parse().ok()),
        );
        let not_extracted = rows_of(&self.not_extracted.update(that_are(is_not_extracted)));
        tell_of_archives(notifier, Kind::ExtractionFailed, &not_extracted);
        let extracted = rows_of(&self.extracted.update(that_are(is_extracted)));
        tell_of_archives(notifier, Kind::Extracted, &extracted);
    }
}

fn tell_of_files(notifier: &Notifier, kind: Kind, links: &[&DownloadRow]) {
    let body = match links {
        [] => return,
        [link] => link.name.clone(),
        _ => tr!("One file downloaded successfully" | "{n} files downloaded successfully" % links.len()).to_string(),
    };
    let mut buttons: Vec<Button> = place_of(links).map(Button::Browse).into_iter().collect();
    if let ([_], Some(file)) = (links, place_of(links)) {
        buttons.push(Button::Open(file));
    }
    notifier.send(kind, &kind.title(), &body, &buttons);
}

fn tell_of_failures(notifier: &Notifier, kind: Kind, title: &str, links: &[&DownloadRow]) {
    let buttons = [Button::Retry(ids_of(links))];
    match links {
        [] => {}
        [link] => {
            let body = [link.name.as_str(), &link.status].into_iter().filter(|text| !text.is_empty());
            notifier.send(kind, title, &body.collect::<Vec<_>>().join(": "), &buttons);
        }
        _ => {
            let names: Vec<String> = links.iter().map(|link| link.name.clone()).collect();
            notifier.send(kind, &kind.title(), &list_names(&names), &buttons);
        }
    }
}

/// JDownloader has no way to ask for some captchas, and says it only in the status of their downloads.
fn tell_of_captchas(notifier: &Notifier, links: &[&DownloadRow]) {
    if links.is_empty() {
        return;
    }
    let names: Vec<String> = links.iter().map(|link| link.name.clone()).collect();
    let hosts: Vec<String> = links.iter().map(|link| link.host.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    log::warn!("JDownloader skipped {} downloads by captchas that it didn't offer, of {}", links.len(), hosts.join(", "));
    let kind = Kind::CaptchaSkipped;
    notifier.send(kind, &kind.title(), &format!("{}: {}", list_names(&hosts), list_names(&names)), &[Button::Retry(ids_of(links))]);
}

/// All the parts of an archive are told as one, by the package that they are in.
fn tell_of_archives(notifier: &Notifier, kind: Kind, links: &[&DownloadRow]) {
    let mut names: Vec<String> = links.iter().map(|link| link.package_name.clone()).collect();
    names.dedup();
    if !names.is_empty() {
        let folder = folder_of(links).map(Button::Browse);
        let retry = (kind == Kind::ExtractionFailed).then(|| Button::ExtractAgain(ids_of(links)));
        let buttons: Vec<Button> = retry.into_iter().chain(folder).collect();
        notifier.send(kind, &kind.title(), &list_names(&names), &buttons);
    }
}

/// Tells once if what is being downloaded doesn't fit.
fn look_for_space(watches: &Rc<RefCell<DownloadWatches>>, notifier: &Notifier, links: &[DownloadRow], is_running: bool) {
    const INTERVAL: Duration = Duration::from_secs(30);
    let is_recent = watches.borrow().space_checked.is_some_and(|last| last.elapsed() < INTERVAL);
    if !is_running || is_recent || !Kind::NoSpace.is_enabled() {
        return;
    }
    watches.borrow_mut().space_checked = Some(Instant::now());
    let mut needs: HashMap<String, u64> = HashMap::new();
    for link in links.iter().filter(|link| link.enabled && !link.finished && !link.skipped && !link.save_to.is_empty()) {
        *needs.entry(link.save_to.clone()).or_default() += (link.bytes_total - link.bytes_loaded).max(0) as u64;
    }
    let (watches, notifier) = (watches.clone(), notifier.clone());
    crate::gui::spawn::api_call(
        move || lack_of_space(&needs),
        move |lack| {
            let was_told = std::mem::replace(&mut watches.borrow_mut().lacks_space, lack.is_some());
            if let Some((free, needed)) = lack.filter(|_| !was_told) {
                let [free, needed] = [free, needed].map(|bytes| format_size_jd(bytes as i64));
                let body = tr!("There are {} free, and the downloads need {}", free, needed);
                notifier.send(Kind::NoSpace, &Kind::NoSpace.title(), body.as_ref(), &[Button::Stop]);
            }
        },
    );
}

/// How the extraction of the archive that a link is part of ended, if it did.
fn extraction_result(link: &Value) -> Option<&str> {
    link.pointer("/advancedStatus/ExtractionStatus/id").and_then(Value::as_str)
}

fn is_extracted(link: &Value) -> bool {
    extraction_result(link) == Some("SUCCESSFUL")
}

fn is_not_extracted(link: &Value) -> bool {
    // JDownloader has them as ERROR_CRC, and also ERRROR_FILE_NOT_FOUND.
    extraction_result(link).is_some_and(|id| id.starts_with("ERR"))
}

pub(crate) fn ids_of(links: &[&DownloadRow]) -> Vec<i64> {
    links.iter().filter_map(|link| link.uuid.parse().ok()).collect()
}

/// The folder where all the `links` are.
fn folder_of(links: &[&DownloadRow]) -> Option<std::path::PathBuf> {
    place_of(links).map(|_| links[0].save_to.clone().into())
}

/// The file that `links` are, or the folder that has them all, if it's the same.
fn place_of(links: &[&DownloadRow]) -> Option<std::path::PathBuf> {
    if crate::jd::connection::is_remote() {
        return None;
    }
    let (first, rest) = links.split_first()?;
    let folder = std::path::Path::new(&first.save_to);
    if first.save_to.is_empty() || rest.iter().any(|link| link.save_to != first.save_to) {
        return None;
    }
    Some(if rest.is_empty() { folder.join(&first.name) } else { folder.to_path_buf() })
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

fn is_skipped_by_captcha(link: &Value) -> bool {
    link.pointer("/advancedStatus/SkipReason/id").and_then(Value::as_str) == Some("CAPTCHA")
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

pub(crate) fn package_row_from_json(pkg: &Value, state: RowState) -> PackageRow {
    let uuid = get_num_at(pkg, "uuid").unwrap_or(0);
    let name = get_str_at(pkg, "name");
    let save_to = get_str_at(pkg, "saveTo");
    let child_count = get_num_at(pkg, "childCount").unwrap_or(0);
    let bytes_total = get_num_at(pkg, "bytesTotal").unwrap_or(0);
    let bytes_loaded = get_num_at(pkg, "bytesLoaded").unwrap_or(0);
    let running = get_bool_at(pkg, "running");
    let status = get_str_at(pkg, "status");
    let speed_text = if running {
        // Unknown for a moment when a download starts.
        format!("{}/s", short_size(get_num_at(pkg, "speed").unwrap_or(0)))
    } else {
        String::new()
    };
    let extraction_progress =
        get_num_at(pkg, "extractionCurrent").zip(get_num_at(pkg, "extractionTotal"));
    let progress = progress_of(extraction_progress, bytes_total, bytes_loaded);
    let size_text = loaded_of_total(bytes_loaded, bytes_total, running);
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
        downloading: running && get_bool_at(pkg, "downloading"),
        speed_text,
        eta_text: get_num_at(pkg, "eta").map(time_left).unwrap_or_default(),
        enabled: get_bool_at(pkg, "enabled"),
        finished: get_bool_at(pkg, "finished"),
        running,
        comment: get_str_at(pkg, "comment"),
        hosts: Vec::new(),
        tags: String::new(),
        download_password: Some(String::new()),
        priority: get_str_at(pkg, "priority"),
        parts: Parts::default(),
        finished_file_count: get_num_at(pkg, "finishedFileCount").unwrap_or(0),
        file_count: get_num_at(pkg, "fileCount").unwrap_or(0),
        online_count: get_num_at(pkg, "onlineCount").unwrap_or(0),
        offline_count: get_num_at(pkg, "offlineCount").unwrap_or(0),
        added_text: get_num_at(pkg, "addedDate").map(format_date).unwrap_or_default(),
        added: get_num_at(pkg, "addedDate").unwrap_or(0),
        finished_text: get_num_at(pkg, "finishedDate").map(format_date).unwrap_or_default(),
        extraction_progress,
        has_stop_mark: false,
    }
}

pub(crate) fn row_from_json(link: &Value, state: RowState) -> DownloadRow {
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
    let status = get_str("status");
    let running = get_bool("running");
    let size_text = loaded_of_total(bytes_loaded, bytes_total, running);
    let speed_text = if running {
        // Unknown for a moment when a download starts.
        format!("{}/s", short_size(get_num("speed").unwrap_or(0)))
    } else {
        String::new()
    };
    let eta_text = get_num("eta").map(time_left).unwrap_or_default();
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
        has_stop_mark: false,
        tags: String::new(),
        download_password: get_str("downloadPassword"),
        variant: None,
        uncheckable: false,
    }
}

/// The unit of JDownloader's SizeFormatter for that many bytes, and how many it has.
fn size_unit(bytes: i64) -> (f64, &'static str) {
    match bytes.abs() {
        abs if abs >= 1 << 40 => ((1i64 << 40) as f64, "TiB"),
        abs if abs >= 1 << 30 => ((1i64 << 30) as f64, "GiB"),
        abs if abs >= 1 << 20 => ((1i64 << 20) as f64, "MiB"),
        abs if abs >= 1 << 10 => ((1i64 << 10) as f64, "KiB"),
        _ => (1.0, "B"),
    }
}

/// Formats a byte count as JDownloader's SizeFormatter does, but with the decimal mark
/// of the user's locale.
pub(crate) fn format_size_jd(bytes: i64) -> String {
    let (divisor, unit) = size_unit(bytes);
    let amount = match unit {
        "B" => bytes.to_string(),
        _ => format!("{:.2}", bytes as f64 / divisor).trim_end_matches('0').trim_end_matches('.').to_string(),
    };
    format!("{} {unit}", localized(&amount))
}

/// `number` with the decimal mark of the user's locale.
fn localized(number: &str) -> String {
    static MARK: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let mark = MARK.get_or_init(|| {
        // Has a decimal: "1.5 kB".
        let size = glib::format_size(1500);
        size.chars().skip(1).take_while(|c| !c.is_numeric()).collect()
    });
    number.replace('.', mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_place_up_or_down() {
        let list = [4, 7, 9];
        assert_eq!([4, 7, 9, 5].map(|id| after_step(&list, id, true)), [None, Some(0), Some(4), None]);
        assert_eq!([4, 7, 9, 5].map(|id| after_step(&list, id, false)), [Some(7), Some(9), None, None]);
    }

    #[test]
    fn short_figures() {
        const MIB: i64 = 1 << 20;
        let size = |loaded, total, running| loaded_of_total(loaded, total, running).replace(',', ".");
        assert_eq!(size(1950 * MIB, 3789 * MIB, true), tr!("{} of {}", "1.9", "3.7 GiB").to_string());
        assert_eq!(size(60 * MIB, 420 * MIB, false), tr!("{} of {}", "60", "420 MiB").to_string());
        assert_eq!(size(0, 420 * MIB, true), tr!("{} of {}", "0", "420 MiB").to_string());
        assert_eq!(size(0, 420 * MIB, false), "420 MiB");
        assert_eq!(size(1024, 1024, false), "1 KiB");
        assert_eq!(size(0, 0, false), tr!("{} of {}", "0", "0 B").to_string());
        assert_eq!(time_left(59), tr!("{} s", 59).to_string());
        assert_eq!(time_left(210), tr!("{} min", 3).to_string());
        assert_eq!(time_left(7500), tr!("{} h {} min", 2, 5).to_string());
        assert_eq!(time_left(100_000), tr!("{} d {} h", 1, 3).to_string());
    }

    #[test]
    fn tells_paused_from_stopped() {
        let link = |running, loaded| serde_json::json!({"enabled": true, "running": running, "bytesLoaded": loaded});
        assert_eq!(link_state(&link(true, 5), false), RowState::Active);
        assert_eq!(link_state(&link(true, 5), true), RowState::Paused);
        assert_eq!(link_state(&link(false, 5), true), RowState::Stopped);
        assert_eq!(link_state(&link(false, 0), false), RowState::Waiting);
    }

    #[test]
    fn package_with_finished_links_was_started() {
        use RowState::*;
        let state = |links: &[RowState]| package_state(links.iter().copied());
        assert_eq!(state(&[Finished, Waiting]), Stopped);
        assert_eq!(state(&[Waiting, Disabled]), Waiting);
        assert_eq!(state(&[Finished, Disabled]), Finished);
        assert_eq!(state(&[Stopped, Paused]), Paused);
        assert_eq!(state(&[]), Waiting);
    }
}
