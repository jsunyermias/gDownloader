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

use crate::gui::properties_panel::{priority_icons, priority_label, PRIORITIES};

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
    /// One of [`PRIORITIES`].
    pub priority: String,
    pub comment: String,
    /// Where it's downloaded from, hidden if empty.
    pub url: String,
    /// The rest, which can't be edited, as label and value. Those without a
    /// value are left out.
    pub details: Vec<(String, String)>,
}

/// What takes longer to find out, see [`PackageActions::load_extras`].
#[derive(Clone, Default)]
pub struct PackageExtras {
    /// `None` if there's nothing to extract in the package.
    pub archive: Option<ArchiveOptions>,
    /// To show after those of [`PackageInfo`].
    pub details: Vec<(String, String)>,
}

#[derive(Clone, Default)]
pub struct ArchiveOptions {
    pub password: String,
    pub auto_extract: bool,
}

/// How often the extras are loaded again while in sight.
const EXTRAS_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Called with a package's uuid and the new value when the user edits it.
pub struct PackageActions {
    pub rename: Box<dyn Fn(i64, String)>,
    pub set_directory: Box<dyn Fn(i64, String)>,
    pub set_priority: Box<dyn Fn(i64, String)>,
    pub set_comment: Box<dyn Fn(i64, String)>,
    pub set_archive_password: Box<dyn Fn(i64, String)>,
    /// With `"true"` or `"false"`.
    pub set_auto_extract: Box<dyn Fn(i64, String)>,
    /// Reads the extras in the background and passes them to the function.
    pub load_extras: Box<dyn Fn(i64, Box<dyn FnOnce(PackageExtras)>)>,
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

