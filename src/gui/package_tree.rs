//! Shared scaffolding for the package/link tree views used by the Downloads
//! and Link Grabber panels: both show a `GtkColumnView` over a
//! `GtkTreeListModel` of collapsible package rows, each with its own child
//! store of link rows, and persist each package's expand/collapse state
//! across refreshes. This module holds the parts of that plumbing which
//! don't depend on either panel's specific row types.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::package_info::PackageSections;

/// Returns the item at `list_item`'s position unwrapped from its
/// `TreeListRow`, along with the row itself (for depth/expander access).
pub(crate) fn tree_item(list_item: &gtk4::ListItem) -> Option<(gtk4::TreeListRow, glib::BoxedAnyObject)> {
    let tree_row = list_item.item().and_downcast::<gtk4::TreeListRow>()?;
    let obj = tree_row.item()?.downcast::<glib::BoxedAnyObject>().ok()?;
    Some((tree_row, obj))
}

/// Resolves the open/closed package icon for a given expand state, mirroring
/// JDownloader's own package row icon.
pub(crate) fn package_icon(expanded: bool) -> gio::Icon {
    crate::gui::jd_icon::resolve(if expanded {
        crate::gui::icon_key::ICON_PACKAGE_OPEN
    } else {
        crate::gui::icon_key::ICON_PACKAGE_CLOSED
    })
}

/// Makes `store`, of boxed `T`s, hold `new_items`, which it already has when
/// their `key` is the same. Only touches the rows that are new, gone, moved or
/// changed, so the others keep their selection and the view its place.
pub(crate) fn sync_store<T, K>(store: &gio::ListStore, new_items: Vec<T>, key: impl Fn(&T) -> K)
where
    T: PartialEq + 'static,
    K: Eq + Hash,
{
    sync_store_keep_expanded(store, new_items, key, |_, _| false, |_| {});
}

