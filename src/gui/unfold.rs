// gJDownloader
// Copyright (c) 2026. jsunyermias
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.


//! Unfolds the links of a package from under it, and folds them back.
//!
//! A `GtkListView` shows or removes them at once. So while it lasts, what's drawn is made of two
//! pictures of the list, with the package expanded and collapsed: the links come out of the first
//! one, and what's below them moves down, or up, in the second one.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk4::graphene::{Point, Rect};
use gtk4::{glib, gsk};

use crate::gui::cells::row_progress::row_widget;

/// From the end of the card to the middle of the arrow of a package, and half of its size.
const ARROW: (f32, f32) = (24.0, 8.0);
/// How long it takes, in milliseconds: the least, what each pixel adds and the most.
const TIME: (f32, f32, f32) = (220.0, 0.2, 340.0);

/// Where a row was drawn.
struct Row {
    row: gtk4::TreeListRow,
    /// `None` if it's a package.
    package: Option<gtk4::TreeListRow>,
    bounds: Rect,
}

/// The list as it was drawn once.
struct Picture {
    node: gsk::RenderNode,
    rows: Vec<Row>,
}

impl Picture {
    fn package(&self, package: &gtk4::TreeListRow) -> Option<Rect> {
        self.rows.iter().find(|row| row.row == *package).map(|row| row.bounds)
    }

    /// Where the links of `package` that are in sight end.
    fn end_of_links(&self, package: &gtk4::TreeListRow) -> Option<f32> {
        let links = self.rows.iter().filter(|row| row.package.as_ref() == Some(package));
        links.map(|row| bottom(&row.bounds)).reduce(f32::max)
    }
}

fn bottom(bounds: &Rect) -> f32 {
    bounds.y() + bounds.height()
}

/// What moves, once it's known where everything goes.
struct Course {
    /// The list as it was before.
    before: gsk::RenderNode,
    is_expanding: bool,
    /// The card of the package.
    card: Rect,
    /// Where the package ends, before and now.
    from: f32,
    to: f32,
    /// The height of the links.
    height: f32,
}

enum Motion {
    /// The package has just changed, and the list isn't laid out yet.
    Pending { package: gtk4::TreeListRow, before: Option<Picture>, shown: f64 },
    Going { package: gtk4::TreeListRow, course: Course },
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Unfold {
        pub(super) child: RefCell<Option<gtk4::Widget>>,
        pub(super) bound: Rc<RefCell<HashSet<gtk4::ListItem>>>,
        pub(super) last: RefCell<Option<Picture>>,
        pub(super) motion: RefCell<Option<Motion>>,
        pub(super) animation: RefCell<Option<adw::TimedAnimation>>,
        /// How much of the links is in sight, from 0 to 1.
        pub(super) shown: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Unfold {
        const NAME: &'static str = "GjdUnfold";
        type Type = super::Unfold;
        type ParentType = gtk4::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_layout_manager_type::<gtk4::BinLayout>();
        }
    }

    impl ObjectImpl for Unfold {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Unfold {
        fn unmap(&self) {
            self.stop();
            self.last.take();
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let Some(child) = self.child.borrow().clone() else {
                return;
            };
            let own = gtk4::Snapshot::new();
            self.obj().snapshot_child(&child, &own);
            let Some(node) = own.to_node() else {
                return;
            };
            let now = Picture { node, rows: self.rows() };
            self.start(&now);
            match &*self.motion.borrow() {
                Some(Motion::Going { course, .. }) => self.draw(snapshot, course, &now.node),
                _ => snapshot.append_node(&now.node),
            }
            self.last.replace(Some(now));
        }
    }

    impl Unfold {
        fn rows(&self) -> Vec<Row> {
            let obj = self.obj();
            let bound = self.bound.borrow();
            let rows = bound.iter().filter_map(|list_item| {
                let row = list_item.item().and_downcast::<gtk4::TreeListRow>()?;
                let widget = row_widget(list_item).filter(|widget| widget.is_mapped())?;
                Some(Row { package: row.parent(), bounds: widget.compute_bounds(&*obj)?, row })
            });
            rows.collect()
        }