    let update = Rc::new(move |header: &gtk4::ListHeader, strip: &Rc<Strip>| {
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
    let known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>> = Rc::default();
    let strips: Rc<RefCell<HashMap<gtk4::ListHeader, Rc<Strip>>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup({
        let strips = strips.clone();
        move |_, header| {
            let header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
            let strip = Strip::build(actions.clone(), known_extras.clone());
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

    glib::timeout_add_local(EXTRAS_INTERVAL, {
        let (view, strips) = (view.downgrade(), strips.clone());
        move || {
            if view.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            for strip in strips.borrow().values() {
                if strip.bound.get() && strip.widget.is_mapped() {
                    strip.load_extras();
                }
            }
            glib::ControlFlow::Continue
        }
    });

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
    priority: gtk4::DropDown,
    /// Shown when the package has something to extract.
    archive: [gtk4::Box; 2],
    password: Rc<Field>,
    auto_extract: gtk4::Switch,
    /// Shown when the package has an address.
    url_box: gtk4::Box,
    url: gtk4::Label,
    details: adw::WrapBox,
    /// The part of `details` in [`PackageInfo`].
    info_details: RefCell<Vec<(String, String)>>,
    extras: RefCell<PackageExtras>,
    /// Shared by all the strips: the last extras of each package, to show until
    /// they are loaded.
    known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
    /// Counts the changes that make the extras being loaded out of date.
    edits: Cell<u32>,
    /// Set while the priority and the switch are changed from here rather than
    /// by the user.
    loading: Cell<bool>,
    actions: Rc<PackageActions>,
}

impl Strip {
    fn build(
        actions: Rc<PackageActions>,
        known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
    ) -> Rc<Self> {
        let (name, save_to, comment) = (Field::new(), Field::new(), Field::new());
        let password = Field::new();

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

        let labels = gtk4::StringList::new(&[]);
        for key in PRIORITIES {
            labels.append(&priority_label(key));
        }
        let priority = crate::gui::fields::icon_dropdown(labels, priority_icons());

        let auto_extract = gtk4::Switch::new();
        auto_extract.set_halign(gtk4::Align::Start);
        auto_extract.set_valign(gtk4::Align::Center);
        auto_extract.set_vexpand(true);
        let archive = [
            captioned(tr!("Extraction Password").as_ref(), &password.entry),
            captioned(tr!("Auto Extract").as_ref(), &auto_extract),
        ];

        let url = gtk4::Label::new(None);
        url.set_xalign(0.0);
        url.set_selectable(true);
        url.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        let url_box = captioned(tr!("Download from").as_ref(), &url);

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
        widget.attach(&captioned(tr!("Comment").as_ref(), &comment.entry), 0, 1, 1, 1);
        widget.attach(&captioned(tr!("Priority").as_ref(), &priority), 1, 1, 1, 1);
        widget.attach(&archive[0], 0, 2, 1, 1);
        widget.attach(&archive[1], 1, 2, 1, 1);
        widget.attach(&url_box, 0, 3, 2, 1);
        widget.attach(&details, 0, 4, 2, 1);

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
            priority,
            archive,
            password,
            auto_extract,
            url_box,
            url,
            details,
            info_details: RefCell::default(),
            extras: RefCell::default(),
            known_extras,
            edits: Cell::new(0),
            loading: Cell::new(false),
            actions: actions.clone(),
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
                strip.forget_extras();
                action(&actions)(strip.uuid.get(), text.to_string());
                Applied::Yes
            });
        };
        on_apply(&strip.name, false, |actions| &actions.rename);
        on_apply(&strip.save_to, false, |actions| &actions.set_directory);
        on_apply(&strip.comment, true, |actions| &actions.set_comment);
        on_apply(&strip.password, true, |actions| &actions.set_archive_password);
        strip.priority.connect_selected_notify({
            let strip = Rc::downgrade(&strip);
            move |dropdown| {
                let Some(strip) = strip.upgrade().filter(|strip| !strip.loading.get()) else {
                    return;
                };
                if let Some(key) = PRIORITIES.get(dropdown.selected() as usize) {
                    (strip.actions.set_priority)(strip.uuid.get(), key.to_string());
                }
            }
        });
        strip.auto_extract.connect_active_notify({
            let strip = Rc::downgrade(&strip);
            move |switch| {
                let Some(strip) = strip.upgrade().filter(|strip| !strip.loading.get()) else {
                    return;
                };
                strip.forget_extras();
                (strip.actions.set_auto_extract)(strip.uuid.get(), switch.is_active().to_string());
            }
        });
        strip
    }

    fn set_info(self: &Rc<Self>, info: &PackageInfo) {
        let same_package = self.uuid.replace(info.uuid) == info.uuid;
        for (field, text) in
            [(&self.name, &info.name), (&self.save_to, &info.save_to), (&self.comment, &info.comment)]
        {
            // Not while the user is typing.
            if !(same_package && field.has_changes()) {
                field.load(text);
            }
        }

        let priority = PRIORITIES.iter().position(|key| *key == info.priority);
        let default = PRIORITIES.iter().position(|key| *key == "DEFAULT");
        self.loading.set(true);
        self.priority.set_selected(priority.or(default).unwrap_or(0) as u32);
        self.loading.set(false);

        self.url_box.set_visible(!info.url.is_empty());
        // Setting it would drop the selection.
        if self.url.text() != info.url {
            self.url.set_text(&info.url);
            self.url.set_tooltip_text(Some(&info.url));
        }

        self.info_details.replace(info.details.clone());
        if !same_package {
            let known = self.known_extras.borrow().get(&info.uuid).cloned();
            self.set_extras(known.unwrap_or_default(), false);
            self.load_extras();
        }
        self.show_details();
    }

    fn load_extras(self: &Rc<Self>) {
        let uuid = self.uuid.get();
        if uuid == 0 {
            return;
        }
        let (strip, edits) = (Rc::downgrade(self), self.edits.get());
        let on_loaded = move |extras: PackageExtras| {
            let Some(strip) = strip.upgrade() else {
                return;
            };
            if strip.uuid.get() == uuid && strip.edits.get() == edits {
                strip.known_extras.borrow_mut().insert(uuid, extras.clone());
                strip.set_extras(extras, true);
                strip.show_details();
            }
        };
        (self.actions.load_extras)(uuid, Box::new(on_loaded));
    }

    /// To call when the user changes something in the extras.
    fn forget_extras(&self) {
        self.edits.set(self.edits.get() + 1);
        self.known_extras.borrow_mut().remove(&self.uuid.get());
    }

    fn set_extras(&self, extras: PackageExtras, same_package: bool) {
        for widget in &self.archive {
            widget.set_visible(extras.archive.is_some());
        }
        let archive = extras.archive.clone().unwrap_or_default();
        if !(same_package && self.password.has_changes()) {
            self.password.load(&archive.password);
        }
        self.loading.set(true);
        self.auto_extract.set_active(archive.auto_extract);
        self.loading.set(false);
        self.extras.replace(extras);
    }

    fn show_details(&self) {
        let info = self.info_details.borrow();
        let extras = self.extras.borrow();
        let details = info.iter().chain(&extras.details);

        let mut detail = self.details.first_child();
        for (label, value) in details.filter(|(_, value)| !value.is_empty()) {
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
