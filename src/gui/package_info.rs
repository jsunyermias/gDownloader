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

//! What the downloads table shows of an expanded package around its links: the
//! strip before them, with the package's properties, some of them editable, and
//! the footer after them, with its dates.
//!
//! The cells of a `GtkColumnView` can't span columns, but the headers of its
//! sections take the whole width, and they are neither rows nor selectable. So
//! the links of each package make up a section, and its header is the strip.
//!
//! There are no section footers, but the header of the next section is in the
//! same place. For the last package to have a next section too, the model ends
//! with an item of its own, whose row can't be seen nor used.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gio, glib};

use crate::gui::properties_panel::{priority_icons, priority_label, PRIORITIES};

/// Marks the strip, for the style sheet and [`is_editing`].
const CSS_CLASS: &str = "package-info";
const FOOTER_CSS_CLASS: &str = "package-footer";

/// Shown in place of an empty or unknown value.
const NOTHING: &str = "–";

mod imp {
    use super::*;

    /// Splits a `GtkTreeListModel` of packages and links in sections: one per
    /// package, and one for all the links of each expanded package. Unless it's
    /// empty, there's one more at the end, with `tail`.
    #[derive(Default)]
    pub struct PackageSections {
        pub tree: std::cell::OnceCell<gtk4::TreeListModel>,
        pub tail: std::cell::OnceCell<glib::Object>,
    }

    impl PackageSections {
        fn n_rows(&self) -> u32 {
            self.tree.get().map_or(0, |tree| tree.n_items())
        }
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
            glib::Object::static_type()
        }

        fn n_items(&self) -> u32 {
            match self.n_rows() {
                0 => 0,
                rows => rows + 1,
            }
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            if position > 0 && position == self.n_rows() {
                return self.tail.get().cloned();
            }
            self.tree.get()?.item(position)
        }
    }

    impl SectionModelImpl for PackageSections {
        fn section(&self, position: u32) -> (u32, u32) {
            let (n_items, n_rows) = (self.n_items(), self.n_rows());
            if position == n_rows && position < n_items {
                return (position, position + 1);
            }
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
            (start.min(position), (start + links).clamp(position + 1, n_rows))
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
            move |tree, position, removed, added| {
                let Some(sections) = sections.upgrade() else {
                    return;
                };
                let rows = tree.n_items();
                let had_tail = rows + removed > added;
                // The tail comes and goes with the rows.
                let (removed, added) = match (had_tail, rows > 0) {
                    (true, false) => (removed + 1, added),
                    (false, true) => (removed, added + 1),
                    _ => (removed, added),
                };
                sections.items_changed(position, removed, added);
            }
        });
        sections.imp().tree.set(tree).expect("just created");
        let tail = glib::BoxedAnyObject::new(()).upcast();
        sections.imp().tail.set(tail).expect("just created");
        sections
    }
}

/// A read-only value of a package.
#[derive(Clone)]
pub struct Detail {
    pub label: String,
    /// The detail is left out if this is empty.
    pub values: Vec<DetailValue>,
}

#[derive(Clone)]
pub struct DetailValue {
    pub text: String,
    /// With the CSS class for its color, if any.
    pub icon: Option<(gio::Icon, &'static str)>,
}

impl Detail {
    /// Without a value if `text` is empty.
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let values = match text.is_empty() {
            true => vec![],
            false => vec![DetailValue { text, icon: None }],
        };
        Self { label: label.into(), values }
    }
}

/// What the strip and the footer show of a package.
#[derive(Default)]
pub struct PackageInfo {
    pub uuid: i64,
    pub save_to: String,
    /// One of [`PRIORITIES`].
    pub priority: String,
    pub comment: String,
    pub enabled: bool,
    /// Where its links come from.
    pub hosters: Vec<DetailValue>,
    /// The rest, which can't be edited.
    pub details: Vec<Detail>,
    /// These are for the footer. Empty if unknown.
    pub added: String,
    pub finished: String,
}

/// More for the footer, empty if unknown.
#[derive(Clone, Default)]
pub struct SavedDetails {
    pub modified: String,
    pub duration: String,
}

/// What takes longer to find out, see [`PackageActions::load_extras`].
#[derive(Clone, Default)]
pub struct PackageExtras {
    /// `None` if there's nothing to extract in the package.
    pub archive: Option<ArchiveOptions>,
    /// Empty if unknown.
    pub max_chunks: String,
}

#[derive(Clone, Default)]
pub struct ArchiveOptions {
    pub password: String,
    pub auto_extract: bool,
}

/// How often the extras and the footers are loaded again while in sight.
const EXTRAS_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Called with a package's uuid and the new value when the user edits it.
pub struct PackageActions {
    pub set_directory: Box<dyn Fn(i64, String)>,
    pub set_priority: Box<dyn Fn(i64, String)>,
    pub set_comment: Box<dyn Fn(i64, String)>,
    /// Sets the extraction password and whether to extract automatically, those
    /// that aren't `None`.
    pub set_archive: Box<dyn Fn(i64, Option<String>, Option<bool>)>,
    /// Of the package and all its links.
    pub set_enabled: Box<dyn Fn(i64, bool)>,
    /// Asks before.
    pub remove: Box<dyn Fn(i64)>,
    /// Reads the extras in the background and passes them to the function.
    pub load_extras: Box<dyn Fn(i64, Box<dyn FnOnce(PackageExtras)>)>,
    /// The same with those of the footer.
    pub load_saved: Box<dyn Fn(i64, Box<dyn FnOnce(SavedDetails)>)>,
}

