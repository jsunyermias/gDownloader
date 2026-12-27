//! Changing the order of the packages, and of the links in each, by dragging
//! them.
//!
//! Its row follows the pointer up and down, and sticks to the places where it
//! can go. The rest stay put until it's dropped. Links stay in their package.
//!
//! It isn't GTK's own drag and drop because that one leaves to the desktop where
//! what's dragged is shown, so it couldn't stick to anything.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use super::cells::row_progress::row_widget;

/// Half of the gap between two packages.
const HALF_GAP: f32 = 3.0;
const LINE_HEIGHT: i32 = 2;
/// How far the pointer has to go to start dragging, rather than clicking.
const THRESHOLD: f64 = 8.0;
/// How close to a place the row has to be to stick to it.
const SNAP_DISTANCE: f32 = 14.0;
/// How much closer the row gets to where it should be in each frame.
const FOLLOW: f32 = 0.45;
/// How close to the ends of the list the row makes it scroll, and how many
/// pixels per frame at most.
const SCROLL_EDGE: f32 = 40.0;
const SCROLL_SPEED: f64 = 14.0;
const DRAGGED_CLASS: &str = "dragged";

/// Where the user dropped a package or link.
#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub id: i64,
    /// The one it goes after, or 0 if it goes first, as JDownloader wants it.
    pub after: i64,
    /// The package it's in, if it's a link.
    pub package: Option<i64>,
}

/// What's being dragged.
struct Dragged {
    id: i64,
    package: Option<i64>,
    /// All the packages, or all the links in its package, in order.
    siblings: Vec<i64>,
    height: f32,
    pointer: f32,
    /// From the pointer to the middle of the row.
    grab: f32,
    /// Where the row is shown, by its middle, and where it should be, unless it
    /// sticks to a place.
    shown: f32,
    wanted: f32,
    /// To cancel with Escape.
    keys: Option<(gtk4::Root, gtk4::EventControllerKey)>,
}

/// A row that's laid out, though maybe not in sight.
struct Row {
    position: u32,
    widget: gtk4::Widget,
    /// `None` for the item at the end that isn't a row (see `package_info`).
    row: Option<gtk4::TreeListRow>,
    bounds: gtk4::graphene::Rect,
    top: f32,
    bottom: f32,
}

struct RowDrag {
    view: glib::WeakRef<gtk4::ColumnView>,
    scroll: glib::WeakRef<gtk4::ScrolledWindow>,
    line: gtk4::Box,
    /// Holds a picture of the row that's being dragged.
    card: gtk4::Picture,
    id_of: fn(&gtk4::TreeListRow) -> Option<i64>,
    can_move: Box<dyn Fn() -> bool>,
    on_move: Box<dyn Fn(Move)>,
    bound: RefCell<HashSet<gtk4::ListItem>>,
    dragged: RefCell<Option<Dragged>>,
    /// Told apart from the frames of a drag that ended.
    number: Cell<u32>,
}

