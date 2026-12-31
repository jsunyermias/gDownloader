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

/// Between the choices.
const SPACING: i32 = 3;
/// What's left around the choices for their shadow, as in the style sheet.
const MARGIN: i32 = 12;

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
        let list = gtk4::Box::new(gtk4::Orientation::Vertical, SPACING);
        list.set_homogeneous(true);
        list.add_css_class("choices");
        let names = Names::new();
        let choices: Vec<gtk4::ToggleButton> = PRIORITIES
            .iter()
            .map(|key| {
                let choice = gtk4::ToggleButton::builder()
                    .icon_name(priority_symbol(key))
                    .css_classes(["flat"])
                    .build();
                choice.update_property(&[gtk4::accessible::Property::Label(&priority_name(key))]);
                names.add(&choice, &priority_name(key));
                list.append(&choice);
                choice
            })
            .collect();
        choices[1..].iter().for_each(|choice| choice.set_group(Some(&choices[0])));
        let both = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        both.append(&list);
        both.append(&names.widget);
        // With the choices under the button, and not the names.
        let popover = gtk4::Popover::builder()
            .child(&both)
            .has_arrow(false)
            .halign(gtk4::Align::Start)
            .css_classes(["priorities"])
            .build();
        // In the middle of the button, which is narrower.
        popover.set_offset(-MARGIN - 5, -MARGIN);
        // What's around the choices isn't seen, so it's as clicking out of it.
        let click = gtk4::GestureClick::new();
        click.set_button(0);
        click.connect_pressed({
            let (popover, list) = (popover.downgrade(), list.downgrade());
            move |click, _, x, y| {
                let (Some(popover), Some(list), Some(all)) = (popover.upgrade(), list.upgrade(), click.widget()) else {
                    return;
                };
                let place = list.compute_bounds(&all);
                if !place.is_some_and(|place| place.contains_point(&gtk4::graphene::Point::new(x as f32, y as f32))) {
                    popover.popdown();
                }
            }
        });
        popover.add_controller(click);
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

/// What tells beside the choices the name of the one that has the focus, which goes with the pointer. A tooltip
/// would cover the next one. It's in the same popover, which GDK would complain about closing before another one
/// that comes from it.
struct Names {
    /// One for each choice, at its height.
    widget: gtk4::Box,
}

impl Names {
    fn new() -> Self {
        let widget = gtk4::Box::new(gtk4::Orientation::Vertical, SPACING);
        widget.set_homogeneous(true);
        widget.set_can_target(false);
        widget.add_css_class("names");
        Self { widget }
    }

    /// Tells `text` while `choice`, which is the next one, has the focus.
    fn add(&self, choice: &gtk4::ToggleButton, text: &str) {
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
        let name = gtk4::Label::builder().label(text).halign(gtk4::Align::Start).valign(gtk4::Align::Center).build();
        // Not hidden, for the others to keep their place.
        name.set_opacity(0.0);
        self.widget.append(&name);
        choice.connect_has_focus_notify(move |choice| name.set_opacity(if choice.has_focus() { 1.0 } else { 0.0 }));
    }
}