/// Like [`sync_store`], but for a *package*-level top store: when a changed
/// item's `keep_in_place` (given the old and new item) returns true, its
/// `BoxedAnyObject` is mutated in place (`glib::BoxedAnyObject::replace`)
/// instead of being spliced in as a new one.
///
/// GTK's `GtkTreeListModel` has no lighter-weight "this item's value
/// changed but it's still the same node" signal — any splice at a position
/// (even replacing an item with an equal-`key` one) makes it discard that
/// row's expanded state and cached child model outright. For a package
/// that's currently expanded, that meant every refresh which changed so
/// much as its size/speed/status text (i.e. constantly, while downloading)
/// silently collapsed it again. Mutating in place instead means the
/// package's own row doesn't get a fresh `connect_bind` on every tick while
/// expanded (its children, which live in their own store, keep updating
/// live regardless) — `on_kept_in_place` is the caller's hook to repaint
/// that row's already-bound widgets some other way (see
/// [`LiveCells`]), so the row doesn't go visually stale for as long
/// as it stays expanded.
///
/// `keep_in_place` gets both the old and new item (not just "is this
/// expanded?") so callers can force a real splice on a significant
/// transition even while expanded: a genuine
/// rebind is the one path guaranteed to repaint correctly, so it's worth
/// paying for occasionally, on transitions that matter, rather than always
/// trusting every column's own live-refresh registry to have a widget
/// registered for this exact uuid at this exact moment.
pub(crate) fn sync_store_keep_expanded<T, K>(
    store: &gio::ListStore,
    new_items: Vec<T>,
    key: impl Fn(&T) -> K,
    keep_in_place: impl Fn(&T, &T) -> bool,
    on_kept_in_place: impl Fn(&glib::BoxedAnyObject),
) where
    T: PartialEq + 'static,
    K: Eq + Hash,
{
    let new_positions: HashMap<K, usize> =
        new_items.iter().enumerate().map(|(pos, item)| (key(item), pos)).collect();
    // Where each row goes, `None` for those that are gone.
    let mut rows: Vec<Option<usize>> = store
        .iter::<glib::BoxedAnyObject>()
        .flatten()
        .map(|row| new_positions.get(&key(&row.borrow::<T>())).copied())
        .collect();

    let mut end = rows.len();
    while end > 0 {
        let start = rows[..end].iter().rposition(|row| row.is_some()).map_or(0, |pos| pos + 1);
        if start < end {
            store.splice(start as u32, (end - start) as u32, &[] as &[glib::BoxedAnyObject]);
        }
        end = start.saturating_sub(1);
    }
    rows.retain(Option::is_some);

    // Only as many as needed are moved, as the others keep their place then.
    let mut rows: Vec<usize> = rows.into_iter().flatten().collect();
    let in_order = longest_increasing(&rows);
    if in_order.len() < rows.len() {
        let mut moved = Vec::new();
        for pos in (0..rows.len()).rev() {
            if in_order.binary_search(&rows[pos]).is_err() {
                if let Some(row) = store.item(pos as u32) {
                    moved.push((rows.remove(pos), row));
                    store.remove(pos as u32);
                }
            }
        }
        for (new_position, row) in moved {
            let pos = rows.partition_point(|other| *other < new_position);
            rows.insert(pos, new_position);
            store.insert(pos as u32, &row);
        }
    }

    let mut kept = rows.into_iter().peekable();
    let mut added: Vec<glib::BoxedAnyObject> = Vec::new();
    let insert = |added: &mut Vec<glib::BoxedAnyObject>, end: usize| {
        if !added.is_empty() {
            store.splice((end - added.len()) as u32, 0, added);
            added.clear();
        }
    };
    let count = new_items.len();
    for (pos, new_item) in new_items.into_iter().enumerate() {
        if kept.next_if_eq(&pos).is_none() {
            added.push(glib::BoxedAnyObject::new(new_item));
            continue;
        }
        insert(&mut added, pos);
        let Some(row) = store.item(pos as u32).and_downcast::<glib::BoxedAnyObject>() else {
            continue;
        };
        let (changed, keep) = {
            let old_item = row.borrow::<T>();
            (*old_item != new_item, keep_in_place(&old_item, &new_item))
        };
        if changed && keep {
            row.replace(new_item);
            on_kept_in_place(&row);
        } else if changed {
            store.splice(pos as u32, 1, &[glib::BoxedAnyObject::new(new_item)]);
        }
    }
    insert(&mut added, count);
}

/// The longest part of `values`, which are all different, that is in order
/// already, not necessarily contiguous.
fn longest_increasing(values: &[usize]) -> Vec<usize> {
    // The indices of the smallest value that ends a part of each length, and of
    // the value before each one in its part.
    let mut ends: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let length = ends.partition_point(|end| values[*end] < *value);
        previous.push(length.checked_sub(1).map(|shorter| ends[shorter]));
        match ends.get_mut(length) {
            Some(end) => *end = index,
            None => ends.push(index),
        }
    }
    let mut longest: Vec<usize> =
        std::iter::successors(ends.last().copied(), |index| previous[*index]).map(|index| values[index]).collect();
    longest.reverse();
    longest
}

/// The rows on screen of a column and how to repaint each when its item changes
/// in place (see [`sync_store_keep_expanded`]). Filled by the column's
/// `connect_bind` and emptied by its `connect_unbind`.
#[derive(Clone, Default)]
pub(crate) struct LiveCells(Rc<RefCell<HashMap<gtk4::ListItem, LiveCell>>>);

type LiveCell = (glib::BoxedAnyObject, Rc<dyn Fn(&glib::BoxedAnyObject)>);

impl LiveCells {
    /// Paints the cell of `list_item`, which shows `row`, with `update`, now
    /// and whenever it changes.
    pub fn bind(
        &self,
        list_item: &gtk4::ListItem,
        row: glib::BoxedAnyObject,
        update: impl Fn(&glib::BoxedAnyObject) + 'static,
    ) {
        update(&row);
        self.0.borrow_mut().insert(list_item.clone(), (row, Rc::new(update)));
    }