/// Lets the user drag the rows of `view`, inside of `scroll`, and calls
/// `on_move` when they drop one somewhere else. `name_column` must have been
/// built by `package_tree::build_name_column`, and `id_of` gives the id of a
/// package or link. Nothing is dragged unless `can_move`. Returns the widget to show in place of `scroll`.
pub fn enable(
    view: &gtk4::ColumnView,
    scroll: &gtk4::ScrolledWindow,
    name_column: &gtk4::ColumnViewColumn,
    id_of: fn(&gtk4::TreeListRow) -> Option<i64>,
    can_move: impl Fn() -> bool + 'static,
    on_move: impl Fn(Move) + 'static,
) -> gtk4::Overlay {
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    line.add_css_class("drop-line");
    line.set_height_request(LINE_HEIGHT);
    let card = gtk4::Picture::new();
    card.add_css_class("dragged-card");
    card.set_overflow(gtk4::Overflow::Hidden);
    card.set_halign(gtk4::Align::Start);
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(scroll));
    for widget in [line.upcast_ref::<gtk4::Widget>(), card.upcast_ref()] {
        widget.set_valign(gtk4::Align::Start);
        widget.set_can_target(false);
        widget.set_visible(false);
        overlay.add_overlay(widget);
    }

    let drag = Rc::new(RowDrag {
        view: view.downgrade(),
        scroll: scroll.downgrade(),
        line,
        card,
        id_of,
        can_move: Box::new(can_move),
        on_move: Box::new(on_move),
        bound: RefCell::default(),
        dragged: RefCell::default(),
        number: Cell::default(),
    });
    if let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() {
        factory.connect_bind({
            let drag = drag.clone();
            move |_, list_item| {
                drag.bound.borrow_mut().insert(list_item.downcast_ref::<gtk4::ListItem>().unwrap().clone());
            }
        });
        factory.connect_unbind({
            let drag = drag.clone();
            move |_, list_item| {
                drag.bound.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
            }
        });
    }

    let gesture = gtk4::GestureDrag::new();
    gesture.set_button(gdk::BUTTON_PRIMARY);
    gesture.connect_drag_begin(|gesture, _, _| {
        // Which scrolls the list instead.
        if gesture.device().is_some_and(|device| device.source() == gdk::InputSource::Touchscreen) {
            gesture.set_state(gtk4::EventSequenceState::Denied);
        }
    });
    gesture.connect_drag_update({
        let drag = drag.clone();
        move |gesture, _, offset| {
            let Some((x, start)) = gesture.start_point() else {
                return;
            };
            if drag.dragged.borrow().is_none() {
                if offset.abs() < THRESHOLD {
                    return;
                }
                if drag.start(gesture, x, start).is_none() {
                    gesture.set_state(gtk4::EventSequenceState::Denied);
                    return;
                }
                gesture.set_state(gtk4::EventSequenceState::Claimed);
            }
            if let Some(dragged) = drag.dragged.borrow_mut().as_mut() {
                dragged.pointer = (start + offset) as f32;
            }
            drag.follow_pointer();
        }
    });
    gesture.connect_cancel({
        let drag = drag.clone();
        move |_, _| drag.stop()
    });
    gesture.connect_drag_end(move |_, _, _| {
        let place = drag.place();
        drag.stop();
        if let Some((Some(place), _)) = place {
            (drag.on_move)(place);
        }
    });
    view.add_controller(gesture);
    overlay
}

impl RowDrag {
    /// Those that are laid out, in order.
    fn rows(&self) -> Vec<Row> {
        let Some(scroll) = self.scroll.upgrade() else {
            return Vec::new();
        };
        let mut rows: Vec<Row> = self
            .bound
            .borrow()
            .iter()
            .filter_map(|list_item| {
                let widget = row_widget(list_item).filter(|widget| widget.is_mapped())?;
                let bounds = widget.compute_bounds(&scroll)?;
                Some(Row {
                    position: list_item.position(),
                    widget,
                    row: list_item.item().and_downcast(),
                    top: bounds.y(),
                    bottom: bounds.y() + bounds.height(),
                    bounds,
                })
            })
            .collect();
        rows.sort_by_key(|row| row.position);
        rows
    }

    /// Starts dragging the row at a point of the view, if there's one.
    fn start(self: &Rc<Self>, gesture: &gtk4::GestureDrag, x: f64, y: f64) -> Option<()> {
        let view = self.view.upgrade().filter(|_| (self.can_move)())?;
        // Selecting text isn't dragging the row.
        let widget = view.pick(x, y, gtk4::PickFlags::DEFAULT)?;
        if widget.is::<gtk4::Text>() || widget.ancestor(gtk4::Text::static_type()).is_some() {
            return None;
        }
        let y = y as f32;
        let Row { widget, row, bounds, top, .. } =
            self.rows().into_iter().find(|row| row.top <= y && y < row.bottom)?;
        let row = row?;
        let parent = row.parent();
        let siblings = match &parent {
            Some(package) => {
                let links = package.children().map_or(0, |links| links.n_items());
                (0..links).filter_map(|n| (self.id_of)(&package.child_row(n)?)).collect()
            }
            None => view
                .model()?
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|item| item.downcast::<gtk4::TreeListRow>().ok())
                .filter(|row| row.depth() == 0)
                .filter_map(|row| (self.id_of)(&row))
                .collect(),
        };
        let id = (self.id_of)(&row)?;
        let package = match &parent {
            Some(package) => Some((self.id_of)(package)?),
            None => None,
        };