/// Whether `focus`, the widget with the keyboard focus, is in a strip.
pub fn is_editing(focus: &gtk4::Widget) -> bool {
    std::iter::successors(Some(focus.clone()), |widget| widget.parent())
        .any(|widget| widget.has_css_class(CSS_CLASS))
}

/// The widgets of a section's header, of which one is visible at most.
struct Header {
    /// For the links of a package.
    strip: Rc<Strip>,
    /// For what follows the links of a package.
    footer: Rc<Footer>,
}

impl Header {
    fn update(
        &self,
        header: &gtk4::ListHeader,
        model: Option<&gtk4::SelectionModel>,
        info: &dyn Fn(&glib::BoxedAnyObject) -> Option<PackageInfo>,
    ) {
        // `link` is a row of the package or not.
        let package_info = |link: Option<glib::Object>| {
            let package = link.and_downcast::<gtk4::TreeListRow>()?.parent()?;
            info(&package.item().and_downcast()?)
        };
        let strip = package_info(header.item());
        self.strip.widget.set_visible(strip.is_some());
        self.strip.set_info(&strip.as_ref().unwrap_or(&PackageInfo::default()));

        // Not `header.start()`: it isn't updated when what changes is before it.
        let position = match header.item().and_downcast::<gtk4::TreeListRow>() {
            Some(row) => row.position(),
            None => model.map_or(0, |model| model.n_items().saturating_sub(1)),
        };
        let footer = match (&strip, position.checked_sub(1)) {
            (None, Some(previous)) => package_info(model.and_then(|model| model.item(previous))),
            _ => None,
        };
        self.footer.widget.set_visible(footer.is_some());
        self.footer.set_info(&footer.unwrap_or_default());
    }
}

/// Shows the strip and the footer of the expanded packages of `view`, whose
/// `selection` must be over a `GtkTreeListModel`. `info` reads a package.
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
    let rows = gtk4::SignalListItemFactory::new();
    rows.connect_bind(|_, row| {
        let row = row.downcast_ref::<gtk4::ColumnViewRow>().unwrap();
        let is_real = row.item().is_some_and(|item| item.is::<gtk4::TreeListRow>());
        row.set_selectable(is_real);
        row.set_activatable(is_real);
        row.set_focusable(is_real);
    });
    view.set_row_factory(Some(&rows));
    keep_off_the_tail(view);

    let update = Rc::new({
        let view = view.downgrade();
        move |list_header: &gtk4::ListHeader, header: &Header| {
            let model = view.upgrade().and_then(|view| view.model());
            header.update(list_header, model.as_ref(), &info);
        }
    });

    let actions = Rc::new(actions);
    let known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>> = Rc::default();
    let known_saved: Rc<RefCell<HashMap<i64, SavedDetails>>> = Rc::default();
    let drafts = Drafts::default();
    let headers: Rc<RefCell<HashMap<gtk4::ListHeader, Rc<Header>>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup({
        let headers = headers.clone();
        move |_, list_header| {
            let list_header = list_header.downcast_ref::<gtk4::ListHeader>().unwrap();
            let header = Header {
                strip: Strip::build(list_header, actions.clone(), known_extras.clone(), drafts.clone()),
                footer: Footer::build(actions.clone(), known_saved.clone()),
            };
            let child = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            child.append(&header.strip.widget);
            child.append(&header.footer.widget);
            list_header.set_child(Some(&child));
            headers.borrow_mut().insert(list_header.clone(), Rc::new(header));
        }
    });
    let header_of = {
        let headers = headers.clone();
        move |header: &glib::Object| {
            let list_header = header.downcast_ref::<gtk4::ListHeader>().unwrap();
            headers.borrow().get(list_header).cloned().map(|header| (list_header.clone(), header))
        }
    };
    factory.connect_bind({
        let (header_of, update) = (header_of.clone(), update.clone());
        move |_, header| {
            if let Some((list_header, header)) = header_of(header) {
                header.strip.bound.set(true);
                update(&list_header, &header);
            }
        }
    });
    factory.connect_unbind(move |_, header| {
        if let Some((_, header)) = header_of(header) {
            header.strip.bound.set(false);
        }
    });
    factory.connect_teardown({
        let headers = headers.clone();
        move |_, header| {
            headers.borrow_mut().remove(header.downcast_ref::<gtk4::ListHeader>().unwrap());
        }
    });
    view.set_header_factory(Some(&factory));

    let update_all: Rc<dyn Fn()> = Rc::new({
        let headers = headers.clone();
        move || {
            let headers: Vec<_> = headers
                .borrow()
                .iter()
                .filter(|(_, header)| header.strip.bound.get())
                .map(|(list_header, header)| (list_header.clone(), header.clone()))
                .collect();
            for (list_header, header) in headers {
                update(&list_header, &header);
            }
        }
    });

    glib::timeout_add_local(EXTRAS_INTERVAL, {
        let (view, headers) = (view.downgrade(), headers.clone());
        let update_all = update_all.clone();
        move || {
            if view.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            // The icons of the hosters may have arrived.
            update_all();
            for header in headers.borrow().values().filter(|header| header.strip.bound.get()) {
                if header.strip.widget.is_mapped() {
                    header.strip.load_extras();
                }
                if header.footer.widget.is_mapped() {
                    header.footer.load_saved();
                }
            }
            glib::ControlFlow::Continue
        }
    });

    // What precedes a section may change without the section itself changing.
    // Once the list is done updating, and with a priority that beats the next
    // redraw.
    let scheduled = Rc::new(Cell::new(false));
    selection.connect_items_changed({
        let update_all = update_all.clone();
        move |_, _, _, _| {
            if scheduled.replace(true) {
                return;
            }
            let (update_all, scheduled) = (update_all.clone(), scheduled.clone());
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                scheduled.set(false);
                update_all();
                glib::ControlFlow::Break
            });
        }
    });
    update_all
}