    pub fn unbind(&self, list_item: &gtk4::ListItem) {
        self.0.borrow_mut().remove(list_item);
    }

    pub fn update(&self, row: &glib::BoxedAnyObject) {
        let updates: Vec<_> = self
            .0
            .borrow()
            .values()
            .filter(|(shown, _)| shown == row)
            .map(|(_, update)| update.clone())
            .collect();
        for update in updates {
            update(row);
        }
    }
}

/// The tree scaffolding shared by the Downloads and Link Grabber panels:
/// a top-level store of package rows, each package's child store of link
/// rows (lazily created, keyed by package uuid), the `MultiSelection` (over
/// a `TreeListModel`) built from them, and the persisted expand/collapse
/// state consulted by [`sync_store_keep_expanded`] and by the name column
/// built by [`build_name_column`].
pub(crate) struct PackageTree {
    pub store: gio::ListStore,
    /// The packages of `store` that pass the filter, sorted.
    pub shown: gio::ListModel,
    pub child_stores: Rc<RefCell<HashMap<i64, gio::ListStore>>>,
    pub expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
    pub selection: gtk4::MultiSelection,
}

impl PackageTree {
    /// `config_key` is the `crate::config` expand-state namespace
    /// (`"downloads"` / `"linkgrabber"`); `uuid_of` extracts a package row's
    /// uuid from its `BoxedAnyObject` — the `TreeListModel`'s child-model
    /// lookup needs it to key `child_stores`, but GTK's create-fn type-erases
    /// the item to `glib::Object`, so the concrete package row type `P` has
    /// to be threaded through as a generic parameter here. `filters` and
    /// `sorters` are for the packages and for the links.
    pub(crate) fn build<P: 'static>(
        config_key: &'static str,
        uuid_of: impl Fn(&P) -> i64 + 'static,
        filters: Option<(gtk4::Filter, gtk4::Filter)>,
        sorters: Option<(gtk4::Sorter, gtk4::Sorter)>,
    ) -> Self {
        let arranged = |model: gio::ListModel, filter: Option<gtk4::Filter>, sorter: Option<gtk4::Sorter>| {
            let model = match filter {
                Some(filter) => gtk4::FilterListModel::new(Some(model), Some(filter)).upcast(),
                None => model,
            };
            match sorter {
                Some(sorter) => gtk4::SortListModel::new(Some(model), Some(sorter)).upcast(),
                None => model,
            }
        };
        let (package_filter, link_filter) = filters.unzip();
        let (package_sorter, link_sorter) = sorters.unzip();
        let store = gio::ListStore::builder()
            .item_type(glib::BoxedAnyObject::static_type())
            .build();

        let child_stores: Rc<RefCell<HashMap<i64, gio::ListStore>>> =
            Rc::new(RefCell::new(HashMap::new()));

        // Remembers each package's expand/collapse state across refreshes
        // (packages start collapsed, like JDownloader).
        let expanded_state: Rc<RefCell<HashMap<i64, bool>>> =
            Rc::new(RefCell::new(crate::config::get_expanded_map(config_key)));

        let shown = arranged(store.clone().upcast(), package_filter, package_sorter);
        let tree_model = {
            let child_stores = child_stores.clone();
            gtk4::TreeListModel::new(shown.clone(), false, false, move |item| {
                let obj = item.downcast_ref::<glib::BoxedAnyObject>()?;
                let borrowed = obj.try_borrow::<P>().ok()?;
                let uuid = uuid_of(&borrowed);
                let child = child_stores
                    .borrow_mut()
                    .entry(uuid)
                    .or_insert_with(|| {
                        gio::ListStore::builder()
                            .item_type(glib::BoxedAnyObject::static_type())
                            .build()
                    })
                    .clone();
                Some(arranged(child.upcast(), link_filter.clone(), link_sorter.clone()))
            })
        };

        let selection = gtk4::MultiSelection::new(Some(tree_model));

        Self {
            store,
            shown,
            child_stores,
            expanded_state,
            selection,
        }
    }
}

