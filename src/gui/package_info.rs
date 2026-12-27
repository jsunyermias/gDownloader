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

//! The strip between an expanded package and its links in the downloads table,
//! with the package's properties, some of them editable, and other details.
//!
//! The cells of a `GtkColumnView` can't span columns, but the headers of its
//! sections take the whole width, and they are neither rows nor selectable. So
//! the links of each package make up a section, and its header is the strip.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gio, glib};

/// Marks the strip, for the style sheet and [`is_editing`].
const CSS_CLASS: &str = "package-info";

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

/// What the strip shows of a package.
#[derive(Default)]
pub struct PackageInfo {
    pub uuid: i64,
    pub name: String,
    pub save_to: String,
    pub comment: String,
    /// The rest, which can't be edited, as label and value. Those without a
    /// value are left out.
    pub details: Vec<(String, String)>,
}

/// Called with a package's uuid and the new value when the user edits it.
pub struct PackageActions {
    pub rename: Box<dyn Fn(i64, String)>,
    pub set_directory: Box<dyn Fn(i64, String)>,
    pub set_comment: Box<dyn Fn(i64, String)>,
}

/// Whether `focus`, the widget with the keyboard focus, is in a strip.
pub fn is_editing(focus: &gtk4::Widget) -> bool {
    std::iter::successors(Some(focus.clone()), |widget| widget.parent())
        .any(|widget| widget.has_css_class(CSS_CLASS))
}

/// Shows the strip under the expanded packages of `view`, whose `selection`
/// must be over a `GtkTreeListModel`. `info` reads a package.
///
/// Returns a function to call when a package changes without the model telling
/// about it.
pub fn show_package_info(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    info: impl Fn(&glib::BoxedAnyObject) -> Option<PackageInfo> + 'static,
    actions: PackageActions,
) -> Rc<dyn Fn()> {
    if let Some(tree) = selection.model().and_downcast::<gtk4::TreeListModel>() {
        selection.set_model(Some(&PackageSections::new(tree)));
    }

    let update = Rc::new(move |header: &gtk4::ListHeader, strip: &Strip| {
        let info = header
            .item()
            .and_downcast::<gtk4::TreeListRow>()
            .and_then(|row| row.parent())
            .and_then(|package| package.item())
            .and_downcast::<glib::BoxedAnyObject>()
            .and_then(|package| info(&package));
        // The section of a package itself has no strip.
        strip.widget.set_visible(info.is_some());
        strip.set_info(&info.unwrap_or_default());
    });

    let actions = Rc::new(actions);
    let strips: Rc<RefCell<HashMap<gtk4::ListHeader, Rc<Strip>>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup({
        let strips = strips.clone();
        move |_, header| {
            let header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
            let strip = Strip::build(actions.clone());
            header.set_child(Some(&strip.widget));
            strips.borrow_mut().insert(header.clone(), strip);
        }
    });
    let strip_of = {
        let strips = strips.clone();
        move |header: &glib::Object| {
            let header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
            strips.borrow().get(header).cloned().map(|strip| (header.clone(), strip))
        }
    };
    factory.connect_bind({
        let (strip_of, update) = (strip_of.clone(), update.clone());
        move |_, header| {
            if let Some((header, strip)) = strip_of(header) {
                strip.bound.set(true);
                update(&header, &strip);
            }
        }
    });
    factory.connect_unbind(move |_, header| {
        if let Some((_, strip)) = strip_of(header) {
            strip.bound.set(false);
        }
    });
    factory.connect_teardown({
        let strips = strips.clone();
        move |_, header| {
            strips.borrow_mut().remove(header.downcast_ref::<gtk4::ListHeader>().unwrap());
        }
    });
    view.set_header_factory(Some(&factory));

    Rc::new(move || {
        let strips: Vec<_> =
            strips.borrow().iter().map(|(header, strip)| (header.clone(), strip.clone())).collect();
        for (header, strip) in strips.into_iter().filter(|(_, strip)| strip.bound.get()) {
            update(&header, &strip);
        }
    })
}

enum Applied {
    Yes,
    /// The entry goes back to the text it had.
    Rejected,
    NotNow,
}

/// An entry that applies its text on Enter and when leaving it.
struct Field {
    entry: gtk4::Entry,
    /// The text when it was last loaded or applied.
    applied: RefCell<String>,
}

impl Field {
    fn new() -> Rc<Self> {
        let entry = gtk4::Entry::new();
        entry.set_hexpand(true);
        entry.set_width_chars(8);
        Rc::new(Self { entry, applied: RefCell::default() })
    }

    fn connect_apply(self: &Rc<Self>, apply: impl Fn(&str) -> Applied + 'static) {
        let field = Rc::downgrade(self);
        let apply = Rc::new(move || {
            let Some(field) = field.upgrade() else {
                return;
            };
            let text = field.entry.text().to_string();
            if text == *field.applied.borrow() {
                return;
            }
            match apply(&text) {
                Applied::Yes => {
                    field.applied.replace(text);
                }
                Applied::Rejected => field.entry.set_text(&field.applied.borrow()),
                Applied::NotNow => {}
            }
        });
        self.entry.connect_activate({
            let apply = apply.clone();
            move |_| apply()
        });
        let focus = gtk4::EventControllerFocus::new();
        focus.connect_leave(move |_| apply());
        self.entry.add_controller(focus);
    }

    fn load(&self, text: &str) {
        self.applied.replace(text.to_string());
        if self.entry.text() != text {
            self.entry.set_text(text);
        }
    }