/// The keys that go to the end of the list wouldn't select anything there, as
/// the last item isn't a row: selects the last row instead.
fn keep_off_the_tail(view: &gtk4::ColumnView) {
    use gtk4::gdk::{Key, ModifierType};

    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, modifiers| {
        let Some(view) = keys.widget().and_downcast::<gtk4::ColumnView>() else {
            return glib::Propagation::Proceed;
        };
        let goes_down = matches!(key, Key::End | Key::KP_End | Key::Page_Down | Key::KP_Page_Down)
            && !modifiers.intersects(ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK);
        let editing = view.root().and_then(|root| root.focus()).is_some_and(|f| is_editing(&f));
        if goes_down && !editing {
            let selected = |view: &gtk4::ColumnView| view.model().map(|m| m.selection().minimum());
            let before = selected(&view);
            // Once the list has handled the key.
            glib::idle_add_local_once(move || {
                let rows = view.model().map_or(0, |model| model.n_items().saturating_sub(1));
                if rows > 0 && selected(&view) == before {
                    let flags = gtk4::ListScrollFlags::SELECT | gtk4::ListScrollFlags::FOCUS;
                    view.scroll_to(rows - 1, None, flags, None);
                }
            });
        }
        glib::Propagation::Proceed
    });
    view.add_controller(keys);
}

/// The dates of a package and how long it took. When it finished and the
/// duration are below the ends of the progress bar.
struct Footer {
    widget: gtk4::Box,
    dates: adw::WrapBox,
    finished_date: gtk4::Box,
    finished_value: gtk4::Label,
    duration: gtk4::Box,
    duration_value: gtk4::Label,
    uuid: Cell<i64>,
    added: RefCell<String>,
    finished: RefCell<String>,
    saved: RefCell<SavedDetails>,
    /// Shared by all the footers: the last details of each package, to show
    /// until they are loaded.
    known_saved: Rc<RefCell<HashMap<i64, SavedDetails>>>,
    actions: Rc<PackageActions>,
}

impl Footer {
    fn build(
        actions: Rc<PackageActions>,
        known_saved: Rc<RefCell<HashMap<i64, SavedDetails>>>,
    ) -> Rc<Self> {
        let dates = details_box();
        dates.set_hexpand(true);
        let finished_value = gtk4::Label::new(None);
        finished_value.set_halign(gtk4::Align::Start);
        let finished_date = captioned(tr!("Finished").as_ref(), &finished_value);
        let duration_value = gtk4::Label::new(None);
        duration_value.set_halign(gtk4::Align::End);
        let duration = captioned(tr!("Duration").as_ref(), &duration_value);
        duration.set_hexpand(true);
        if let Some(caption) = duration.first_child() {
            caption.set_halign(gtk4::Align::End);
        }
        let below_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        // Not to share the space left with the dates.
        below_bar.set_hexpand(false);
        below_bar.add_css_class("bar-footer");
        below_bar.append(&finished_date);
        below_bar.append(&duration);
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        widget.add_css_class(FOOTER_CSS_CLASS);
        widget.append(&dates);
        widget.append(&below_bar);
        let remove = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_REMOVE);
        remove.set_tooltip_text(Some(tr!("Delete").as_ref()));
        remove.add_css_class("delete");
        remove.set_valign(gtk4::Align::Center);
        widget.append(&side_slot(&remove));
        let footer = Rc::new(Self {
            widget,
            dates,
            finished_date,
            finished_value,
            duration,
            duration_value,
            uuid: Cell::new(0),
            added: RefCell::default(),
            finished: RefCell::default(),
            saved: RefCell::default(),
            known_saved,
            actions,
        });
        remove.connect_clicked({
            let footer = Rc::downgrade(&footer);
            move |_| {
                if let Some(footer) = footer.upgrade() {
                    (footer.actions.remove)(footer.uuid.get());
                }
            }
        });
        footer
    }

    fn set_info(self: &Rc<Self>, info: &PackageInfo) {
        set_dimmed(&self.widget, !info.enabled);
        self.added.replace(info.added.clone());
        self.finished.replace(info.finished.clone());
        if self.uuid.replace(info.uuid) != info.uuid {
            let known = self.known_saved.borrow().get(&info.uuid).cloned();
            self.saved.replace(known.unwrap_or_default());
            self.load_saved();
        }
        self.show();
    }

    fn load_saved(self: &Rc<Self>) {
        let uuid = self.uuid.get();
        if uuid == 0 {
            return;
        }
        let footer = Rc::downgrade(self);
        let on_loaded = move |saved: SavedDetails| {
            let Some(footer) = footer.upgrade() else {
                return;
            };
            footer.known_saved.borrow_mut().insert(uuid, saved.clone());
            if footer.uuid.get() == uuid {
                footer.saved.replace(saved);
                footer.show();
            }
        };
        (self.actions.load_saved)(uuid, Box::new(on_loaded));
    }

    fn show(&self) {
        let saved = self.saved.borrow();
        let details = [
            Detail::new(tr!("Added"), self.added.borrow().as_str()),
            Detail::new(tr!("Modified"), saved.modified.as_str()),
        ];
        show_details(&self.dates, details.iter());
        let finished = self.finished.borrow();
        self.finished_date.set_visible(!finished.is_empty());
        self.finished_value.set_text(&finished);
        self.duration.set_visible(!saved.duration.is_empty());
        self.duration_value.set_text(&saved.duration);
    }
}

