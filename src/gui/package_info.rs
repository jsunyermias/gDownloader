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
    pub set_archive_password: Box<dyn Fn(i64, String)>,
    /// With `"true"` or `"false"`.
    pub set_auto_extract: Box<dyn Fn(i64, String)>,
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
    let headers: Rc<RefCell<HashMap<gtk4::ListHeader, Rc<Header>>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup({
        let headers = headers.clone();
        move |_, list_header| {
            let list_header = list_header.downcast_ref::<gtk4::ListHeader>().unwrap();
            let header = Header {
                strip: Strip::build(actions.clone(), known_extras.clone()),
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

enum Applied {
    Yes,
    /// The entry goes back to the text it had.
    Rejected,
    NotNow,
}

/// Something to write in, which applies its text on Enter and when leaving it.
struct Field {
    input: Input,
    /// The text when it was last loaded or applied.
    applied: RefCell<String>,
}

enum Input {
    Line(gtk4::Entry),
    /// Shift+Enter starts a new line.
    Lines(gtk4::TextView),
}

impl Field {
    fn new(input: Input) -> Rc<Self> {
        Rc::new(Self { input, applied: RefCell::default() })
    }

    fn text(&self) -> glib::GString {
        match &self.input {
            Input::Line(entry) => entry.text(),
            Input::Lines(view) => {
                let buffer = view.buffer();
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), false)
            }
        }
    }

    fn set_text(&self, text: &str) {
        match &self.input {
            Input::Line(entry) => entry.set_text(text),
            Input::Lines(view) => view.buffer().set_text(text),
        }
    }

    fn connect_apply(self: &Rc<Self>, apply: impl Fn(&str) -> Applied + 'static) {
        let field = Rc::downgrade(self);
        let apply = Rc::new(move || {
            let Some(field) = field.upgrade() else {
                return;
            };
            let text = field.text().to_string();
            if text == *field.applied.borrow() {
                return;
            }
            match apply(&text) {
                Applied::Yes => {
                    field.applied.replace(text);
                }
                Applied::Rejected => field.set_text(&field.applied.borrow()),
                Applied::NotNow => {}
            }
        });
        let focus = gtk4::EventControllerFocus::new();
        focus.connect_leave({
            let apply = apply.clone();
            move |_| apply()
        });
        match &self.input {
            Input::Line(entry) => {
                entry.connect_activate(move |_| apply());
                entry.add_controller(focus);
            }
            Input::Lines(view) => {
                connect_enter(view, move || apply());
                view.add_controller(focus);
            }
        }
    }

    fn load(&self, text: &str) {
        self.applied.replace(text.to_string());
        if self.text() != text {
            self.set_text(text);
        }
    }

    fn has_changes(&self) -> bool {
        self.text() != *self.applied.borrow()
    }
}

fn entry() -> gtk4::Entry {
    let entry = gtk4::Entry::new();
    entry.set_hexpand(true);
    entry.set_width_chars(1);
    entry
}

/// Calls `on_enter` instead of starting a new line in `view`, unless Shift is
/// pressed too.
fn connect_enter(view: &gtk4::TextView, on_enter: impl Fn() + 'static) {
    use gtk4::gdk::{Key, ModifierType};

    // Enter also accepts what an input method suggests.
    let composing = Rc::new(Cell::new(false));
    view.connect_preedit_changed({
        let composing = composing.clone();
        move |_, preedit| composing.set(!preedit.is_empty())
    });
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let is_enter = matches!(key, Key::Return | Key::KP_Enter | Key::ISO_Enter);
        if !is_enter || modifiers.contains(ModifierType::SHIFT_MASK) || composing.get() {
            return glib::Propagation::Proceed;
        }
        on_enter();
        glib::Propagation::Stop
    });
    view.add_controller(keys);
}

