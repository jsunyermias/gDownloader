//! The Link Collector: the links that were found, before they are downloaded.
//!
//! It's the same list as that of the downloads, whose rows and tools it shares. What
//! each row tells, instead of its progress, is where its links come from, and with its
//! color whether they are available.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::busy;
use crate::gui::clipboard;
use crate::gui::events::CollectorWatch;
use crate::gui::notifications::{list_names, Button, Kind, Notifier};
use crate::gui::cells::row_columns::{fit_columns, Columns};
use crate::gui::cells::row_progress::{setup_view, RowState};
use crate::gui::cells::variant_button;
use crate::gui::dialogs::links_dialog::Link;
use crate::gui::downloads_panel::{
    directory_action, enable_action,
    action, archive_actions, archive_options, availability, cleanup_button, cleanup_rows, enable_moving, mover, find_row, format_size_jd, get_num_at,
    get_str_at, id_of, enable_clicks, hoster, link_availability, link_info, name_column, package_info, package_row_from_json,
    ids_of, packages_heading, remove_link, remove_links, remove_package, row_from_json, row_size, selected_rows, set_link_hash, text_column,
    set_link_tags, set_package_tags, with_no_results, ChildStores, DownloadRow, ListKind, PackageRow, Refresh, Removed, ShownRows, Variant,
};
use crate::gui::list_search::{Filters, ListSearch};
use crate::gui::list_sort::{ListSort, Sorters};
use crate::gui::details_panel::{Details, Item, Source};
use crate::gui::package_info::{show_values, DetailValue, MediaButtons, PackageActions, PackageExtras, PackageInfo};
use crate::gui::package_tree::{append_expander_column, tree_item, LiveCells, PackageTree, SecondLine};
use crate::gui::spawn::Unchanged;
use crate::jd::api::direct::remote;
use crate::jd::{AddLinksOptions, JdApi, LinkFilterSettings, LinkgrabberSettings};

/// How many hosters fit in a row with their names, and just with their icons.
const MAX_NAMES: usize = 3;
const MAX_ICONS: usize = 12;

pub struct LinkGrabberPanel {
    pub details: Rc<Details>,
    pub widget: gtk4::Box,
    /// The options of this view, for its menu in the header bar.
    pub view_options: crate::gui::menus::Toggles,
    /// Those to start the links or just add them to the downloads, with the name
    /// `confirm`, and the menu with all of them.
    pub confirm_actions: gio::SimpleActionGroup,
    pub store: gio::ListStore,
    pub child_stores: ChildStores,
    pub selection: gtk4::MultiSelection,
    /// Shows the circles to select rows.
    pub select: gtk4::ToggleButton,
    pub search: Rc<ListSearch>,
    pub rows: crate::gui::row_click::RowFinder,
    pub view: gtk4::ColumnView,
    pub(crate) shown: Rc<ShownRows>,
    pub(crate) refresh: Refresh,
}

/// For [`PackageActions::check`].
pub(crate) fn check_action(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    check: fn(&JdApi, i64) -> anyhow::Result<()>,
) -> Option<Box<dyn Fn(i64, Box<dyn FnOnce(bool)>)>> {
    let (api, refresh) = (api.clone(), refresh.clone());
    Some(Box::new(move |uuid, on_started| {
        let (api, refresh) = (api.clone(), refresh.clone());
        crate::gui::spawn::api_call(
            move || check(&api, uuid),
            move |result| {
                if let Err(e) = &result {
                    log::warn!("checking the availability of {}: {}", uuid, e);
                }
                on_started(result.is_ok());
                refresh.now();
            },
        );
    }))
}

fn confirm_package(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    child_stores: &ChildStores,
    start: bool,
) -> impl Fn(i64) + 'static {
    let (api, refresh, child_stores) = (api.clone(), refresh.clone(), child_stores.clone());
    move |package| {
        let links = child_stores.borrow().get(&package).cloned();
        confirm(&api, &refresh, link_ids(links.iter()), start);
    }
}

