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


//! Where the details of what's chosen go: beside the list or below it, as the user prefers.
//!
//! In the narrowest windows they take the place of the list either way.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk4::glib;

use crate::gui::details_panel::{Columns, Details};

const KEY: &str = "details_place";
const BELOW: &str = "below";

/// The least height for the details, and what they have until the user changes it.
const MIN_HEIGHT: i32 = 160;
const HEIGHT: i32 = 300;

thread_local! {
    static ON_CHANGED: RefCell<Vec<Rc<dyn Fn()>>> = RefCell::default();
}

/// Whether the user wants them below the list.
pub fn is_below() -> bool {
    crate::config::get_string(KEY).as_deref() == Some(BELOW)
}

pub fn set_below(below: bool) {
    crate::config::set_string(KEY, if below { BELOW } else { "beside" });
    let callbacks = ON_CHANGED.with_borrow(Clone::clone);
    callbacks.iter().for_each(|callback| callback());
}

/// The space that the window has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Space {
    /// There's only place for the list or the details.
    Narrow,
    Medium,
    Wide,
}

/// The window with the list and its details, which are in sight while `button` is on.
pub struct DetailsPlace {
    pub split: adw::OverlaySplitView,
    paned: gtk4::Paned,
    panel: adw::ToolbarView,
    bar: adw::HeaderBar,
    /// To close them when they are over the list.
    back: gtk4::Button,
    button: gtk4::ToggleButton,
    details: Vec<Rc<Details>>,
    is_below: Cell<bool>,
    space: Cell<Space>,
    height: Cell<i32>,
    animation: RefCell<Option<adw::TimedAnimation>>,
}

impl DetailsPlace {
    /// `list` goes in `window`, with the details in `panel`.
    pub fn new(
        window: &adw::ToolbarView,
        list: &impl IsA<gtk4::Widget>,
        (panel, bar, back): (adw::ToolbarView, adw::HeaderBar, gtk4::Button),
        button: &gtk4::ToggleButton,
        details: Vec<Rc<Details>>,
    ) -> Rc<Self> {
        let paned = gtk4::Paned::builder()
            .orientation(gtk4::Orientation::Vertical)
            .start_child(list)
            .shrink_start_child(false)
            .resize_end_child(false)
            .shrink_end_child(false)
            .build();
        window.set_content(Some(&paned));
        let split = adw::OverlaySplitView::builder()
            .content(window)
            .sidebar(&panel)
            .sidebar_position(gtk4::PackType::End)
            .min_sidebar_width(320.0)
            .max_sidebar_width(460.0)
            .sidebar_width_fraction(0.34)
            .pin_sidebar(true)
            .show_sidebar(false)
            .build();
        let place = Rc::new(Self {
            split,
            paned,
            panel,
            bar,
            back,
            button: button.clone(),
            details,
            is_below: Cell::new(false),
            space: Cell::new(Space::Wide),
            height: Cell::new(HEIGHT),
            animation: RefCell::default(),
        });
        button.connect_active_notify({
            let place = Rc::downgrade(&place);
            move |_| {
                if let Some(place) = place.upgrade() {
                    place.show_or_hide(true);
                }
            }
        });
        // It's also closed with a click out of it, or by dragging it.
        place.split.connect_show_sidebar_notify({
            let place = Rc::downgrade(&place);
            move |split| {
                if let Some(place) = place.upgrade().filter(|place| !place.is_below.get()) {
                    place.button.set_active(split.shows_sidebar());
                }
            }
        });
        place.split.connect_collapsed_notify({
            let place = Rc::downgrade(&place);
            move |_| {
                if let Some(place) = place.upgrade() {
                    place.update_back();
                }
            }
        });
        place.back.connect_clicked({
            let button = button.downgrade();
            move |_| {
                if let Some(button) = button.upgrade() {
                    button.set_active(false);
                }
            }
        });
        ON_CHANGED.with_borrow_mut(|callbacks| {
            let place = Rc::downgrade(&place);
            callbacks.push(Rc::new(move || {
                if let Some(place) = place.upgrade() {
                    place.update();
                }
            }));
        });
        place.update();
        place
    }

    pub fn set_space(&self, space: Space) {
        self.space.set(space);
        self.update();
    }

