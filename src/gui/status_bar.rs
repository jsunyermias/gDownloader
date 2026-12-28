// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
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

//! A line of figures about a list, such as "Speed 9 MiB/s".

use gtk4::prelude::*;

pub struct StatusBar {
    pub widget: gtk4::Box,
    /// Each with its value.
    figures: Vec<(gtk4::Box, gtk4::Label)>,
}

impl StatusBar {
    /// Without anything to show, until it's [`Self::set`]. The last one is at the end.
    pub fn new<const N: usize>(names: [String; N]) -> Self {
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 18);
        widget.add_css_class("status-bar");
        widget.add_css_class("caption");
        let figures = names.map(|name| {
            let name = gtk4::Label::new(Some(&name));
            name.add_css_class("dimmed");
            // What gives way when they don't fit.
            name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let value = gtk4::Label::new(None);
            value.add_css_class("numeric");
            let figure = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            figure.append(&name);
            figure.append(&value);
            figure.set_visible(false);
            widget.append(&figure);
            (figure, value)
        });
        if let Some((figure, value)) = figures.last() {
            value.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            figure.set_hexpand(true);
            figure.set_halign(gtk4::Align::End);
        }
        Self { widget, figures: figures.into() }
    }

    /// Adds `widgets` from the corner of the window on, before the line, which starts
    /// at `indent` whether they are visible or not.
    pub fn add_to_corner(&self, widgets: &[&gtk4::Widget], indent: i32) {
        let corner = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        corner.set_size_request(indent - self.widget.spacing(), -1);
        for widget in widgets {
            corner.append(*widget);
        }
        self.widget.prepend(&corner);
    }

    /// Sets the values, in the order of the names. Those with none are hidden.
    pub fn set<const N: usize>(&self, values: [Option<String>; N]) {
        for ((figure, label), value) in self.figures.iter().zip(values) {
            figure.set_visible(value.is_some());
            label.set_text(&value.unwrap_or_default());
        }
    }
}