/// What can be edited of a package.
#[derive(Clone, Default)]
struct Values {
    save_to: String,
    comment: String,
    /// Position in [`PRIORITIES`].
    priority: u32,
    password: String,
    auto_extract: bool,
}

/// How long what was saved is shown instead of what JDownloader says, which may
/// not know about it yet.
const SAVED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// A package being edited.
struct Draft {
    /// What it had before.
    original: Values,
    edited: Values,
    /// When the user finished, if so.
    saved: Option<std::time::Instant>,
}

impl Draft {
    /// Takes from `values` what the user hasn't changed.
    fn update(&mut self, values: &Values) {
        fn update<T: Clone + PartialEq>(original: &mut T, edited: &mut T, value: &T) {
            if original == edited {
                original.clone_from(value);
                edited.clone_from(value);
            }
        }
        let (original, edited) = (&mut self.original, &mut self.edited);
        update(&mut original.save_to, &mut edited.save_to, &values.save_to);
        update(&mut original.comment, &mut edited.comment, &values.comment);
        update(&mut original.priority, &mut edited.priority, &values.priority);
        update(&mut original.password, &mut edited.password, &values.password);
        update(&mut original.auto_extract, &mut edited.auto_extract, &values.auto_extract);
    }
}

/// Shared by all the strips, by package. The list may show a package in another
/// strip at any time, or in none, and what the user is typing has to survive.
type Drafts = Rc<RefCell<HashMap<i64, Draft>>>;

fn entry() -> gtk4::Entry {
    let entry = gtk4::Entry::new();
    entry.set_hexpand(true);
    entry.set_width_chars(1);
    entry
}

struct Strip {
    widget: gtk4::Grid,
    /// What it's in.
    list_header: glib::WeakRef<gtk4::ListHeader>,
    uuid: Cell<i64>,
    /// Whether it's in use.
    bound: Cell<bool>,
    save_to: gtk4::Entry,
    browse: gtk4::Button,
    comment: gtk4::TextView,
    /// In place of an empty comment.
    no_comment: gtk4::Label,
    priority: gtk4::DropDown,
    /// Shown when the package has something to extract.
    archive: [gtk4::Box; 2],
    password: gtk4::Entry,
    auto_extract: gtk4::Switch,
    /// In place of the switch while not editing.
    auto_extract_text: gtk4::Label,
    /// Starts and finishes editing.
    edit: gtk4::Button,
    /// Pressed while the package is enabled.
    enabled: gtk4::ToggleButton,
    /// In the menu of the button with the dots.
    max_chunks: gtk4::Label,
    /// Where that button is.
    more_slot: gtk4::Box,
    hosters: adw::WrapBox,
    details: adw::WrapBox,
    /// Shared by all the strips: the last extras of each package, to show until
    /// they are loaded.
    known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
    /// Counts the changes that make the extras being loaded out of date.
    edits: Cell<u32>,
    /// What JDownloader says.
    values: RefCell<Values>,
    drafts: Drafts,
    /// Set while the fields are changed from here rather than by the user.
    loading: Cell<bool>,
    actions: Rc<PackageActions>,
}

