use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::cells::row_progress::{set_row_progress, setup_view, RowState};
use crate::gui::package_tree::{
    align_header, build_name_column, sync_store, sync_store_keep_expanded,
    tree_item, HeaderAlign, NAME_OFFSET, PackageTree,
};
use crate::jd::{GeneralSettings, GraphicalUserInterfaceSettings, JdApi};

#[derive(Clone, Debug)]
pub struct DownloadRow {
    pub uuid: String,
    pub package_uuid: i64,
    pub package_name: String,
    pub name: String,
    pub url: String,
    pub priority: String,
    pub file_type_icon: gio::Icon,
    pub host_icon: gio::Icon,
    pub host_name: String,
    /// True when a real PNG was resolved for this host (false = using fallback icon).
    /// Included in PartialEq so the store rebuilds when a favicon download completes.
    pub has_host_icon: bool,
    pub bytes_total: i64,
    pub bytes_loaded: i64,
    pub size_text: String,
    /// See `progress_of`.
    pub progress: f64,
    pub progress_text: String,
    pub remaining_text: String,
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
            && self.priority == other.priority
            && self.host_name == other.host_name
            && self.has_host_icon == other.has_host_icon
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
    pub remaining_text: String,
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
            && self.extraction_progress == other.extraction_progress
    }
}

pub struct DownloadsPanel {
    /// Header-bar button opening this view's options popover.
    pub view_options: gtk4::Box,
    pub widget: gtk4::Box,
    /// Top-level store of packages. Each package's children live in their
    /// own store, held in `child_stores`, lazily attached by the
    /// `TreeListModel`'s create function.
    pub store: gio::ListStore,
    pub child_stores: Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    pub selection: gtk4::MultiSelection,
    pub view: gtk4::ColumnView,
    pub overview: Rc<crate::gui::overview_panel::OverviewPanel>,
    /// Shared with `start_refresh`, which consults it to avoid ever
    /// splicing an *expanded* package's own row back into `store` (that
    /// would discard its `TreeListRow`'s expanded state — see
    /// `sync_store_keep_expanded`).
    expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
    /// One [`PackageLiveRefresh`] registry per column that shows package
    /// data, collected while building `view`'s columns. `start_refresh`
    /// fans a mutated-in-place package out through all of them so an
    /// expanded package's row keeps repainting on every tick.
    package_live: Vec<PackageLiveRefresh>,
    /// Whether JDownloader's global download speed cap is on — read by the
    /// Speed column to color its text red, mirroring `SpeedColumn`. Updated
    /// by `start_refresh`'s poll.
    speed_limited: Rc<Cell<bool>>,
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

/// `GraphicalUserInterfaceSettings` config keys backing this panel's "visible
/// fields" checkboxes (the priority dropdown has no key of its own: it's
/// shown/hidden together with the comment field, as JDownloader itself does).
const CFG_PACKAGE_NAME_VISIBLE: &str = "DownloadsPropertiesPanelPackagenameVisible";
const CFG_FILE_NAME_VISIBLE: &str = "DownloadsPropertiesPanelFilenameVisible";
const CFG_SAVE_TO_VISIBLE: &str = "DownloadsPropertiesPanelSaveToVisible";
const CFG_SOURCE_VISIBLE: &str = "DownloadsPropertiesPanelDownloadFromVisible";
const CFG_COMMENT_VISIBLE: &str = "DownloadsPropertiesPanelCommentVisible";

/// Maps a properties-panel field key to its JDownloader config key.
fn field_cfg_key(field: &str) -> Option<&'static str> {
    use crate::gui::properties_panel::*;
    match field {
        FIELD_PACKAGE_NAME => Some(CFG_PACKAGE_NAME_VISIBLE),
        FIELD_FILE_NAME => Some(CFG_FILE_NAME_VISIBLE),
        FIELD_SAVE_TO => Some(CFG_SAVE_TO_VISIBLE),
        FIELD_SOURCE => Some(CFG_SOURCE_VISIBLE),
        FIELD_COMMENT => Some(CFG_COMMENT_VISIBLE),
        _ => None,
    }
}

fn properties_actions(
    api: Arc<JdApi>,
    gui_settings: GraphicalUserInterfaceSettings,
) -> crate::gui::properties_panel::PropertiesActions {
    crate::gui::properties_panel::PropertiesActions {
        rename_link: Box::new({
            let api = api.clone();
            move |id, name| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.rename_download_link(id, &name);
                });
            }
        }),
        rename_package: Box::new({
            let api = api.clone();
            move |id, name| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.rename_download_package(id, &name);
                });
            }
        }),
        set_comment: Box::new({
            let api = api.clone();
            move |link_id, comment| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_download_comment(&[link_id], &[], false, &comment);
                });
            }
        }),
        set_priority: Box::new({
            let api = api.clone();
            move |link_id, priority| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_download_priority(&[link_id], &[], &priority);
                });
            }
        }),
        set_download_directory: Box::new({
            let api = api.clone();
            move |package_id, dir| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_download_directory(&dir, &[package_id]);
                });
            }
        }),
        set_field_visible: Box::new(move |field, visible| {
            let Some(cfg_key) = field_cfg_key(field) else {
                return;
            };
            let gui_settings = gui_settings.clone();
            crate::gui::spawn::api_fire(move || {
                let _ = gui_settings.set_flag(cfg_key, visible);
            });
        }),
    }
}

