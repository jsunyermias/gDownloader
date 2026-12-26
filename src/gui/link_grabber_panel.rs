use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::package_tree::{
    align_header, append_button_spacer, build_name_column, sync_store, sync_store_keep_expanded,
    tree_item, HeaderAlign, NAME_OFFSET, PackageTree,
};
use crate::jd::{
    AddLinksOptions, GraphicalUserInterfaceSettings, JdApi, LinkFilterSettings, LinkgrabberSettings,
};

#[derive(Clone, Debug)]
pub struct LinkGrabberRow {
    pub file: String,
    pub file_icon: gtk4::gio::Icon,
    /// Current variant's display name (e.g. a video resolution/format), or
    /// empty when the link's plugin doesn't support variants.
    pub variant: String,
    pub variant_id: String,
    pub variant_icon: gtk4::gio::Icon,
    /// True when the variant's icon key actually resolved to a real image.
    /// Most variant icon keys aren't part of gDownloader's bundled/JD-theme
    /// icons, so `variant_icon` alone would render as a broken-image glyph.
    pub has_variant_icon: bool,
    pub save_to: String,
    pub size: String,
    pub host_icon: gtk4::gio::Icon,
    pub host_name: String,
    /// True when a real PNG was resolved for this host (false = using fallback icon).
    /// Included in PartialEq so the store rebuilds when a favicon download completes.
    pub has_host_icon: bool,
    pub avail_icon: gtk4::gio::Icon,
    pub avail_tooltip: String,
    /// True when the link is offline (`availability == "OFFLINE"`) — used
    /// by the bottom bar's "Delete offline" action.
    pub offline: bool,
    /// The link's own enabled/disabled checkbox state — used by the bottom
    /// bar's "Delete disabled" action.
    pub enabled: bool,
    pub uuid: String,
    pub package_uuid: i64,
    pub package_name: String,
    pub url: String,
    pub priority: String,
    pub comment: String,
}

impl PartialEq for LinkGrabberRow {
    fn eq(&self, other: &Self) -> bool {
        self.file == other.file
            && self.variant == other.variant
            && self.variant_id == other.variant_id
            && self.has_variant_icon == other.has_variant_icon
            && self.save_to == other.save_to
            && self.size == other.size
            && self.host_name == other.host_name
            && self.has_host_icon == other.has_host_icon
            && self.avail_tooltip == other.avail_tooltip
            && self.offline == other.offline
            && self.enabled == other.enabled
            && self.uuid == other.uuid
            && self.package_uuid == other.package_uuid
            && self.package_name == other.package_name
            && self.url == other.url
            && self.priority == other.priority
            && self.comment == other.comment
    }
}

/// A package (group) row: the collapsible parent of a set of
/// [`LinkGrabberRow`]s in the link grabber tree, mirroring JDownloader.
#[derive(Clone, Debug)]
pub struct LinkGrabberPackageRow {
    pub uuid: i64,
    pub name: String,
    pub save_to: String,
    pub child_count: i64,
    pub bytes_total: i64,
    pub size_text: String,
    pub enabled: bool,
    pub finished: bool,
    pub comment: String,
}

impl PartialEq for LinkGrabberPackageRow {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
            && self.name == other.name
            && self.save_to == other.save_to
            && self.child_count == other.child_count
            && self.bytes_total == other.bytes_total
            && self.size_text == other.size_text
            && self.enabled == other.enabled
            && self.finished == other.finished
            && self.comment == other.comment
    }
}

pub struct LinkGrabberPanel {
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
    /// `package_tree::sync_store_keep_expanded`).
    expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
}

/// Keys identifying each Overview stat, passed to
/// `overview_panel::OverviewPanel::set_value`.
const OVERVIEW_PACKAGES: &str = "packages";
const OVERVIEW_LINKS: &str = "links";
const OVERVIEW_SIZE: &str = "size";
const OVERVIEW_ONLINE: &str = "online";
const OVERVIEW_HOSTER: &str = "hoster";
const OVERVIEW_OFFLINE: &str = "offline";
const OVERVIEW_UNKNOWN: &str = "unknown";