impl Strip {
    fn build(
        list_header: &gtk4::ListHeader,
        actions: Rc<PackageActions>,
        known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
        drafts: Drafts,
    ) -> Rc<Self> {
        let (save_to_entry, password_entry) = (entry(), entry());
        let comment_view = gtk4::TextView::new();
        comment_view.set_wrap_mode(gtk4::WrapMode::WordChar);
        comment_view.set_accepts_tab(false);
        let comment_scroll = gtk4::ScrolledWindow::new();
        comment_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        comment_scroll.set_vexpand(true);
        comment_scroll.add_css_class("text-box");
        comment_scroll.set_child(Some(&comment_view));
        let no_comment = gtk4::Label::new(Some(NOTHING));
        no_comment.set_halign(gtk4::Align::Start);
        no_comment.set_valign(gtk4::Align::Start);
        no_comment.set_margin_top(6);
        no_comment.set_can_target(false);
        let comment_box = gtk4::Overlay::new();
        comment_box.set_child(Some(&comment_scroll));
        comment_box.add_overlay(&no_comment);

        let browse = gtk4::Button::from_icon_name("folder-symbolic");
        browse.set_tooltip_text(Some(tr!("Browse…").as_ref()));
        browse.connect_clicked({
            let entry = save_to_entry.clone();
            move |button| browse_folder(button, &entry)
        });
        let save_to_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        save_to_box.add_css_class("linked");
        save_to_box.append(&save_to_entry);
        save_to_box.append(&browse);

        let labels = gtk4::StringList::new(&[]);
        for key in PRIORITIES {
            labels.append(&priority_label(key));
        }
        let priority = crate::gui::fields::icon_dropdown(labels, priority_icons());

        let auto_extract = gtk4::Switch::new();
        auto_extract.set_halign(gtk4::Align::Start);
        auto_extract.set_valign(gtk4::Align::Center);
        let auto_extract_text = gtk4::Label::new(None);
        let auto_extract_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        auto_extract_box.set_vexpand(true);
        auto_extract_box.append(&auto_extract);
        auto_extract_box.append(&auto_extract_text);
        let archive = [
            captioned(tr!("Extraction Password").as_ref(), &password_entry),
            captioned(tr!("Auto Extract").as_ref(), &auto_extract_box),
        ];

        let (hosters, details) = (details_box(), details_box());

        let widget = gtk4::Grid::new();
        widget.add_css_class(CSS_CLASS);
        widget.set_row_spacing(10);
        // The first column is as wide as the name of the rows, whatever the
        // second, which is below the progress bar, leaves.
        let save_to_field = captioned(tr!("Save To").as_ref(), &save_to_box);
        let priority_field = captioned(tr!("Priority").as_ref(), &priority);
        for field in [&save_to_field, &priority_field, &archive[0]] {
            field.set_hexpand(true);
            field.set_margin_end(6);
            // Not to widen the column in narrow windows.
            if let Some(caption) = field.first_child().and_downcast::<gtk4::Label>() {
                caption.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            }
        }
        let comment_field = captioned(tr!("Comment").as_ref(), &comment_box);
        comment_field.set_hexpand(false);
        for field in [&comment_field, &archive[1]] {
            field.set_margin_start(6);
        }
        comment_field.add_css_class("below-bar");
        widget.attach(&save_to_field, 0, 0, 1, 1);
        widget.attach(&priority_field, 0, 1, 1, 1);
        widget.attach(&comment_field, 1, 0, 1, 2);
        widget.attach(&archive[0], 0, 2, 1, 1);
        widget.attach(&archive[1], 1, 2, 1, 1);
        // Below the comment, and no wider. The rest, below the other fields.
        hosters.set_margin_start(6);
        hosters.add_css_class("below-bar");
        details.set_margin_end(6);
        for (column, details) in [&details, &hosters].into_iter().enumerate() {
            details.set_natural_line_length(1);
            details.set_valign(gtk4::Align::Start);
            widget.attach(details, column as i32, 3, 1, 1);
        }

        // Below the button that expands the row, each next to a field.
        let edit = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_EDIT);
        let enabled = side_button(gtk4::ToggleButton::new(), crate::gui::icon_key::ICON_ENABLED);
        enabled.set_active(true);
        enabled.set_tooltip_text(Some(tr!("Disable").as_ref()));
        let buttons = [edit.upcast_ref::<gtk4::Widget>(), enabled.upcast_ref()];
        for (row, button) in buttons.into_iter().enumerate() {
            widget.attach(&field_side_slot(button), 2, row as i32, 1, 1);
        }
        let more = gtk4::MenuButton::new();
        more.set_icon_name("view-more-symbolic");
        more.set_tooltip_text(Some(tr!("More").as_ref()));
        more.set_has_frame(false);
        more.add_css_class("circular");
        more.add_css_class("side-button");
        more.set_halign(gtk4::Align::Center);
        let max_chunks = gtk4::Label::new(None);
        max_chunks.set_halign(gtk4::Align::Start);
        let options = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        options.add_css_class("package-options");
        options.append(&captioned(tr!("Max. Chunks per Download").as_ref(), &max_chunks));
        let popover = gtk4::Popover::new();
        popover.set_child(Some(&options));
        more.set_popover(Some(&popover));
        let more_slot = field_side_slot(&more);
        widget.attach(&more_slot, 2, 3, 1, 1);