        self.card.set_paintable(Some(&gtk4::WidgetPaintable::new(Some(&widget)).current_image()));
        self.card.set_size_request(bounds.width() as i32, bounds.height() as i32);
        self.card.set_margin_start(bounds.x() as i32);

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let gesture = gesture.downgrade();
            move |_, key, _, _| {
                if key != gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                if let Some(gesture) = gesture.upgrade() {
                    // Which cancels it.
                    gesture.reset();
                }
                glib::Propagation::Stop
            }
        });
        let keys = view.root().map(|root| {
            root.add_controller(keys.clone());
            (root, keys)
        });

        let middle = top + bounds.height() / 2.0;
        self.dragged.replace(Some(Dragged {
            id,
            package,
            siblings,
            height: bounds.height(),
            pointer: y,
            grab: middle - y,
            shown: middle,
            wanted: middle,
            keys,
        }));
        self.number.set(self.number.get().wrapping_add(1));
        view.add_tick_callback({
            let (drag, number) = (self.clone(), self.number.get());
            move |view, _| {
                if drag.dragged.borrow().is_none() || drag.number.get() != number {
                    return glib::ControlFlow::Break;
                }
                drag.follow_pointer();
                drag.scroll_near_edges();
                drag.show(view.settings().is_gtk_enable_animations());
                glib::ControlFlow::Continue
            }
        });
        Some(())
    }

    fn stop(&self) {
        let Some(dragged) = self.dragged.take() else {
            return;
        };
        if let Some((root, keys)) = dragged.keys {
            root.remove_controller(&keys);
        }
        self.line.set_visible(false);
        self.card.set_visible(false);
        self.card.set_paintable(None::<&gdk::Paintable>);
        for row in self.rows() {
            row.widget.remove_css_class(DRAGGED_CLASS);
        }
    }

    /// Links can't be taken out of their package.
    fn follow_pointer(&self) {
        let mut dragged = self.dragged.borrow_mut();
        let Some(dragged) = dragged.as_mut() else {
            return;
        };
        let mut wanted = dragged.pointer + dragged.grab;
        if dragged.package.is_some() {
            let rows = self.rows();
            let find = |id: Option<&i64>| {
                rows.iter().find(|row| id.is_some() && row.row.as_ref().and_then(self.id_of).as_ref() == id)
            };
            // They aren't laid out if they are far from what's in sight.
            if let Some(last) = find(dragged.siblings.last()) {
                wanted = wanted.min(last.bottom);
            }
            if let Some(first) = find(dragged.siblings.first()) {
                wanted = wanted.max(first.top);
            }
        }
        dragged.wanted = wanted;
    }

    fn scroll_near_edges(&self) {
        let (Some(scroll), Some(wanted)) =
            (self.scroll.upgrade(), self.dragged.borrow().as_ref().map(|dragged| dragged.wanted))
        else {
            return;
        };
        let above = SCROLL_EDGE - wanted;
        let below = wanted - (scroll.height() as f32 - SCROLL_EDGE);
        let (beyond, direction) = if above > below { (above, -1.0) } else { (below, 1.0) };
        if beyond > 0.0 {
            let speed = SCROLL_SPEED * f64::from((beyond / SCROLL_EDGE).min(1.0));
            let position = scroll.vadjustment();
            position.set_value(position.value() + direction * speed);
        }
    }

    /// Moves the row closer to the pointer, or to the place it sticks to.
    fn show(&self, animate: bool) {
        let place = self.place();
        let Some(height) = self.scroll.upgrade().map(|scroll| scroll.height()) else {
            return;
        };
        let mut dragged = self.dragged.borrow_mut();
        let Some(dragged) = dragged.as_mut() else {
            return;
        };
        for row in self.rows() {
            if row.row.as_ref().and_then(self.id_of) == Some(dragged.id) {
                row.widget.add_css_class(DRAGGED_CLASS);
            } else {
                row.widget.remove_css_class(DRAGGED_CLASS);
            }
        }
        let sticks_to = place
            .map(|(_, middle)| middle)
            .filter(|middle| (middle - dragged.wanted).abs() < SNAP_DISTANCE);
        let target = sticks_to.unwrap_or(dragged.wanted);
        dragged.shown = if animate && (target - dragged.shown).abs() > 0.5 {
            dragged.shown + (target - dragged.shown) * FOLLOW
        } else {
            target
        };
        let top = (dragged.shown - dragged.height / 2.0).round() as i32;
        self.card.set_margin_top(top.clamp(0, (height - dragged.height as i32).max(0)));
        self.card.set_visible(true);
        // Where it would go if dropped now.
        let line = place.filter(|(place, _)| place.is_some()).map(|(_, middle)| middle);
        if let Some(line) = line {
            let top = line.round() as i32 - LINE_HEIGHT / 2;
            self.line.set_margin_top(top.clamp(0, (height - LINE_HEIGHT).max(0)));
        }
        self.line.set_visible(line.is_some());
    }

    /// Where what's dragged would go if dropped now, and the height of that place.
    /// The first is `None` if it would stay where it is, and all of it if it
    /// can't be dropped there.
    fn place(&self) -> Option<(Option<Move>, f32)> {
        let dragged = self.dragged.borrow();
        let dragged = dragged.as_ref()?;
        let y = dragged.wanted;
        let rows = self.rows();
        let (next_to, below, line) = match dragged.package {
            None => self.package_at(&rows, y)?,
            Some(package) => self.link_at(&rows, y, package)?,
        };
        let index = dragged.siblings.iter().position(|id| *id == next_to)? + usize::from(below);
        let Some(after) = destination(&dragged.siblings, dragged.id, index) else {
            let own = rows.iter().find(|row| row.row.as_ref().and_then(self.id_of) == Some(dragged.id))?;
            return Some((None, (own.top + own.bottom) / 2.0));
        };
        Some((Some(Move { id: dragged.id, after, package: dragged.package }), line))
    }

    /// The package at `y`, along with its details and links, whether `y` is in
    /// the lower half of what's in sight of it, and where that end is.
    fn package_at(&self, rows: &[Row], y: f32) -> Option<(i64, bool, f32)> {
        let height = self.scroll.upgrade()?.height() as f32;
        let package_of = |row: &Row| {
            let row = row.row.as_ref()?;
            (self.id_of)(&row.parent().unwrap_or_else(|| row.clone()))
        };
        let last = rows.iter().rposition(|row| row.row.is_some() && row.top - HALF_GAP <= y);
        let package = package_of(rows.get(last.unwrap_or(0))?)?;
        let top = rows
            .iter()
            .find(|row| package_of(row) == Some(package))
            .filter(|row| row.row.as_ref().is_some_and(|row| row.depth() == 0))
            .map_or(0.0, |row| row.top - HALF_GAP);
        let bottom = rows
            .iter()
            .skip(last.unwrap_or(0))
            .find(|row| package_of(row) != Some(package))
            .map_or(height, |next| if next.row.is_some() { next.top - HALF_GAP } else { next.top });
        let below = y >= (top.max(0.0) + bottom.min(height)) / 2.0;
        Some((package, below, if below { bottom } else { top }))
    }

    /// The same for the links of `package`, as long as `y` is in it.
    fn link_at(&self, rows: &[Row], y: f32, package: i64) -> Option<(i64, bool, f32)> {
        let is_in_package = |row: &&Row| {
            let parent = row.row.as_ref().and_then(|row| row.parent());
            parent.is_some_and(|parent| (self.id_of)(&parent) == Some(package))
        };
        let last = rows.iter().rposition(|row| row.row.is_some() && row.top - HALF_GAP <= y)?;
        let row = rows[last].row.as_ref()?;
        if row.depth() == 0 && (self.id_of)(row) != Some(package) || row.depth() > 0 && !is_in_package(&&rows[last]) {
            return None;
        }
        let links: Vec<&Row> = rows.iter().filter(is_in_package).collect();
        let link = links.iter().find(|link| y < link.bottom).or(links.last())?;
        let below = y >= (link.top + link.bottom) / 2.0;
        let id = link.row.as_ref().and_then(self.id_of)?;
        Some((id, below, if below { link.bottom } else { link.top }))
    }
}

/// The one that `id` goes after to be at `index` of `siblings`, counting itself,
/// or 0 if it's the first. `None` if it's there already.
fn destination(siblings: &[i64], id: i64, index: usize) -> Option<i64> {
    let current = siblings.iter().position(|sibling| *sibling == id)?;
    if index == current || index == current + 1 {
        return None;
    }
    Some(if index == 0 { 0 } else { *siblings.get(index - 1)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_after_the_previous_one() {
        let siblings = [11, 12, 13, 14];
        assert_eq!(destination(&siblings, 13, 0), Some(0));
        assert_eq!(destination(&siblings, 13, 1), Some(11));
        assert_eq!(destination(&siblings, 11, 2), Some(12));
        assert_eq!(destination(&siblings, 11, 4), Some(14));
    }

    #[test]
    fn stays_where_it_is() {
        let siblings = [11, 12, 13];
        assert_eq!(destination(&siblings, 12, 1), None);
        assert_eq!(destination(&siblings, 12, 2), None);
        assert_eq!(destination(&siblings, 13, 3), None);
        assert_eq!(destination(&siblings, 99, 0), None);
    }
}