struct Strip {
    widget: gtk4::Grid,
    uuid: Cell<i64>,
    /// The list rebinds the strip whenever the first link changes, that is,
    /// all the time. What the user is typing has to survive that, but mustn't
    /// be applied if the strip goes away instead.
    bound: Cell<bool>,
    save_to: Rc<Field>,
    comment: Rc<Field>,
    priority: gtk4::DropDown,
    /// Shown when the package has something to extract.
    archive: [gtk4::Box; 2],
    password: Rc<Field>,
    auto_extract: gtk4::Switch,
    /// Pressed while the package is enabled.
    enabled: gtk4::ToggleButton,
    /// In the menu of the button with the dots.
    max_chunks: gtk4::Label,
    hosters: adw::WrapBox,
    details: adw::WrapBox,
    /// Shared by all the strips: the last extras of each package, to show until
    /// they are loaded.
    known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
    /// Counts the changes that make the extras being loaded out of date.
    edits: Cell<u32>,
    /// Set while the priority and the switches are changed from here rather than
    /// by the user.
    loading: Cell<bool>,
    actions: Rc<PackageActions>,
}

impl Strip {
    fn build(
        actions: Rc<PackageActions>,
        known_extras: Rc<RefCell<HashMap<i64, PackageExtras>>>,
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
        auto_extract.set_vexpand(true);
        let archive = [
            captioned(tr!("Extraction Password").as_ref(), &password_entry),
            captioned(tr!("Auto Extract").as_ref(), &auto_extract),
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
        let comment_field = captioned(tr!("Comment").as_ref(), &comment_scroll);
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
        // It does nothing yet.
        edit.set_tooltip_text(Some(tr!("Edit").as_ref()));
        let enabled = side_button(gtk4::ToggleButton::new(), crate::gui::icon_key::ICON_ENABLED);
        enabled.set_active(true);
        enabled.set_tooltip_text(Some(tr!("Disable").as_ref()));
        let buttons = [edit.upcast_ref::<gtk4::Widget>(), enabled.upcast_ref()];
        for (row, button) in buttons.into_iter().enumerate() {
            button.set_valign(gtk4::Align::End);
            // To the middle of the field.
            button.set_margin_bottom(3);
            widget.attach(&side_slot(button), 2, row as i32, 1, 1);
        }
        let more = gtk4::MenuButton::new();
        more.set_icon_name("view-more-symbolic");
        more.set_tooltip_text(Some(tr!("More").as_ref()));
        more.set_has_frame(false);
        more.add_css_class("circular");
        more.add_css_class("side-button");
        more.set_halign(gtk4::Align::Center);
        more.set_valign(gtk4::Align::Center);
        let max_chunks = gtk4::Label::new(None);
        max_chunks.set_halign(gtk4::Align::Start);
        let options = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        options.add_css_class("package-options");
        options.append(&captioned(tr!("Max. Chunks per Download").as_ref(), &max_chunks));
        let popover = gtk4::Popover::new();
        popover.set_child(Some(&options));
        more.set_popover(Some(&popover));
        widget.attach(&side_slot(&more), 2, 3, 1, 1);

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
            save_to: Field::new(Input::Line(save_to_entry)),
            comment: Field::new(Input::Lines(comment_view)),
            priority,
            archive,
            password: Field::new(Input::Line(password_entry)),
            auto_extract,
            enabled,
            max_chunks,
            hosters,
            details,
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
        for (field, text) in [(&self.save_to, &info.save_to), (&self.comment, &info.comment)] {
            // Not while the user is typing.
            if !(same_package && field.has_changes()) {
                field.load(text);
            }
        }

        let priority = PRIORITIES.iter().position(|key| *key == info.priority);
        let default = PRIORITIES.iter().position(|key| *key == "DEFAULT");
        self.loading.set(true);
        self.priority.set_selected(priority.or(default).unwrap_or(0) as u32);
        self.enabled.set_active(info.enabled);
        self.loading.set(false);
        set_dimmed(&self.widget, !info.enabled);

        let hosters = Detail { label: tr!("Hoster").to_string(), values: info.hosters.clone() };
        show_details(&self.hosters, [&hosters].into_iter());
        show_details(&self.details, info.details.iter());
        if !same_package {
            let known = self.known_extras.borrow().get(&info.uuid).cloned();
            self.set_extras(known.unwrap_or_default(), false);
            self.load_extras();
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
                strip.set_extras(extras, true);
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
        let max_chunks = Some(extras.max_chunks).filter(|chunks| !chunks.is_empty());
        self.max_chunks.set_text(max_chunks.as_deref().unwrap_or("–"));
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