        let strip = Rc::new(Self {
            widget,
            list_header: list_header.downgrade(),
            uuid: Cell::new(0),
            bound: Cell::new(false),
            save_to: save_to_entry,
            browse,
            comment: comment_view,
            no_comment,
            priority,
            archive,
            password: password_entry,
            auto_extract,
            auto_extract_text,
            edit,
            enabled,
            max_chunks,
            more_slot,
            hosters,
            details,
            known_extras,
            edits: Cell::new(0),
            values: RefCell::default(),
            drafts,
            loading: Cell::new(false),
            actions,
        });

        let on_change = {
            let strip = Rc::downgrade(&strip);
            move || {
                if let Some(strip) = strip.upgrade().filter(|strip| !strip.loading.get()) {
                    strip.keep_changes();
                }
            }
        };
        for entry in [&strip.save_to, &strip.password] {
            let on_change = on_change.clone();
            entry.connect_changed(move |_| on_change());
            let strip = Rc::downgrade(&strip);
            entry.connect_activate(move |_| {
                if let Some(strip) = strip.upgrade() {
                    strip.finish_editing(true);
                }
            });
        }
        strip.comment.buffer().connect_changed({
            let on_change = on_change.clone();
            move |_| on_change()
        });
        strip.priority.connect_selected_notify({
            let on_change = on_change.clone();
            move |_| on_change()
        });
        strip.auto_extract.connect_active_notify(move |_| on_change());
        strip.edit.connect_clicked({
            let strip = Rc::downgrade(&strip);
            move |_| {
                let Some(strip) = strip.upgrade() else {
                    return;
                };
                if strip.is_being_edited() {
                    strip.finish_editing(true);
                } else {
                    strip.start_editing();
                }
            }
        });