/// Overview stats and their JDownloader `GraphicalUserInterfaceSettings`
/// visibility flags (JDownloader's own key names, reused verbatim), in
/// `LinkgrabberOverview.createDataEntries()`'s declaration order — that
/// order drives the 2-row grid packing (see `overview_panel::relayout`).
/// Defaults mirror JDownloader's `@DefaultBooleanValue` on each
/// `is...Visible()`.
fn overview_field_defs() -> Vec<crate::gui::overview_panel::OverviewFieldDef> {
    use crate::gui::overview_panel::OverviewFieldDef;
    vec![
        OverviewFieldDef::new(
            OVERVIEW_PACKAGES,
            "OverviewPanelLinkgrabberPackageCountVisible",
            tr!("Packages").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_LINKS,
            "OverviewPanelLinkgrabberLinksCountVisible",
            tr!("Links").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_SIZE,
            "OverviewPanelLinkgrabberTotalBytesVisible",
            tr!("Size").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_ONLINE,
            "OverviewPanelLinkgrabberStatusOnlineVisible",
            tr!("Online").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_HOSTER,
            "OverviewPanelLinkgrabberHosterCountVisible",
            tr!("Hoster").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_OFFLINE,
            "OverviewPanelLinkgrabberStatusOfflineVisible",
            tr!("Offline").to_string(),
            true,
        ),
        OverviewFieldDef::new(
            OVERVIEW_UNKNOWN,
            "OverviewPanelLinkgrabberStatusUnknownVisible",
            tr!("Unknown").to_string(),
            true,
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
const CFG_PACKAGE_NAME_VISIBLE: &str = "LinkPropertiesPanelPackagenameVisible";
const CFG_FILE_NAME_VISIBLE: &str = "LinkPropertiesPanelFilenameVisible";
const CFG_SAVE_TO_VISIBLE: &str = "LinkPropertiesPanelSaveToVisible";
const CFG_SOURCE_VISIBLE: &str = "LinkPropertiesPanelDownloadFromVisible";
const CFG_COMMENT_VISIBLE: &str = "LinkPropertiesPanelCommentVisible";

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
                    let _ = api.rename_linkgrabber_link(id, &name);
                });
            }
        }),
        rename_package: Box::new({
            let api = api.clone();
            move |id, name| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.rename_linkgrabber_package(id, &name);
                });
            }
        }),
        set_comment: Box::new({
            let api = api.clone();
            move |link_id, comment| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_linkgrabber_comment(&[link_id], &[], false, &comment);
                });
            }
        }),
        set_priority: Box::new({
            let api = api.clone();
            move |link_id, priority| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_linkgrabber_priority(&[link_id], &[], &priority);
                });
            }
        }),
        set_download_directory: Box::new({
            let api = api.clone();
            move |package_id, dir| {
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.set_linkgrabber_directory(&dir, &[package_id]);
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

impl LinkGrabberPanel {
    #[allow(deprecated)]
    pub fn build(api: Arc<JdApi>, gui_settings: GraphicalUserInterfaceSettings) -> Self {
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        page.set_vexpand(true);
        page.set_hexpand(true);

        // Table
        let PackageTree {
            store,
            child_stores,
            expanded_state,
            selection,
            ..
        } = PackageTree::build::<LinkGrabberPackageRow>("linkgrabber", |p| p.uuid);

        let view = gtk4::ColumnView::new(Some(selection.clone()));
        view.set_vexpand(true);
        view.set_hexpand(true);
        view.set_show_row_separators(true);
        view.set_show_column_separators(false);

        // Text column showing `pkg_accessor(&LinkGrabberPackageRow)` for
        // package rows (depth 0) and `link_accessor(&LinkGrabberRow)` for
        // link rows (depth 1).
        let dual_text_col = |pkg_accessor: fn(&LinkGrabberPackageRow) -> &str,
                             link_accessor: fn(&LinkGrabberRow) -> &str,
                             xalign: f32,
                             min_width: i32,
                             title: &str,
                             resizable: bool,
                             expand: bool,
                             ellipsize: bool|
         -> gtk4::ColumnViewColumn {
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
            factory.connect_bind(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let Some((tree_row, obj)) = tree_item(list_item) else {
                    return;
                };
                let Some(label) = list_item.child().and_downcast::<gtk4::Label>() else {
                    return;
                };
                let text = if tree_row.depth() == 0 {
                    pkg_accessor(&obj.borrow::<LinkGrabberPackageRow>()).to_string()
                } else {
                    link_accessor(&obj.borrow::<LinkGrabberRow>()).to_string()
                };
                label.set_text(&text);
                if ellipsize {
                    label.set_tooltip_text(Some(&text));
                }
            });
            let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
            col.set_fixed_width(min_width);
            col.set_resizable(resizable);
            col.set_expand(expand);
            col
        };

        // Columns the "choose visible columns" header menu can toggle (the
        // File column itself always stays visible, matching JDownloader).
        let mut togglable_columns: Vec<(&'static str, String, gtk4::ColumnViewColumn)> = Vec::new();

        // File: TreeExpander (package/link indentation + expand triangle) + icon + label.
        {
            let col = build_name_column::<LinkGrabberPackageRow, LinkGrabberRow>(
                tr!("File").as_ref(),
                140,
                "linkgrabber",
                expanded_state.clone(),
                |p| p.uuid,
                |p| &p.name,
                (|r| &r.file_icon, |r| &r.file),
            );
            view.append_column(&col);
            align_header(&view, &col, HeaderAlign::Start(NAME_OFFSET));
        }
        // Variant: mirrors JDownloader's in-cell variant chooser (e.g. video
        // resolution/format). Shown only for links whose plugin supports
        // variants; clicking fetches the available options and lets the
        // user pick one.
        {
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup({
                let api = api.clone();
                move |_, list_item| {
                    let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap().clone();
                    let btn = gtk4::Button::new();
                    btn.set_has_frame(false);
                    btn.set_halign(gtk4::Align::Fill);
                    btn.set_hexpand(true);
                    btn.set_size_request(100, -1);
                    let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                    hbox.set_hexpand(true);
                    let icon = gtk4::Image::new();
                    icon.set_pixel_size(14);
                    let label = gtk4::Label::new(None);
                    label.set_halign(gtk4::Align::Start);
                    label.set_hexpand(true);
                    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                    // Combo-style down arrow, always pinned at the end even
                    // when the label truncates, mirroring JDownloader's
                    // Variant column combobox (which uses IconKey.ICON_POPDOWNLARGE
                    // for its dropdown arrow, not the list-reorder "go-down" icon).
                    let arrow = gtk4::Image::from_gicon(&crate::gui::jd_icon::resolve(
                        crate::gui::icon_key::ICON_POPDOWNLARGE,
                    ));
                    arrow.set_pixel_size(10);
                    arrow.set_halign(gtk4::Align::End);
                    hbox.append(&icon);
                    hbox.append(&label);
                    hbox.append(&arrow);
                    btn.set_child(Some(&hbox));

                    // One popover per (recycled) button, parented once, so a
                    // slow/failed fetch on one row can never leave a stray
                    // half-parented popover behind on a button that gets
                    // rebound to a different row later.
                    let popover = gtk4::Popover::new();
                    popover.set_parent(&btn);

                    let api = api.clone();
                    let click_list_item = list_item.clone();
                    btn.connect_clicked(move |_| {
                        let Some((tree_row, obj)) = tree_item(&click_list_item) else {
                            return;
                        };
                        if tree_row.depth() == 0 {
                            return;
                        }
                        let row = obj.borrow::<LinkGrabberRow>();
                        let link_id: i64 = row.uuid.parse().unwrap_or(0);
                        let current_variant_id = row.variant_id.clone();
                        drop(row);
                        if link_id == 0 {
                            return;
                        }
                        let api_bg = api.clone();
                        let api_ui = api.clone();
                        let popover = popover.clone();
                        crate::gui::spawn::api_call(
                            move || api_bg.get_link_variants(link_id),
                            move |result| {
                                let api = api_ui;
                                let variants = match result {
                                    Ok(v) => v,
                                    Err(e) => {
                                        log::warn!("getVariants for link {}: {}", link_id, e);
                                        return;
                                    }
                                };
                                if variants.is_empty() {
                                    log::warn!("No variants returned for link {}", link_id);
                                    return;
                                }
                                // A ListBox rather than a plain Box: its rows
                                // pick up the usual hover/active highlight of
                                // menu entries, which a bare CheckButton
                                // doesn't get. The radio indicator itself is
                                // set non-target-able so pointer events hit
                                // the row (and its hover style) instead of
                                // being absorbed by the CheckButton.
                                let list_box = gtk4::ListBox::new();
                                list_box.set_selection_mode(gtk4::SelectionMode::None);
                                list_box.add_css_class("boxed-list");
                                list_box.set_margin_start(4);
                                list_box.set_margin_end(4);
                                list_box.set_margin_top(4);
                                list_box.set_margin_bottom(4);
                                // Grouped CheckButtons, one per variant, so
                                // the currently active variant shows
                                // pre-selected — mirroring JDownloader's
                                // variant chooser.
                                let mut group: Option<gtk4::CheckButton> = None;
                                for v in &variants {
                                    let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                                    let name = v.get("name").and_then(Value::as_str).unwrap_or("");
                                    let check = gtk4::CheckButton::builder()
                                        .can_target(false)
                                        .can_focus(false)
                                        .active(id == current_variant_id)
                                        .build();
                                    if let Some(leader) = &group {
                                        check.set_group(Some(leader));
                                    } else {
                                        group = Some(check.clone());
                                    }
                                    let api = api.clone();
                                    let popover_for_click = popover.clone();
                                    check.connect_toggled(move |check| {
                                        if !check.is_active() {
                                            return;
                                        }
                                        let api = api.clone();
                                        let id = id.clone();
                                        crate::gui::spawn::api_fire(move || {
                                            let _ = api.set_link_variant(link_id, &id);
                                        });
                                        popover_for_click.popdown();
                                    });

                                    let label = gtk4::Label::new(Some(name));
                                    label.set_halign(gtk4::Align::Start);
                                    label.set_hexpand(true);

                                    let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                                    hbox.set_margin_start(4);
                                    hbox.set_margin_end(4);
                                    hbox.set_margin_top(2);
                                    hbox.set_margin_bottom(2);
                                    hbox.append(&check);
                                    hbox.append(&label);

                                    let list_row = gtk4::ListBoxRow::new();
                                    list_row.set_child(Some(&hbox));
                                    list_box.append(&list_row);
                                }
                                list_box.connect_row_activated(move |_, row| {
                                    let Some(hbox) = row.child().and_downcast::<gtk4::Box>() else {
                                        return;
                                    };
                                    let Some(check) =
                                        hbox.first_child().and_downcast::<gtk4::CheckButton>()
                                    else {
                                        return;
                                    };
                                    check.set_active(true);
                                });
                                // Scroll instead of growing unbounded: some
                                // hosts (e.g. YouTube) return dozens of
                                // variants, which without a cap render an
                                // oversized, effectively invisible popover —
                                // JDownloader's own variant menu scrolls too.
                                let scroll = gtk4::ScrolledWindow::builder()
                                    .child(&list_box)
                                    .max_content_height(320)
                                    .propagate_natural_height(true)
                                    .hscrollbar_policy(gtk4::PolicyType::Never)
                                    .build();
                                popover.set_child(Some(&scroll));
                                popover.popup();
                            },
                        );
                    });
                    list_item.set_child(Some(&btn));
                }
            });
            factory.connect_bind(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let Some((tree_row, obj)) = tree_item(list_item) else {
                    return;
                };
                let Some(btn) = list_item.child().and_downcast::<gtk4::Button>() else {
                    return;
                };
                let Some(hbox) = btn.child().and_downcast::<gtk4::Box>() else {
                    return;
                };
                let Some(icon) = hbox.first_child().and_downcast::<gtk4::Image>() else {
                    return;
                };
                let Some(label) = icon.next_sibling().and_downcast::<gtk4::Label>() else {
                    return;
                };
                if tree_row.depth() == 0 {
                    btn.set_visible(false);
                    return;
                }
                let row = obj.borrow::<LinkGrabberRow>();
                if row.variant_id.is_empty() {
                    btn.set_visible(false);
                    return;
                }
                btn.set_visible(true);
                icon.set_visible(row.has_variant_icon);
                if row.has_variant_icon {
                    icon.set_from_gicon(&row.variant_icon);
                }
                label.set_text(&row.variant);
            });
            let col = gtk4::ColumnViewColumn::new(Some(tr!("Variant").as_ref()), Some(factory));
            col.set_expand(true);
            togglable_columns.push(("variant", tr!("Variant").to_string(), col.clone()));
            view.append_column(&col);
            // The button's own padding.
            align_header(&view, &col, HeaderAlign::Start(6));
        }
        let save_to_col = dual_text_col(
            |p| &p.save_to,
            |r| &r.save_to,
            0.0,
            140,
            tr!("Save To").as_ref(),
            false,
            true,
            true,
        );
        togglable_columns.push(("save_to", tr!("Save To").to_string(), save_to_col.clone()));
        view.append_column(&save_to_col);

        let size_col = dual_text_col(
            |p| &p.size_text,
            |r| &r.size,
            1.0,
            90,
            tr!("Size").as_ref(),
            false,
            false,
            false,
        );
        togglable_columns.push(("size", tr!("Size").to_string(), size_col.clone()));
        view.append_column(&size_col);
        align_header(&view, &size_col, HeaderAlign::End);

        // Icon columns: link-only (Hoster/Availability are blank on package rows).
        let icon_col = |accessor: fn(&LinkGrabberRow) -> &gtk4::gio::Icon,
                        tooltip: fn(&LinkGrabberRow) -> &str,
                        min_width: i32,
                        title: &str|
         -> gtk4::ColumnViewColumn {
            let factory = gtk4::SignalListItemFactory::new();
            factory.connect_setup(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let image = gtk4::Image::new();
                image.set_halign(gtk4::Align::Start);
                image.set_pixel_size(16);
                image.set_has_tooltip(true);
                let list_item_obj = list_item.clone();
                image.connect_query_tooltip(move |_, _x, _y, _kb, ttip| {
                    let list_item = list_item_obj.downcast_ref::<gtk4::ListItem>().unwrap();
                    let Some((tree_row, obj)) = tree_item(list_item) else {
                        return false;
                    };
                    if tree_row.depth() == 0 {
                        return false;
                    }
                    let row = obj.borrow::<LinkGrabberRow>();
                    let text = tooltip(&row);
                    if text.is_empty() {
                        return false;
                    }
                    let tip_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
                    let img = gtk4::Image::from_gicon(accessor(&row));
                    img.set_pixel_size(16);
                    tip_box.append(&img);
                    tip_box.append(&gtk4::Label::new(Some(text)));
                    ttip.set_custom(Some(&tip_box));
                    true
                });
                list_item.set_child(Some(&image));
            });
            factory.connect_bind(move |_, list_item| {
                let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
                let Some((tree_row, obj)) = tree_item(list_item) else {
                    return;
                };
                let Some(image) = list_item.child().and_downcast::<gtk4::Image>() else {
                    return;
                };
                if tree_row.depth() == 0 {
                    image.set_visible(false);
                } else {
                    let row = obj.borrow::<LinkGrabberRow>();
                    image.set_from_gicon(accessor(&row));
                    image.set_visible(true);
                }
            });
            let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
            col.set_fixed_width(min_width);
            col.set_resizable(false);
            col
        };

        let hoster_col = icon_col(
            |r| &r.host_icon,
            |r| &r.host_name,
            90,
            tr!("Hoster").as_ref(),
        );
        togglable_columns.push(("hoster", tr!("Hoster").to_string(), hoster_col.clone()));
        view.append_column(&hoster_col);

        let availability_col = icon_col(
            |r| &r.avail_icon,
            |r| &r.avail_tooltip,
            90,
            tr!("Availability").as_ref(),
        );
        togglable_columns.push((
            "availability",
            tr!("Availability").to_string(),
            availability_col.clone(),
        ));
        view.append_column(&availability_col);
        append_button_spacer(&view);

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
        columns_btn.add_css_class("columns-button");
        {
            let saved = crate::config::get_bool_map("linkgrabber_columns");
            let columns_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            for (key, title, col) in &togglable_columns {
                let visible = saved.get(*key).copied().unwrap_or(true);
                col.set_visible(visible);
                let check = gtk4::CheckButton::with_label(title);
                check.set_active(visible);
                check.connect_toggled({
                    let col = col.clone();
                    let key = key.to_string();
                    move |c| {
                        col.set_visible(c.is_active());
                        crate::config::set_bool_entry("linkgrabber_columns", &key, c.is_active());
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
            crate::gui::icon_key::ICON_LINKGRABBER,
            tr!("No Links").as_ref(),
        ));

        // Properties panel: shown for the selected link, hidden otherwise.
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
                let row = obj.borrow::<LinkGrabberRow>();
                properties.update(Some(crate::gui::properties_panel::PropertiesData {
                    link_id: row.uuid.parse().unwrap_or(0),
                    package_id: row.package_uuid,
                    file_name: row.file.clone(),
                    file_icon: row.file_icon.clone(),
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
        // `PasteLinksAction` accelerators), active while the link table
        // itself has focus — attached to `view` rather than the whole
        // panel so it doesn't steal normal Ctrl+V paste from the search
        // entry or any other text field.
        let paste_shortcut_controller = gtk4::EventControllerKey::new();
        paste_shortcut_controller.connect_key_pressed({
            let api = api.clone();
            move |_, key, _, modifier| {
                if key == gtk4::gdk::Key::v && modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK) {
                    let deep = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
                    paste_links(api.clone(), deep);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        view.add_controller(paste_shortcut_controller);

        // Clear: wipes the whole link collector regardless of selection,
        // like JDownloader's own `ClearLinkgrabberAction`.
        let clear_btn = gtk4::Button::builder()
            .child(&gtk4::Image::from_gicon(&crate::gui::jd_icon::resolve(
                crate::gui::icon_key::ICON_RESET,
            )))
            .tooltip_text(tr!("Clear linkgrabber").to_string())
            .build();
        clear_btn.connect_clicked({
            let api = api.clone();
            let child_stores = child_stores.clone();
            let store = store.clone();
            let view = view.clone();
            move |_| {
                let uuids = all_uuids(&child_stores);
                if uuids.is_empty() {
                    return;
                }
                let count = uuids.len();
                let ids: Vec<i64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
                let task_text = tr!(
                    "Clear {n} link from the Link Collector" | "Clear {n} links from the Link Collector" % count
                )
                .to_string();
                let api = api.clone();
                let child_stores = child_stores.clone();
                let store = store.clone();
                let on_confirm = move |_| {
                    crate::gui::spawn::api_call(
                        move || {
                            let _ = api.remove_linkgrabber_links(&ids);
                        },
                        move |_| {
                            remove_rows_by_uuid(&child_stores, &uuids);
                            prune_empty_packages(&store, &child_stores);
                        },
                    );
                };
                crate::gui::dialogs::confirm(
                    &view,
                    "skip_confirm_linkgrabber_clear",
                    tr!("Are you sure?").as_ref(),
                    &task_text,
                    &[],
                    on_confirm,
                );
            }
        });

        // Confirm: the main button sends every link to the download list and
        // starts it (JDownloader's own default,
        // `ConfirmSelectionBarAction_main_button_add_and_start_all`); its
        // menu has the "only add" and "only the selected ones" variants.
        let confirm_actions = gio::SimpleActionGroup::new();
        for (name, only_selected, start) in [
            ("add-all", false, false),
            ("start-all", false, true),
            ("add-selected", true, false),
            ("start-selected", true, true),
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate({
                let api = api.clone();
                let selection = selection.clone();
                let child_stores = child_stores.clone();
                move |_, _| {
                    let uuids = if only_selected {
                        selected_uuids(&selection, &child_stores)
                    } else {
                        all_uuids(&child_stores)
                    };
                    let ids: Vec<u64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
                    if ids.is_empty() {
                        return;
                    }
                    let api = api.clone();
                    crate::gui::spawn::api_fire(move || {
                        let result = if start {
                            api.start_linkgrabber_downloads(&ids).map(|_| ())
                        } else {
                            let ids: Vec<i64> = ids.iter().map(|&id| id as i64).collect();
                            api.move_linkgrabber_to_downloadlist(&ids).map(|_| ())
                        };
                        if let Err(e) = result {
                            log::warn!("confirming links failed: {}", e);
                        }
                    });
                }
            });
            confirm_actions.add_action(&action);
        }
        page.insert_action_group("confirm", Some(&confirm_actions));

        let confirm_menu = gio::Menu::new();
        for (title, add, start) in [
            (tr!("Download All"), "confirm.add-all", "confirm.start-all"),
            (tr!("Download Selected"), "confirm.add-selected", "confirm.start-selected"),
        ] {
            let section = gio::Menu::new();
            section.append(Some(tr!("... add to Download List").as_ref()), Some(add));
            section.append(Some(tr!("... start Downloads").as_ref()), Some(start));
            confirm_menu.append_section(Some(title.as_ref()), &section);
        }
        let confirm_btn = adw::SplitButton::new();
        confirm_btn.set_label(tr!("Start all Downloads").as_ref());
        confirm_btn.set_action_name(Some("confirm.start-all"));
        confirm_btn.set_menu_model(Some(&confirm_menu));
        confirm_btn.set_direction(gtk4::ArrowType::Up);
        confirm_btn.add_css_class("suggested-action");

        let action_bar = gtk4::ActionBar::new();
        action_bar.pack_start(&clear_btn);
        action_bar.pack_end(&confirm_btn);
        // Nothing to clear or start while the list is empty.
        action_bar.set_revealed(store.n_items() > 0);
        store.connect_items_changed({
            let action_bar = action_bar.clone();
            move |store, _, _, _| action_bar.set_revealed(store.n_items() > 0)
        });

        let settings_popover_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        // View options, shown in the main menu while this view is current.
        let (add_at_top_row, add_at_top_check) =
            crate::gui::menus::check_row(tr!("Add at top").as_ref());
        settings_popover_box.append(&add_at_top_row);
        let (auto_confirm_row, auto_confirm_check) =
            crate::gui::menus::check_row(tr!("Auto confirm").as_ref());
        settings_popover_box.append(&auto_confirm_row);
        let (auto_start_row, auto_start_check) =
            crate::gui::menus::check_row(tr!("Auto start").as_ref());
        settings_popover_box.append(&auto_start_row);
        let (link_filter_row, link_filter_check) =
            crate::gui::menus::check_row(tr!("Link filter").as_ref());
        settings_popover_box.append(&link_filter_row);
        settings_popover_box.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
        let (properties_row, properties_check) =
            crate::gui::menus::check_row(tr!("Properties").as_ref());
        settings_popover_box.append(&properties_row);
        let (overview_row, overview_check) =
            crate::gui::menus::check_row(tr!("Overview").as_ref());
        settings_popover_box.append(&overview_row);
        // Loads the 6 toggles' current state once, then applies both the
        // checkbox state and (for the 2 panel toggles) the actual panel
        // visibility. `loading_settings` suppresses each checkbox's
        // `connect_toggled` persistence handler while this initial
        // `set_active` call is still in flight.
        let loading_settings = Rc::new(Cell::new(true));
        let linkgrabber_settings = LinkgrabberSettings::new(api.clone());
        let link_filter_settings = LinkFilterSettings::new(api.clone());
        crate::gui::spawn::api_call(
            {
                let linkgrabber_settings = linkgrabber_settings.clone();
                let link_filter_settings = link_filter_settings.clone();
                let gui_settings = gui_settings.clone();
                move || {
                    (
                        linkgrabber_settings.get_linkgrabber_add_at_top().unwrap_or(false),
                        linkgrabber_settings.get_linkgrabber_auto_confirm_enabled().unwrap_or(false),
                        linkgrabber_settings.get_linkgrabber_auto_start_enabled().unwrap_or(true),
                        link_filter_settings.get_link_filter_enabled().unwrap_or(true),
                        gui_settings.get_flag("LinkgrabberTabPropertiesPanelVisible", true).unwrap_or(true),
                        gui_settings.get_flag("LinkgrabberTabOverviewVisible", true).unwrap_or(true),
                    )
                }
            },
            {
                let loading_settings = loading_settings.clone();
                let add_at_top_check = add_at_top_check.clone();
                let auto_confirm_check = auto_confirm_check.clone();
                let auto_start_check = auto_start_check.clone();
                let link_filter_check = link_filter_check.clone();
                let properties_check = properties_check.clone();
                let overview_check = overview_check.clone();
                let properties = properties.clone();
                let overview = overview.clone();
                move |(add_top, auto_confirm, auto_start, link_filter, props_visible, overview_visible)| {
                    add_at_top_check.set_active(add_top);
                    auto_confirm_check.set_active(auto_confirm);
                    auto_start_check.set_active(auto_start);
                    link_filter_check.set_active(link_filter);
                    properties_check.set_active(props_visible);
                    overview_check.set_active(overview_visible);
                    properties.widget.set_visible(props_visible);
                    overview.widget.set_visible(overview_visible);
                    loading_settings.set(false);
                }
            },
        );

        add_at_top_check.connect_toggled({
            let linkgrabber_settings = linkgrabber_settings.clone();
            let loading_settings = loading_settings.clone();
            move |btn| {
                if loading_settings.get() {
                    return;
                }
                let value = btn.is_active();
                let linkgrabber_settings = linkgrabber_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = linkgrabber_settings.set_linkgrabber_add_at_top(value);
                });
            }
        });
        auto_confirm_check.connect_toggled({
            let linkgrabber_settings = linkgrabber_settings.clone();
            let loading_settings = loading_settings.clone();
            move |btn| {
                if loading_settings.get() {
                    return;
                }
                let value = btn.is_active();
                let linkgrabber_settings = linkgrabber_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = linkgrabber_settings.set_linkgrabber_auto_confirm_enabled(value);
                });
            }
        });
        auto_start_check.connect_toggled({
            let linkgrabber_settings = linkgrabber_settings.clone();
            let loading_settings = loading_settings.clone();
            move |btn| {
                if loading_settings.get() {
                    return;
                }
                let value = btn.is_active();
                let linkgrabber_settings = linkgrabber_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = linkgrabber_settings.set_linkgrabber_auto_start_enabled(value);
                });
            }
        });
        link_filter_check.connect_toggled({
            let link_filter_settings = link_filter_settings.clone();
            let loading_settings = loading_settings.clone();
            move |btn| {
                if loading_settings.get() {
                    return;
                }
                let value = btn.is_active();
                let link_filter_settings = link_filter_settings.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = link_filter_settings.set_link_filter_enabled(value);
                });
            }
        });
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
                    let _ = gui_settings.set_flag("LinkgrabberTabPropertiesPanelVisible", value);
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
                    let _ = gui_settings.set_flag("LinkgrabberTabOverviewVisible", value);
                });
            }
        });
        page.append(&action_bar);

        Self {
            widget: page,
            view_options: settings_popover_box,
            store,
            child_stores,
            selection,
            view,
            overview,
            expanded_state,
        }
    }

    /// Starts the periodic refresh loop (every 2 s).
    ///
    /// Fetches collected links from JDownloader and updates the package/link
    /// tree. Triggers favicon downloads in the background for hosts not yet
    /// cached.
    pub fn start_refresh(&self, api: Arc<JdApi>) {
        let view = self.view.clone();
        let store = self.store.clone();
        let child_stores = self.child_stores.clone();
        let selection = self.selection.clone();
        let overview = self.overview.clone();
        let expanded_state = self.expanded_state.clone();
        let last_packages: Rc<RefCell<Vec<LinkGrabberPackageRow>>> =
            Rc::new(RefCell::new(Vec::new()));
        let last_links_by_package: Rc<RefCell<HashMap<i64, Vec<LinkGrabberRow>>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let fetching: Arc<Mutex<std::collections::HashSet<String>>> =
            Arc::new(Mutex::new(std::collections::HashSet::new()));
        let variant_fetching: Arc<Mutex<std::collections::HashSet<String>>> =
            Arc::new(Mutex::new(std::collections::HashSet::new()));

        glib::source::timeout_add_local(Duration::from_secs(2), move || {
            let api = api.clone();
            let view = view.clone();
            let store = store.clone();
            let child_stores = child_stores.clone();
            let selection = selection.clone();
            let fetching = fetching.clone();
            let variant_fetching = variant_fetching.clone();
            let overview = overview.clone();
            let expanded_state = expanded_state.clone();
            let last_packages = last_packages.clone();
            let last_links_by_package = last_links_by_package.clone();

            let (tx, rx) = async_channel::bounded::<(Vec<Value>, Vec<Value>)>(1);
            let api_fetch = api.clone();
            std::thread::spawn(move || {
                if let Ok(data) = api_fetch.query_collector() {
                    let _ = tx.try_send(data);
                }
            });

            glib::MainContext::default().spawn_local(async move {
                if let Ok((packages_json, links_json)) = rx.recv().await {
                    update_overview_values(&overview, packages_json.len(), &links_json);
                    let new_packages: Vec<LinkGrabberPackageRow> =
                        packages_json.iter().map(package_row_from_json).collect();
                    let new_links: Vec<LinkGrabberRow> =
                        links_json.iter().map(row_from_json).collect();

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

                    // Trigger variant icon downloads for keys not yet cached.
                    // Most variant icon keys are opaque, server-side
                    // composited descriptors (e.g. `"kc.<hash>"`) with no
                    // bundled/JD-theme PNG equivalent, so they must be
                    // fetched individually via /contentV2/getIcon.
                    for link_json in &links_json {
                        let key = link_json
                            .pointer("/variant/iconKey")
                            .or_else(|| link_json.pointer("/infoMap/variant/iconKey"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if key.is_empty()
                            || crate::gui::remote_icon::resolve(key).is_some()
                            || variant_fetching.lock().unwrap().contains(key)
                        {
                            continue;
                        }
                        variant_fetching.lock().unwrap().insert(key.to_string());
                        let key = key.to_string();
                        let api = api.clone();
                        let variant_fetching = variant_fetching.clone();
                        std::thread::spawn(move || {
                            if let Err(e) = crate::gui::remote_icon::fetch(&api, &key) {
                                log::warn!("variant icon for {}: {}", key, e);
                            }
                            variant_fetching.lock().unwrap().remove(&key);
                        });
                    }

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
                                packages.insert(obj.borrow::<LinkGrabberPackageRow>().uuid);
                            } else {
                                links.insert(obj.borrow::<LinkGrabberRow>().uuid.clone());
                            }
                        }
                        (packages, links)
                    };

                    let mut links_by_package: HashMap<i64, Vec<LinkGrabberRow>> = HashMap::new();
                    for row in new_links {
                        links_by_package.entry(row.package_uuid).or_default().push(row);
                    }

                    // sync_store/sync_store_keep_expanded rebuild rows via
                    // remove_all()+re-append when the list changes, which
                    // tears down the GtkListItem holding keyboard focus (if
                    // the user had clicked a row). GTK doesn't reassign focus
                    // on its own, so without this the Delete shortcut (wired
                    // on `view` in mod.rs) silently stops receiving events a
                    // few seconds after the row is touched.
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
                                && old.finished == new.finished
                        },
                        |_| {},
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
                                selected_packages
                                    .contains(&obj.borrow::<LinkGrabberPackageRow>().uuid)
                            } else {
                                selected_links.contains(&obj.borrow::<LinkGrabberRow>().uuid)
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
    /// them (== the order shown, since [`crate::gui::package_tree::sync_store`]
    /// never reorders items on its own). Used by the toolbar's move actions
    /// to compute a target package for `movePackages`'s `afterDestPackageId`.
    pub fn all_package_uuids(&self) -> Vec<i64> {
        (0..self.store.n_items())
            .filter_map(|pos| {
                self.store
                    .item(pos)
                    .and_downcast::<glib::BoxedAnyObject>()
                    .map(|obj| obj.borrow::<LinkGrabberPackageRow>().uuid)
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
                let uuid = obj.borrow::<LinkGrabberPackageRow>().uuid;
                Some(uuid)
            })
            .collect()
    }
}

/// Walks the flattened tree and collects the uuid of every link that should
/// be affected by an action on the current selection: individually selected
/// link rows, plus (mirroring JDownloader) every link belonging to a
/// selected package row, since acting on a package acts on all files inside it.
pub(crate) fn selected_uuids(
    selection: &gtk4::MultiSelection,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
) -> std::collections::HashSet<String> {
    let bitset = selection.selection();
    let stores = child_stores.borrow();
    let mut uuids = std::collections::HashSet::new();
    for i in 0..bitset.size() {
        let pos = bitset.nth(i as u32);
        let Some(tree_row) = selection.item(pos).and_downcast::<gtk4::TreeListRow>() else {
            continue;
        };
        if tree_row.depth() == 0 {
            let Some(obj) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            let package_uuid = obj.borrow::<LinkGrabberPackageRow>().uuid;
            if let Some(store) = stores.get(&package_uuid) {
                for cpos in 0..store.n_items() {
                    if let Some(child) = store.item(cpos).and_downcast::<glib::BoxedAnyObject>() {
                        uuids.insert(child.borrow::<LinkGrabberRow>().uuid.clone());
                    }
                }
            }
        } else if let Some(obj) = tree_row.item().and_downcast::<glib::BoxedAnyObject>() {
            uuids.insert(obj.borrow::<LinkGrabberRow>().uuid.clone());
        }
    }
    uuids
}

/// Collects the uuid of every link currently held in the link grabber,
/// regardless of selection — used by "Start All Downloads".
pub(crate) fn all_uuids(
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
) -> std::collections::HashSet<String> {
    child_stores
        .borrow()
        .values()
        .flat_map(|store| {
            (0..store.n_items()).filter_map(|pos| {
                let obj = store.item(pos).and_downcast::<glib::BoxedAnyObject>()?;
                let uuid = obj.borrow::<LinkGrabberRow>().uuid.clone();
                Some(uuid)
            })
        })
        .collect()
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
                if uuids.contains(&obj.borrow::<LinkGrabberRow>().uuid) {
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
            let uuid = obj.borrow::<LinkGrabberPackageRow>().uuid;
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

/// Config key for the "Don't show this again" checkbox on this dialog
/// (mirrors JDownloader's per-dialog dont-show-again registry, keyed there
/// by `GenericResetLinkgrabberRlyDialog.getDontShowAgainKey()`).
const SKIP_CONFIRM_KEY: &str = "skip_confirm_linkgrabber_remove";

/// Asks before removing collected links. They haven't been downloaded yet,
/// so unlike the downloads list there is no recycle/delete-on-disk choice.
fn confirm_remove(
    parent: &impl IsA<gtk4::Widget>,
    link_count: usize,
    links_left: usize,
    on_confirm: impl FnOnce() + 'static,
) {
    let body = format!(
        "{} — {}",
        tr!("Delete selected link" | "Delete selected links" % link_count),
        tr!("{n} link remaining" | "{n} links remaining" % links_left),
    );
    crate::gui::dialogs::confirm(
        parent,
        SKIP_CONFIRM_KEY,
        tr!("Delete Selected Links?").as_ref(),
        &body,
        &[],
        move |_| on_confirm(),
    );
}

/// Reads the GTK clipboard and, if it holds non-empty text, submits it
/// straight to the link collector via `linkgrabberv2/addLinks` — mirroring
/// JDownloader's own "Paste Links" bottom-bar action, which skips the "Add
/// Links" dialog entirely (`deep_decrypt` picks the Normal vs. Deep Link
/// Analyse variant).
pub(crate) fn paste_links(api: Arc<JdApi>, deep_decrypt: bool) {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    display
        .clipboard()
        .read_text_async(gtk4::gio::Cancellable::NONE, move |res| {
            let Ok(Some(text)) = res else {
                return;
            };
            if text.trim().is_empty() {
                return;
            }
            let opts = AddLinksOptions {
                links: text.to_string(),
                deep_decrypt,
                ..Default::default()
            };
            std::thread::spawn(move || {
                let _ = api.add_links_with_options(&opts);
            });
        });
}

/// Removes the selected links from the link collector, mirroring
/// JDownloader's "Remove" action: prompts for confirmation (as JDownloader
/// always does, regardless of selection size) before removing the links.
pub fn remove_selected(
    api: &Arc<JdApi>,
    selection: &gtk4::MultiSelection,
    store: &gio::ListStore,
    child_stores: &Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    view: &gtk4::ColumnView,
) {
    let uuids = selected_uuids(selection, child_stores);
    if uuids.is_empty() {
        return;
    }
    let link_count = uuids.len();
    let links_left: usize = child_stores
        .borrow()
        .values()
        .map(|s| s.n_items() as usize)
        .sum::<usize>()
        - link_count;

    // Lowest flattened-tree position among the rows about to be removed:
    // once they're gone, the row that slides up into this position is the
    // one immediately below the deleted selection.
    let focus_pos = selection.selection().minimum();

    let api = api.clone();
    let store = store.clone();
    let child_stores = child_stores.clone();
    let selection = selection.clone();
    let view = view.clone();
    confirm_remove(&view.clone(), link_count, links_left, move || {
        let ids: Vec<i64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
        crate::gui::spawn::api_call(
            move || {
                let _ = api.remove_linkgrabber_links(&ids);
            },
            move |_| {
                remove_rows_by_uuid(&child_stores, &uuids);
                prune_empty_packages(&store, &child_stores);
                super::downloads_panel::select_and_focus_row(&view, &selection, focus_pos);
            },
        );
    });
}

/// Recomputes every Overview stat from the flat list of collected links
/// (mirrors JDownloader's `AggregatedCrawlerNumbers`), and pushes the
/// results into `overview`.
fn update_overview_values(overview: &crate::gui::overview_panel::OverviewPanel, packages_len: usize, links_json: &[Value]) {
    let mut bytes_total: i64 = 0;
    let mut online = 0i64;
    let mut offline = 0i64;
    let mut unknown = 0i64;
    let mut hosters: std::collections::HashSet<String> = std::collections::HashSet::new();
    for link in links_json {
        bytes_total += super::downloads_panel::get_num_at(link, "bytesTotal").unwrap_or(0);
        let host = super::downloads_panel::get_str_at(link, "host");
        if !host.is_empty() {
            hosters.insert(host);
        }
        match super::downloads_panel::get_str_at(link, "availability").as_str() {
            "ONLINE" | "Online" => online += 1,
            "OFFLINE" | "Offline" => offline += 1,
            _ => unknown += 1,
        }
    }

    overview.set_value(OVERVIEW_PACKAGES, &packages_len.to_string());
    overview.set_value(OVERVIEW_LINKS, &links_json.len().to_string());
    overview.set_value(OVERVIEW_SIZE, &super::downloads_panel::format_size_jd(bytes_total));
    overview.set_value(OVERVIEW_ONLINE, &online.to_string());
    overview.set_value(OVERVIEW_HOSTER, &hosters.len().to_string());
    overview.set_value(OVERVIEW_OFFLINE, &offline.to_string());
    overview.set_value(OVERVIEW_UNKNOWN, &unknown.to_string());
}

fn package_row_from_json(pkg: &Value) -> LinkGrabberPackageRow {
    let get_str = |key: &str| -> String {
        pkg.pointer(&format!("/{}", key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let get_num = |key: &str| -> Option<i64> { pkg.pointer(&format!("/{}", key)).and_then(Value::as_i64) };
    let get_bool = |key: &str| -> bool {
        pkg.pointer(&format!("/{}", key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let bytes_total = get_num("bytesTotal").unwrap_or(0);
    let child_count = get_num("childCount").unwrap_or(0);
    LinkGrabberPackageRow {
        uuid: get_num("uuid").unwrap_or(0),
        name: get_str("name"),
        save_to: get_str("saveTo"),
        child_count,
        bytes_total,
        size_text: super::downloads_panel::format_size_jd(bytes_total),
        enabled: get_bool("enabled"),
        finished: get_bool("finished"),
        comment: get_str("comment"),
    }
}

fn row_from_json(link: &Value) -> LinkGrabberRow {
    let get_str = |key: &str| -> String {
        link.pointer(&format!("/{}", key))
            .or_else(|| link.pointer(&format!("/infoMap/{}", key)))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let get_num = |key: &str| -> Option<i64> {
        link.pointer(&format!("/{}", key))
            .or_else(|| link.pointer(&format!("/infoMap/{}", key)))
            .and_then(Value::as_i64)
    };
    let get_bool = |key: &str, default: bool| -> bool {
        link.pointer(&format!("/{}", key))
            .or_else(|| link.pointer(&format!("/infoMap/{}", key)))
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    let name = link
        .pointer("/name")
        .or_else(|| link.pointer("/infoMap/name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let host = get_str("host");
    let save_to = get_str("saveTo");
    let size = get_num("bytesTotal")
        .or_else(|| get_num("size"))
        .map(super::downloads_panel::format_size_jd)
        .unwrap_or_default();
    let availability = get_str("availability");
    let offline = availability.eq_ignore_ascii_case("offline");
    let enabled = get_bool("enabled", true);
    let uuid = get_num("uuid")
        .map(|n| n.to_string())
        .unwrap_or_default();
    let package_uuid = get_num("packageUUID").unwrap_or(0);
    let package_name = get_str("packageName");
    let url = get_str("url");
    let priority = {
        let p = get_str("priority");
        if p.is_empty() { "DEFAULT".to_string() } else { p }
    };
    let comment = get_str("comment");
    let variant_id = get_str("variant/id");
    let variant_name = get_str("variant/name");
    let variant_icon_key = get_str("variant/iconKey");
    let variant_icon_resolved = crate::gui::remote_icon::resolve(&variant_icon_key);
    let has_variant_icon = variant_icon_resolved.is_some();
    let variant_icon =
        variant_icon_resolved.unwrap_or_else(|| crate::gui::jd_icon::resolve(&variant_icon_key));
    let file_icon = crate::gui::jd_icon::resolve(super::downloads_panel::file_type_icon_key(&name));
    let has_host_icon = !host.is_empty() && crate::gui::jd_icon::resolve_path(&host).is_some();
    let host_icon = crate::gui::jd_icon::resolve_or(&host, crate::gui::icon_key::ICON_BROWSE);
    let (avail_icon, avail_tooltip) = match availability.as_str() {
        "ONLINE" | "Online" => (
            crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_OK),
            tr!("Online").to_string(),
        ),
        "OFFLINE" | "Offline" => (
            crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_ERROR),
            tr!("Offline").to_string(),
        ),
        "TEMP_UNKNOWN" | "TEMPORARILY_UNAVAILABLE" | "Temporarily Unknown" => (
            crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_QUESTION),
            tr!("Temporarily Unknown").to_string(),
        ),
        _ => (
            crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_QUESTION),
            tr!("Unknown").to_string(),
        ),
    };
    LinkGrabberRow {
        file: name,
        file_icon,
        variant: variant_name,
        variant_id,
        variant_icon,
        has_variant_icon,
        save_to,
        size,
        host_icon,
        host_name: host,
        has_host_icon,
        avail_icon,
        avail_tooltip,
        offline,
        enabled,
        uuid,
        package_uuid,
        package_name,
        url,
        priority,
        comment,
    }
}