/// Where a column's data sits, for [`align_header`].
pub(crate) enum HeaderAlign {
    /// Starts this many pixels after the cell's own start.
    Start(i32),
    End,
}

/// Lines `col`'s title up with its data. `GtkColumnView` always puts titles at
/// the start and has no API to change it, so this reaches for the title's
/// label inside `view`'s header row. `col` must already be in `view`.
pub(crate) fn align_header(
    view: &gtk4::ColumnView,
    col: &gtk4::ColumnViewColumn,
    align: HeaderAlign,
) {
    fn find_label(widget: &gtk4::Widget, text: &str) -> Option<gtk4::Label> {
        if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
            return (label.text() == text).then(|| label.clone());
        }
        std::iter::successors(widget.first_child(), |child| child.next_sibling())
            .find_map(|child| find_label(&child, text))
    }
    let title = col.title().unwrap_or_default();
    let Some(label) = view.first_child().and_then(|header| find_label(&header, &title)) else {
        log::warn!("no header found for column {}", title);
        return;
    };
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    match align {
        HeaderAlign::Start(offset) => label.set_margin_start(offset),
        HeaderAlign::End => {
            label.set_hexpand(true);
            label.set_xalign(1.0);
        }
    }
}

/// Distance from the start of the name column to a package's name: the
/// package icon.
pub(crate) const NAME_OFFSET: i32 = 22;

fn expander_icon(expanded: bool) -> &'static str {
    if expanded { "pan-up-symbolic" } else { "pan-down-symbolic" }
}

/// Appends the column with the button that expands and collapses each package
/// and link, at the end of its row. It also keeps the last title clear of the
/// "choose visible columns" button.
pub(crate) fn append_expander_column(
    view: &gtk4::ColumnView,
    sections: &PackageSections,
) -> gtk4::ColumnViewColumn {
    let factory = gtk4::SignalListItemFactory::new();
    let toggled = sections.clone();
    factory.connect_setup(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        let button = gtk4::Button::new();
        button.add_css_class("flat");
        button.add_css_class("circular");
        button.add_css_class("expander-button");
        button.set_halign(gtk4::Align::Center);
        button.set_valign(gtk4::Align::Center);
        // The keyboard expands rows through the name column's `TreeExpander`.
        button.set_can_focus(false);
        let (item, sections) = (list_item.downgrade(), toggled.clone());
        button.connect_clicked(move |_| {
            let row = item.upgrade().and_then(|item| item.item()).and_downcast::<gtk4::TreeListRow>();
            if let Some(row) = row {
                sections.toggle(&row);
            }
        });
        list_item.set_child(Some(&button));
    });
    // Keeps each bound button's icon in step with its row.
    let bindings: Rc<RefCell<HashMap<gtk4::ListItem, glib::Binding>>> = Rc::default();
    // The same for the links.
    let links: Rc<RefCell<HashMap<gtk4::ListItem, gtk4::Button>>> = Rc::default();
    sections.connect_open_changed({
        let (links, sections) = (links.clone(), sections.downgrade());
        move || {
            let Some(sections) = sections.upgrade() else {
                return;
            };
            for (list_item, button) in links.borrow().iter() {
                if let Some(row) = list_item.item().and_downcast::<gtk4::TreeListRow>() {
                    button.set_icon_name(expander_icon(sections.is_open(&row)));
                }
            }
        }
    });
    factory.connect_bind({
        let (bindings, links, sections) = (bindings.clone(), links.clone(), sections.clone());
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let Some(button) = list_item.child().and_downcast::<gtk4::Button>() else {
                return;
            };
            let Some(row) = list_item.item().and_downcast::<gtk4::TreeListRow>() else {
                return;
            };
            if row.depth() > 0 {
                button.set_icon_name(expander_icon(sections.is_open(&row)));
                links.borrow_mut().insert(list_item.clone(), button);
                return;
            }
            let binding = row
                .bind_property("expanded", &button, "icon-name")
                .transform_to(|_, expanded: bool| {
                    Some(expander_icon(expanded))
                })
                .sync_create()
                .build();
            if let Some(old) = bindings.borrow_mut().insert(list_item.clone(), binding) {
                old.unbind();
            }
        }
    });
    factory.connect_unbind(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        if let Some(binding) = bindings.borrow_mut().remove(list_item) {
            binding.unbind();
        }
        links.borrow_mut().remove(list_item);
    });
    let col = gtk4::ColumnViewColumn::new(None, Some(factory));
    col.set_fixed_width(44);
    view.append_column(&col);
    col
}

