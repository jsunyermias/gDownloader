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

//! A button with the icon of the priority, which opens the rest of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use tr::tr;

use crate::gui::context_menu::priority_symbol;
use crate::gui::priority::{priority_name, PRIORITIES};

/// Only with icons, whose names are in bubbles beside them.
pub struct PriorityButton {
    pub widget: gtk4::MenuButton,
    icon: gtk4::Image,
    choices: Vec<gtk4::ToggleButton>,
    selected: Cell<usize>,
    on_chosen: RefCell<Option<Box<dyn Fn(usize)>>>,
}

impl PriorityButton {
    pub fn new() -> Rc<Self> {
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        let bubble = Bubble::new(&list);
        let choices: Vec<gtk4::ToggleButton> = PRIORITIES
            .iter()
            .map(|key| {
                let choice = gtk4::ToggleButton::builder()
                    .icon_name(priority_symbol(key))
                    .css_classes(["flat"])
                    .build();
                choice.update_property(&[gtk4::accessible::Property::Label(&priority_name(key))]);
                bubble.add(&choice, priority_name(key));
                list.append(&choice);
                choice
            })
            .collect();
        choices[1..].iter().for_each(|choice| choice.set_group(Some(&choices[0])));
        let popover = gtk4::Popover::builder().child(&list).has_arrow(false).css_classes(["priorities"]).build();
        let icon = gtk4::Image::new();
        let widget =
            gtk4::MenuButton::builder().child(&icon).popover(&popover).valign(gtk4::Align::Center).build();
        let button =
            Rc::new(Self { widget, icon, choices, selected: Cell::new(0), on_chosen: RefCell::default() });
        button.select(PRIORITIES.iter().position(|key| *key == "DEFAULT").unwrap_or(0));
        for (i, choice) in button.choices.iter().enumerate() {
            let button = Rc::downgrade(&button);
            choice.connect_clicked(move |_| {
                let Some(button) = button.upgrade() else { return };
                button.widget.popdown();
                if button.selected.get() != i {
                    button.select(i);
                    if let Some(on_chosen) = button.on_chosen.borrow().as_ref() {
                        on_chosen(i);
                    }
                }
            });
        }
        popover.connect_map({
            let button = Rc::downgrade(&button);
            move |_| {
                let button = button.clone();
                // Once GTK has given it to another.
                glib::idle_add_local_once(move || {
                    if let Some(button) = button.upgrade() {
                        button.choices[button.selected.get()].grab_focus();
                    }
                });
            }
        });
        button
    }

    /// Shows the one at `position` of [`PRIORITIES`].
    pub fn select(&self, position: usize) {
        self.selected.set(position);
        self.choices[position].set_active(true);
        let key = PRIORITIES[position];
        self.icon.set_icon_name(Some(priority_symbol(key)));
        let text = format!("{}: {}", tr!("Priority"), priority_name(key));
        self.widget.set_tooltip_text(Some(&text));
        self.widget.update_property(&[gtk4::accessible::Property::Label(&text)]);
    }

    /// `on_chosen` gets the position in [`PRIORITIES`] of the one that the user chooses.
    pub fn connect_chosen(&self, on_chosen: impl Fn(usize) + 'static) {
        self.on_chosen.replace(Some(Box::new(on_chosen)));
    }
}

/// What tells beside `list` the name of the choice that has the focus, which goes with the pointer. A tooltip
/// would cover the next one.
struct Bubble {
    popover: gtk4::Popover,
    label: gtk4::Label,
    list: gtk4::Box,
}

impl Bubble {
    fn new(list: &gtk4::Box) -> Rc<Self> {
        let label = gtk4::Label::new(None);
        let popover = gtk4::Popover::builder()
            .child(&label)
            .position(gtk4::PositionType::Right)
            .autohide(false)
            .has_arrow(false)
            .can_target(false)
            .can_focus(false)
            .css_classes(["bubble"])
            .build();
        popover.set_offset(8, 0);
        popover.set_parent(list);
        list.connect_destroy({
            let popover = popover.clone();
            move |_| popover.unparent()
        });
        list.connect_unmap({
            let popover = popover.downgrade();
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            }
        });
        Rc::new(Self { popover, label, list: list.clone() })
    }

    /// Tells `text` while `choice` has the focus.
    fn add(self: &Rc<Self>, choice: &gtk4::ToggleButton, text: String) {
        let pointer = gtk4::EventControllerMotion::new();
        // Not when it opens under the pointer, as it starts with the one that is selected.
        pointer.connect_motion({
            let choice = choice.downgrade();
            move |_, _, _| {
                if let Some(choice) = choice.upgrade().filter(|choice| !choice.has_focus()) {
                    choice.grab_focus();
                }
            }
        });
        choice.add_controller(pointer);
        let bubble = self.clone();
        choice.connect_has_focus_notify(move |choice| {
            let Some(place) = choice.compute_bounds(&bubble.list).filter(|_| choice.has_focus()) else { return };
            let (x, y) = (place.x() as i32, place.y() as i32);
            let place = gtk4::gdk::Rectangle::new(x, y, place.width() as i32, place.height() as i32);
            bubble.label.set_text(&text);
            bubble.popover.set_pointing_to(Some(&place));
            bubble.popover.popup();
        });
    }
}
