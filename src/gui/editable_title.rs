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


//! A title with a button to change it in its place.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use tr::tr;

pub struct EditableTitle {
    pub widget: gtk4::Stack,
    label: gtk4::Label,
    shown: gtk4::Box,
    entry: gtk4::Entry,
    text: RefCell<String>,
}

impl EditableTitle {
    /// One for a page, with as many as three lines.
    pub fn with_lines(edit_tooltip: &str, save: impl Fn(&str) + 'static) -> Rc<Self> {
        let title = Self::new(edit_tooltip, save);
        let label = &title.label;
        label.set_css_classes(&["title-3"]);
        label.set_wrap(true);
        label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        label.set_lines(3);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        label.set_justify(gtk4::Justification::Center);
        title
    }

    /// `save` gets the new text once the user accepts it.
    pub fn new(edit_tooltip: &str, save: impl Fn(&str) + 'static) -> Rc<Self> {
        // The names of the parts of a file only differ at their ends.
        let label = gtk4::Label::builder().ellipsize(gtk4::pango::EllipsizeMode::Middle).css_classes(["title"]).build();
        let edit = gtk4::Button::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text(edit_tooltip)
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        let shown = gtk4::Box::builder().spacing(6).halign(gtk4::Align::Center).build();
        shown.append(&label);
        shown.append(&edit);
        let entry = gtk4::Entry::builder()
            .width_chars(8)
            .max_width_chars(48)
            .valign(gtk4::Align::Center)
            .secondary_icon_name("object-select-symbolic")
            .secondary_icon_tooltip_text(tr!("Save").to_string())
            .build();
        entry.update_property(&[gtk4::accessible::Property::Label(edit_tooltip)]);
        let widget = gtk4::Stack::builder().hhomogeneous(false).build();
        widget.add_child(&shown);
        widget.add_child(&entry);
        let title = Rc::new(Self { widget, label, shown, entry, text: RefCell::default() });

        edit.connect_clicked({
            let title = Rc::downgrade(&title);
            move |_| {
                if let Some(title) = title.upgrade() {
                    title.edit();
                }
            }
        });
        let accept = Rc::new({
            let title = Rc::downgrade(&title);
            move || {
                let Some(title) = title.upgrade().filter(|title| title.is_editing()) else {
                    return;
                };
                let text = title.entry.text();
                title.stop_editing();
                if text != title.text.borrow().as_str() {
                    save(&text);
                }
            }
        });
        title.entry.connect_activate({
            let accept = accept.clone();
            move |_| accept()
        });
        title.entry.connect_icon_release(move |_, _| accept());
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let title = Rc::downgrade(&title);
            move |_, key, _, _| match title.upgrade() {
                Some(title) if key == gtk4::gdk::Key::Escape => {
                    title.stop_editing();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        title.entry.add_controller(keys);
        // What has been written isn't lost by going to another place.
        let focus = gtk4::EventControllerFocus::new();
        focus.connect_leave({
            let title = Rc::downgrade(&title);
            move |_| {
                if let Some(title) = title.upgrade().filter(|title| title.entry.text() == title.text.borrow().as_str()) {
                    title.stop_editing();
                }
            }
        });
        title.entry.add_controller(focus);
        title
    }

    pub fn set_text(&self, text: &str) {
        if *self.text.borrow() != text {
            self.text.replace(text.to_string());
            self.label.set_text(text);
            self.label.set_tooltip_text(Some(text));
        }
    }

    fn is_editing(&self) -> bool {
        self.widget.visible_child().as_ref() == Some(self.entry.upcast_ref())
    }

    fn edit(&self) {
        let text = self.text.borrow().clone();
        self.entry.set_text(&text);
        self.widget.set_visible_child(&self.entry);
        self.entry.grab_focus();
        // Without its extension, as in Files.
        let is_extension = |end: &str| (1..=4).contains(&end.len()) && end.chars().all(char::is_alphanumeric);
        if let Some((name, _)) = text.rsplit_once('.').filter(|(name, end)| !name.is_empty() && is_extension(end)) {
            self.entry.select_region(0, name.chars().count() as i32);
        }
    }

    pub fn stop_editing(&self) {
        if self.is_editing() {
            self.widget.set_visible_child(&self.shown);
        }
    }
}