fn package_actions(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    child_stores: &ChildStores,
    remove: impl Fn(i64) + 'static,
) -> PackageActions {
    PackageActions {
        check: check_action(api, refresh, |api, package| api.check_linkgrabber_availability(&[], &[package])),
        start: Some(Box::new(confirm_package(api, refresh, child_stores, true))),
        add: Some(Box::new(confirm_package(api, refresh, child_stores, false))),
        links: Some({
            let child_stores = child_stores.clone();
            Box::new(move |package| {
                let links = child_stores.borrow().get(&package).cloned();
                let links = links.iter().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten());
                links
                    .map(|link| {
                        let link = link.borrow::<DownloadRow>();
                        Link { name: link.name.clone(), url: link.url.clone() }
                    })
                    .collect()
            })
        }),
        set_enabled: enable_action(api, refresh, |api, enabled, package| {
            api.set_linkgrabber_enabled(enabled, &[], &[package])
        }),
        set_archive: archive_actions(api, refresh, false).set_archive,
        load_extras: load_archive(api, false),
        set_tags: set_package_tags(refresh, child_stores),
        set_download_password: action(api, |api, package, password| {
            api.set_linkgrabber_password(&[], &[package], password)
        }),
        remove: Some(Box::new(remove)),
        ..PackageActions::new(
            action(api, |api, package, name| api.rename_linkgrabber_package(package, name)),
            directory_action(ListKind::Collector, api, refresh, false),
            action(api, |api, package, priority| api.set_linkgrabber_priority(&[], &[package], priority)),
            action(api, |api, package, comment| api.set_linkgrabber_comment(&[], &[package], false, comment)),
        )
    }
}

fn confirm_link(api: &Arc<JdApi>, refresh: &Refresh, start: bool) -> impl Fn(i64) + 'static {
    let (api, refresh) = (api.clone(), refresh.clone());
    move |link| confirm(&api, &refresh, vec![link], start)
}

/// For [`PackageActions::load_extras`]: how it will be extracted once downloaded.
fn load_archive(api: &Arc<JdApi>, is_link: bool) -> Box<dyn Fn(i64, Box<dyn FnOnce(PackageExtras)>)> {
    let api = api.clone();
    Box::new(move |uuid, on_loaded| {
        let api = api.clone();
        let load = move || PackageExtras {
            archive: archive_options(&api, Item { is_link, uuid }),
            ..Default::default()
        };
        crate::gui::spawn::api_call(load, on_loaded);
    })
}

fn link_actions(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    search: &Rc<OnceCell<Weak<ListSearch>>>,
    remove: impl Fn(i64) + 'static,
) -> PackageActions {
    PackageActions {
        check: check_action(api, refresh, |api, link| api.check_linkgrabber_availability(&[link], &[])),
        start: Some(Box::new(confirm_link(api, refresh, true))),
        add: Some(Box::new(confirm_link(api, refresh, false))),
        set_enabled: enable_action(api, refresh, |api, enabled, link| {
            api.set_linkgrabber_enabled(enabled, &[link], &[])
        }),
        set_archive: archive_actions(api, refresh, true).set_archive,
        load_extras: load_archive(api, true),
        set_tags: set_link_tags(refresh),
        set_hash: set_link_hash(refresh),
        remove: Some(Box::new(remove)),
        set_download_password: action(api, |api, link, password| api.set_linkgrabber_password(&[link], &[], password)),
        media_buttons: {
            let (api, refresh, search) = (api.clone(), refresh.clone(), search.clone());
            Some(Box::new(move |current| {
                let on_done = {
                    let refresh = refresh.clone();
                    move || refresh.now()
                };
                let on_added = {
                    let (refresh, search) = (refresh.clone(), search.clone());
                    move |added: Option<(i64, i64)>| {
                        if let Some(((package, link), search)) = added.zip(search.get().and_then(Weak::upgrade)) {
                            search.mark_added(package, link);
                        }
                        refresh.now();
                    }
                };
                let (choosing, adding) = (current.clone(), current);
                MediaButtons {
                    choose: variant_button::new(&api, move || choosing(), on_done),
                    add: variant_button::new_adding(&api, move || adding(), on_added),
                }
            }))
        },
        ..PackageActions::new(
            action(api, |api, link, name| api.rename_linkgrabber_link(link, name)),
            directory_action(ListKind::Collector, api, refresh, true),
            action(api, |api, link, priority| api.set_linkgrabber_priority(&[link], &[], priority)),
            action(api, |api, link, comment| api.set_linkgrabber_comment(&[link], &[], false, comment)),
        )
    }
}

/// Sends links to the downloads, and also starts them if `start`.
fn confirm(api: &Arc<JdApi>, refresh: &Refresh, links: Vec<i64>, start: bool) {
    if links.is_empty() {
        return;
    }
    let (api, refresh) = (api.clone(), refresh.clone());
    crate::gui::spawn::api_call(
        move || {
            if start {
                let links: Vec<u64> = links.iter().map(|&link| link as u64).collect();
                api.start_linkgrabber_downloads(&links).map(|_| ())
            } else {
                api.move_linkgrabber_to_downloadlist(&links)
            }
        },
        move |result| {
            if let Err(e) = result {
                log::warn!("confirming links failed: {}", e);
            }
            refresh.now();
        },
    );
}

/// The ids of the links in `stores`.
fn link_ids<'a>(stores: impl Iterator<Item = &'a gio::ListStore>) -> Vec<i64> {
    stores
        .flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten())
        .filter_map(|link| link.borrow::<DownloadRow>().uuid.parse().ok())
        .collect()
}

