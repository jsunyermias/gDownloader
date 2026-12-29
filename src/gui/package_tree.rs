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
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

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
///
/// When a changed item's `keep_in_place` (given the old and new item) returns true, its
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

    /// Repaints all of them.
    pub fn update_all(&self) {
        let cells: Vec<_> = self.0.borrow().values().cloned().collect();
        for (row, update) in cells {
            update(&row);
        }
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
        filters: (gtk4::Filter, gtk4::Filter),
        sorters: (gtk4::Sorter, gtk4::Sorter),
    ) -> Self {
        let arranged = |model: gio::ListModel, filter: gtk4::Filter, sorter: gtk4::Sorter| -> gio::ListModel {
            let model = gtk4::FilterListModel::new(Some(model), Some(filter));
            gtk4::SortListModel::new(Some(model), Some(sorter)).upcast()
        };
        let (package_filter, link_filter) = filters;
        let (package_sorter, link_sorter) = sorters;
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

thread_local! {
    /// The last package that was expanded, and when, for its links to appear smoothly.
    static LAST_EXPANDED: RefCell<Option<(gtk4::TreeListRow, Instant)>> = const { RefCell::new(None) };
}

/// Whether `row` is a link that is seen because its package has just been expanded.
fn is_appearing(row: &gtk4::TreeListRow) -> bool {
    let package = row.parent();
    LAST_EXPANDED.with_borrow(|last| {
        last.as_ref().is_some_and(|(row, when)| Some(row) == package.as_ref() && when.elapsed() < Duration::from_millis(100))
    })
}

/// Makes the links that have just been shown appear, which the style sheet does.
fn appear(list_item: &gtk4::ListItem) {
    const APPEARING: &str = "appearing";
    let is_link = list_item.item().and_downcast::<gtk4::TreeListRow>().is_some_and(|row| is_appearing(&row));
    let Some(widget) = crate::gui::cells::row_progress::row_widget(list_item).filter(|_| is_link) else {
        return;
    };
    widget.add_css_class(APPEARING);
    let widget = widget.downgrade();
    glib::timeout_add_local_once(Duration::from_millis(300), move || {
        if let Some(widget) = widget.upgrade() {
            widget.remove_css_class(APPEARING);
        }
    });
}

/// The arrow of `button`, which the style sheet turns.
fn turn(button: &gtk4::Button, expanded: bool) {
    if expanded {
        button.add_css_class("expanded");
    } else {
        button.remove_css_class("expanded");
    }
}

/// Appends the column with the button that expands and collapses each package, at the
/// end of its row.
pub(crate) fn append_expander_column(view: &gtk4::ColumnView) -> gtk4::ColumnViewColumn {
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        let button = gtk4::Button::from_icon_name("pan-down-symbolic");
        button.add_css_class("flat");
        button.add_css_class("circular");
        button.add_css_class("expander-button");
        button.set_halign(gtk4::Align::Center);
        button.set_valign(gtk4::Align::Center);
        // The keyboard expands rows through the name column's `TreeExpander`.
        button.set_can_focus(false);
        let item = list_item.downgrade();
        button.connect_clicked(move |_| {
            let row = item.upgrade().and_then(|item| item.item()).and_downcast::<gtk4::TreeListRow>();
            if let Some(row) = row {
                row.set_expanded(!row.is_expanded());
            }
        });
        list_item.set_child(Some(&button));
    });
    // Keeps the arrow of each bound button in step with its row.
    type Handler = (gtk4::TreeListRow, glib::SignalHandlerId);
    let bindings: Rc<RefCell<HashMap<gtk4::ListItem, Handler>>> = Rc::default();
    factory.connect_bind({
        let bindings = bindings.clone();
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let button = list_item.child().and_downcast::<gtk4::Button>();
            let row = list_item.item().and_downcast::<gtk4::TreeListRow>();
            let Some((button, row)) = button.zip(row) else {
                return;
            };
            button.set_visible(row.depth() == 0);
            // At once, as the row was of another package.
            button.remove_css_class("turning");
            turn(&button, row.is_expanded());
            let button = button.downgrade();
            let handler = row.connect_expanded_notify(move |row| {
                if row.is_expanded() {
                    LAST_EXPANDED.set(Some((row.clone(), Instant::now())));
                }
                if let Some(button) = button.upgrade() {
                    button.add_css_class("turning");
                    turn(&button, row.is_expanded());
                }
            });
            if let Some((old, handler)) = bindings.borrow_mut().insert(list_item.clone(), (row, handler)) {
                old.disconnect(handler);
            }
        }
    });
    factory.connect_unbind(move |_, list_item| {
        let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
        if let Some((row, handler)) = bindings.borrow_mut().remove(list_item) {
            row.disconnect(handler);
        }
    });
    let col = gtk4::ColumnViewColumn::new(None, Some(factory));
    col.set_fixed_width(44);
    view.append_column(&col);
    col
}

/// CSS classes for the place of a row in its block: a package and, while it's
/// expanded, its links, the last of which is also marked.
const BLOCK_START: &str = "block-start";
const BLOCK_MIDDLE: &str = "block-middle";
const BLOCK_END: &str = "block-end";