    fn has_changes(&self) -> bool {
        self.entry.text() != *self.applied.borrow()
    }
}

struct Strip {
    widget: gtk4::Grid,
    uuid: Cell<i64>,
    /// The list rebinds the strip whenever the first link changes, that is,
    /// all the time. What the user is typing has to survive that, but mustn't
    /// be applied if the strip goes away instead.
    bound: Cell<bool>,
    name: Rc<Field>,
    save_to: Rc<Field>,
    comment: Rc<Field>,
    details: adw::WrapBox,
}

impl Strip {
    fn build(actions: Rc<PackageActions>) -> Rc<Self> {
        let (name, save_to, comment) = (Field::new(), Field::new(), Field::new());

        let browse = gtk4::Button::from_icon_name("folder-symbolic");
        browse.set_tooltip_text(Some(tr!("Browse…").as_ref()));
        browse.connect_clicked({
            let entry = save_to.entry.clone();
            move |button| browse_folder(button, &entry)
        });
        let save_to_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        save_to_box.add_css_class("linked");
        save_to_box.append(&save_to.entry);
        save_to_box.append(&browse);

        let details = adw::WrapBox::new();
        details.set_child_spacing(24);
        details.set_line_spacing(6);

        let widget = gtk4::Grid::new();
        widget.add_css_class(CSS_CLASS);
        widget.set_column_homogeneous(true);
        widget.set_column_spacing(12);
        widget.set_row_spacing(10);
        widget.attach(&captioned(tr!("Package name").as_ref(), &name.entry), 0, 0, 1, 1);
        widget.attach(&captioned(tr!("Save To").as_ref(), &save_to_box), 1, 0, 1, 1);
        widget.attach(&captioned(tr!("Comment").as_ref(), &comment.entry), 0, 1, 2, 1);
        widget.attach(&details, 0, 2, 2, 1);

        // The table has shortcuts of its own, such as Delete to remove the
        // selected downloads, which mustn't work while typing here.
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(|_, key, _, _| match key {
            gtk4::gdk::Key::Tab | gtk4::gdk::Key::ISO_Left_Tab | gtk4::gdk::Key::Escape => {
                glib::Propagation::Proceed
            }
            _ => glib::Propagation::Stop,
        });
        widget.add_controller(keys);

        let strip = Rc::new(Self {
            widget,
            uuid: Cell::new(0),
            bound: Cell::new(false),
            name,
            save_to,
            comment,
            details,
        });

        let on_apply = |field: &Rc<Field>, accepts_empty: bool, action: fn(&PackageActions) -> &dyn Fn(i64, String)| {
            let (strip, actions) = (Rc::downgrade(&strip), actions.clone());
            field.connect_apply(move |text| {
                let Some(strip) = strip.upgrade().filter(|strip| strip.bound.get()) else {
                    return Applied::NotNow;
                };
                if !accepts_empty && text.trim().is_empty() {
                    return Applied::Rejected;
                }
                action(&actions)(strip.uuid.get(), text.to_string());
                Applied::Yes
            });
        };
        on_apply(&strip.name, false, |actions| &actions.rename);
        on_apply(&strip.save_to, false, |actions| &actions.set_directory);
        on_apply(&strip.comment, true, |actions| &actions.set_comment);
        strip
    }

    fn set_info(&self, info: &PackageInfo) {
        let same_package = self.uuid.replace(info.uuid) == info.uuid;
        for (field, text) in
            [(&self.name, &info.name), (&self.save_to, &info.save_to), (&self.comment, &info.comment)]
        {
            // Not while the user is typing.
            if !(same_package && field.has_changes()) {
                field.load(text);
            }
        }

        let mut detail = self.details.first_child();
        for (label, value) in info.details.iter().filter(|(_, value)| !value.is_empty()) {
            let widget = detail.take().unwrap_or_else(|| {
                let value = gtk4::Label::new(None);
                value.set_xalign(0.0);
                value.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                let widget = captioned("", &value).upcast();
                self.details.append(&widget);
                widget
            });
            for (child, text) in [(widget.first_child(), label), (widget.last_child(), value)] {
                if let Some(child) = child.and_downcast::<gtk4::Label>() {
                    child.set_text(text);
                }
            }
            detail = widget.next_sibling();
        }
        while let Some(widget) = detail {
            detail = widget.next_sibling();
            self.details.remove(&widget);
        }
    }
}

/// `widget` under a small label, like the figures in `overview_panel`.
fn captioned(text: &str, widget: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    let label = gtk4::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("caption");
    label.add_css_class("dim-label");
    let captioned = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    captioned.append(&label);
    captioned.append(widget);
    captioned
}

/// Lets the user choose the folder in `entry`, and applies it.
fn browse_folder(button: &gtk4::Button, entry: &gtk4::Entry) {
    let dialog = gtk4::FileDialog::new();
    dialog.set_title(tr!("Select Folder").as_ref());
    let current = std::path::PathBuf::from(entry.text());
    if current.is_dir() {
        dialog.set_initial_folder(Some(&gio::File::for_path(current)));
    }
    let window = button.root().and_downcast::<gtk4::Window>();
    // The strip may be showing another package by the time the user chooses.
    let previous = entry.text();
    let entry = entry.clone();
    glib::MainContext::default().spawn_local(async move {
        let Ok(folder) = dialog.select_folder_future(window.as_ref()).await else {
            return;
        };
        if let Some(path) = folder.path().filter(|_| entry.text() == previous) {
            entry.set_text(&path.to_string_lossy());
            entry.emit_activate();
        }
    });
}