/// There's nothing downloaded yet to tell about.
fn collected_info(info: PackageInfo, size: &str, availability: &str) -> PackageInfo {
    PackageInfo { summary: size.to_string(), availability: availability.to_string(), progress: None, ..info }
}

fn hosters_cell() -> gtk4::Box {
    let hosters = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    hosters.set_hexpand(true);
    let text = gtk4::Label::new(None);
    text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    let cell = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    cell.add_css_class("hosters");
    cell.append(&hosters);
    cell.append(&text);
    cell.append(&gtk4::Image::new());
    cell
}

fn show_row_hosters(cell: &gtk4::Box, api: &Arc<JdApi>, row: &glib::BoxedAnyObject, room: i32) {
    if let Ok(pkg) = row.try_borrow::<PackageRow>() {
        let online = availability(pkg.online_count, pkg.offline_count, pkg.child_count);
        show_hosters(cell, api, &pkg.hosts, (&online, &pkg.status), room);
    } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
        let online = link_availability(link.online);
        show_hosters(cell, api, &[(link.host.clone(), 1)], (&online, &link.status), room);
    }
}

/// The size of a row, its hosters and whether it's available, below its name. `room` is the
/// width for all of it.
fn hosters_line(api: &Arc<JdApi>, room: &Rc<Cell<i32>>) -> SecondLine {
    /// Roughly, what the count of links and the size take.
    const OTHERS: i32 = 110;
    let (api, room) = (api.clone(), room.clone());
    SecondLine {
        is_on: Rc::default(),
        build: Box::new(|| {
            let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            line.append(&gtk4::Label::builder().css_classes(["numeric", "dimmed"]).build());
            line.append(&hosters_cell());
            line.upcast()
        }),
        show: Box::new(move |line, row| {
            let size = line.first_child().and_downcast::<gtk4::Label>();
            let Some((size, cell)) = size.zip(line.last_child().and_downcast::<gtk4::Box>()) else {
                return;
            };
            if let Ok(pkg) = row.try_borrow::<PackageRow>() {
                size.set_text(&pkg.size_text);
            } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                size.set_text(&link.size_text);
            }
            show_row_hosters(&cell, &api, row, room.get() - OTHERS);
        }),
    }
}

/// Where the links come from, side by side, and whether they are available. `room` is
/// the width of the column.
fn hosters_column(api: &Arc<JdApi>, room: &Rc<Cell<i32>>) -> (gtk4::ColumnViewColumn, LiveCells) {
    let live = LiveCells::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        list_item.set_child(Some(&hosters_cell()));
    });
    factory.connect_bind({
        let (live, api, room) = (live.clone(), api.clone(), room.clone());
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let hosters = list_item.child().and_downcast::<gtk4::Box>();
            let Some((hosters, (_, row))) = hosters.zip(tree_item(list_item)) else {
                return;
            };
            let (api, room) = (api.clone(), room.clone());
            live.bind(list_item, row, move |row| show_row_hosters(&hosters, &api, row, room.get()));
        }
    });
    factory.connect_unbind({
        let live = live.clone();
        move |_, list_item| live.unbind(list_item.downcast_ref().unwrap())
    });
    (gtk4::ColumnViewColumn::new(Some(tr!("Hoster").as_ref()), Some(factory)), live)
}

/// Fills a cell of [`hosters_column`], whose text is left out if all are online. Its
/// tooltip has the whole `availability` and the names of the hosters, which only show if
/// they fit in `room`.
fn show_hosters(
    cell: &gtk4::Box,
    api: &Arc<JdApi>,
    hosts: &[(String, usize)],
    (online, availability): (&DetailValue, &str),
    room: i32,
) {
    let hosts: Vec<_> = hosts.iter().filter(|(host, _)| !host.is_empty()).collect();
    let text: &str = online.icon.as_ref().filter(|(_, class)| *class != "success").map_or("", |_| &online.text);
    // Roughly, as they are in a proportional font.
    const CHAR: usize = 7;
    /// What a hoster takes without its name, and how much more if it has a count.
    const ICON: usize = 42;
    const COUNT: usize = 26;
    const STATE: usize = 40;
    let room = (room.max(0) as usize).saturating_sub(STATE);
    // The icon already tells the most of it.
    let text = if ICON + COUNT + text.chars().count() * CHAR <= room { text } else { "" };
    let room = room - text.chars().count() * CHAR;
    let width = |(host, count): &(String, usize), named: bool| {
        ICON + if *count > 1 { COUNT } else { 0 } + if named { host.chars().count() * CHAR + 6 } else { 0 }
    };
    let mut used = 0;
    let fit = hosts.iter().take(MAX_ICONS).take_while(|host| {
        used += width(host, false);
        used <= room
    });
    // At least one, though it's cut.
    let fit = fit.count().max(1);
    let mut hosters: Vec<_> =
        hosts.iter().take(fit).map(|(host, count)| hoster(api, host, *count)).collect();
    if hosts.len() > MAX_NAMES || hosts.iter().map(|host| width(host, true)).sum::<usize>() > room {
        for hoster in &mut hosters {
            hoster.text.clear();
        }
    }
    let Some(hosters_box) = cell.first_child().and_downcast::<gtk4::Box>() else {
        return;
    };
    show_values(&hosters_box, &hosters);
    let label = hosters_box.next_sibling().and_downcast::<gtk4::Label>();
    let image = cell.last_child().and_downcast::<gtk4::Image>();
    if let Some(((label, image), (icon, class))) = label.zip(image).zip(online.icon.as_ref()) {
        label.set_text(text);
        label.set_visible(!text.is_empty());
        label.set_css_classes(&["caption", class]);
        image.set_from_gicon(icon);
        image.set_css_classes(&[class]);
    }
    let mut tooltip = vec![availability.to_string()];
    tooltip.extend(hosts.iter().map(|(host, count)| match count {
        1 => host.clone(),
        count => format!("{host} ({count})"),
    }));
    cell.set_tooltip_text(Some(&tooltip.join("\n")));
}