/// The `BLOCK_*` classes of `row`, none for a package on its own.
fn block_classes(row: &gtk4::TreeListRow) -> &'static [&'static str] {
    if let Some(package) = row.parent() {
        let links = package.children().map_or(0, |links| links.n_items());
        let is_last = row.position() == package.position() + links;
        return if is_last { &[BLOCK_MIDDLE, BLOCK_END] } else { &[BLOCK_MIDDLE] };
    }
    let has_links = row.children().is_some_and(|links| links.n_items() > 0);
    if row.is_expanded() && has_links { &[BLOCK_START] } else { &[] }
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
            // Once it's in the view, and it's known what was expanded.
            let is_link = list_item.item().and_downcast::<gtk4::TreeListRow>().is_some_and(|row| row.depth() > 0);
            if is_link {
                let list_item = list_item.clone();
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    appear(&list_item);
                    glib::ControlFlow::Break
                });
            }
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
    // With two lines, those of the links go on over the empty cell at the end, which the
    // style sheet does with a margin.
    if let Some(cell) = list_item.child().and_then(|child| child.parent()) {
        cell.set_overflow(gtk4::Overflow::Visible);
    }
    let row = list_item.item().and_downcast::<gtk4::TreeListRow>();
    let classes = row.as_ref().map_or(&[][..], block_classes);
    for candidate in [BLOCK_START, BLOCK_MIDDLE, BLOCK_END] {
        if classes.contains(&candidate) {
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
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        label.set_has_tooltip(true);
        // See `set_two_lines`.
        let text = gtk4::Grid::builder().column_spacing(6).row_spacing(2).hexpand(true).valign(gtk4::Align::Center).build();
        hbox.append(&icon_overlay);
        hbox.append(&text);
        text.attach(&label, 0, 0, 1, 1);
        // See `set_row_name`.
        let count = gtk4::Label::new(None);
        count.add_css_class("row-count");
        count.add_css_class("numeric");
        count.set_visible(false);
        text.attach(&count, 1, 0, 1, 1);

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
            let Some(label) = row_name(list_item) else {
                return;
            };
            if tree_row.depth() == 0 {
                let uuid = package_uuid(&obj.borrow::<P>());
                let desired = expanded_state.borrow().get(&uuid).copied().unwrap_or(false);
                if tree_row.is_expanded() != desired {
                    // Deferred to idle: this bind is itself running as GTK
                    // processes the items-changed that just recreated this
                    // row (e.g. a package's fields changed, so its store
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

/// The name in a row of a column built by [`build_name_column`].
pub(crate) fn row_name(list_item: &gtk4::ListItem) -> Option<gtk4::Label> {
    let expander = list_item.child().and_downcast::<gtk4::TreeExpander>()?;
    find_icon_overlay(&expander.child()?)?.next_sibling()?.first_child().and_downcast()
}

/// What goes below the names while the rows have two lines, for when there is little space.
pub(crate) struct SecondLine {
    pub is_on: Rc<Cell<bool>>,
    pub build: Box<dyn Fn() -> gtk4::Widget>,
    /// Fills what `build` returned.
    pub show: Box<dyn Fn(&gtk4::Widget, &glib::BoxedAnyObject)>,
}

/// Adds the second line to a row of a column built by [`build_name_column`], hidden.
pub(crate) fn add_second_line(list_item: &gtk4::ListItem, line: &gtk4::Widget) {
    let Some(text) = row_name(list_item).and_then(|name| name.parent()).and_downcast::<gtk4::Grid>() else {
        return;
    };
    line.set_visible(false);
    line.set_hexpand(true);
    line.add_css_class("second-line");
    text.attach(line, 1, 1, 1, 1);
}

/// Gives the name the whole width of the row, with the count of files and `line` below,
/// or puts the count after the name again. To call after [`set_row_name`].
pub(crate) fn show_second_line(list_item: &gtk4::ListItem, line: &SecondLine, row: &glib::BoxedAnyObject) {
    let Some(name) = row_name(list_item) else {
        return;
    };
    let grid = name.parent().and_downcast::<gtk4::Grid>();
    let count = name.next_sibling();
    let widget = count.as_ref().and_then(|count| count.next_sibling());
    let Some(((grid, count), widget)) = grid.zip(count).zip(widget) else {
        return;
    };
    let is_on = line.is_on.get();
    let cell = |widget: &gtk4::Widget| {
        let layout = grid.layout_manager()?;
        layout.layout_child(widget).downcast::<gtk4::GridLayoutChild>().ok()
    };
    // Links have no count before it.
    if let Some(line) = cell(&widget) {
        let has_count = count.get_visible();
        line.set_column(if has_count { 1 } else { 0 });
        line.set_column_span(if has_count { 1 } else { 2 });
    }
    if widget.get_visible() != is_on {
        widget.set_visible(is_on);
        if let Some((name, count)) = cell(name.upcast_ref()).zip(cell(&count)) {
            name.set_column_span(if is_on { 2 } else { 1 });
            count.set_column(if is_on { 0 } else { 1 });
            count.set_row(if is_on { 1 } else { 0 });
        }
    }
    if is_on {
        (line.show)(&widget, row);
    }
}

/// Changes the name shown in a row of a column built by [`build_name_column`],
/// and, if it's a package, `files`, which tells how many it has, at the end of the
/// column.
pub(crate) fn set_row_name(list_item: &gtk4::ListItem, name: &str, files: Option<&str>) {
    let Some(label) = row_name(list_item) else {
        return;
    };
    label.set_text(name);
    label.set_tooltip_text(Some(name));
    if let Some(count) = label.next_sibling().and_downcast::<gtk4::Label>() {
        count.set_visible(files.is_some());
        count.set_text(files.unwrap_or_default());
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
        sync_store_keep_expanded(&store, new.to_vec(), |item| item.0, |_, _| false, |_| {});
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
