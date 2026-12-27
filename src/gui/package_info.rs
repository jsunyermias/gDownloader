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

//! The strip of details between an expanded package and its links in the
//! downloads table.
//!
//! The cells of a `GtkColumnView` can't span columns, but the headers of its
//! sections take the whole width, and they are neither rows nor selectable. So
//! the links of each package make up a section, and its header is the strip.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gio, glib};

mod imp {
    use super::*;

    /// Splits a `GtkTreeListModel` of packages and links in sections: one per
    /// package, and one for all the links of each expanded package.
    #[derive(Default)]
    pub struct PackageSections {
        pub tree: std::cell::OnceCell<gtk4::TreeListModel>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PackageSections {
        const NAME: &'static str = "GdlPackageSections";
        type Type = super::PackageSections;
        type Interfaces = (gio::ListModel, gtk4::SectionModel);
    }

    impl ObjectImpl for PackageSections {}

    impl ListModelImpl for PackageSections {
        fn item_type(&self) -> glib::Type {
            gtk4::TreeListRow::static_type()
        }

        fn n_items(&self) -> u32 {
            self.tree.get().map_or(0, |tree| tree.n_items())
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.tree.get()?.item(position)
        }
    }

    impl SectionModelImpl for PackageSections {
        fn section(&self, position: u32) -> (u32, u32) {
            let n_items = self.n_items();
            let Some(row) = self.item(position).and_downcast::<gtk4::TreeListRow>() else {
                // What the interface asks for past the end.
                return (n_items, u32::MAX);
            };
            let Some(package) = row.parent() else {
                return (position, position + 1);
            };
            // Links can't be expanded, so they directly follow their package.
            let start = package.position() + 1;
            let links = package.children().map_or(0, |links| links.n_items());
            (start.min(position), (start + links).clamp(position + 1, n_items))
        }
    }
}

glib::wrapper! {
    pub struct PackageSections(ObjectSubclass<imp::PackageSections>)
        @implements gio::ListModel, gtk4::SectionModel;
}

impl PackageSections {
    fn new(tree: gtk4::TreeListModel) -> Self {
        let sections: Self = glib::Object::new();
        tree.connect_items_changed({
            let sections = sections.downgrade();
            move |_, position, removed, added| {
                if let Some(sections) = sections.upgrade() {
                    sections.items_changed(position, removed, added);
                }
            }
        });
        sections.imp().tree.set(tree).expect("just created");
        sections
    }
}

/// Shows the strip under the expanded packages of `view`, whose `selection`
/// must be over a `GtkTreeListModel`. `details` lists what to show of a
/// package, as label and value; those without a value are left out.
///
/// Returns a function to call when a package changes without the model telling
/// about it.
pub fn show_package_info(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    details: impl Fn(&glib::BoxedAnyObject) -> Vec<(String, String)> + 'static,
) -> Rc<dyn Fn()> {
    if let Some(tree) = selection.model().and_downcast::<gtk4::TreeListModel>() {
        selection.set_model(Some(&PackageSections::new(tree)));
    }

    let update = Rc::new(move |header: &gtk4::ListHeader| {
        let Some(wrap) = header.child().and_downcast::<adw::WrapBox>() else {
            return;
        };
        let package = header
            .item()
            .and_downcast::<gtk4::TreeListRow>()
            .and_then(|row| row.parent())
            .and_then(|package| package.item())
            .and_downcast::<glib::BoxedAnyObject>();
        // The section of a package itself has no strip.
        wrap.set_visible(package.is_some());
        let details = package.map(|package| details(&package)).unwrap_or_default();
        let mut field = wrap.first_child();
        for (label, value) in details.iter().filter(|(_, value)| !value.is_empty()) {
            let widget = field.take().unwrap_or_else(|| {
                let widget = build_field();
                wrap.append(&widget);
                widget
            });
            set_field(&widget, label, value);
            field = widget.next_sibling();
        }
        while let Some(widget) = field {
            field = widget.next_sibling();
            wrap.remove(&widget);
        }
    });

    let bound: Rc<RefCell<Vec<gtk4::ListHeader>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup(|_, header| {
        let header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
        let wrap = adw::WrapBox::new();
        wrap.add_css_class("package-info");
        wrap.set_child_spacing(24);
        wrap.set_line_spacing(6);
        header.set_child(Some(&wrap));
    });
    factory.connect_bind({
        let (bound, update) = (bound.clone(), update.clone());
        move |_, header| {
            let header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
            update(header);
            bound.borrow_mut().push(header.clone());
        }
    });
    factory.connect_unbind({
        let bound = bound.clone();
        move |_, header| {
            bound.borrow_mut().retain(|other| other.upcast_ref::<glib::Object>() != header);
        }
    });
    view.set_header_factory(Some(&factory));

    Rc::new(move || bound.borrow().iter().for_each(|header| update(header)))
}

/// A label over its value, like the figures in `overview_panel`.
fn build_field() -> gtk4::Widget {
    let label = gtk4::Label::new(None);
    label.set_xalign(0.0);
    label.add_css_class("caption");
    label.add_css_class("dim-label");
    let value = gtk4::Label::new(None);
    value.set_xalign(0.0);
    value.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    let field = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    field.append(&label);
    field.append(&value);
    field.upcast()
}

fn set_field(field: &gtk4::Widget, label: &str, value: &str) {
    if let Some(widget) = field.first_child().and_downcast::<gtk4::Label>() {
        widget.set_text(label);
    }
    if let Some(widget) = field.last_child().and_downcast::<gtk4::Label>() {
        // A comment may have several lines.
        widget.set_text(&value.replace('\n', " "));
        widget.set_tooltip_text(Some(value));
    }
}