        pub(super) fn stop(&self) {
            if let Some(animation) = self.animation.take() {
                animation.pause();
            }
            self.motion.take();
        }

        /// Finds out what has to move, now that the list is laid out, and starts to.
        fn start(&self, now: &Picture) {
            let (package, before, shown) = match self.motion.take() {
                Some(Motion::Pending { package, before, shown }) => (package, before, shown),
                other => {
                    self.motion.replace(other);
                    return;
                }
            };
            let Some(course) = before.and_then(|before| self.course(&package, before, now)) else {
                return;
            };
            let to = if course.is_expanding { 1.0 } else { 0.0 };
            let time = (TIME.0 + TIME.1 * course.height).min(TIME.2) * (to - shown).abs() as f32;
            self.shown.set(shown);
            self.motion.replace(Some(Motion::Going { package, course }));
            let obj = self.obj().downgrade();
            // Not while drawing, and without counting what the list took to be laid out.
            glib::idle_add_local_once(move || {
                if let Some(obj) = obj.upgrade() {
                    obj.imp().play(shown, to, time as u32);
                }
            });
        }

        fn course(&self, package: &gtk4::TreeListRow, before: Picture, now: &Picture) -> Option<Course> {
            let is_expanding = package.is_expanded();
            let (card_before, card) = (before.package(package)?, now.package(package)?);
            let (from, to) = (bottom(&card_before), bottom(&card));
            // It also went somewhere else in the list, to show something.
            if is_expanding && (from - to).abs() > 1.0 {
                return None;
            }
            let (expanded, start) = if is_expanding { (now, to) } else { (&before, from) };
            let height = expanded.end_of_links(package)?.min(self.obj().height() as f32) - start;
            (height > 0.0).then_some(Course { before: before.node, is_expanding, card, from, to, height })
        }

        fn play(&self, from: f64, to: f64, time: u32) {
            if !matches!(&*self.motion.borrow(), Some(Motion::Going { .. })) {
                return;
            }
            let obj = self.obj();
            let target = adw::CallbackAnimationTarget::new({
                let obj = obj.downgrade();
                move |shown| {
                    if let Some(obj) = obj.upgrade() {
                        obj.imp().shown.set(shown);
                        obj.queue_draw();
                    }
                }
            });
            let animation = adw::TimedAnimation::new(&*obj, from, to, time, target);
            animation.set_easing(adw::Easing::EaseOutCubic);
            animation.connect_done({
                let obj = obj.downgrade();
                move |_| {
                    if let Some(obj) = obj.upgrade() {
                        obj.imp().motion.take();
                        obj.queue_draw();
                    }
                }
            });
            self.animation.replace(Some(animation.clone()));
            animation.play();
        }