        // The table has shortcuts of its own, such as Delete to remove the
        // selected downloads, which mustn't work while typing here.
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let strip = Rc::downgrade(&strip);
            move |_, key, _, _| {
                use gtk4::gdk::Key;

                let strip = strip.upgrade().filter(|strip| strip.is_being_edited());
                match (key, strip) {
                    (Key::Escape, Some(strip)) => {
                        strip.finish_editing(false);
                        glib::Propagation::Stop
                    }
                    (Key::Tab | Key::ISO_Left_Tab | Key::Escape, _) => glib::Propagation::Proceed,
                    _ => glib::Propagation::Stop,
                }
            }
        });
        strip.widget.add_controller(keys);

        strip.enabled.connect_active_notify({
            let strip = Rc::downgrade(&strip);
            move |button| {
                let is_enabled = button.is_active();
                let tooltip = if is_enabled { tr!("Disable") } else { tr!("Enable") };
                button.set_tooltip_text(Some(tooltip.as_ref()));
                let Some(strip) = strip.upgrade().filter(|strip| !strip.loading.get()) else {
                    return;
                };
                (strip.actions.set_enabled)(strip.uuid.get(), is_enabled);
            }
        });
        strip
    }

    fn set_info(self: &Rc<Self>, info: &PackageInfo) {
        let same_package = self.uuid.replace(info.uuid) == info.uuid;
        let priority = PRIORITIES.iter().position(|key| *key == info.priority);
        let default = PRIORITIES.iter().position(|key| *key == "DEFAULT");
        {
            let mut values = self.values.borrow_mut();
            values.save_to.clone_from(&info.save_to);
            values.comment.clone_from(&info.comment);
            values.priority = priority.or(default).unwrap_or(0) as u32;
        }
        self.loading.set(true);
        self.enabled.set_active(info.enabled);
        self.loading.set(false);
        set_dimmed(&self.widget, !info.enabled);

        let hosters = Detail { label: tr!("Hoster").to_string(), values: info.hosters.clone() };
        show_details(&self.hosters, [&hosters].into_iter());
        show_details(&self.details, info.details.iter());
        if !same_package {
            let known = self.known_extras.borrow().get(&info.uuid).cloned();
            self.set_extras(known.unwrap_or_default());
            self.load_extras();
        } else {
            self.show_values();
        }
    }

    fn is_being_edited(&self) -> bool {
        self.drafts.borrow().get(&self.uuid.get()).is_some_and(|draft| draft.saved.is_none())
    }

    /// Shows the values, or the user's if the package is being edited.
    fn show_values(&self) {
        let (values, editing) = {
            let mut drafts = self.drafts.borrow_mut();
            let uuid = self.uuid.get();
            let is_over = |draft: &Draft| draft.saved.is_some_and(|saved| saved.elapsed() > SAVED_FOR);
            if drafts.get(&uuid).is_some_and(is_over) {
                drafts.remove(&uuid);
            }
            match drafts.get_mut(&uuid) {
                Some(draft) => {
                    draft.update(&self.values.borrow());
                    (draft.edited.clone(), draft.saved.is_none())
                }
                None => (self.values.borrow().clone(), false),
            }
        };
        self.loading.set(true);
        // Not to move the cursor.
        for (entry, text) in [(&self.save_to, &values.save_to), (&self.password, &values.password)] {
            if entry.text() != *text {
                entry.set_text(text);
            }
        }
        if self.comment_text() != values.comment {
            self.comment.buffer().set_text(&values.comment);
        }
        self.priority.set_selected(values.priority);
        self.auto_extract.set_active(values.auto_extract);
        self.loading.set(false);

        if editing {
            self.widget.add_css_class("editing");
        } else {
            self.widget.remove_css_class("editing");
        }
        for entry in [&self.save_to, &self.password] {
            entry.set_editable(editing);
            entry.set_can_focus(editing);
            entry.set_can_target(editing);
        }
        self.password.set_placeholder_text(Some(NOTHING).filter(|_| !editing));
        self.browse.set_visible(editing);
        self.comment.set_editable(editing);
        self.comment.set_can_focus(editing);
        self.comment.set_cursor_visible(editing);
        self.no_comment.set_visible(!editing && values.comment.is_empty());
        self.priority.set_can_focus(editing);
        self.priority.set_can_target(editing);
        self.auto_extract.set_visible(editing);
        self.auto_extract_text.set_visible(!editing);
        let auto_extract = if values.auto_extract { tr!("Yes") } else { tr!("No") };
        self.auto_extract_text.set_text(auto_extract.as_ref());
        // It may not fit.
        let field = self.save_to.parent().and_then(|parent| parent.parent());
        if let Some(field) = field {
            field.set_tooltip_text(Some(values.save_to.as_str()).filter(|_| !editing));
        }

        let (icon, tooltip) = if editing {
            (gio::ThemedIcon::new("object-select-symbolic").upcast(), tr!("Save"))
        } else {
            (crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_EDIT), tr!("Edit"))
        };
        if let Some(image) = self.edit.child().and_downcast::<gtk4::Image>() {
            image.set_from_gicon(&icon);
        }
        self.edit.set_tooltip_text(Some(tooltip.as_ref()));
        if editing {
            self.edit.add_css_class("confirm");
        } else {
            self.edit.remove_css_class("confirm");
        }
    }

    fn comment_text(&self) -> glib::GString {
        let buffer = self.comment.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
    }

    /// To call when the user changes a field.
    fn keep_changes(&self) {
        if let Some(draft) = self.drafts.borrow_mut().get_mut(&self.uuid.get()) {
            draft.edited = Values {
                save_to: self.save_to.text().into(),
                comment: self.comment_text().into(),
                priority: self.priority.selected(),
                password: self.password.text().into(),
                auto_extract: self.auto_extract.is_active(),
            };
        }
    }

    fn start_editing(&self) {
        {
            let mut drafts = self.drafts.borrow_mut();
            // Unless it has just been saved.
            let last = drafts.remove(&self.uuid.get()).map(|draft| draft.edited);
            let values = last.unwrap_or_else(|| self.values.borrow().clone());
            let draft = Draft { original: values.clone(), edited: values, saved: None };
            drafts.insert(self.uuid.get(), draft);
        }
        self.show_values();
        self.save_to.grab_focus_without_selecting();
        self.save_to.set_position(-1);
    }

    /// Applies what the user has changed, or forgets it.
    fn finish_editing(&self, save: bool) {
        let uuid = self.uuid.get();
        let Some(mut draft) = self.drafts.borrow_mut().remove(&uuid) else {
            return;
        };
        if save {
            let Draft { original, edited, .. } = &mut draft;
            if edited.save_to.trim().is_empty() {
                edited.save_to.clone_from(&original.save_to);
            }
            let actions = &self.actions;
            if edited.save_to != original.save_to {
                (actions.set_directory)(uuid, edited.save_to.clone());
            }
            if edited.comment != original.comment {
                (actions.set_comment)(uuid, edited.comment.clone());
            }
            if edited.priority != original.priority {
                if let Some(key) = PRIORITIES.get(edited.priority as usize) {
                    (actions.set_priority)(uuid, key.to_string());
                }
            }
            if edited.password != original.password || edited.auto_extract != original.auto_extract {
                self.forget_extras();
                let password = Some(&edited.password).filter(|password| **password != original.password);
                let auto_extract =
                    Some(edited.auto_extract).filter(|enabled| *enabled != original.auto_extract);
                (actions.set_archive)(uuid, password.cloned(), auto_extract);
            }
            draft.saved = Some(std::time::Instant::now());
            self.drafts.borrow_mut().insert(uuid, draft);
        }
        let focus = self.widget.root().and_then(|root| root.focus());
        let had_focus = focus.is_some_and(|focus| focus.is_ancestor(&self.widget));
        self.show_values();
        if had_focus {
            self.focus_first_link();
        }
    }

    /// Gives the focus back to the list, for its shortcuts to work.
    fn focus_first_link(&self) {
        let header = self.widget.ancestor(gtk4::ColumnView::static_type()).zip(self.list_header.upgrade());
        let Some((view, header)) = header else {
            return;
        };
        let link = header.item().and_downcast::<gtk4::TreeListRow>();
        if let Some((view, link)) = view.downcast::<gtk4::ColumnView>().ok().zip(link) {
            view.scroll_to(link.position(), None, gtk4::ListScrollFlags::FOCUS, None);
        }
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
                strip.set_extras(extras);
            }
        };
        (self.actions.load_extras)(uuid, Box::new(on_loaded));
    }

    /// To call when the user changes something in the extras.
    fn forget_extras(&self) {
        self.edits.set(self.edits.get() + 1);
        self.known_extras.borrow_mut().remove(&self.uuid.get());
    }

    fn set_extras(&self, extras: PackageExtras) {
        for widget in &self.archive {
            widget.set_visible(extras.archive.is_some());
        }
        // Right after the other buttons.
        let place = self.widget.layout_manager().map(|layout| layout.layout_child(&self.more_slot));
        if let Some(place) = place.and_downcast::<gtk4::GridLayoutChild>() {
            place.set_row(if extras.archive.is_some() { 2 } else { 3 });
        }
        let archive = extras.archive.clone().unwrap_or_default();
        {
            let mut values = self.values.borrow_mut();
            values.password = archive.password;
            values.auto_extract = archive.auto_extract;
        }
        self.show_values();
        let max_chunks = Some(extras.max_chunks).filter(|chunks| !chunks.is_empty());
        self.max_chunks.set_text(max_chunks.as_deref().unwrap_or(NOTHING));
    }
}