impl LinkGrabberPanel {
    pub fn build(api: Arc<JdApi>) -> Self {
        let (filters, sorters) = (Filters::default(), Sorters::default());
        let tree = PackageTree::build::<PackageRow>(
            "linkgrabber",
            |p| p.uuid,
            (filters.packages.clone().upcast(), filters.links.clone().upcast()),
            (sorters.packages.clone().upcast(), sorters.links.clone().upcast()),
        );
        let sort = ListSort::build(ListKind::Collector, &tree.selection, sorters);
        let (store, child_stores, selection) =
            (tree.store.clone(), tree.child_stores.clone(), tree.selection.clone());
        let view = gtk4::ColumnView::new(Some(selection.clone()));
        view.set_vexpand(true);
        view.set_hexpand(true);
        view.set_show_column_separators(false);
        // Without progress, the whole row has the color.
        view.add_css_class("whole-rows");
        let refresh = Refresh::default();
        let list_search: Rc<OnceCell<Weak<ListSearch>>> = Rc::default();

        type Remove =
            fn(ListKind, &Arc<JdApi>, &gtk4::MultiSelection, &gio::ListStore, &ChildStores, &gtk4::ColumnView, i64);
        let remove = |remove: Remove| {
            let (api, selection) = (api.clone(), selection.clone());
            let (store, child_stores) = (store.clone(), child_stores.clone());
            let view = view.downgrade();
            move |id| {
                if let Some(view) = view.upgrade() {
                    remove(ListKind::Collector, &api, &selection, &store, &child_stores, &view, id);
                }
            }
        };
        let details = Details::new(Source {
                id_of,
                find: find_row(&store, &child_stores),
                package: {
                    let api = api.clone();
                    Box::new(move |row| {
                        let package = row.try_borrow::<PackageRow>().ok()?;
                        Some(collected_info(package_info(&api, &package), &package.size_text, &package.status))
                    })
                },
                package_actions: package_actions(&api, &refresh, &child_stores, remove(remove_package)),
                link: {
                    let api = api.clone();
                    Box::new(move |row| {
                        let link = row.try_borrow::<DownloadRow>().ok()?;
                        Some(collected_info(link_info(&api, &link), &link.size_text, &link.status))
                    })
                },
                link_actions: link_actions(&api, &refresh, &list_search, remove(remove_link)),
                list: ListKind::Collector,
        });

        let line_room = Rc::new(Cell::new(0));
        let line = hosters_line(&api, &line_room);
        let two_lines = line.is_on.clone();
        let (name_col, name_live) = name_column(
            &view,
            &selection,
            tree.expanded_state.clone(),
            "linkgrabber",
            &details,
            |pkg| format!("({}/{})", pkg.online_count, pkg.child_count),
            line,
        );
        let (size_col, size_live) =
            text_column(|p| &p.size_text, |r| &r.size_text, gtk4::Align::End, tr!("Size").as_ref());
        view.append_column(&size_col);
        let room = Rc::new(Cell::new(0));
        let (hosters_col, hosters_live) = hosters_column(&api, &room);
        view.append_column(&hosters_col);
        let expander_col = append_expander_column(&view);

        let table_scroll = gtk4::ScrolledWindow::builder().child(&view).vexpand(true).hexpand(true).build();
        let search = ListSearch::build(ListKind::Collector, &view, &name_col, &tree, filters, &sort);
        let _ = list_search.set(Rc::downgrade(&search));
        setup_view(&view);
        let fit_columns = fit_columns(
            &view,
            &table_scroll,
            Columns {
                name: name_col.clone(),
                size: Some(size_col),
                status: hosters_col,
                expander: expander_col,
            },
            row_size,
            {
                let search = Rc::downgrade(&search);
                let (room, hosters_live, name_live) = (room.clone(), hosters_live.clone(), name_live.clone());
                move |widths| {
                    if room.replace(widths.status) != widths.status {
                        hosters_live.update_all();
                    }
                    let was_on = two_lines.replace(widths.two_lines);
                    let had_room = line_room.replace(widths.text);
                    if was_on != widths.two_lines || widths.two_lines && had_room != widths.text {
                        name_live.update_all();
                    }
                    if let Some(search) = search.upgrade() {
                        search.set_width(widths.name);
                    }
                }
            },
        );
        let mover = mover(&view, &tree, {
            let (api, refresh) = (api.clone(), refresh.clone());
            move |place| {
                let (api, refresh) = (api.clone(), refresh.clone());
                crate::gui::spawn::api_call(
                    move || match place.package {
                        Some(package) => api.move_linkgrabber_links(&place.ids, place.after, package),
                        None => api.move_linkgrabber_packages(&place.ids, place.after),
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
        let cleanup = cleanup_button(
            ListKind::Collector,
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
                        remove_links(ListKind::Collector, &api, &selection, &store, &child_stores, &view, rows, 0, what);
                    }
                }
            },
        );
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        page.set_vexpand(true);
        page.set_hexpand(true);
        let select = gtk4::ToggleButton::new();
        page.append(&packages_heading(&view, &selection, &cleanup, &store, &search, &sort, &select, {
            let fit_columns = fit_columns.clone();
            move || fit_columns()
        }));
        page.append(&crate::gui::package_tree::with_empty_state(
            &with_no_results(&table, &store, &tree.shown, &search),
            &store,
            crate::gui::icon_key::ICON_LINKGRABBER,
            tr!("No Links").as_ref(),
        ));

        let shown = Rc::new(ShownRows {
            view: view.clone(),
            selection: selection.clone(),
            store: store.clone(),
            child_stores: child_stores.clone(),
            live_cells: vec![name_live, size_live, hosters_live],
            on_changed: Rc::new({
                let details = details.clone();
                move || {
                    fit_columns();
                    details.update();
                }
            }),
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
        let rows = crate::gui::row_click::RowFinder::new(&view, &name_col);
        enable_clicks(&view, &rows, &selection, &details, &select);
        enable_paste(&view, &api);
        let confirm_actions = confirm_actions(&api, &refresh, &shown);

        Self {
            widget: page,
            view_options: view_options(&api),
            confirm_actions,
            store,
            child_stores,
            selection,
            select,
            search,
            rows,
            view,
            shown,
            refresh,
            details,
        }
    }

    /// Starts the periodic refresh loop (every 2 s), which also gets the icons of the
    /// variants and of the hosters.
    pub fn start_refresh(&self, api: Arc<JdApi>, notifier: Notifier) {
        let watch = Rc::new(RefCell::new(CollectorWatch::default()));
        // The JDownloader that it watches.
        let watched = Rc::new(Cell::new(remote::choice()));
        let rows = self.shown.clone();
        let fetching: Arc<Mutex<HashSet<String>>> = Arc::default();
        // How many were started, and which one the table shows.
        let (started_count, shown) = (Cell::new(0u64), Rc::new(Cell::new(0u64)));
        let refresh: Rc<dyn Fn()> = Rc::new(move || {
            let number = started_count.get() + 1;
            started_count.set(number);
            let (rows, shown) = (rows.clone(), shown.clone());
            let fetching = fetching.clone();
            let (watch, watched, notifier) = (watch.clone(), watched.clone(), notifier.clone());
            let asked = Unchanged::since_now();
            let (api, fetch_api) = (api.clone(), api.clone());
            crate::gui::spawn::api_call(
                move || {
                    let (packages, links) = api.query_collector()?;
                    // For the menu to offer other formats.
                    let has_formats = || links.iter().any(|link| !get_str_at(link, "variant/id").is_empty());
                    if !crate::gui::capabilities::has_ffmpeg() && has_formats() {
                        crate::gui::capabilities::refresh_ffmpeg(&api);
                    }
                    anyhow::Ok((packages, links))
                },
                move |result| {
                    let Ok((packages, links)) = result else {
                        return;
                    };
                    if !asked.is_current() {
                        return;
                    }
                    // What is in another one isn't news.
                    if watched.replace(remote::choice()) != remote::choice() {
                        watch.take();
                    }
                    // They may take more or less.
                    if number < shown.replace(number.max(shown.get())) {
                        return;
                    }
                    for link in &links {
                        fetch_variant_icon(&fetch_api, &fetching, &variant_icon_key(link));
                    }
                    let mut links: Vec<DownloadRow> = links.iter().map(collected_link).collect();
                    let mut by_package: HashMap<i64, Vec<&DownloadRow>> = HashMap::new();
                    for link in &links {
                        by_package.entry(link.package_uuid).or_default().push(link);
                    }
                    let packages: Vec<PackageRow> = packages
                        .iter()
                        .map(|package| {
                            let uuid = get_num_at(package, "uuid").unwrap_or(0);
                            collected_package(package, by_package.get(&uuid).map_or(&[], Vec::as_slice))
                        })
                        .collect();
                    // Only the packages come with it.
                    let folders: HashMap<i64, &str> =
                        packages.iter().map(|package| (package.uuid, package.save_to.as_str())).collect();
                    for link in &mut links {
                        link.save_to = folders.get(&link.package_uuid).copied().unwrap_or_default().to_string();
                    }
                    let checked: Vec<(&str, bool)> =
                        links.iter().map(|link| (link.uuid.as_str(), link.online.is_some() || link.uncheckable)).collect();
                    let news = watch.borrow_mut().update(&checked);
                    tell_of_links(&notifier, &links.iter().filter(|link| news.contains(&link.uuid)).collect::<Vec<_>>());
                    rows.set(packages, links);
                    busy::updated(busy::Part::Links);
                },
            );
        });
        self.refresh.0.replace(Some(refresh.clone()));
        busy::on_refresh(busy::Part::Links, refresh.clone());
        glib::source::timeout_add_local(Duration::from_secs(2), move || {
            if !crate::jd::connection::is_crowded() {
                refresh();
            }
            glib::ControlFlow::Continue
        });
    }
}

/// Tells of the links that have been added.
fn tell_of_links(notifier: &Notifier, links: &[&DownloadRow]) {
    let (offline, others): (Vec<&DownloadRow>, Vec<&DownloadRow>) =
        links.iter().partition(|link| link.online == Some(false));
    if !offline.is_empty() {
        let names: Vec<String> = offline.iter().map(|link| link.name.clone()).collect();
        let buttons = [Button::Remove(ids_of(&offline))];
        notifier.send(Kind::Offline, &Kind::Offline.title(), &list_names(&names), &buttons);
    }
    // Those of the clipboard have their own.
    if !others.is_empty() && !(Kind::Clipboard.is_enabled() && clipboard::is_capturing()) {
        let body = tr!("One link captured" | "{n} links captured" % others.len());
        let buttons = [Button::Add(ids_of(&others)), Button::AddAndStart(ids_of(&others))];
        notifier.send(Kind::NewLinks, &Kind::NewLinks.title(), body.as_ref(), &buttons);
    }
}

/// The ways to confirm links: starting them all, or the selected ones, which can also be
/// just added to the downloads.
fn confirm_actions(api: &Arc<JdApi>, refresh: &Refresh, rows: &Rc<ShownRows>) -> gio::SimpleActionGroup {
    let actions = gio::SimpleActionGroup::new();
    let (mut for_all, mut for_selected) = (Vec::new(), Vec::new());
    for (name, only_selected, start) in [
        ("start-all", false, true),
        ("add-selected", true, false),
        ("start-selected", true, true),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.set_enabled(false);
        action.connect_activate({
            let (api, refresh, rows) = (api.clone(), refresh.clone(), rows.clone());
            move |_, _| {
                let links = if only_selected {
                    let selected = selected_rows(&rows.selection, &rows.child_stores, &rows.search);
                    selected.iter().filter_map(|(link, _)| link.parse().ok()).collect()
                } else {
                    link_ids(rows.child_stores.borrow().values())
                };
                confirm(&api, &refresh, links, start);
            }
        });
        actions.add_action(&action);
        if only_selected { &mut for_selected } else { &mut for_all }.push(action);
    }
    rows.store.connect_items_changed(move |store, _, _, _| {
        for action in &for_all {
            action.set_enabled(store.n_items() > 0);
        }
    });
    let update = move |selection: &gtk4::MultiSelection| {
        for action in &for_selected {
            action.set_enabled(!selection.selection().is_empty());
        }
    };
    rows.selection.connect_selection_changed({
        let update = update.clone();
        move |selection, _, _| update(selection)
    });
    rows.selection.connect_items_changed(move |selection, _, _, _| update(selection));

    actions
}

/// What JDownloader does with the links it finds, for the menu of this view.
fn view_options(api: &Arc<JdApi>) -> crate::gui::menus::Toggles {
    type Read = Box<dyn Fn() -> bool + Send + Sync>;
    type Write = Arc<dyn Fn(bool) -> anyhow::Result<()> + Send + Sync>;

    let options = crate::gui::menus::Toggles::new("collector-view");
    let (links, filter) = (LinkgrabberSettings::new(api.clone()), LinkFilterSettings::new(api.clone()));
    macro_rules! option {
        ($settings:expr, $get:ident, $set:ident, $default:expr) => {{
            let (reader, writer) = ($settings.clone(), $settings.clone());
            let read: Read = Box::new(move || reader.$get().unwrap_or($default));
            let write: Write = Arc::new(move |value| writer.$set(value).map(|_| ()));
            (read, write)
        }};
    }
    let settings = [
        (
            "add-at-top",
            tr!("Add at top"),
            "go-top-symbolic",
            option!(links, get_linkgrabber_add_at_top, set_linkgrabber_add_at_top, false),
        ),
        (
            "auto-confirm",
            tr!("Auto confirm"),
            "gdl-status-ok-symbolic",
            option!(links, get_linkgrabber_auto_confirm_enabled, set_linkgrabber_auto_confirm_enabled, false),
        ),
        (
            "auto-start",
            tr!("Auto start"),
            "media-playback-start-symbolic",
            option!(links, get_linkgrabber_auto_start_enabled, set_linkgrabber_auto_start_enabled, true),
        ),
        (
            "link-filter",
            tr!("Link filter"),
            "gdl-filter-symbolic",
            option!(filter, get_link_filter_enabled, set_link_filter_enabled, true),
        ),
    ];
    // Until they are read, they change from here rather than by the user.
    let loading = Rc::new(Cell::new(true));
    let (mut checks, mut reads) = (Vec::new(), Vec::new());
    for (name, title, icon, (read, write)) in settings {
        let check = options.add(&options.menu, name, title.as_ref(), icon);
        let loading = loading.clone();
        check.connect_toggled(move |check| {
            if loading.get() {
                return;
            }
            let (write, value) = (write.clone(), check.is_active());
            crate::gui::spawn::api_save("an option of the Link Collector", move || write(value));
        });
        checks.push(check);
        reads.push(read);
    }
    let (checks, reads) = (Rc::new(checks), Arc::new(reads));
    let load = move || {
        let (checks, reads, loading) = (checks.clone(), reads.clone(), loading.clone());
        crate::gui::spawn::api_call(
            move || reads.iter().map(|read| read()).collect::<Vec<_>>(),
            move |values| {
                loading.set(true);
                for (check, value) in checks.iter().zip(values) {
                    check.set_active(value);
                }
                loading.set(false);
            },
        );
    };
    load();
    crate::gui::devices::on_change(load);
    options
}

/// Adds the shortcuts of JDownloader to paste links, Ctrl+V and Ctrl+Shift+V, to a
/// list. Only while it has the focus, for them to work as usual in text fields.
pub(crate) fn enable_paste(view: &gtk4::ColumnView, api: &Arc<JdApi>) {
    use gtk4::gdk::{Key, ModifierType};

    let keys = gtk4::EventControllerKey::new();
    let api = api.clone();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        if !matches!(key, Key::v | Key::V) || !modifiers.contains(ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        paste_links(api.clone(), modifiers.contains(ModifierType::SHIFT_MASK));
        glib::Propagation::Stop
    });
    view.add_controller(keys);
}

/// Adds the links in the clipboard, as JDownloader's own "Paste Links" does, without
/// asking anything. `deep_decrypt` is whether to analyse them deeply.
pub(crate) fn paste_links(api: Arc<JdApi>, deep_decrypt: bool) {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    display.clipboard().read_text_async(gio::Cancellable::NONE, move |text| {
        let Some(text) = text.ok().flatten().filter(|text| !text.trim().is_empty()) else {
            return;
        };
        let options = AddLinksOptions { links: text.to_string(), deep_decrypt, ..Default::default() };
        std::thread::spawn(move || {
            if let Err(e) = api.add_links_with_options(&options) {
                crate::gui::spawn::failed("pasting links", format!("{e:#}"));
            }
        });
    });
}

/// `None` if it isn't known.
pub(crate) fn is_online(link: &Value) -> Option<bool> {
    match get_str_at(link, "availability").to_uppercase().as_str() {
        "ONLINE" => Some(true),
        "OFFLINE" => Some(false),
        _ => None,
    }
}

/// How many of the `total` links are in each state, leaving out the states without any.
fn availability_summary(online: i64, offline: i64, uncheckable: i64, total: i64) -> String {
    let unchecked = total - online - offline - uncheckable;
    let states = [
        (offline, tr!("{n} offline" | "{n} offline" % offline)),
        (online, tr!("{n} online" | "{n} online" % online)),
        (unchecked, tr!("{n} not checked" | "{n} not checked" % unchecked)),
        (uncheckable, tr!("{n} cannot be checked" | "{n} cannot be checked" % uncheckable)),
    ];
    let mut states: Vec<String> =
        states.into_iter().filter(|(count, _)| *count > 0).map(|(_, text)| text.to_string()).collect();
    if states.len() > 1 {
        let last = states.pop().unwrap_or_default();
        let previous = states.pop().unwrap_or_default();
        states.push(tr!("{} and {}", previous, last).to_string());
    }
    states.join(", ")
}

/// What gives a row its color: green if all its links are online, red if none is, and
/// yellow if only some are. There's none while it isn't known.
fn row_state(online: i64, offline: i64, total: i64, enabled: bool) -> RowState {
    match (online, offline) {
        _ if !enabled => RowState::Disabled,
        (0, 0) => RowState::Waiting,
        (online, _) if online == total => RowState::Finished,
        (_, offline) if offline == total => RowState::Failed,
        (_, 0) => RowState::Waiting,
        _ => RowState::Stopped,
    }
}

fn variant_icon_key(link: &Value) -> String {
    get_str_at(link, "variant/iconKey")
}

/// Gets an icon in the background, unless it's there. Most of those of the variants
/// are made by JDownloader, and can't come with this program.
fn fetch_variant_icon(api: &Arc<JdApi>, fetching: &Arc<Mutex<HashSet<String>>>, key: &str) {
    if key.is_empty()
        || crate::gui::remote_icon::resolve(key).is_some()
        || !fetching.lock().unwrap().insert(key.to_string())
    {
        return;
    }
    let (api, fetching, key) = (api.clone(), fetching.clone(), key.to_string());
    std::thread::spawn(move || {
        if let Err(e) = crate::gui::remote_icon::fetch(&api, &key) {
            log::warn!("variant icon for {}: {}", key, e);
        }
        fetching.lock().unwrap().remove(&key);
    });
}

fn collected_link(link: &Value) -> DownloadRow {
    let mut row = row_from_json(link, RowState::Waiting);
    row.online = is_online(link);
    row.uncheckable = get_str_at(link, "availability").eq_ignore_ascii_case("TEMP_UNKNOWN");
    // It keeps its id in the downloads, and so its tags and its hash.
    row.tags = crate::gui::link_tags::of(&row.uuid);
    (row.hash, row.hash_status) = crate::gui::file_hash::of(&row.uuid);
    row.state = row_state((row.online == Some(true)).into(), (row.online == Some(false)).into(), 1, row.enabled);
    row.size_text = format_size_jd(row.bytes_total);
    row.status = link_availability(row.online).text;
    let id = get_str_at(link, "variant/id");
    row.variant = (!id.is_empty()).then(|| Variant {
        id,
        name: crate::gui::media_format::variant_name(&get_str_at(link, "variant/name")),
        icon: crate::gui::remote_icon::resolve(&variant_icon_key(link)),
    });
    row
}

/// `links` are those of the package.
fn collected_package(package: &Value, links: &[&DownloadRow]) -> PackageRow {
    let count = |online: bool| links.iter().filter(|link| link.online == Some(online)).count() as i64;
    let mut row = package_row_from_json(package, RowState::Waiting);
    row.child_count = links.len() as i64;
    row.set_links(links);
    (row.online_count, row.offline_count) = (count(true), count(false));
    // Like in the downloads, it's enabled while any of its links is.
    let enabled = links.is_empty() || links.iter().any(|link| link.enabled);
    row.state = row_state(row.online_count, row.offline_count, row.child_count, enabled);
    row.size_text = format_size_jd(row.bytes_total);
    let uncheckable = links.iter().filter(|link| link.uncheckable).count() as i64;
    row.status = availability_summary(row.online_count, row.offline_count, uncheckable, row.child_count);
    // When the first one was.
    if let Some(first) = links.iter().filter(|link| link.added > 0).min_by_key(|link| link.added) {
        (row.added, row.added_text) = (first.added, first.added_text.clone());
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_the_availability() {
        assert_eq!(availability_summary(4, 6, 1, 12), "6 offline, 4 online, 1 not checked and 1 cannot be checked");
        assert_eq!(availability_summary(1, 0, 0, 1), "1 online");
        assert_eq!(availability_summary(0, 0, 0, 2), "2 not checked");
    }

    #[test]
    fn color_tells_the_availability() {
        assert_eq!(row_state(3, 0, 3, true), RowState::Finished);
        assert_eq!(row_state(0, 2, 2, true), RowState::Failed);
        assert_eq!(row_state(1, 1, 2, true), RowState::Stopped);
        // With some to check.
        assert_eq!(row_state(0, 1, 2, true), RowState::Stopped);
        assert_eq!(row_state(1, 0, 2, true), RowState::Waiting);
        assert_eq!(row_state(0, 0, 2, true), RowState::Waiting);
        assert_eq!(row_state(2, 0, 2, false), RowState::Disabled);
    }
}
