//! The circles before the packages and links, to select several without the
//! keyboard, and the one that selects them all.
//!
//! They show and change the selection of the list, which is what the actions
//! are applied to. What's done to a package is done to all its links, so these
//! show up as selected with it even though their rows aren't.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::glib;

use super::row_progress::SELECTING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Unselected,
    /// A package with only some of its links selected.
    Partial,
    Selected,
}

/// Those on screen.
type Circles = Rc<RefCell<HashMap<gtk4::ListItem, gtk4::CheckButton>>>;

/// Adds a circle to the rows of `name_column`, which must have been built by
/// `package_tree::build_name_column`. They only show while `view` is [`SELECTING`].
pub fn add_to(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    name_column: &gtk4::ColumnViewColumn,
) {
    let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() else {
        return;
    };
    let circles = Circles::default();
    let update = {
        let (view, selection) = (view.downgrade(), selection.downgrade());
        move |list_item: &gtk4::ListItem, circle: &gtk4::CheckButton| {
            if let Some((view, slot)) = view.upgrade().zip(circle.parent()) {
                slot.set_visible(view.has_css_class(SELECTING));
            }
            let row = list_item.item().and_downcast::<gtk4::TreeListRow>();
            let Some((selection, row)) = selection.upgrade().zip(row) else {
                return;
            };
            let state = row_state(&selection, &row);
            circle.set_active(state == State::Selected);
            circle.set_inconsistent(state == State::Partial);
        }
    };

    factory.connect_setup({
        let selection = selection.downgrade();
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let Some(expander) = list_item.child().and_downcast::<gtk4::TreeExpander>() else {
                return;
            };
            let Some(name_box) = expander.child().and_downcast::<gtk4::Box>() else {
                return;
            };
            // The style sheet does it, as the circles of the packages are before
            // their cards.
            expander.set_indent_for_depth(false);
            let circle = gtk4::CheckButton::new();
            circle.add_css_class("selection-mode");
            circle.set_valign(gtk4::Align::Center);
            // The rows already have the keyboard focus, and select with it.
            circle.set_focusable(false);
            // Only takes a click when it's released, and the row would already
            // have replaced the selection. So what's around it takes them.
            circle.set_can_target(false);
            let slot = adw::Bin::new();
            slot.add_css_class("selection-circle");
            slot.set_vexpand(true);
            slot.set_child(Some(&circle));
            let click = gtk4::GestureClick::new();
            click.connect_pressed(|click, _, _, _| {
                click.set_state(gtk4::EventSequenceState::Claimed);
            });
            click.connect_released({
                let selection = selection.clone();
                let list_item = list_item.downgrade();
                move |click, _, x, y| {
                    if !click.widget().is_some_and(|slot| slot.contains(x, y)) {
                        return;
                    }
                    let Some(list_item) = list_item.upgrade() else {
                        return;
                    };
                    let row = list_item.item().and_downcast::<gtk4::TreeListRow>();
                    if let Some((selection, row)) = selection.upgrade().zip(row) {
                        toggle(&selection, &row);
                        // For the shortcuts of the list, such as Delete.
                        if let Some(widget) = super::row_progress::row_widget(&list_item) {
                            widget.grab_focus();
                        }
                    }
                }
            });
            slot.add_controller(click);
            name_box.prepend(&slot);
        }
    });
    factory.connect_bind({
        let (circles, update) = (circles.clone(), update.clone());
        move |_, list_item| {
            let list_item = list_item.downcast_ref::<gtk4::ListItem>().unwrap();
            let circle = list_item
                .child()
                .and_downcast::<gtk4::TreeExpander>()
                .and_then(|expander| expander.child()?.first_child()?.first_child())
                .and_downcast::<gtk4::CheckButton>();
            if let Some(circle) = circle {
                update(list_item, &circle);
                circles.borrow_mut().insert(list_item.clone(), circle);
            }
        }
    });
    factory.connect_unbind({
        let circles = circles.clone();
        move |_, list_item| {
            circles.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
        }
    });

    let update_all = move || {
        for (list_item, circle) in circles.borrow().iter() {
            update(list_item, circle);
        }
    };
    // The links that are gone, or hidden, are no longer selected, which isn't
    // told as a change of the selection. Once the list is done updating.
    let scheduled = Rc::new(Cell::new(false));
    selection.connect_items_changed({
        let update_all = update_all.clone();
        move |_, _, _, _| {
            if scheduled.replace(true) {
                return;
            }
            let (update_all, scheduled) = (update_all.clone(), scheduled.clone());
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                scheduled.set(false);
                update_all();
                glib::ControlFlow::Break
            });
        }
    });
    selection.connect_selection_changed({
        let update_all = update_all.clone();
        move |_, _, _| update_all()
    });
    view.connect_css_classes_notify(move |_| update_all());
}

/// Whether `row` is selected, by itself or with all that it has or is in.
pub fn is_selected(selection: &gtk4::MultiSelection, row: &gtk4::TreeListRow) -> bool {
    row_state(selection, row) == State::Selected
}