fn details_box() -> adw::WrapBox {
    let details = adw::WrapBox::new();
    details.set_child_spacing(24);
    details.set_line_spacing(6);
    details
}

/// Fills `widget` with `details`, reusing what's already there.
fn show_details<'a>(widget: &adw::WrapBox, details: impl Iterator<Item = &'a Detail>) {
    let mut next = widget.first_child();
    for detail in details.filter(|detail| !detail.values.is_empty()) {
        let child = next.take().unwrap_or_else(|| {
            let values = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            values.add_css_class("field-line");
            let child = captioned("", &values).upcast();
            widget.append(&child);
            child
        });
        if let Some(label) = child.first_child().and_downcast::<gtk4::Label>() {
            label.set_text(&detail.label);
            // Not to widen the column in narrow windows.
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        }
        if let Some(values) = child.last_child().and_downcast::<gtk4::Box>() {
            show_values(&values, &detail.values);
        }
        next = child.next_sibling();
    }
    while let Some(child) = next {
        next = child.next_sibling();
        widget.remove(&child);
    }
}

fn show_values(widget: &gtk4::Box, values: &[DetailValue]) {
    let mut next = widget.first_child();
    for value in values {
        let child = next.take().unwrap_or_else(|| {
            let label = gtk4::Label::new(None);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let child = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            child.append(&gtk4::Image::new());
            child.append(&label);
            widget.append(&child);
            child.upcast()
        });
        if let Some(image) = child.first_child().and_downcast::<gtk4::Image>() {
            image.set_visible(value.icon.is_some());
            if let Some((icon, class)) = &value.icon {
                if !image.gicon().is_some_and(|shown| shown.equal(Some(icon))) {
                    image.set_from_gicon(icon);
                }
                image.set_css_classes(&[class]);
            }
        }
        if let Some(label) = child.last_child().and_downcast::<gtk4::Label>() {
            label.set_text(&value.text);
        }
        next = child.next_sibling();
    }
    while let Some(child) = next {
        next = child.next_sibling();
        widget.remove(&child);
    }
}

/// A button like the one that expands a row.
fn side_button<B: IsA<gtk4::Button> + IsA<gtk4::Widget>>(button: B, icon: &str) -> B {
    button.set_child(Some(&gtk4::Image::from_gicon(&crate::gui::jd_icon::resolve(icon))));
    for class in ["flat", "circular", "side-button"] {
        button.add_css_class(class);
    }
    button.set_halign(gtk4::Align::Center);
    // The list would take it for the row's.
    button.set_focus_on_click(false);
    button
}

/// Holds `button` in the column of the ones that expand the rows.
fn side_slot(button: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    let slot = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    slot.add_css_class("side-slot");
    button.as_ref().set_vexpand(true);
    slot.append(button);
    slot
}

/// The same, with the button in line with what's in a [`captioned`] field.
fn field_side_slot(button: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    button.as_ref().set_valign(gtk4::Align::Center);
    let line = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    line.add_css_class("field-line");
    line.append(button);
    button.as_ref().set_vexpand(true);
    let slot = side_slot(&captioned("", &line));
    slot.set_valign(gtk4::Align::Start);
    slot
}

/// For what belongs to a disabled package.
fn set_dimmed(widget: &impl IsA<gtk4::Widget>, dimmed: bool) {
    if dimmed {
        widget.as_ref().add_css_class("disabled-package");
    } else {
        widget.as_ref().remove_css_class("disabled-package");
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

/// Lets the user choose the folder in `entry`.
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
        if let Some(path) = folder.path().filter(|_| entry.is_editable() && entry.text() == previous) {
            entry.set_text(&path.to_string_lossy());
        }
    });
}
