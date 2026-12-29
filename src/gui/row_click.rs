//! What clicks on a row do. A single one doesn't select it: that's what a double one is
//! for, or its circle (see `cells::selection_circle`), or clicking with Ctrl or Shift.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use super::cells::row_progress::row_widget;

/// Finds the rows of a view by where they are.
#[derive(Clone)]
pub struct RowFinder {
    view: glib::WeakRef<gtk4::ColumnView>,
    bound: Rc<RefCell<HashSet<gtk4::ListItem>>>,
}

impl RowFinder {
    /// `name_column` must have been built by `package_tree::build_name_column`.
    pub fn new(view: &gtk4::ColumnView, name_column: &gtk4::ColumnViewColumn) -> Self {
        let bound: Rc<RefCell<HashSet<gtk4::ListItem>>> = Rc::default();
        if let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() {
            factory.connect_bind({
                let bound = bound.clone();
                move |_, list_item| {
                    bound.borrow_mut().insert(list_item.downcast_ref::<gtk4::ListItem>().unwrap().clone());
                }
            });
            factory.connect_unbind({
                let bound = bound.clone();
                move |_, list_item| {
                    bound.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
                }
            });
        }
        Self { view: view.downgrade(), bound }
    }

    /// The row at a point of the view, if there's one.
    pub fn row_at(&self, x: f64, y: f64) -> Option<gtk4::TreeListRow> {
        self.find(x, y).and_then(|(list_item, _)| list_item.item().and_downcast())
    }

    /// The row that has the keyboard focus, or that something inside it has.
    pub fn focused(&self) -> Option<gtk4::TreeListRow> {
        let focus = self.view.upgrade()?.root()?.focus()?;
        self.containing(focus).and_then(|(list_item, _)| list_item.item().and_downcast())
    }

    /// The name's item of the row at a point of the view, and the widgets there,
    /// from the innermost to the one before the row.
    fn find(&self, x: f64, y: f64) -> Option<(gtk4::ListItem, Vec<gtk4::Widget>)> {
        self.containing(self.view.upgrade()?.pick(x, y, gtk4::PickFlags::DEFAULT)?)
    }

    /// The same for the row that has `widget`.
    fn containing(&self, widget: gtk4::Widget) -> Option<(gtk4::ListItem, Vec<gtk4::Widget>)> {
        let mut inside = Vec::new();
        for widget in std::iter::successors(Some(widget), |widget| widget.parent()) {
            let bound = self.bound.borrow();
            let found = bound.iter().find(|item| row_widget(item).as_ref() == Some(&widget));
            if let Some(list_item) = found {
                return Some((list_item.clone(), inside));
            }
            inside.push(widget);
        }
        None
    }

    /// The row at a point of the view, unless there's something in it that takes
    /// the clicks itself, such as a button.
    pub fn clickable(&self, x: f64, y: f64) -> Option<gtk4::ListItem> {
        let (list_item, inside) = self.find(x, y)?;
        let taken = inside.iter().any(|widget| {
            widget.is::<gtk4::Button>()
                || widget.is::<gtk4::Editable>()
                || widget.has_css_class("selection-circle")
                || widget.css_name() == "expander"
        });
        (!taken).then_some(list_item)
    }
}

/// Calls `on_click` when a row of `view` is clicked, or Enter is pressed on it,
/// instead of selecting it, and then `on_double_click` if it's clicked again at once.
pub fn enable(
    view: &gtk4::ColumnView,
    rows: &RowFinder,
    on_click: impl Fn(&gtk4::TreeListRow) + 'static,
    on_double_click: impl Fn(&gtk4::TreeListRow) + 'static,
) {
    let on_click = Rc::new(on_click);
    view.connect_activate({
        let on_click = on_click.clone();
        move |view, position| {
            let row = view.model().and_then(|model| model.item(position));
            if let Some(row) = row.and_downcast::<gtk4::TreeListRow>() {
                on_click(&row);
            }
        }
    });

    let pressed: Rc<RefCell<Option<gtk4::TreeListRow>>> = Rc::default();
    let click = gtk4::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    // The row selects itself when the click is released, unless it's claimed
    // before the row gets it. Not when it's pressed, as it may be to drag it.
    click.set_propagation_phase(gtk4::PropagationPhase::Capture);
    click.connect_pressed({
        let (rows, pressed) = (rows.clone(), pressed.clone());
        move |click, times, x, y| {
            pressed.replace(None);
            let selecting = click
                .current_event_state()
                .intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK);
            if selecting {
                return;
            }
            let Some(list_item) = rows.clickable(x, y) else {
                return;
            };
            if times > 1 {
                click.set_state(gtk4::EventSequenceState::Claimed);
                let row = list_item.item().and_downcast::<gtk4::TreeListRow>();
                if let Some(row) = row.filter(|_| times == 2) {
                    on_double_click(&row);
                }
                return;
            }
            pressed.replace(list_item.item().and_downcast());
        }
    });
    click.connect_released({
        let rows = rows.clone();
        move |click, _, x, y| {
            let Some(row) = pressed.take() else {
                return;
            };
            click.set_state(gtk4::EventSequenceState::Claimed);
            let Some(list_item) = rows.clickable(x, y) else {
                return;
            };
            if list_item.item().and_downcast_ref() == Some(&row) {
                on_click(&row);
            }
        }
    });
    view.add_controller(click);
}