/// CSS classes for the place of a row in its block: a package and, while it's
/// expanded, its links, which are followed by a footer (see `package_info`).
const BLOCK_START: &str = "block-start";
const BLOCK_MIDDLE: &str = "block-middle";
/// For the row that isn't one, at the end of the table (see `package_info`).
const TAIL: &str = "tail";

/// The `BLOCK_*` class of `row`, or `None` for a package on its own.
fn block_class(row: &gtk4::TreeListRow) -> Option<&'static str> {
    if row.depth() > 0 {
        return Some(BLOCK_MIDDLE);
    }
    let has_links = row.children().is_some_and(|links| links.n_items() > 0);
    (row.is_expanded() && has_links).then_some(BLOCK_START)
}

/// Keeps the rows of `view` marked with their `BLOCK_*` class, so that the
/// style sheet can join each package with its links. `name_column` must be
/// built by [`build_name_column`], and `view` must have its model already.
pub(crate) fn mark_blocks(view: &gtk4::ColumnView, name_column: &gtk4::ColumnViewColumn) {
    let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() else {
        return;
    };
    let bound: Rc<RefCell<HashSet<gtk4::ListItem>>> = Rc::default();
    let scheduled = Rc::new(Cell::new(false));
    // A row's place may change without the row itself changing (e.g. a link
    // added after it), so all rows on screen are checked every time. Once the
    // list is done updating, and with a priority that beats the next redraw.
    let schedule = {
        let bound = bound.clone();
        move || {
            if scheduled.replace(true) {
                return;
            }
            let (bound, scheduled) = (bound.clone(), scheduled.clone());
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                scheduled.set(false);
                for list_item in bound.borrow().iter() {
                    mark_block(list_item);
                }
                glib::ControlFlow::Break
            });
        }
    };
    factory.connect_bind({
        let (bound, schedule) = (bound.clone(), schedule.clone());
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            bound.borrow_mut().insert(list_item.clone());
            schedule();
        }
    });
    factory.connect_unbind(move |_, list_item| {
        bound.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
    });
    if let Some(model) = view.model() {
        model.connect_items_changed(move |_, _, _, _| schedule());
    }
}

fn mark_block(list_item: &gtk4::ListItem) {
    // Not in the view (yet): see `cells::row_progress::row_widget`.
    let Some(widget) = crate::gui::cells::row_progress::row_widget(list_item) else {
        return;
    };
    let item = list_item.item();
    let class = match item.and_downcast::<gtk4::TreeListRow>() {
        Some(row) => block_class(&row),
        None => Some(TAIL),
    };
    // Otherwise they would give the row its height. The table itself only
    // changes them along with the columns.
    let is_tail = class == Some(TAIL);
    if is_tail != widget.has_css_class(TAIL) {
        let mut cell = widget.first_child();
        while let Some(widget) = cell {
            widget.set_visible(!is_tail);
            cell = widget.next_sibling();
        }
    }
    for candidate in [BLOCK_START, BLOCK_MIDDLE, TAIL] {
        if class == Some(candidate) {
            widget.add_css_class(candidate);
        } else {
            widget.remove_css_class(candidate);
        }
    }
}