/// This panel's package row type, bound to [`crate::gui::package_tree::PackageLiveRefresh`].
type PackageLiveRefresh = crate::gui::package_tree::PackageLiveRefresh<PackageRow>;

/// How far a row's download or extraction is: 0.0-1.0, and the size left to
/// download (empty when done or unknown). While extracting, the progress is
/// the extraction's, so there's no download left to show next to it.
fn progress_of(
    extraction: Option<(i64, i64)>,
    bytes_total: i64,
    bytes_loaded: i64,
) -> (f64, String) {
    let ratio = |current: i64, total: i64| {
        if total > 0 {
            (current as f64 / total as f64).clamp(0.0, 1.0)
        } else {
            // Also "finished" links of 0 bytes, which is how JDownloader
            // reports files that failed before their size was known.
            0.0
        }
    };
    match extraction {
        Some((current, total)) => (ratio(current, total), String::new()),
        None => {
            let left = bytes_total - bytes_loaded;
            let left = if left > 0 { format_size_jd(left) } else { String::new() };
            (ratio(bytes_loaded, bytes_total), left)
        }
    }
}

fn percent_text(fraction: f64) -> String {
    format!("{:.1}%", fraction * 100.0)
}

/// `paused` is whether JDownloader as a whole is paused, which keeps its
/// links running at a crawl.
fn link_state(link: &Value, paused: bool) -> RowState {
    let extraction_failed = link
        .pointer("/advancedStatus/ExtractionStatus/id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.starts_with("ERROR"));
    if is_failed_link(link) || extraction_failed {
        RowState::Failed
    } else if get_bool_at(link, "running") {
        if paused { RowState::Paused } else { RowState::Active }
    } else if get_bool_at(link, "finished") {
        RowState::Finished
    } else {
        RowState::Paused
    }
}

/// A package's state from its links': any failure shows, then any activity.
fn package_state(links: impl Iterator<Item = RowState>) -> RowState {
    let rank = |state: &RowState| match state {
        RowState::Failed => 3,
        RowState::Active => 2,
        RowState::Paused => 1,
        RowState::Finished => 0,
    };
    links.max_by_key(rank).unwrap_or(RowState::Paused)
}

impl DownloadsPanel {
    pub fn build(
        api: Arc<JdApi>,
        gui_settings: GraphicalUserInterfaceSettings,
    ) -> Self {
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        page.set_vexpand(true);
        page.set_hexpand(true);

        let PackageTree {
            store,
            child_stores,
            expanded_state,
            selection,
            ..
        } = PackageTree::build::<PackageRow>("downloads", |p| p.uuid);

        let view = gtk4::ColumnView::new(Some(selection.clone()));
        view.set_vexpand(true);
        view.set_hexpand(true);
        setup_view(&view);
        view.set_show_column_separators(false);

        // Text column showing `pkg_accessor(&PackageRow)` for package rows
        // (depth 0) and `link_accessor(&DownloadRow)` for link rows (depth 1).
        let dual_text_col = |pkg_accessor: fn(&PackageRow) -> &str,
                             link_accessor: fn(&DownloadRow) -> &str,
                             xalign: f32,
                             min_width: i32,
                             title: &str,
                             resizable: bool,
                             expand: bool,
                             ellipsize: bool|
         -> (gtk4::ColumnViewColumn, PackageLiveRefresh) {
            let live: PackageLiveRefresh = Rc::default();
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let label = gtk4::Label::new(None);
                label.set_halign(if xalign == 1.0 {
                    gtk4::Align::End
                } else {
                    gtk4::Align::Start
                });
                label.set_xalign(xalign);
                if ellipsize {
                    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    label.set_has_tooltip(true);
                }
                list_item.set_child(Some(&label));
            });
            factory.connect_bind({
                let live = live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    let Some((tree_row, obj)) = tree_item(list_item) else {
                        return;
                    };
                    let Some(label) = list_item.child().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    if tree_row.depth() == 0 {
                        let pkg = obj.borrow::<PackageRow>();
                        label.set_text(pkg_accessor(&pkg));
                        if ellipsize {
                            label.set_tooltip_text(Some(pkg_accessor(&pkg)));
                        }
                        let uuid = pkg.uuid;
                        let label = label.clone();
                        live.borrow_mut().insert(
                            uuid,
                            list_item,
                            move |pkg: &PackageRow| {
                                let text = pkg_accessor(pkg);
                                label.set_text(text);
                                if ellipsize {
                                    label.set_tooltip_text(Some(text));
                                }
                            },
                        );
                    } else {
                        let row = obj.borrow::<DownloadRow>();
                        let text = link_accessor(&row);
                        label.set_text(text);
                        if ellipsize {
                            label.set_tooltip_text(Some(text));
                        }
                    }
                }
            });
            factory.connect_unbind({
                let live = live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    if let Some((_, obj)) = tree_item(list_item) {
                        // Not `tree_row.depth() == 0`: a row's depth can no
                        // longer be trusted once it's being torn down (e.g.
                        // as part of removing rows), so the underlying
                        // `BoxedAnyObject`'s actual type is checked directly
                        // instead — `borrow` would panic on a mismatch.
                        if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                            live.borrow_mut().remove(pkg.uuid, list_item);
                        }
                    }
                }
            });
            let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
            col.set_fixed_width(min_width);
            col.set_resizable(resizable);
            col.set_expand(expand);
            (col, live)
        };
        let mut package_live: Vec<PackageLiveRefresh> = Vec::new();
        // Set by `start_refresh`'s poll; only the speed figure reads it.
        let speed_limited: Rc<Cell<bool>> = Rc::new(Cell::new(false));

        // Columns the "choose visible columns" header menu can toggle (the
        // Name column itself always stays visible, matching JDownloader).
        let mut togglable_columns: Vec<(&'static str, String, gtk4::ColumnViewColumn)> = Vec::new();

        // Name: TreeExpander (package/link indentation + expand triangle) +
        // file/package icon + label.
        {
            let col = build_name_column::<PackageRow, DownloadRow>(
                tr!("Name").as_ref(),
                200,
                "downloads",
                expanded_state.clone(),
                |p| p.uuid,
                |p| &p.name,
                (|r| &r.file_type_icon, |r| &r.name),
            );
            // Every row is its own progress bar. This hangs from the name
            // column because it's the only one that can't be hidden.
            let row_live: PackageLiveRefresh = Rc::default();
            if let Some(factory) = col.factory().and_downcast::<gtk4::SignalListItemFactory>() {
                factory.connect_bind({
                    let row_live = row_live.clone();
                    move |_, list_item| {
                        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                        let Some((tree_row, obj)) = tree_item(list_item) else {
                            return;
                        };
                        if tree_row.depth() != 0 {
                            let row = obj.borrow::<DownloadRow>();
                            set_row_progress(list_item, row.progress, row.state);
                            return;
                        }
                        let pkg = obj.borrow::<PackageRow>();
                        set_row_progress(list_item, pkg.progress, pkg.state);
                        let item = list_item.clone();
                        row_live.borrow_mut().insert(
                            pkg.uuid,
                            list_item,
                            move |pkg: &PackageRow| set_row_progress(&item, pkg.progress, pkg.state),
                        );
                    }
                });
                factory.connect_unbind({
                    let row_live = row_live.clone();
                    move |_, list_item| {
                        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                        if let Some((_, obj)) = tree_item(list_item) {
                            // See `dual_text_col`'s `connect_unbind` for why
                            // this checks the object's actual type instead
                            // of `tree_row.depth()`.
                            if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                                row_live.borrow_mut().remove(pkg.uuid, list_item);
                            }
                        }
                    }
                });
            }
            package_live.push(row_live);
            view.append_column(&col);
            align_header(&view, &col, HeaderAlign::Start(NAME_OFFSET));
        }

        let (size_col, size_live) = dual_text_col(
            |p| &p.size_text,
            |r| &r.size_text,
            1.0,
            115,
            tr!("Size").as_ref(),
            false,
            false,
            false,
        );
        togglable_columns.push(("size", tr!("Size").to_string(), size_col.clone()));
        view.append_column(&size_col);
        align_header(&view, &size_col, HeaderAlign::End);
        package_live.push(size_live);

        let (progress_col, progress_live) = dual_text_col(
            |p| &p.progress_text,
            |r| &r.progress_text,
            1.0,
            80,
            tr!("Progress").as_ref(),
            false,
            false,
            false,
        );
        if let Some(factory) = progress_col.factory().and_downcast::<gtk4::SignalListItemFactory>() {
            factory.connect_setup(|_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                if let Some(label) = list_item.child() {
                    label.add_css_class("progress-percent");
                }
            });
        }
        togglable_columns.push(("progress", tr!("Progress").to_string(), progress_col.clone()));
        view.append_column(&progress_col);
        align_header(&view, &progress_col, HeaderAlign::End);
        package_live.push(progress_live);

        let (remaining_col, remaining_live) = dual_text_col(
            |p| &p.remaining_text,
            |r| &r.remaining_text,
            1.0,
            94,
            tr!("Remaining").as_ref(),
            false,
            false,
            false,
        );
        togglable_columns.push(("remaining", tr!("Remaining").to_string(), remaining_col.clone()));
        view.append_column(&remaining_col);
        align_header(&view, &remaining_col, HeaderAlign::End);
        package_live.push(remaining_live);

        let (eta_col, eta_live) = dual_text_col(
            |p| &p.eta_text,
            |r| &r.eta_text,
            1.0,
            118,
            tr!("ETA").as_ref(),
            false,
            false,
            false,
        );
        togglable_columns.push(("eta", tr!("ETA").to_string(), eta_col.clone()));
        view.append_column(&eta_col);
        align_header(&view, &eta_col, HeaderAlign::End);
        package_live.push(eta_live);

        // Hoster and connection: the hoster's favicon plus the connection
        // icons. Link-only (JDownloader also keeps both blank on package
        // rows). The connection part mirrors `ConnectionColumn.configureRendererComponent`: the
        // cell is blank by default (`resetRenderer`), and each icon is a
        // narrow, specific condition rather than a general link-state
        // summary — notably there's *no* icon for finished or disabled;
        // those show nothing here (a finished link's checkmark lives in the
        // Status column instead, via `FinalLinkState`'s own icon).
        {
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                row_box.set_halign(gtk4::Align::Start);
                let host = gtk4::Image::new();
                host.set_pixel_size(16);
                row_box.append(&host);
                let icons: [&'static str; 2] = [
                    crate::gui::icon_key::ICON_SKIPPED,
                    crate::gui::icon_key::ICON_MEDIA_PLAYBACK_START,
                ];
                for icon in icons {
                    let img = gtk4::Image::from_gicon(&crate::gui::jd_icon::resolve(icon));
                    img.set_pixel_size(14);
                    img.set_visible(false);
                    row_box.append(&img);
                }
                list_item.set_child(Some(&row_box));
            });
            factory.connect_bind(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let Some((tree_row, obj)) = tree_item(list_item) else {
                    return;
                };
                let Some(row_box) = list_item.child().and_downcast::<gtk4::Box>() else {
                    return;
                };
                let is_link = tree_row.depth() != 0;
                row_box.set_visible(is_link);
                if !is_link {
                    return;
                }
                let row = obj.borrow::<DownloadRow>();
                let Some(host) = row_box.first_child().and_downcast::<gtk4::Image>() else {
                    return;
                };
                host.set_from_gicon(&row.host_icon);
                host.set_tooltip_text(Some(&row.host_name));
                let mut icon = host.next_sibling();
                for visible in [row.skipped, row.running && !row.finished] {
                    if let Some(current) = icon {
                        current.set_visible(visible);
                        icon = current.next_sibling();
                    }
                }
            });
            let col = gtk4::ColumnViewColumn::new(Some(tr!("Hoster").as_ref()), Some(factory));
            col.set_fixed_width(75);
            col.set_resizable(false);
            togglable_columns.push(("hoster", tr!("Hoster").to_string(), col.clone()));
            view.append_column(&col);
        }

        // Status: icon + text. `status`/`statusIconKey` as returned by the API
        // are already the exact label/icon JDownloader's own column would
        // show, for both links and packages. While downloading, the current
        // speed takes the place of the text.
        {
            let status_live: PackageLiveRefresh = Rc::default();
            // The speed turns red whenever a global speed limit is on,
            // regardless of any row's actual speed, as in JDownloader's own
            // `SpeedColumn`.
            let speed_limited = speed_limited.clone();
            let update = move |(icon, label): &(gtk4::Image, gtk4::Label),
                               status: &str,
                               status_icon: &gio::Icon,
                               speed: Option<&str>| {
                fn set_class(widget: &impl IsA<gtk4::Widget>, class: &str, on: bool) {
                    if on {
                        widget.add_css_class(class);
                    } else {
                        widget.remove_css_class(class);
                    }
                }
                match speed {
                    Some(_) => icon.set_from_gicon(&crate::gui::jd_icon::resolve(
                        crate::gui::icon_key::ICON_DOWNLOAD,
                    )),
                    None => icon.set_from_gicon(status_icon),
                }
                icon.set_visible(speed.is_some() || !status.is_empty());
                set_class(icon, "accent", speed.is_some());
                label.set_text(speed.unwrap_or(status));
                label.set_tooltip_text(Some(status));
                set_class(label, "numeric", speed.is_some());
                set_class(label, "error", speed.is_some() && speed_limited.get());
            };
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                let icon = gtk4::Image::new();
                icon.set_pixel_size(14);
                icon.set_valign(gtk4::Align::Center);
                let label = gtk4::Label::new(None);
                label.set_xalign(0.0);
                label.set_hexpand(true);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                label.set_has_tooltip(true);
                hbox.append(&icon);
                hbox.append(&label);
                list_item.set_child(Some(&hbox));
            });
            factory.connect_bind({
                let status_live = status_live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    let Some((tree_row, obj)) = tree_item(list_item) else {
                        return;
                    };
                    let Some(hbox) = list_item.child().and_downcast::<gtk4::Box>() else {
                        return;
                    };
                    let Some(icon) = hbox.first_child().and_downcast::<gtk4::Image>() else {
                        return;
                    };
                    let Some(label) = icon.next_sibling().and_downcast::<gtk4::Label>() else {
                        return;
                    };
                    let widgets = (icon, label);
                    if tree_row.depth() == 0 {
                        let pkg = obj.borrow::<PackageRow>();
                        update(&widgets, &pkg.status, &pkg.status_icon, pkg.shown_speed());
                        let update = update.clone();
                        status_live.borrow_mut().insert(
                            pkg.uuid,
                            list_item,
                            move |pkg: &PackageRow| {
                                update(&widgets, &pkg.status, &pkg.status_icon, pkg.shown_speed())
                            },
                        );
                    } else {
                        let row = obj.borrow::<DownloadRow>();
                        update(&widgets, &row.status, &row.status_icon, row.shown_speed());
                    }
                }
            });
            factory.connect_unbind({
                let status_live = status_live.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                    if let Some((_, obj)) = tree_item(list_item) {
                        // See `dual_text_col`'s `connect_unbind` for why this
                        // checks the object's actual type instead of
                        // `tree_row.depth()`.
                        if let Ok(pkg) = obj.try_borrow::<PackageRow>() {
                            status_live.borrow_mut().remove(pkg.uuid, list_item);
                        }
                    }
                }
            });
            let col = gtk4::ColumnViewColumn::new(Some(tr!("Status").as_ref()), Some(factory));
            col.set_fixed_width(235);
            col.set_resizable(false);
            togglable_columns.push(("status", tr!("Status").to_string(), col.clone()));
            view.append_column(&col);
            package_live.push(status_live);
        }

        let (save_to_col, save_to_live) = dual_text_col(
            |p| &p.save_to,
            |r| &r.save_to,
            0.0,
            220,
            tr!("Save To").as_ref(),
            false,
            true,
            true,
        );
        togglable_columns.push(("save_to", tr!("Save To").to_string(), save_to_col.clone()));
        view.append_column(&save_to_col);
        package_live.push(save_to_live);

        let (comment_col, comment_live) = dual_text_col(
            |p| &p.comment,
            |r| &r.comment,
            0.0,
            220,
            tr!("Comment").as_ref(),
            false,
            false,
            true,
        );
        togglable_columns.push(("comment", tr!("Comment").to_string(), comment_col.clone()));
        view.append_column(&comment_col);
        package_live.push(comment_live);

        let table_scroll = gtk4::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .build();

        // "Choose visible columns" button, overlaid at the top-right corner
        // of the table (GTK's `ColumnViewColumn::header-menu` turned out to
        // show no visible affordance in this GTK version, so a real button
        // is used instead, styled like the properties panel's own "visible
        // fields" button). Visibility is persisted in gDownloader's own
        // config: JDownloader keeps this as internal Swing table-model
        // state with no RemoteAPI exposure.
        let columns_btn = gtk4::MenuButton::new();
        columns_btn.set_icon_name("view-more-symbolic");
        columns_btn.set_has_frame(false);
        columns_btn.set_tooltip_text(Some(tr!("Choose visible columns").as_ref()));
        columns_btn.set_halign(gtk4::Align::End);
        columns_btn.set_valign(gtk4::Align::Start);
        // Level with the titles, which are in a taller header here.
        columns_btn.set_margin_top(4);
        columns_btn.add_css_class("columns-button");
        {
            let saved = crate::config::get_bool_map("downloads_columns");
            let columns_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            for (key, title, col) in &togglable_columns {
                // Hidden unless asked for: with them the rows would be
                // wider than the window, and since each row is a progress
                // bar, its fill would look further along than it is.
                let default = !matches!(*key, "save_to" | "comment");
                let visible = saved.get(*key).copied().unwrap_or(default);
                col.set_visible(visible);
                let check = gtk4::CheckButton::with_label(title);
                check.set_active(visible);
                check.connect_toggled({
                    let col = col.clone();
                    let key = key.to_string();
                    move |c| {
                        col.set_visible(c.is_active());
                        crate::config::set_bool_entry("downloads_columns", &key, c.is_active());
                    }
                });
                columns_box.append(&check);
            }
            let popover = gtk4::Popover::new();
            popover.set_child(Some(&columns_box));
            columns_btn.set_popover(Some(&popover));
        }

        let table_overlay = gtk4::Overlay::new();
        table_overlay.set_child(Some(&table_scroll));
        table_overlay.add_overlay(&columns_btn);
        table_overlay.set_vexpand(true);
        table_overlay.set_hexpand(true);

        page.append(&crate::gui::package_tree::with_empty_state(
            &table_overlay,
            &store,
            crate::gui::icon_key::ICON_DOWNLOAD,
            tr!("No Downloads").as_ref(),
        ));

        // Properties panel: shown for the selected download, hidden otherwise.
        let properties = Rc::new(crate::gui::properties_panel::PropertiesPanel::build(
            properties_actions(api.clone(), gui_settings.clone()),
        ));
        page.append(&properties.widget);
        crate::gui::properties_panel::restore_field_visibility(properties.clone(), {
            let gui_settings = gui_settings.clone();
            move || gui_settings.is_ready()
        }, {
            let gui_settings = gui_settings.clone();
            move || {
            vec![
                (
                    crate::gui::properties_panel::FIELD_PACKAGE_NAME,
                    gui_settings.get_flag(CFG_PACKAGE_NAME_VISIBLE, true).unwrap_or(true),
                ),
                (
                    crate::gui::properties_panel::FIELD_FILE_NAME,
                    gui_settings.get_flag(CFG_FILE_NAME_VISIBLE, true).unwrap_or(true),
                ),
                (
                    crate::gui::properties_panel::FIELD_SAVE_TO,
                    gui_settings.get_flag(CFG_SAVE_TO_VISIBLE, true).unwrap_or(true),
                ),
                (
                    crate::gui::properties_panel::FIELD_SOURCE,
                    gui_settings.get_flag(CFG_SOURCE_VISIBLE, false).unwrap_or(false),
                ),
                (
                    crate::gui::properties_panel::FIELD_COMMENT,
                    gui_settings.get_flag(CFG_COMMENT_VISIBLE, true).unwrap_or(true),
                ),
            ]
            }
        });
        // Removing the selected rows doesn't emit `selection-changed`. Checked
        // from idle so a refresh gets to restore the selection first.
        selection.connect_items_changed({
            let properties = properties.clone();
            move |selection, _, removed, _| {
                if removed == 0 {
                    return;
                }
                let selection = selection.clone();
                let properties = properties.clone();
                glib::idle_add_local_once(move || {
                    if selection.selection().is_empty() {
                        properties.update(None);
                    }
                });
            }
        });
        // Properties panel only supports link-level detail for now: package
        // selections hide it, matching "no data to show" rather than guessing.
        selection.connect_selection_changed({
            let selection = selection.clone();
            let properties = properties.clone();
            move |_, _, _| {
                let bitset = selection.selection();
                if bitset.size() == 0 {
                    properties.update(None);
                    return;
                }
                let pos = bitset.nth(0);
                let Some(tree_row) = selection.item(pos).and_downcast::<gtk4::TreeListRow>()
                else {
                    properties.update(None);
                    return;
                };
                if tree_row.depth() == 0 {
                    properties.update(None);
                    return;
                }
                let Some(obj) = tree_row
                    .item()
                    .and_then(|i| i.downcast::<glib::BoxedAnyObject>().ok())
                else {
                    properties.update(None);
                    return;
                };
                let row = obj.borrow::<DownloadRow>();
                properties.update(Some(crate::gui::properties_panel::PropertiesData {
                    link_id: row.uuid.parse().unwrap_or(0),
                    package_id: row.package_uuid,
                    file_name: row.name.clone(),
                    file_icon: row.file_type_icon.clone(),
                    package_name: row.package_name.clone(),
                    save_to: row.save_to.clone(),
                    url: row.url.clone(),
                    comment: row.comment.clone(),
                    priority: row.priority.clone(),
                }));
            }
        });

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
        let settings_popover_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let (properties_row, properties_check) =
            crate::gui::menus::check_row(tr!("Package or Link Properties").as_ref());
        settings_popover_box.append(&properties_row);
        let (overview_row, overview_check) =
            crate::gui::menus::check_row(tr!("Overview Panel visible").as_ref());
        settings_popover_box.append(&overview_row);

        // Properties/Overview panel visibility: not shown anywhere else, so
        // a plain one-time load is enough.
        let loading_settings = Rc::new(Cell::new(true));
        crate::gui::spawn::api_call(
            {
                let gui_settings = gui_settings.clone();
                move || {
                    (
                        gui_settings.get_flag("DownloadsTabPropertiesPanelVisible", true).unwrap_or(true),
                        gui_settings.get_flag("DownloadTabOverviewVisible", true).unwrap_or(true),
                    )
                }
            },
            {
                let loading_settings = loading_settings.clone();
                let properties_check = properties_check.clone();
                let overview_check = overview_check.clone();
                let properties = properties.clone();
                let overview = overview.clone();
                move |(props_visible, overview_visible)| {
                    properties_check.set_active(props_visible);
                    overview_check.set_active(overview_visible);
                    properties.widget.set_visible(props_visible);
                    overview.widget.set_visible(overview_visible);
                    loading_settings.set(false);
                }
            },
        );
        properties_check.connect_toggled({
            let gui_settings = gui_settings.clone();
            let loading_settings = loading_settings.clone();
            let properties = properties.clone();
            move |btn| {
                let value = btn.is_active();
                properties.widget.set_visible(value);
                if loading_settings.get() {
                    return;
                }
                let gui_settings = gui_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = gui_settings.set_flag("DownloadsTabPropertiesPanelVisible", value);
                });
            }
        });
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
            view_options: settings_popover_box,
            store,
            child_stores,
            selection,
            view,
            overview,
            expanded_state,
            package_live,
            speed_limited,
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
        let expanded_state = self.expanded_state.clone();
        let package_live = self.package_live.clone();
        let speed_limited = self.speed_limited.clone();
        let last_packages: Rc<RefCell<Vec<PackageRow>>> = Rc::new(RefCell::new(Vec::new()));
        let last_links_by_package: Rc<RefCell<HashMap<i64, Vec<DownloadRow>>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let had_running = Rc::new(Cell::new(false));
        let fetching: Arc<Mutex<std::collections::HashSet<String>>> =
            Arc::new(Mutex::new(std::collections::HashSet::new()));
        let icon_fetching: Arc<Mutex<std::collections::HashSet<String>>> =
            Arc::new(Mutex::new(std::collections::HashSet::new()));

        glib::source::timeout_add_local(Duration::from_secs(2), move || {
            let api = api.clone();
            let view = view.clone();
            let store = store.clone();
            let child_stores = child_stores.clone();
            let selection = selection.clone();
            let overview = overview.clone();
            let expanded_state = expanded_state.clone();
            let package_live = package_live.clone();
            let speed_limited = speed_limited.clone();
            let last_packages = last_packages.clone();
            let last_links_by_package = last_links_by_package.clone();
            let had_running = had_running.clone();
            let fetching = fetching.clone();
            let icon_fetching = icon_fetching.clone();
            let window = window.clone();
            let app = app.clone();
            let toast_overlay = toast_overlay.clone();

            let (tx, rx) = async_channel::bounded::<(Vec<Value>, Vec<Value>, bool, bool)>(1);
            let api_fetch = api.clone();
            std::thread::spawn(move || {
                if let Ok((packages, links)) = api_fetch.query_downloads() {
                    let limit_enabled = GeneralSettings::new(api_fetch.clone())
                        .get_download_speed_limit_enabled()
                        .unwrap_or(false);
                    let paused = api_fetch.get_toolbar_status().is_ok_and(|status| status.pause);
                    let _ = tx.try_send((packages, links, limit_enabled, paused));
                }
            });

            glib::MainContext::default().spawn_local(async move {
                if let Ok((packages_json, links_json, limit_enabled, paused)) = rx.recv().await {
                    speed_limited.set(limit_enabled);
                    update_overview_values(&overview, packages_json.len(), &links_json);
                    let new_links: Vec<DownloadRow> = links_json
                        .iter()
                        .map(|link| row_from_json(link, link_state(link, paused)))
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

                    // Trigger favicon downloads for hosts not yet cached.
                    for row in &new_links {
                        let host = &row.host_name;
                        if !host.is_empty()
                            && crate::gui::jd_icon::resolve_path(host).is_none()
                            && crate::gui::favicon::cached(host).is_none()
                            && !fetching.lock().unwrap().contains(host)
                        {
                            fetching.lock().unwrap().insert(host.clone());
                            let host = host.clone();
                            let api = api.clone();
                            let fetching = fetching.clone();
                            std::thread::spawn(move || {
                                if let Err(e) = crate::gui::favicon::resolve(&api, &host) {
                                    log::warn!("favicon for {}: {}", host, e);
                                }
                                fetching.lock().unwrap().remove(&host);
                            });
                        }
                    }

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
                    let any_running = new_links.iter().any(|r| r.running);
                    let any_finished = new_links.iter().any(|r| r.finished);
                    if had_running.get() && !any_running && any_finished {
                        let count = new_links.iter().filter(|r| r.finished).count();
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
                    had_running.set(any_running);

                    // Capture the current selection (by identity) before
                    // touching any store, since positions inside a child
                    // store aren't the same coordinate space as the
                    // flattened tree the selection model exposes.
                    let (selected_packages, selected_links): (
                        std::collections::HashSet<i64>,
                        std::collections::HashSet<String>,
                    ) = {
                        let mut packages = std::collections::HashSet::new();
                        let mut links = std::collections::HashSet::new();
                        let bitset = selection.selection();
                        for i in 0..bitset.size() {
                            let pos = bitset.nth(i as u32);
                            let Some(tree_row) =
                                selection.item(pos).and_downcast::<gtk4::TreeListRow>()
                            else {
                                continue;
                            };
                            let Some(obj) = tree_row
                                .item()
                                .and_then(|i| i.downcast::<glib::BoxedAnyObject>().ok())
                            else {
                                continue;
                            };
                            if tree_row.depth() == 0 {
                                packages.insert(obj.borrow::<PackageRow>().uuid);
                            } else {
                                links.insert(obj.borrow::<DownloadRow>().uuid.clone());
                            }
                        }
                        (packages, links)
                    };

                    let mut links_by_package: HashMap<i64, Vec<DownloadRow>> = HashMap::new();
                    for row in new_links {
                        links_by_package.entry(row.package_uuid).or_default().push(row);
                    }

                    // sync_store/sync_store_keep_expanded rebuild rows via
                    // remove_all()+re-append when the list changes, which
                    // tears down the GtkListItem holding keyboard focus (if
                    // the user had clicked a row). GTK doesn't reassign focus
                    // on its own, so without this the Delete shortcut wired
                    // on `view` silently stops receiving events a few
                    // seconds after the row is touched.
                    let had_focus = view
                        .root()
                        .and_then(|r| r.focus())
                        .is_some_and(|f| f == view.clone().upcast::<gtk4::Widget>() || f.is_ancestor(&view));

                    sync_store_keep_expanded(
                        &store,
                        &mut last_packages.borrow_mut(),
                        new_packages,
                        |p| p.uuid,
                        |old, new| {
                            expanded_state.borrow().get(&new.uuid).copied().unwrap_or(false)
                                // A package finishing/restarting is worth a
                                // real rebind even while expanded — see
                                // `sync_store_keep_expanded`'s doc comment.
                                && old.running == new.running
                                && old.finished == new.finished
                        },
                        |p| {
                            for live in &package_live {
                                live.borrow().update(p.uuid, p);
                            }
                        },
                    );

                    // Drop child stores/history for packages that no longer exist.
                    let current_uuids: std::collections::HashSet<i64> =
                        links_by_package.keys().copied().collect();
                    child_stores
                        .borrow_mut()
                        .retain(|uuid, _| current_uuids.contains(uuid));
                    last_links_by_package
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
                        let mut last = last_links_by_package
                            .borrow_mut()
                            .remove(&package_uuid)
                            .unwrap_or_default();
                        sync_store(&child_store, &mut last, links, |l| l.uuid.clone());
                        last_links_by_package.borrow_mut().insert(package_uuid, last);
                    }

                    // Restore the previous selection by identity.
                    if !selected_packages.is_empty() || !selected_links.is_empty() {
                        for pos in 0..selection.n_items() {
                            let Some(tree_row) =
                                selection.item(pos).and_downcast::<gtk4::TreeListRow>()
                            else {
                                continue;
                            };
                            let Some(obj) = tree_row
                                .item()
                                .and_then(|i| i.downcast::<glib::BoxedAnyObject>().ok())
                            else {
                                continue;
                            };
                            let matches = if tree_row.depth() == 0 {
                                selected_packages.contains(&obj.borrow::<PackageRow>().uuid)
                            } else {
                                selected_links.contains(&obj.borrow::<DownloadRow>().uuid)
                            };
                            if matches {
                                selection.select_item(pos, false);
                            }
                        }
                    }

                    if had_focus {
                        view.grab_focus();
                    }
                }
            });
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
/// inside it.
fn selected_rows(
    selection: &gtk4::MultiSelection,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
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
                for cpos in 0..store.n_items() {
                    if let Some(child) = store.item(cpos).and_downcast::<glib::BoxedAnyObject>() {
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

/// Selects and focuses the flattened-tree row at `pos` (clamped to the last
/// row once items have been removed), so after deleting a selection the row
/// that slid up to fill its place ends up selected and focused — mirroring
/// how most file managers handle "delete the selected item(s)".
pub fn select_and_focus_row(view: &gtk4::ColumnView, selection: &gtk4::MultiSelection, pos: u32) {
    let n = selection.n_items();
    if n == 0 {
        return;
    }
    let target = pos.min(n - 1);
    selection.select_item(target, true);
    // `ListScrollFlags::FOCUS` targets the row widget directly, but that
    // widget may not be realized/mapped yet right after the model changes,
    // in which case the focus request is silently dropped — the row still
    // *looks* selected, but keyboard events (e.g. a second Delete) no
    // longer reach it. Scroll the row into view, then grab focus on the
    // already-mapped `view` itself, which GTK forwards to the selected row;
    // this is the same reliable pattern used to restore focus after the
    // periodic refresh.
    view.scroll_to(target, None, gtk4::ListScrollFlags::SELECT, None);
    view.grab_focus();
}

/// `DeleteFileOptions` enum names, as used by JDownloader's `/downloadsV2/cleanup`.
const MODE_REMOVE_LINKS_ONLY: &str = "REMOVE_LINKS_ONLY";
const MODE_RECYCLE_FILES: &str = "REMOVE_LINKS_AND_RECYCLE_FILES";
const MODE_DELETE_FILES: &str = "REMOVE_LINKS_AND_DELETE_FILES";

/// Config key for the "Don't show this again" checkbox on this dialog
/// (mirrors JDownloader's per-dialog dont-show-again registry).
const SKIP_CONFIRM_KEY: &str = "skip_confirm_downloads_remove";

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
    on_confirm: impl FnOnce(&'static str) + 'static,
) {
    let mut body = format!(
        "{} — {}",
        tr!("Delete selected link" | "Delete selected links" % link_count),
        tr!("{n} link remaining" | "{n} links remaining" % links_left),
    );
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
        SKIP_CONFIRM_KEY,
        tr!("Delete Selected Downloads?").as_ref(),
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
) {
    let rows = selected_rows(selection, child_stores);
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

    // Lowest flattened-tree position among the rows about to be removed:
    // once they're gone, the row that slides up into this position is the
    // one immediately below the deleted selection.
    let focus_pos = selection.selection().minimum();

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
        move |mode| {
            let ids: Vec<i64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
            crate::gui::spawn::api_call(
                move || {
                    let _ = api.cleanup_downloads(&ids, mode);
                },
                move |_| {
                    remove_rows_by_uuid(&child_stores, &uuids);
                    prune_empty_packages(&store, &child_stores);
                    select_and_focus_row(&view, &selection, focus_pos);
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
    let (progress, remaining_text) = progress_of(extraction_progress, bytes_total, bytes_loaded);
    let mut size_text = format_size_jd(bytes_total);
    if child_count > 1 {
        size_text = format!("[{child_count}] {size_text}");
    }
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
        remaining_text,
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
        extraction_progress,
    }
}

fn row_from_json(link: &Value, state: RowState) -> DownloadRow {
    let get_str = |key: &str| get_str_at(link, key);
    let get_num = |key: &str| get_num_at(link, key);
    let get_bool = |key: &str| get_bool_at(link, key);
    let name = get_str("name");
    let host = get_str("host");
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
    let size_text = format_size_jd(bytes_total);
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

    let has_host_icon = !host.is_empty() && crate::gui::jd_icon::resolve_path(&host).is_some();

    let (progress, remaining_text) = progress_of(extraction_progress, bytes_total, bytes_loaded);

    DownloadRow {
        uuid,
        package_uuid,
        package_name,
        name: name.clone(),
        url,
        priority,
        file_type_icon: crate::gui::jd_icon::resolve(file_type_icon_key(&name)),
        host_icon: crate::gui::jd_icon::resolve_or(&host, crate::gui::icon_key::ICON_BROWSE),
        host_name: host,
        has_host_icon,
        bytes_total,
        bytes_loaded,
        size_text,
        progress,
        progress_text: percent_text(progress),
        remaining_text,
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