    /// Puts the details where they go now.
    fn update(&self) {
        let below = is_below() && self.space.get() != Space::Narrow;
        if below != self.is_below.get() {
            self.stop_animation();
            // For the changes of one not to be taken as the user's.
            let is_shown = self.button.is_active();
            self.is_below.set(true);
            if below {
                self.split.set_show_sidebar(false);
                self.split.set_sidebar(None::<&gtk4::Widget>);
                self.paned.set_end_child(Some(&self.panel));
            } else {
                self.paned.set_end_child(None::<&gtk4::Widget>);
                self.panel.set_visible(true);
                self.split.set_sidebar(Some(&self.panel));
                self.split.set_show_sidebar(is_shown);
            }
            self.is_below.set(below);
            // Those of the window stay above the list.
            self.bar.set_show_end_title_buttons(!below);
            self.bar.set_show_start_title_buttons(!below);
            if below {
                self.panel.add_css_class("details-below");
            } else {
                self.panel.remove_css_class("details-below");
            }
            self.button.set_icon_name(if below { "gdl-bottom-bar-symbolic" } else { "sidebar-show-right-symbolic" });
            self.show_or_hide(false);
        }
        self.update_back();
        let columns = match self.space.get() {
            _ if !below => Columns::One,
            Space::Wide => Columns::Three,
            _ => Columns::Two,
        };
        self.details.iter().for_each(|details| details.set_columns(columns));
    }

    fn update_back(&self) {
        self.back.set_visible(self.split.is_collapsed() && !self.is_below.get());
    }

    fn show_or_hide(&self, animated: bool) {
        let shows = self.button.is_active();
        if !self.is_below.get() {
            self.split.set_show_sidebar(shows);
            return;
        }
        let was_moving = self.stop_animation();
        let (whole, position) = (self.paned.height(), self.paned.position());
        if self.panel.is_visible() && !shows && !was_moving && whole > 0 {
            self.height.set((whole - position).max(MIN_HEIGHT));
        }
        let was_visible = self.panel.is_visible();
        self.panel.set_visible(true);
        self.panel.set_size_request(-1, MIN_HEIGHT);
        if whole == 0 {
            // The window isn't there yet.
            self.panel.set_visible(shows);
            return;
        }
        let from = if was_visible { position } else { whole };
        let to = if shows { (whole - self.height.get()).max(0) } else { whole };
        self.paned.set_shrink_end_child(true);
        self.paned.set_position(from);
        let target = adw::PropertyAnimationTarget::new(&self.paned, "position");
        let animation = adw::TimedAnimation::new(&self.paned, from.into(), to.into(), 200, target);
        animation.connect_done({
            let (paned, panel) = (self.paned.downgrade(), self.panel.downgrade());
            move |_| {
                if let Some((paned, panel)) = paned.upgrade().zip(panel.upgrade()) {
                    panel.set_visible(shows);
                    paned.set_shrink_end_child(false);
                }
            }
        });
        self.animation.replace(Some(animation.clone()));
        animation.play();
        if !animated {
            animation.skip();
        }
    }

    /// Returns whether it was moving. It stays where it was.
    fn stop_animation(&self) -> bool {
        let animation = self.animation.take();
        let animation = animation.filter(|animation| animation.state() == adw::AnimationState::Playing);
        if let Some(animation) = &animation {
            animation.pause();
        }
        animation.is_some()
    }
}

/// The width under which a window has less than [`Space::Wide`], for the details in three columns.
pub const WIDE: f64 = 1000.0;

/// Follows the breakpoints of the window: those in `narrow` are of [`Space::Narrow`], and any other
/// one of [`Space::Medium`].
pub fn follow_space(place: &Rc<DetailsPlace>, window: &adw::ApplicationWindow, narrow: Vec<adw::Breakpoint>) {
    let place = place.clone();
    window.connect_current_breakpoint_notify(move |window| {
        let space = match window.current_breakpoint() {
            None => Space::Wide,
            Some(current) if narrow.contains(&current) => Space::Narrow,
            Some(_) => Space::Medium,
        };
        let place = place.clone();
        // Not while the window is being laid out.
        glib::idle_add_local_once(move || place.set_space(space));
    });
}