/// A child row's icon/label accessors, as passed to [`build_name_column`].
pub(crate) type ChildAccessors<C> = (fn(&C) -> &gio::Icon, fn(&C) -> &str);

/// Builds the tree's leading name column: a `GtkTreeExpander` (indentation and
/// keyboard shortcuts) wrapping an icon + label, showing `package_icon`/
/// `package_name` for package rows (depth 0, row type `P`) and `child_icon`/
/// `child_label` for child rows (depth 1, row type `C`).
///
/// Also owns the expand/collapse persistence dance: restoring each package's
/// saved expand state (deferred to idle, since this bind can itself be
/// running mid-update — see the inline comment) and saving it back (to both
/// `expanded_state` and `crate::config`) whenever the user toggles a row.
pub(crate) fn build_name_column<P: 'static, C: 'static>(
    title: &str,
    min_width: i32,
    config_key: &'static str,
    expanded_state: Rc<RefCell<HashMap<i64, bool>>>,
    package_uuid: fn(&P) -> i64,
    package_name: fn(&P) -> &str,
    child_accessors: ChildAccessors<C>,
) -> gtk4::ColumnViewColumn {
    let (child_icon, child_label) = child_accessors;
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        hbox.set_halign(gtk4::Align::Fill);
        hbox.set_hexpand(true);
        let icon = gtk4::Image::new();
        icon.add_css_class("row-icon");
        // See `row_emblem`.
        let emblem = gtk4::Image::new();
        emblem.add_css_class("row-emblem");
        emblem.set_halign(gtk4::Align::End);
        emblem.set_valign(gtk4::Align::End);
        emblem.set_visible(false);
        let icon_overlay = gtk4::Overlay::new();
        icon_overlay.set_valign(gtk4::Align::Center);
        icon_overlay.set_child(Some(&icon));
        icon_overlay.add_overlay(&emblem);
        let label = gtk4::Label::new(None);
        label.set_halign(gtk4::Align::Fill);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        label.set_has_tooltip(true);
        hbox.append(&icon_overlay);
        hbox.append(&label);
        // See `row_name`.
        let entry = gtk4::Entry::new();
        entry.set_hexpand(true);
        entry.set_width_chars(1);
        entry.set_visible(false);
        hbox.append(&entry);
        // See `set_row_name`.
        let count = gtk4::Label::new(None);
        count.add_css_class("row-count");
        count.add_css_class("numeric");
        count.set_visible(false);
        hbox.append(&count);

        let expander = gtk4::TreeExpander::new();
        expander.set_hexpand(true);
        expander.set_child(Some(&hbox));
        // The button to expand is at the end of the row instead (see
        // `append_expander_column`).
        expander.set_hide_expander(true);
        expander.set_indent_for_icon(false);

        list_item.set_child(Some(&expander));
    });
    factory.connect_bind({
        let expanded_state = expanded_state.clone();
        move |_, list_item| {
            let expanded_state = expanded_state.clone();
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let Some(tree_row) = list_item.item().and_downcast::<gtk4::TreeListRow>() else {
                return;
            };
            let Some(obj) = tree_row
                .item()
                .and_then(|i| i.downcast::<glib::BoxedAnyObject>().ok())
            else {
                return;
            };
            let Some(expander) = list_item.child().and_downcast::<gtk4::TreeExpander>() else {
                return;
            };
            expander.set_list_row(Some(&tree_row));
            let Some(hbox) = expander.child().and_downcast::<gtk4::Box>() else {
                return;
            };
            let Some(icon_overlay) = find_icon_overlay(hbox.upcast_ref()) else {
                return;
            };
            let Some(icon) = icon_overlay.child().and_downcast::<gtk4::Image>() else {
                return;
            };
            let Some(label) = icon_overlay.next_sibling().and_downcast::<gtk4::Label>() else {
                return;
            };
            if tree_row.depth() == 0 {
                let uuid = package_uuid(&obj.borrow::<P>());
                let desired = expanded_state.borrow().get(&uuid).copied().unwrap_or(false);
                if tree_row.is_expanded() != desired {
                    // Deferred to idle: this bind is itself running as GTK
                    // processes the items-changed that just recreated this
                    // row (e.g. a package's fields changed, so `sync_store`
                    // replaced its list item). Expanding synchronously here
                    // re-enters the tree model mid-update and the row can
                    // end up visually collapsed anyway.
                    let deferred_row = tree_row.clone();
                    glib::source::idle_add_local_once(move || {
                        if deferred_row.is_expanded() != desired {
                            deferred_row.set_expanded(desired);
                        }
                    });
                }
                icon.set_from_gicon(&package_icon(tree_row.is_expanded()));
                tree_row.connect_expanded_notify({
                    let expanded_state = expanded_state.clone();
                    let icon = icon.clone();
                    move |row| {
                        // A row that is being replaced (its package changed)
                        // also reports itself as collapsed. That isn't the
                        // user's doing, and it's no longer expandable then.
                        if !row.is_expandable() {
                            return;
                        }
                        expanded_state.borrow_mut().insert(uuid, row.is_expanded());
                        crate::config::set_expanded(config_key, uuid, row.is_expanded());
                        icon.set_from_gicon(&package_icon(row.is_expanded()));
                    }
                });
                let pkg = obj.borrow::<P>();
                let name = package_name(&pkg);
                label.set_text(name);
                label.set_tooltip_text(Some(name));
            } else {
                let row = obj.borrow::<C>();
                icon.set_from_gicon(child_icon(&row));
                label.set_text(child_label(&row));
                label.set_tooltip_text(Some(child_label(&row)));
            }
        }
    });
    let col = gtk4::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_fixed_width(min_width);
    col.set_resizable(false);
    col.set_expand(true);
    col
}