        fn draw(&self, snapshot: &gtk4::Snapshot, course: &Course, now: &gsk::RenderNode) {
            let obj = self.obj();
            let (width, height) = (obj.width() as f32, obj.height() as f32);
            let shown = self.shown.get() as f32;
            let (expanded, collapsed) =
                if course.is_expanding { (now, &course.before) } else { (&course.before, now) };
            // If the list has to scroll when it gets shorter, the package moves too.
            let line = if course.is_expanding { course.to } else { course.to + (course.from - course.to) * shown };
            let (expanded_line, collapsed_line) =
                if course.is_expanding { (course.to, course.from) } else { (course.from, course.to) };
            let end = line + (course.height * shown).round();
            let (left, right) = (course.card.x(), course.card.x() + course.card.width());
            let part = |node: &gsk::RenderNode, (x, y, right, bottom): (f32, f32, f32, f32), offset: f32| {
                if right <= x || bottom <= y {
                    return;
                }
                snapshot.push_clip(&Rect::new(x, y, right - x, bottom - y));
                snapshot.save();
                snapshot.translate(&Point::new(0.0, offset));
                snapshot.append_node(node);
                snapshot.restore();
                snapshot.pop();
            };
            // The bar to scroll is at a side, and stays where it is.
            part(now, (0.0, 0.0, left, height), 0.0);
            part(now, (right, 0.0, width, height), 0.0);
            let top = line - course.card.height();
            part(now, (left, 0.0, right, top), line - course.to);
            // The package has square corners below and another shade while its links are seen.
            // But not its arrow, which turns by itself.
            let (arrow_left, arrow_top) = (right - ARROW.0 - ARROW.1, (top + line) / 2.0 - ARROW.1);
            let (arrow_right, arrow_bottom) = (arrow_left + 2.0 * ARROW.1, arrow_top + 2.0 * ARROW.1);
            let package = |node: &gsk::RenderNode, offset: f32| {
                part(node, (left, top, arrow_left, line), offset);
                part(node, (arrow_left, top, arrow_right, arrow_top), offset);
                part(node, (arrow_left, arrow_bottom, arrow_right, line), offset);
                part(node, (arrow_right, top, right, line), offset);
            };
            snapshot.push_cross_fade(f64::from(shown));
            package(collapsed, line - collapsed_line);
            snapshot.pop();
            package(expanded, line - expanded_line);
            snapshot.pop();
            part(now, (arrow_left, arrow_top, arrow_right, arrow_bottom), line - course.to);
            part(expanded, (left, line, right, end.min(height)), end - expanded_line - course.height);
            part(collapsed, (left, end, right, height), end - collapsed_line);
        }
    }
}

glib::wrapper! {
    /// Holds a list with packages, to move its rows when one is expanded or collapsed.
    pub struct Unfold(ObjectSubclass<imp::Unfold>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Unfold {
    /// `name_column` must have been built by `package_tree::build_name_column`.
    pub fn new(scroll: &gtk4::ScrolledWindow, name_column: &gtk4::ColumnViewColumn) -> Self {
        let unfold: Self = glib::Object::new();
        unfold.set_overflow(gtk4::Overflow::Hidden);
        scroll.set_parent(&unfold);
        let imp = unfold.imp();
        imp.child.replace(Some(scroll.clone().upcast()));
        scroll.vadjustment().connect_value_changed({
            let unfold = unfold.downgrade();
            move |_| {
                // It's the user who scrolls: the list only does it by itself before moving.
                if let Some(unfold) = unfold.upgrade() {
                    let is_going = matches!(&*unfold.imp().motion.borrow(), Some(Motion::Going { .. }));
                    if is_going {
                        unfold.imp().stop();
                        unfold.queue_draw();
                    }
                }
            }
        });
        if let Some(factory) = name_column.factory().and_downcast::<gtk4::SignalListItemFactory>() {
            let bound = imp.bound.clone();
            factory.connect_bind(move |_, list_item| {
                bound.borrow_mut().insert(list_item.downcast_ref::<gtk4::ListItem>().unwrap().clone());
            });
            let bound = imp.bound.clone();
            factory.connect_unbind(move |_, list_item| {
                bound.borrow_mut().remove(list_item.downcast_ref::<gtk4::ListItem>().unwrap());
            });
        }
        unfold
    }

    /// To call when `package`, whose row has `widget`, has just been expanded or collapsed.
    pub fn toggled(widget: &impl IsA<gtk4::Widget>, package: &gtk4::TreeListRow) {
        let Some(unfold) = widget.as_ref().ancestor(Self::static_type()).and_downcast::<Self>() else {
            return;
        };
        let imp = unfold.imp();
        let (mut shown, mut is_alone) = (if package.is_expanded() { 0.0 } else { 1.0 }, true);
        match imp.motion.take() {
            // From where it was.
            Some(Motion::Going { package: other, .. }) if other == *package => shown = imp.shown.get(),
            // Several at once.
            Some(Motion::Pending { .. }) => is_alone = false,
            _ => {}
        }
        imp.stop();
        let before = imp.last.borrow_mut().take().filter(|_| is_alone);
        imp.motion.replace(Some(Motion::Pending { package: package.clone(), before, shown }));
        unfold.queue_draw();
    }
}