/// Selects `row`, or unselects it if it was selected.
pub fn toggle(selection: &gtk4::MultiSelection, row: &gtk4::TreeListRow) {
    let select = row_state(selection, row) != State::Selected;
    select_row(selection, row, select);
}

/// The circle that selects or unselects all the packages of `view`, to go above
/// those of its rows.
pub fn select_all(view: &gtk4::ColumnView, selection: &gtk4::MultiSelection) -> gtk4::CheckButton {
    let circle = gtk4::CheckButton::new();
    circle.add_css_class("selection-mode");
    circle.set_valign(gtk4::Align::Center);
    circle.set_tooltip_text(Some(tr!("Select All").as_ref()));
    circle.update_property(&[gtk4::accessible::Property::Label(tr!("Select All").as_ref())]);
    circle.set_focus_on_click(false);
    // Set while it's changed from here rather than by the user.
    let updating = Rc::new(Cell::new(false));
    let update = {
        let (circle, selection) = (circle.downgrade(), selection.downgrade());
        let updating = updating.clone();
        move || {
            if let Some((circle, selection)) = circle.upgrade().zip(selection.upgrade()) {
                let state = packages_state(&selection);
                updating.set(true);
                circle.set_active(state == State::Selected);
                circle.set_inconsistent(state == State::Partial);
                updating.set(false);
            }
        }
    };
    circle.connect_toggled({
        let (view, selection) = (view.downgrade(), selection.downgrade());
        let update = update.clone();
        move |_| {
            if updating.get() {
                return;
            }
            let Some((view, selection)) = view.upgrade().zip(selection.upgrade()) else {
                return;
            };
            let selected = gtk4::Bitset::new_empty();
            if packages_state(&selection) != State::Selected {
                for package in packages(&selection) {
                    selected.add(package.position());
                }
            }
            let all = gtk4::Bitset::new_range(0, selection.n_items());
            selection.set_selection(&selected, &all);
            // In case nothing changed.
            update();
            // For the shortcuts of the list, such as Delete.
            view.grab_focus();
        }
    });
    // Once the list is done updating.
    let scheduled = Rc::new(Cell::new(false));
    selection.connect_items_changed({
        let update = update.clone();
        move |_, _, _, _| {
            if scheduled.replace(true) {
                return;
            }
            let (update, scheduled) = (update.clone(), scheduled.clone());
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                scheduled.set(false);
                update();
                glib::ControlFlow::Break
            });
        }
    });
    selection.connect_selection_changed(move |_, _, _| update());
    circle
}

fn packages(selection: &gtk4::MultiSelection) -> Vec<gtk4::TreeListRow> {
    selection
        .iter::<glib::Object>()
        .flatten()
        .filter_map(|item| item.downcast::<gtk4::TreeListRow>().ok())
        .filter(|row| row.depth() == 0)
        .collect()
}

/// That of all the packages together.
fn packages_state(selection: &gtk4::MultiSelection) -> State {
    let states: Vec<State> =
        packages(selection).iter().map(|package| row_state(selection, package)).collect();
    if states.iter().all(|state| *state == State::Unselected) {
        State::Unselected
    } else if states.iter().all(|state| *state == State::Selected) {
        State::Selected
    } else {
        State::Partial
    }
}

/// The positions of the links of `package` that are in the list, which are none
/// while it's collapsed.
fn link_positions(package: &gtk4::TreeListRow) -> std::ops::Range<u32> {
    let first = package.position() + 1;
    let links = package.children().filter(|_| package.is_expanded());
    first..first + links.map_or(0, |links| links.n_items())
}

fn row_state(selection: &gtk4::MultiSelection, row: &gtk4::TreeListRow) -> State {
    if selection.is_selected(row.position()) {
        return State::Selected;
    }
    if let Some(package) = row.parent() {
        let with_package = selection.is_selected(package.position());
        return if with_package { State::Selected } else { State::Unselected };
    }
    let links = link_positions(row);
    let all = links.len();
    match links.filter(|link| selection.is_selected(*link)).count() {
        0 => State::Unselected,
        selected if selected == all => State::Selected,
        _ => State::Partial,
    }
}

/// Selects or unselects `row` without changing the others, other than the links
/// of a package.
fn select_row(selection: &gtk4::MultiSelection, row: &gtk4::TreeListRow, select: bool) {
    let changed = gtk4::Bitset::new_empty();
    let selected = gtk4::Bitset::new_empty();
    changed.add(row.position());
    if select {
        selected.add(row.position());
    }
    match row.parent() {
        None => {
            for link in link_positions(row) {
                changed.add(link);
            }
        }
        // All but this one.
        Some(package) if !select && selection.is_selected(package.position()) => {
            changed.add(package.position());
            for link in link_positions(&package).filter(|link| *link != row.position()) {
                changed.add(link);
                selected.add(link);
            }
        }
        Some(_) => {}
    }
    selection.set_selection(&selected, &changed);
}