/// The icon of a row, which may have a circle to select the row before it (see
/// `cells::selection_circle`).
fn find_icon_overlay(name_box: &gtk4::Widget) -> Option<gtk4::Overlay> {
    std::iter::successors(name_box.first_child(), |child| child.next_sibling())
        .find_map(|child| child.downcast().ok())
}

/// The emblem on the corner of a row's icon, hidden unless shown by the caller.
/// `list_item` must belong to a column built by [`build_name_column`].
pub(crate) fn row_emblem(list_item: &gtk4::ListItem) -> Option<gtk4::Image> {
    let expander = list_item.child().and_downcast::<gtk4::TreeExpander>()?;
    let icon_overlay = find_icon_overlay(&expander.child()?)?;
    icon_overlay.child()?.next_sibling().and_downcast()
}

/// The name in a row of a column built by [`build_name_column`], and the entry to
/// edit it, which is hidden unless shown by the caller.
pub(crate) fn row_name(list_item: &gtk4::ListItem) -> Option<(gtk4::Label, gtk4::Entry)> {
    let expander = list_item.child().and_downcast::<gtk4::TreeExpander>()?;
    let label = find_icon_overlay(&expander.child()?)?.next_sibling().and_downcast::<gtk4::Label>()?;
    let entry = label.next_sibling().and_downcast()?;
    Some((label, entry))
}

/// Changes the name shown in a row of a column built by [`build_name_column`],
/// and, if it's a package, how many of its files are finished and how many there
/// are, at the end of the column.
pub(crate) fn set_row_name(list_item: &gtk4::ListItem, name: &str, files: Option<(i64, i64)>) {
    let Some((label, entry)) = row_name(list_item) else {
        return;
    };
    label.set_text(name);
    label.set_tooltip_text(Some(name));
    if let Some(count) = entry.next_sibling().and_downcast::<gtk4::Label>() {
        count.set_visible(files.is_some());
        count.set_text(&files.map(|(finished, all)| format!("({finished}/{all})")).unwrap_or_default());
    }
}

/// Wraps a package table so that a placeholder with an "Add Links" button
/// shows in its place while `store` has no packages.
pub(crate) fn with_empty_state(
    table: &impl IsA<gtk4::Widget>,
    store: &gio::ListStore,
    icon_key: &str,
    title: &str,
) -> gtk4::Stack {
    let add_btn = gtk4::Button::with_label(tr!("Add Links").as_ref());
    add_btn.set_action_name(Some("win.add-links"));
    add_btn.set_halign(gtk4::Align::Center);
    add_btn.add_css_class("pill");
    add_btn.add_css_class("suggested-action");

    let empty = adw::StatusPage::new();
    empty.set_icon_name(crate::gui::jd_icon::symbolic_name(icon_key));
    empty.set_title(title);
    empty.set_child(Some(&add_btn));

    let stack = gtk4::Stack::new();
    stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
    stack.set_vexpand(true);
    stack.set_hexpand(true);
    stack.add_named(table, Some("table"));
    stack.add_named(&empty, Some("empty"));

    let update = {
        let stack = stack.clone();
        move |store: &gio::ListStore| {
            stack.set_visible_child_name(if store.n_items() == 0 { "empty" } else { "table" });
        }
    };
    update(store);
    store.connect_items_changed(move |store, _, _, _| update(store));
    stack
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes a store from `old` to `new`, of (key, value), and returns the
    /// changes it notified: position, removed and added.
    fn sync(old: &[(i64, i64)], new: &[(i64, i64)]) -> Vec<(u32, u32, u32)> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        for item in old {
            store.append(&glib::BoxedAnyObject::new(*item));
        }
        let changes: Rc<RefCell<Vec<_>>> = Rc::default();
        store.connect_items_changed({
            let changes = changes.clone();
            move |_, position, removed, added| changes.borrow_mut().push((position, removed, added))
        });
        sync_store(&store, new.to_vec(), |item| item.0);
        let result: Vec<(i64, i64)> = store
            .iter::<glib::BoxedAnyObject>()
            .flatten()
            .map(|row| *row.borrow::<(i64, i64)>())
            .collect();
        assert_eq!(result, new);
        changes.take()
    }

    #[test]
    fn sync_store_only_touches_what_changes() {
        let rows = [(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)];
        assert_eq!(sync(&rows, &rows), []);
        assert_eq!(sync(&[], &rows), [(0, 0, 5)]);
        assert_eq!(sync(&rows, &[]), [(0, 5, 0)]);
        assert_eq!(sync(&rows, &rows[..4]), [(4, 1, 0)]);
        assert_eq!(sync(&rows, &[(1, 0), (4, 0), (5, 0)]), [(1, 2, 0)]);
        assert_eq!(sync(&rows, &[(2, 0), (4, 0)]), [(4, 1, 0), (2, 1, 0), (0, 1, 0)]);
        assert_eq!(sync(&rows[..2], &rows), [(2, 0, 3)]);
        assert_eq!(sync(&[(1, 0), (5, 0)], &rows), [(1, 0, 3)]);
        assert_eq!(sync(&rows, &[(1, 0), (2, 9), (3, 0), (4, 0), (5, 0)]), [(1, 1, 1)]);
        // Moved.
        assert_eq!(sync(&rows, &[(2, 0), (3, 0), (4, 0), (5, 0), (1, 0)]), [(0, 1, 0), (4, 0, 1)]);
        assert_eq!(sync(&rows, &[(5, 0), (1, 0), (2, 0), (3, 0), (4, 0)]), [(4, 1, 0), (0, 0, 1)]);
        sync(&rows, &[(5, 0), (4, 0), (3, 0), (2, 0), (1, 0)]);
        sync(&rows, &[(5, 1), (7, 0), (1, 0), (8, 0), (9, 0), (3, 2), (6, 0)]);
    }
}
