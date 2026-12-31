//! The details of a package or link, in a panel at the side of the list. What can be
//! edited is saved as it's changed, or when confirmed if it's a text.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::cells::package_parts::Parts;
use crate::gui::cells::row_progress::set_parts;
use crate::gui::editable_title::EditableTitle;
use crate::gui::capabilities;
use crate::gui::cells::variant_button;
use crate::gui::components::PriorityButton;
use crate::gui::dialogs::hash_dialog;
use crate::gui::dialogs::links_dialog::show_links;
use crate::gui::downloads_panel::{ListKind, Variant};
use crate::gui::package_info::{
    show_in_files, show_values, DetailValue, MediaButtons, PackageActions, PackageExtras, PackageInfo, SavedDetails,
};
use crate::gui::priority::PRIORITIES;
use crate::gui::{file_hash, icon_key, jd_icon, media_format, save_to};

/// How long what was saved is shown instead of what JDownloader says, which may
/// not know about it yet.
const SAVED_FOR: Duration = Duration::from_secs(5);
/// How often what takes longer to find out is loaded again while in sight.
const EXTRAS_INTERVAL: Duration = Duration::from_secs(5);

/// The style of the switch that takes the state of something else at once.
const STILL: &str = "still";

/// Which package, or which link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub is_link: bool,
    pub uuid: i64,
}

impl Item {
    /// As JDownloader takes them: the links and then the packages.
    pub fn ids(self) -> (Vec<i64>, Vec<i64>) {
        if self.is_link { (vec![self.uuid], Vec::new()) } else { (Vec::new(), vec![self.uuid]) }
    }
}

/// Reads a package or link.
type ReadInfo = Box<dyn Fn(&glib::BoxedAnyObject) -> Option<PackageInfo>>;

/// What the details of a list are.
pub struct Source {
    pub id_of: fn(&glib::BoxedAnyObject) -> Option<Item>,
    /// Finds a package or link, if it's still there.
    pub find: Box<dyn Fn(Item) -> Option<glib::BoxedAnyObject>>,
    pub package: ReadInfo,
    pub package_actions: PackageActions,
    pub link: ReadInfo,
    pub link_actions: PackageActions,
    /// Those of the Link Collector have no archives, nor a file to check, but can be
    /// started.
    pub list: ListKind,
}

pub struct Details {
    pub widget: gtk4::Stack,
    id_of: fn(&glib::BoxedAnyObject) -> Option<Item>,
    find: Box<dyn Fn(Item) -> Option<glib::BoxedAnyObject>>,
    package: (ReadInfo, Rc<Pane>),
    link: (ReadInfo, Rc<Pane>),
    shown: Cell<Option<Item>>,
    on_shown: RefCell<Vec<Rc<dyn Fn()>>>,
}

impl Details {
    pub fn new(source: Source) -> Rc<Self> {
        let Source { id_of, find, package, package_actions, link, link_actions, list } = source;
        let package = (package, Pane::build(package_actions, false, list));
        let link = (link, Pane::build(link_actions, true, list));
        let widget = gtk4::Stack::new();
        for (_, pane) in [&package, &link] {
            widget.add_child(&pane.widget);
        }
        let details =
            Rc::new(Self { widget, id_of, find, package, link, shown: Cell::new(None), on_shown: RefCell::default() });
        details.widget.connect_map({
            let details = Rc::downgrade(&details);
            move |_| {
                if let Some(details) = details.upgrade() {
                    details.update();
                    details.load_extras();
                }
            }
        });
        glib::timeout_add_local(EXTRAS_INTERVAL, {
            let details = Rc::downgrade(&details);
            move || {
                let Some(details) = details.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                details.load_extras();
                glib::ControlFlow::Continue
            }
        });
        details
    }

    pub fn set_columns(&self, columns: Columns) {
        for (_, pane) in [&self.package, &self.link] {
            pane.set_columns(columns);
        }
    }

    pub fn shown(&self) -> Option<Item> {
        self.shown.get()
    }

    /// Calls `callback` when another package or link is shown, or none is any more. Also
    /// when the user asks for the one that already was.
    pub fn connect_shown(&self, callback: impl Fn() + 'static) {
        self.on_shown.borrow_mut().push(Rc::new(callback));
    }

    /// Those of the buttons, named `details`. They have them wherever they are.
    pub fn set_actions(&self, actions: &gio::SimpleActionGroup) {
        for (_, pane) in [&self.package, &self.link] {
            pane.head.buttons.insert_action_group("details", Some(actions));
        }
    }

    /// What goes in the bar of the panel while it's below the list.
    pub fn bar_parts(&self) -> Option<BarParts> {
        self.shown.get().and_then(|item| self.pane(item).1.bar_parts())
    }

    /// Shows the package or link of `row`.
    pub fn open(&self, row: &gtk4::TreeListRow) {
        let item = row.item().and_downcast::<glib::BoxedAnyObject>();
        if let Some(item) = item.and_then(|item| (self.id_of)(&item)) {
            self.show(Some(item));
        }
    }

    pub fn show(&self, item: Option<Item>) {
        let before = self.shown.replace(item);
        if let Some(item) = item.filter(|_| before != item) {
            let (_, pane) = self.pane(item);
            if let Some(before) = before.filter(|before| before.is_link != item.is_link) {
                pane.expect_like(self.pane(before).1.as_ref());
            }
            pane.clear(item.uuid);
            self.widget.set_visible_child(&pane.widget);
            self.update();
            pane.load_extras();
        }
        let callbacks = self.on_shown.borrow().clone();
        for callback in callbacks {
            callback();
        }
    }

    fn pane(&self, item: Item) -> &(ReadInfo, Rc<Pane>) {
        if item.is_link { &self.link } else { &self.package }
    }

    /// To call when the packages or links change.
    pub fn update(&self) {
        let Some(item) = self.shown.get() else {
            return;
        };
        let (read, pane) = self.pane(item);
        match (self.find)(item).and_then(|row| read(&row)) {
            Some(info) => pane.set_info(&info),
            // It's been removed, or downloaded if it was a collected one.
            None => self.show(None),
        }
    }

    fn load_extras(&self) {
        if let Some(item) = self.shown.get().filter(|_| self.widget.is_mapped()) {
            self.pane(item).1.load_extras();
        }
    }
}

/// What the user has just saved.
struct Saved<T>(RefCell<Option<(T, Instant)>>);

impl<T: Clone + PartialEq> Saved<T> {
    fn new() -> Self {
        Self(RefCell::new(None))
    }

    fn set(&self, value: T) {
        self.0.replace(Some((value, Instant::now())));
    }

    fn forget(&self) {
        self.0.take();
    }

    /// What to show when JDownloader says `value`.
    fn or(&self, value: T) -> T {
        let mut saved = self.0.borrow_mut();
        if saved.as_ref().is_some_and(|(saved, when)| *saved == value || when.elapsed() > SAVED_FOR) {
            saved.take();
        }
        saved.as_ref().map_or(value, |(saved, _)| saved.clone())
    }
}

/// A row to edit a text, which is saved with Enter or its button.
struct TextField {
    row: adw::EntryRow,
    /// Without what the user is writing.
    text: RefCell<String>,
    saved: Saved<String>,
}

impl TextField {
    /// `save` gets the text and returns it as it was saved, or `None` if it can't be.
    fn new(row: adw::EntryRow, title: &str, save: impl Fn(&str) -> Option<String> + 'static) -> Rc<Self> {
        row.set_title(title);
        row.set_show_apply_button(true);
        let field = Rc::new(Self { row, text: RefCell::default(), saved: Saved::new() });
        field.row.connect_apply({
            let field = Rc::downgrade(&field);
            move |row| {
                let Some(field) = field.upgrade() else {
                    return;
                };
                let text = row.text();
                if text == field.text.borrow().as_str() {
                    return;
                }
                if let Some(text) = save(&text) {
                    field.saved.set(text.clone());
                    field.text.replace(text.clone());
                    field.set_text(&text);
                } else {
                    field.revert();
                }
            }
        });
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let field = Rc::downgrade(&field);
            move |_, key, _, _| match field.upgrade() {
                Some(field) if key == gtk4::gdk::Key::Escape && field.is_being_edited() => {
                    field.revert();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        field.row.add_controller(keys);
        field
    }

    fn is_being_edited(&self) -> bool {
        self.row.text() != self.text.borrow().as_str()
    }

    fn revert(&self) {
        let text = self.text.borrow().clone();
        self.set_text(&text);
    }

    /// Without the button to save it, as it isn't the user who writes it.
    fn set_text(&self, text: &str) {
        self.row.set_show_apply_button(false);
        if self.row.text() != text {
            self.row.set_text(text);
        }
        self.row.set_show_apply_button(true);
    }

    /// Unless the user is changing it.
    fn show(&self, text: &str) {
        let text = self.saved.or(text.to_string());
        if *self.text.borrow() == text {
            return;
        }
        let is_being_edited = self.is_being_edited();
        self.text.replace(text.clone());
        if !is_being_edited {
            self.set_text(&text);
        }
    }

    /// For another package or link. Its text is left until there's that of the new one, as emptying it
    /// would be seen.
    fn forget(&self) {
        self.saved.forget();
        if self.is_being_edited() {
            self.revert();
        }
    }
}

/// A row with something that can't be edited, hidden while there's nothing to tell.
fn property(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).use_markup(false).subtitle_selectable(true).build();
    row.add_css_class("property");
    row.set_visible(false);
    row
}

fn show_property(row: &adw::ActionRow, text: &str) {
    if row.subtitle().is_none_or(|shown| shown != text) {
        row.set_subtitle(text);
    }
    row.set_visible(!text.is_empty());
}

/// A property that shares its row with another.
#[derive(Clone)]
struct Half {
    widget: gtk4::Box,
    value: gtk4::Label,
}

impl Half {
    fn new(title: &str, align: gtk4::Align) -> Self {
        let xalign = if align == gtk4::Align::End { 1.0 } else { 0.0 };
        let justify = if align == gtk4::Align::End { gtk4::Justification::Right } else { gtk4::Justification::Left };
        let title = gtk4::Label::builder().label(title).xalign(xalign).css_classes(["caption", "dimmed"]).build();
        let value = gtk4::Label::builder()
            .xalign(xalign)
            .justify(justify)
            .wrap(true)
            .selectable(true)
            .css_classes(["numeric"])
            .build();
        let widget = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
        widget.set_halign(align);
        widget.set_hexpand(true);
        widget.set_visible(false);
        widget.append(&title);
        widget.append(&value);
        Self { widget, value }
    }

    fn show(&self, text: &str) {
        if self.value.text() != text {
            self.value.set_text(text);
        }
        self.widget.set_visible(!text.is_empty());
    }
}

/// Two properties in a row, each at a side. It's hidden while it has none of them.
fn halves(start: &str, end: &str) -> (adw::PreferencesRow, Half, Half) {
    let (start, end) = (Half::new(start, gtk4::Align::Start), Half::new(end, gtk4::Align::End));
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    content.add_css_class("halves-row");
    content.append(&start.widget);
    content.append(&end.widget);
    let row =
        adw::PreferencesRow::builder().activatable(false).focusable(false).visible(false).child(&content).build();
    for half in [&start, &end] {
        let (row, start, end) = (row.downgrade(), start.widget.downgrade(), end.widget.downgrade());
        half.widget.connect_visible_notify(move |_| {
            if let Some(((row, start), end)) = row.upgrade().zip(start.upgrade()).zip(end.upgrade()) {
                row.set_visible(start.get_visible() || end.get_visible());
            }
        });
    }
    (row, start, end)
}

fn icon_button(icon: &str, tooltip: &str) -> gtk4::Button {
    let button = gtk4::Button::new();
    button.set_child(Some(&gtk4::Image::from_gicon(&jd_icon::resolve(icon))));
    button.set_tooltip_text(Some(tooltip));
    button.set_valign(gtk4::Align::Center);
    button
}

fn text_button(icon: &str, text: &str) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.append(&gtk4::Image::from_gicon(&jd_icon::resolve(icon)));
    let label = gtk4::Label::new(Some(text));
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    content.append(&label);
    let button = gtk4::Button::new();
    button.set_child(Some(&content));
    button
}

/// Takes `widget` out of the box or the bin where it is.
fn leave_parent(widget: &gtk4::Widget) {
    match widget.parent() {
        Some(parent) if parent.is::<gtk4::Box>() => parent.downcast_ref::<gtk4::Box>().unwrap().remove(widget),
        Some(parent) if parent.is::<adw::Bin>() => {
            parent.downcast_ref::<adw::Bin>().unwrap().set_child(None::<&gtk4::Widget>);
        }
        _ => {}
    }
}

pub(crate) fn toast(widget: &impl IsA<gtk4::Widget>, message: &str) {
    let overlay = widget.as_ref().ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
    if let Some(overlay) = overlay {
        overlay.add_toast(adw::Toast::new(message));
    }
}

/// A group of rows, hidden while none of them is shown.
fn group(title: Option<&str>, rows: &[&gtk4::Widget]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    if let Some(title) = title {
        group.set_title(title);
    }
    let update = {
        let (group, rows) = (group.downgrade(), rows.iter().map(|row| row.downgrade()).collect::<Vec<_>>());
        Rc::new(move || {
            if let Some(group) = group.upgrade() {
                group.set_visible(rows.iter().any(|row| row.upgrade().is_some_and(|row| row.get_visible())));
            }
        })
    };
    for row in rows {
        group.add(*row);
        let update = update.clone();
        row.connect_visible_notify(move |_| update());
    }
    update();
    group
}

/// How the details are laid out.
#[derive(Clone, Copy, PartialEq)]
pub enum Columns {
    One,
    Two,
    Three,
}

/// What a panel below the list has in its bar, to have its height for the rest.
pub struct BarParts {
    pub state: gtk4::Widget,
    pub start: gtk4::Widget,
    pub title: gtk4::Widget,
    pub end: gtk4::Widget,
    /// Below the bar.
    pub progress: gtk4::Widget,
}

/// What's before the rows, which goes to the bar while the panel is below the list.
struct Head {
    widget: gtk4::Box,
    /// With the state at the start, and the buttons at the end.
    row: gtk4::CenterBox,
    /// Whether it's enabled, and the priority.
    state: gtk4::Box,
    buttons: gtk4::Box,
    bar_title: Rc<EditableTitle>,
}

/// The details of a package, or those of a link.
struct Pane {
    widget: gtk4::ScrolledWindow,
    clamp: adw::Clamp,
    /// The parts of the details, which can be one below another or in columns.
    parts: gtk4::Grid,
    actions: Rc<PackageActions>,
    is_link: bool,
    uuid: Rc<Cell<i64>>,
    /// See [`PackageInfo::path`].
    path: RefCell<PathBuf>,
    head: Head,
    /// The groups of rows, in the order of [`Pane::arrange`].
    groups: [adw::PreferencesGroup; 6],
    is_below: Cell<bool>,
    title: Rc<EditableTitle>,
    summary: gtk4::Label,
    progress: gtk4::ProgressBar,
    /// Its row isn't shown: it's changed in the title.
    name: Rc<TextField>,
    save_to: Rc<TextField>,
    /// The same in a collected link, which can't have one of its own.
    priority: Rc<PriorityButton>,
    saved_priority: Saved<usize>,
    enabled: gtk4::Switch,
    saved_enabled: Saved<bool>,
    format: adw::ActionRow,
    /// To change the format, only in a collected link.
    choose_format: Option<gtk4::MenuButton>,
    media_link: Rc<RefCell<Option<variant_button::Current>>>,
    auto_extract: adw::SwitchRow,
    saved_auto_extract: Saved<bool>,
    archive: adw::PreferencesGroup,
    archive_password: Rc<TextField>,
    availability: adw::ActionRow,
    url: adw::ActionRow,
    /// Off if the address isn't one for a browser.
    browser: gtk4::Button,
    hosters: adw::PreferencesRow,
    hosters_title: gtk4::Label,
    hoster_list: adw::WrapBox,
    hash: Rc<TextField>,
    hash_status: gtk4::Image,
    tags: Rc<TextField>,
    comment: Rc<TextField>,
    download_password: Rc<TextField>,
    added: Half,
    modified: Half,
    finished: Half,
    duration: Half,
    max_chunks: adw::SpinRow,
    saved_max_chunks: Saved<i64>,
    /// Those of the one that is shown, and not yet of the previous one.
    are_extras_read: Cell<bool>,
    extras: RefCell<PackageExtras>,
    is_saved_read: Cell<bool>,
    /// To set those of a package or link once the user stops changing them.
    setting_max_chunks: RefCell<Option<(i64, glib::SourceId)>>,
    /// Set while the rows are changed from here rather than by the user.
    loading: Cell<bool>,
}

impl Pane {
    fn build(actions: PackageActions, is_link: bool, list: ListKind) -> Rc<Self> {
        let actions = Rc::new(actions);
        let is_download = list == ListKind::Downloads;
        let uuid = Rc::new(Cell::new(0));

        // A field saved with one of the actions.
        type Set = fn(&PackageActions) -> &dyn Fn(i64, String);
        let text_field = |row: adw::EntryRow, title: &str, set: Set, tidy: fn(&str) -> Option<String>| {
            let (actions, uuid) = (actions.clone(), uuid.clone());
            TextField::new(row, title, move |text| {
                let text = tidy(text)?;
                set(&actions)(uuid.get(), text.clone());
                Some(text)
            })
        };
        let any = |text: &str| Some(text.to_string());
        let not_empty = |text: &str| (!text.trim().is_empty()).then(|| text.to_string());
        let name = text_field(adw::EntryRow::new(), tr!("Name").as_ref(), |a| &a.set_name, not_empty);
        let save_to = folder_field(&actions, &uuid);
        let comment = text_field(adw::EntryRow::new(), tr!("Comment").as_ref(), |a| &a.set_comment, any);
        let tags = text_field(adw::EntryRow::new(), tr!("Tags").as_ref(), |a| &a.set_tags, |tags| {
            Some(crate::gui::link_tags::tidy(tags))
        });
        let password_row = || adw::PasswordEntryRow::new().upcast::<adw::EntryRow>();
        let download_password =
            text_field(password_row(), tr!("Download Password").as_ref(), |a| &a.set_download_password, any);
        let hash = text_field(adw::EntryRow::new(), "Hash", |a| &a.set_hash, |hash| match hash.trim() {
            "" => Some(String::new()),
            hash => file_hash::parse(hash).map(|(_, hash)| hash),
        });
        hash.row.set_tooltip_text(Some(hash_dialog::KINDS));
        hash_dialog::tell_kind(&hash.row);
        let hash_status = gtk4::Image::new();
        hash_status.set_visible(false);
        hash.row.add_suffix(&hash_status);

        let browse = icon_button(icon_key::ICON_FOLDER_OPEN, tr!("Browse…").as_ref());
        browse.add_css_class("flat");
        save_to.row.add_suffix(&browse);
        save_to.row.connect_map({
            let browse = browse.clone();
            move |_| browse.set_visible(!crate::jd::connection::is_remote())
        });

        let priority = PriorityButton::new();
        let enabled = gtk4::Switch::builder().valign(gtk4::Align::Center).build();
        // Whether it's on is told apart from its name.
        enabled.update_property(&[gtk4::accessible::Property::Label(tr!("Enabled").as_ref())]);
        let tell = |switch: &gtk4::Switch| {
            let state = if switch.is_active() { tr!("Enabled") } else { tr!("Disabled") };
            switch.set_tooltip_text(Some(state.as_ref()));
        };
        tell(&enabled);
        enabled.connect_active_notify(tell);
        // Such as when it's pressed, after having shown something else.
        enabled.connect_state_flags_changed(|switch, _| {
            if switch.state_flags().contains(gtk4::StateFlags::ACTIVE) {
                switch.remove_css_class(STILL);
            }
        });

        let media_link: Rc<RefCell<Option<variant_button::Current>>> = Rc::default();
        let format = property(tr!("Format").as_ref());
        let mut add_format = None;
        let choose_format = actions.media_buttons.as_ref().map(|build| {
            let current = media_link.clone();
            let MediaButtons { choose, add } = build(Rc::new(move || current.borrow().clone()));
            choose.set_tooltip_text(Some(tr!("Format").as_ref()));
            format.remove_css_class("property");
            format.add_suffix(&choose);
            let row = adw::ActionRow::builder().title(tr!("Add Format").to_string()).build();
            row.set_tooltip_text(Some(tr!("Download it in another format too").as_ref()));
            add.set_child(Some(&gtk4::Image::from_gicon(&jd_icon::resolve(icon_key::ICON_ADD))));
            add.add_css_class("flat");
            row.add_suffix(&add);
            row.set_activatable_widget(Some(&add));
            row.set_subtitle(&variant_button::adding_note());
            format.bind_property("visible", &row, "visible").sync_create().build();
            add_format = Some(row);
            choose
        });

        let auto_extract = adw::SwitchRow::builder().title(tr!("Auto Extract").to_string()).build();
        let archive_password = {
            let (actions, uuid) = (actions.clone(), uuid.clone());
            TextField::new(password_row(), tr!("Extraction Password").as_ref(), move |password| {
                (actions.set_archive)(uuid.get(), Some(password.to_string()), None);
                Some(password.to_string())
            })
        };
        let extract = text_button(icon_key::ICON_EXTRACT, tr!("Extract Now").as_ref());
        extract.add_css_class("flat");
        extract.set_valign(gtk4::Align::Center);

        let availability = property(tr!("Availability").as_ref());
        if actions.check.is_some() {
            availability.add_suffix(&check_button(&actions, &uuid));
        }
        let url = property(tr!("Source").as_ref());
        let copy = gtk4::Button::from_icon_name("edit-copy-symbolic");
        copy.set_tooltip_text(Some(tr!("Copy").as_ref()));
        copy.set_valign(gtk4::Align::Center);
        let browser = icon_button(icon_key::ICON_BROWSE, tr!("Open in Browser").as_ref());
        for button in [&copy, &browser] {
            button.add_css_class("flat");
            url.add_suffix(button);
        }
        url.set_subtitle_lines(2);
        copy.connect_clicked({
            let url = url.downgrade();
            move |button| {
                if let Some(address) = url.upgrade().and_then(|url| url.subtitle()) {
                    button.clipboard().set_text(&address);
                }
            }
        });
        browser.connect_clicked({
            let url = url.downgrade();
            move |button| {
                let Some(address) = url.upgrade().and_then(|url| url.subtitle()) else {
                    return;
                };
                let window = button.root().and_downcast::<gtk4::Window>();
                gtk4::UriLauncher::new(&address).launch(window.as_ref(), gio::Cancellable::NONE, |result| {
                    if let Err(e) = result {
                        log::warn!("opening the address of a link: {}", e);
                    }
                });
            }
        });

        // They have their icons, so they can't be a subtitle.
        let hoster_list = adw::WrapBox::builder().child_spacing(6).line_spacing(6).build();
        let hosters_title = gtk4::Label::new(Some(tr!("Hoster").as_ref()));
        hosters_title.set_xalign(0.0);
        hosters_title.add_css_class("caption");
        hosters_title.add_css_class("dimmed");
        let hoster_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        hoster_box.add_css_class("hosters-row");
        hoster_box.append(&hosters_title);
        hoster_box.append(&hoster_list);
        let hosters = adw::PreferencesRow::builder().activatable(false).focusable(false).child(&hoster_box).build();

        let (added_row, added, modified) = halves(tr!("Added").as_ref(), tr!("Modified").as_ref());
        let (finished_row, finished, duration) = halves(tr!("Finished").as_ref(), tr!("Duration").as_ref());
        let max_chunks = adw::SpinRow::with_range(1.0, 20.0, 1.0);
        max_chunks.set_title(tr!("Max. Chunks per Download").as_ref());
        max_chunks.set_tooltip_text(Some(tr!("It counts from the next time the download starts").as_ref()));

        // The rows that don't apply are left out.
        let basics = group(
            None,
            &[
                save_to.row.upcast_ref(),
            ],
        );
        let mut media_rows: Vec<&gtk4::Widget> = vec![format.upcast_ref()];
        media_rows.extend(add_format.as_ref().map(|row| row.upcast_ref::<gtk4::Widget>()));
        let media = group(Some(tr!("Multimedia").as_ref()), &media_rows);
        let archive = adw::PreferencesGroup::builder().title(tr!("Extraction").to_string()).visible(false).build();
        archive.add(&auto_extract);
        archive.add(&archive_password.row);
        // In the Link Collector there's nothing downloaded yet.
        if is_download {
            archive.set_header_suffix(Some(&extract));
        }
        if is_link {
            auto_extract.set_subtitle(tr!("For the whole archive, with all its parts").as_ref());
        }
        let origin = group(
            None,
            &[
                availability.upcast_ref(),
                url.upcast_ref(),
                hosters.upcast_ref(),
                max_chunks.upcast_ref(),
                download_password.row.upcast_ref(),
            ],
        );
        let notes = group(
            Some(tr!("Information").as_ref()),
            &[
                tags.row.upcast_ref(),
                comment.row.upcast_ref(),
                hash.row.upcast_ref(),
            ],
        );
        notes.connect_map({
            let row = hash.row.clone();
            move |_| row.set_visible(is_link && !crate::jd::connection::is_remote())
        });
        let dates = group(
            None,
            &[
                added_row.upcast_ref(),
                finished_row.upcast_ref(),
            ],
        );

        let rename = {
            let name = Rc::downgrade(&name);
            move |text: &str| {
                if let Some(name) = name.upgrade() {
                    name.row.set_text(text);
                    name.row.emit_by_name::<()>("apply", &[]);
                }
            }
        };
        let bar_title = EditableTitle::new(tr!("Rename").as_ref(), rename.clone());
        let title = EditableTitle::with_lines(tr!("Rename").as_ref(), rename);
        let summary = gtk4::Label::new(None);
        summary.add_css_class("dimmed");
        summary.add_css_class("numeric");
        summary.set_wrap(true);
        summary.set_justify(gtk4::Justification::Center);
        let progress = gtk4::ProgressBar::new();
        progress.add_css_class("download");
        let (buttons, main_button, links) = head_buttons(&actions, &uuid, is_link, is_download);
        let state = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        state.append(&enabled);
        state.append(&priority.widget);
        let row = gtk4::CenterBox::builder().margin_top(4).start_widget(&state).end_widget(&buttons).build();
        let head = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        for widget in [title.widget.upcast_ref::<gtk4::Widget>(), summary.upcast_ref(), progress.upcast_ref(), row.upcast_ref()] {
            head.append(widget);
        }

        let parts = gtk4::Grid::builder().row_spacing(18).column_spacing(18).column_homogeneous(true).build();
        parts.add_css_class("details-content");
        for row in 0..3 {
            let part = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
            part.set_valign(gtk4::Align::Start);
            part.set_hexpand(true);
            parts.attach(&part, 0, row, 1, 1);
        }
        let head = Head { widget: head, row, state, buttons, bar_title };
        let clamp = adw::Clamp::builder().maximum_size(600).child(&parts).build();
        let widget = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();

        let pane = Rc::new(Self {
            widget,
            clamp,
            parts,
            actions,
            is_link,
            uuid,
            path: RefCell::default(),
            head,
            groups: [basics, origin, media, archive.clone(), notes, dates],
            is_below: Cell::new(false),
            title,
            summary,
            progress,
            name,
            save_to,
            priority,
            saved_priority: Saved::new(),
            enabled,
            saved_enabled: Saved::new(),
            format,
            choose_format,
            media_link,
            auto_extract,
            saved_auto_extract: Saved::new(),
            archive,
            archive_password,
            availability,
            url,
            browser,
            hosters,
            hosters_title,
            hoster_list,
            hash,
            hash_status,
            tags,
            comment,
            download_password,
            added,
            modified,
            finished,
            duration,
            max_chunks,
            saved_max_chunks: Saved::new(),
            are_extras_read: Cell::new(false),
            extras: RefCell::default(),
            is_saved_read: Cell::new(false),
            setting_max_chunks: RefCell::default(),
            loading: Cell::new(false),
        });
        pane.connect_rows();
        pane.set_columns(Columns::One);
        // What was saved with the title above.
        pane.name.row.connect_apply({
            let pane = Rc::downgrade(&pane);
            move |_| {
                if let Some(pane) = pane.upgrade() {
                    pane.show_title();
                }
            }
        });
        if is_download {
            main_button.connect_clicked({
                let pane = Rc::downgrade(&pane);
                move |button| {
                    if let Some(pane) = pane.upgrade() {
                        show_in_files(button, pane.path.borrow().clone());
                    }
                }
            });
        }
        links.connect_clicked({
            let pane = Rc::downgrade(&pane);
            move |button| {
                let Some(pane) = pane.upgrade() else {
                    return;
                };
                if let Some(links) = &pane.actions.links {
                    show_links(button, &pane.name.text.borrow(), &links(pane.uuid.get()));
                }
            }
        });
        browse.connect_clicked({
            let pane = Rc::downgrade(&pane);
            move |_| {
                if let Some(pane) = pane.upgrade() {
                    pane.choose_folder();
                }
            }
        });
        extract.connect_clicked({
            let pane = Rc::downgrade(&pane);
            move |button| {
                let Some(pane) = pane.upgrade() else {
                    return;
                };
                // It may have a new password.
                if pane.archive_password.is_being_edited() {
                    pane.archive_password.row.emit_by_name::<()>("apply", &[]);
                }
                let button = button.downgrade();
                let on_started = move |started: bool| {
                    if let Some(button) = button.upgrade().filter(|_| !started) {
                        toast(&button, tr!("There is no complete archive to extract").as_ref());
                    }
                };
                (pane.actions.extract)(pane.uuid.get(), Box::new(on_started));
            }
        });
        pane
    }

    /// Saves what isn't a text as soon as the user changes it.
    fn connect_rows(self: &Rc<Self>) {
        let by_user = |change: fn(&Rc<Self>)| {
            let pane = Rc::downgrade(self);
            move || {
                if let Some(pane) = pane.upgrade().filter(|pane| !pane.loading.get()) {
                    change(&pane);
                }
            }
        };
        self.priority.connect_chosen({
            let pane = Rc::downgrade(self);
            move |chosen| {
                if let Some(pane) = pane.upgrade() {
                    pane.saved_priority.set(chosen);
                    (pane.actions.set_priority)(pane.uuid.get(), PRIORITIES[chosen].to_string());
                }
            }
        });
        let change = by_user(|pane| {
            let enabled = pane.enabled.is_active();
            pane.saved_enabled.set(enabled);
            (pane.actions.set_enabled)(pane.uuid.get(), enabled);
        });
        self.enabled.connect_active_notify(move |_| change());
        let change = by_user(|pane| {
            let auto_extract = pane.auto_extract.is_active();
            pane.saved_auto_extract.set(auto_extract);
            (pane.actions.set_archive)(pane.uuid.get(), None, Some(auto_extract));
        });
        self.auto_extract.connect_active_notify(move |_| change());
        let change = by_user(|pane| pane.max_chunks_changed());
        self.max_chunks.connect_value_notify(move |_| change());
    }

    fn max_chunks_changed(self: &Rc<Self>) {
        let (uuid, chunks) = (self.uuid.get(), self.max_chunks.value() as i64);
        self.saved_max_chunks.set(chunks);
        let pane = Rc::downgrade(self);
        let set = move || {
            let Some(pane) = pane.upgrade() else {
                return;
            };
            // There's none waiting any more, unless it's of another.
            pane.setting_max_chunks.borrow_mut().take_if(|(waiting, _)| *waiting == uuid);
            let Some(set_max_chunks) = &pane.actions.set_max_chunks else {
                return;
            };
            if pane.uuid.get() == uuid {
                pane.saved_max_chunks.set(chunks);
            }
            let pane = Rc::downgrade(&pane);
            let on_set = move |set: bool| {
                let Some(pane) = pane.upgrade().filter(|_| !set) else {
                    return;
                };
                toast(&pane.widget, tr!("The maximum number of chunks could not be changed").as_ref());
                if pane.uuid.get() == uuid {
                    pane.saved_max_chunks.forget();
                    pane.load_extras();
                }
            };
            set_max_chunks(uuid, chunks, Box::new(on_set));
        };
        let waiting = self.setting_max_chunks.take();
        if let Some((_, source)) = waiting.filter(|(waiting, _)| *waiting == uuid) {
            source.remove();
        }
        let source = glib::timeout_add_local_once(Duration::from_millis(700), set);
        self.setting_max_chunks.replace(Some((uuid, source)));
    }

    fn fields(&self) -> [&Rc<TextField>; 7] {
        [
            &self.name,
            &self.save_to,
            &self.archive_password,
            &self.hash,
            &self.tags,
            &self.comment,
            &self.download_password,
        ]
    }

    fn set_columns(&self, columns: Columns) {
        // The column, the row and how many rows each one takes.
        let (places, width) = match columns {
            Columns::One => ([(0, 0, 1), (0, 1, 1), (0, 2, 1)], 600),
            Columns::Two => ([(0, 0, 1), (1, 0, 1), (0, 1, 1)], 1000),
            Columns::Three => ([(0, 0, 1), (1, 0, 1), (2, 0, 1)], 1500),
        };
        self.clamp.set_maximum_size(width);
        self.arrange(columns);
        let Some(layout) = self.parts.layout_manager() else {
            return;
        };
        let parts = std::iter::successors(self.parts.first_child(), |part| part.next_sibling());
        for (part, (column, row, rows)) in parts.zip(places) {
            if let Ok(place) = layout.layout_child(&part).downcast::<gtk4::GridLayoutChild>() {
                place.set_column(column);
                place.set_row(row);
                place.set_row_span(rows);
            }
        }
    }

    /// Puts each thing where it goes. There's more than one column only below the list.
    fn arrange(&self, columns: Columns) {
        let is_below = columns != Columns::One;
        let head = &self.head;
        let title_parts = [self.summary.upcast_ref::<gtk4::Widget>(), self.progress.upcast_ref(), head.row.upcast_ref()];
        let row_parts = [head.state.upcast_ref::<gtk4::Widget>(), head.buttons.upcast_ref()];
        if is_below != self.is_below.replace(is_below) {
            head.row.set_start_widget(None::<&gtk4::Widget>);
            head.row.set_end_widget(None::<&gtk4::Widget>);
            for part in title_parts.iter().chain(&row_parts) {
                leave_parent(part);
            }
            if !is_below {
                head.row.set_start_widget(Some(row_parts[0]));
                head.row.set_end_widget(Some(row_parts[1]));
                title_parts.iter().for_each(|part| head.widget.append(*part));
            }
            head.widget.set_visible(!is_below);
            self.summary.set_wrap(!is_below);
            let ellipsize = if is_below { gtk4::pango::EllipsizeMode::End } else { gtk4::pango::EllipsizeMode::None };
            self.summary.set_ellipsize(ellipsize);
            if is_below {
                self.progress.add_css_class("osd");
            } else {
                self.progress.remove_css_class("osd");
            }
        }

        let [basics, origin, media, archive, notes, dates] = &self.groups;
        let places: [&[&adw::PreferencesGroup]; 3] = match columns {
            Columns::One => [&[basics], &[origin, media], &[archive, notes, dates]],
            Columns::Two => [&[basics, notes, dates], &[origin, media, archive], &[]],
            Columns::Three => [&[basics, media, archive], &[origin], &[notes, dates]],
        };
        self.groups.iter().for_each(|group| leave_parent(group.upcast_ref()));
        leave_parent(head.widget.upcast_ref());
        let parts = std::iter::successors(self.parts.first_child(), |part| part.next_sibling());
        for (i, (part, groups)) in parts.zip(places).enumerate() {
            let Ok(part) = part.downcast::<gtk4::Box>() else {
                continue;
            };
            if i == 0 {
                part.append(&head.widget);
            }
            groups.iter().for_each(|group| part.append(*group));
            part.set_visible(!groups.is_empty());
        }
    }

    fn bar_parts(&self) -> Option<BarParts> {
        self.is_below.get().then(|| BarParts {
            state: self.head.state.clone().upcast(),
            start: self.summary.clone().upcast(),
            title: self.head.bar_title.widget.clone().upcast(),
            end: self.head.buttons.clone().upcast(),
            progress: self.progress.clone().upcast(),
        })
    }

    /// To show the package or link `uuid` from now on.
    fn clear(self: &Rc<Self>, uuid: i64) {
        self.uuid.set(uuid);
        self.title.stop_editing();
        self.head.bar_title.stop_editing();
        for field in self.fields() {
            field.forget();
        }
        self.saved_priority.forget();
        self.saved_enabled.forget();
        // What it was before isn't what is changing.
        self.enabled.add_css_class(STILL);
        self.saved_auto_extract.forget();
        self.saved_max_chunks.forget();
        self.wait_for_extras();
        self.widget.vadjustment().set_value(0.0);
    }

    /// A link usually has the same as its package. It's corrected once it's read.
    fn expect_like(&self, other: &Self) {
        let extras = other.extras.borrow().clone();
        self.set_extras(&PackageExtras { archive: extras.archive, max_chunks: extras.max_chunks, ..Default::default() });
    }

    /// What takes longer to be read stays as it was meanwhile, for the rest not to move twice, and it can't
    /// be changed. It's only emptied if JDownloader doesn't answer.
    fn wait_for_extras(self: &Rc<Self>) {
        const PATIENCE: Duration = Duration::from_secs(10);
        self.are_extras_read.set(false);
        self.is_saved_read.set(false);
        self.archive.set_can_target(false);
        self.max_chunks.set_can_target(false);
        let (pane, uuid) = (Rc::downgrade(self), self.uuid.get());
        glib::timeout_add_local_once(PATIENCE, move || {
            let Some(pane) = pane.upgrade().filter(|pane| pane.uuid.get() == uuid) else { return };
            if !pane.are_extras_read.get() {
                pane.set_extras(&PackageExtras::default());
            }
            if !pane.is_saved_read.get() {
                pane.set_saved(&SavedDetails::default());
            }
        });
    }

    /// The name, which may have just been changed.
    fn show_title(&self) {
        let name = self.name.text.borrow().clone();
        self.title.set_text(&name);
        self.head.bar_title.set_text(&name);
    }

    fn set_info(&self, info: &PackageInfo) {
        self.summary.set_text(&info.summary);
        self.summary.set_visible(!info.summary.is_empty());
        self.progress.set_visible(info.progress.is_some());
        self.progress.set_fraction(info.progress.unwrap_or(0.0).clamp(0.0, 1.0));
        let Parts { image, missing } = &info.parts;
        if image.is_empty() {
            self.progress.remove_css_class("parts");
        } else {
            set_parts(self.progress.upcast_ref(), image);
            self.progress.add_css_class("parts");
        }
        let missing = Some(missing.as_str()).filter(|missing| !missing.is_empty());
        // The bar is thin.
        self.progress.set_tooltip_text(missing);
        self.summary.set_tooltip_text(missing);
        self.path.replace(info.path.clone());

        self.name.show(&info.name);
        self.show_title();
        self.save_to.show(&info.save_to);
        self.comment.show(&info.comment);
        self.tags.show(&info.tags);
        self.download_password.show(&info.download_password);
        let title =
            if info.several_passwords { tr!("Several passwords") } else { tr!("Download Password") };
        self.download_password.row.set_title(title.as_ref());

        let position = |wanted: &str| PRIORITIES.iter().position(|key| *key == wanted);
        // JDownloader leaves it out when it's the default one.
        let priority = position(&info.priority).or_else(|| position("DEFAULT")).unwrap_or(0);
        self.priority.select(self.saved_priority.or(priority));
        self.loading.set(true);
        self.enabled.set_active(self.saved_enabled.or(info.enabled));
        self.loading.set(false);

        show_property(&self.availability, &info.availability);
        show_property(&self.url, &info.url);
        self.browser.set_sensitive(info.url.starts_with("http://") || info.url.starts_with("https://"));
        self.show_hosters(&info.hosters);
        self.hash.show(&info.hash);
        self.show_hash_status(&info.hash_status);
        self.added.show(&info.added);
        self.finished.show(&info.finished);

        if let Some(choose) = &self.choose_format {
            let id = info.variant.as_ref().map(|variant| variant.id.clone()).unwrap_or_default();
            // JDownloader's own name if it isn't a known one: it may also be an image or
            // the language of the subtitles.
            let variant = info.variant.as_ref().map(|variant| {
                let name = media_format::parse(&id).map(|format| format.parts().collect::<Vec<_>>().join(" · "));
                Variant { name: name.unwrap_or_else(|| variant.name.clone()), ..variant.clone() }
            });
            variant_button::show(choose, variant.as_ref());
            let current = variant_button::Current { link: info.uuid, package: info.package, variant: id };
            self.media_link.replace(Some(current));
            self.show_format();
        }
    }

    /// For a collected link, whose format can be chosen: only with ffmpeg.
    fn show_format(&self) {
        let has_formats = self.media_link.borrow().as_ref().is_some_and(|link| !link.variant.is_empty());
        self.format.set_visible(has_formats && capabilities::has_ffmpeg());
    }

    fn show_hosters(&self, hosters: &[DetailValue]) {
        self.hosters.set_visible(!hosters.is_empty());
        let title = if hosters.len() > 1 { tr!("Hosters") } else { tr!("Hoster") };
        self.hosters_title.set_text(title.as_ref());
        let mut next = self.hoster_list.first_child();
        for hoster in hosters {
            let child = next.take().and_downcast::<gtk4::Box>().unwrap_or_else(|| {
                let child = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
                self.hoster_list.append(&child);
                child
            });
            show_values(&child, std::slice::from_ref(hoster));
            next = child.next_sibling();
        }
        while let Some(child) = next {
            next = child.next_sibling();
            self.hoster_list.remove(&child);
        }
    }

    fn show_hash_status(&self, status: &file_hash::Status) {
        use crate::gui::icon_key::{ICON_ERROR, ICON_OK, ICON_WAIT};
        use file_hash::Status;

        let (text, icon, class) = match status {
            Status::None => (String::new(), "", ""),
            Status::Waiting => (tr!("Will be checked once downloaded").to_string(), ICON_WAIT, "dimmed"),
            Status::Checking => (tr!("Checking the file").to_string(), ICON_WAIT, "accent"),
            Status::Matches => (tr!("The file is correct").to_string(), ICON_OK, "success"),
            Status::Differs => (tr!("The file is not the expected one").to_string(), ICON_ERROR, "error"),
            Status::Unreadable(e) => (e.clone(), ICON_ERROR, "warning"),
        };
        self.hash_status.set_visible(!text.is_empty());
        if !text.is_empty() {
            self.hash_status.set_from_gicon(&jd_icon::resolve(icon));
            self.hash_status.set_css_classes(&[class]);
            self.hash_status.set_tooltip_text(Some(&text));
        }
    }

    fn load_extras(self: &Rc<Self>) {
        let uuid = self.uuid.get();
        let still_shown = move |pane: &std::rc::Weak<Self>| pane.upgrade().filter(|pane| pane.uuid.get() == uuid);
        let pane = Rc::downgrade(self);
        let on_loaded = move |extras: PackageExtras| {
            if let Some(pane) = still_shown(&pane) {
                pane.set_extras(&extras);
            }
        };
        (self.actions.load_extras)(uuid, Box::new(on_loaded));
        if !self.is_link {
            let pane = Rc::downgrade(self);
            let on_loaded = move |saved: SavedDetails| {
                if let Some(pane) = still_shown(&pane) {
                    pane.set_saved(&saved);
                }
            };
            (self.actions.load_saved)(uuid, Box::new(on_loaded));
        }
    }

    fn set_extras(&self, extras: &PackageExtras) {
        self.are_extras_read.set(true);
        self.extras.replace(extras.clone());
        self.archive.set_can_target(true);
        self.max_chunks.set_can_target(true);
        self.archive.set_visible(extras.archive.is_some() && capabilities::extracts());
        let archive = extras.archive.clone().unwrap_or_default();
        self.archive_password.show(&archive.password);
        self.loading.set(true);
        self.auto_extract.set_active(self.saved_auto_extract.or(archive.auto_extract));
        self.max_chunks.set_visible(extras.max_chunks.is_some() && self.actions.set_max_chunks.is_some());
        if let Some((min, max)) = extras.max_chunks {
            let chunks = self.saved_max_chunks.or(min);
            // Not to lose what the user is writing.
            if self.max_chunks.value() as i64 != chunks {
                self.max_chunks.set_value(chunks as f64);
            }
            let range = if min == max || chunks != min { String::new() } else { format!("{min}–{max}") };
            self.max_chunks.set_subtitle(&range);
        }
        self.loading.set(false);
        if self.choose_format.is_none() {
            let format = media_format::parse(&extras.variant);
            let format = format.map(|format| format.parts().collect::<Vec<_>>().join(" · "));
            show_property(&self.format, &format.filter(|_| capabilities::has_ffmpeg()).unwrap_or_default());
        } else {
            self.show_format();
        }
        if self.is_link {
            self.duration.show(&extras.duration);
        }
    }

    fn set_saved(&self, saved: &SavedDetails) {
        self.is_saved_read.set(true);
        if !self.is_link {
            self.modified.show(&saved.modified);
            self.duration.show(&saved.duration);
        }
    }

    /// Lets the user choose where to save the package or link.
    fn choose_folder(self: &Rc<Self>) {
        let (pane, uuid) = (Rc::downgrade(self), self.uuid.get());
        save_to::choose(&self.widget, &self.save_to.row.text(), move |folder| {
            // It may be showing another one by now.
            if let Some(pane) = pane.upgrade().filter(|pane| pane.uuid.get() == uuid) {
                pane.save_to.row.set_text(&folder);
                pane.save_to.row.emit_by_name::<()>("apply", &[]);
            }
        });
    }
}

/// Where a package or link is saved. What the user writes stays unless it can't be changed, or
/// they change their mind when they're asked about what's downloaded.
fn folder_field(actions: &Rc<PackageActions>, uuid: &Rc<Cell<i64>>) -> Rc<TextField> {
    let (actions, uuid) = (actions.clone(), uuid.clone());
    let this: Rc<OnceCell<Weak<TextField>>> = Rc::default();
    let field = TextField::new(adw::EntryRow::new(), tr!("Save To").as_ref(), {
        let this = this.clone();
        move |text| {
            let folder = save_to::usable(text)?;
            let field = this.get()?.upgrade()?;
            let (before, id) = (field.text.borrow().clone(), uuid.get());
            let row = field.row.clone().upcast::<gtk4::Widget>();
            let (field, uuid) = (Rc::downgrade(&field), uuid.clone());
            let on_done = move |done: bool| {
                if let Some(field) = field.upgrade().filter(|_| !done && uuid.get() == id) {
                    field.saved.forget();
                    field.text.replace(before.clone());
                    field.set_text(&before);
                }
            };
            (actions.set_directory)(&row, id, folder.clone(), Box::new(on_done));
            Some(folder)
        }
    });
    let _ = this.set(Rc::downgrade(&field));
    field
}

/// The button to check again whether a link, or those of a package, are online.
fn check_button(actions: &Rc<PackageActions>, uuid: &Rc<Cell<i64>>) -> gtk4::Button {
    let button = icon_button(icon_key::ICON_REFRESH, tr!("Check Availability").as_ref());
    button.add_css_class("flat");
    let (actions, uuid) = (actions.clone(), uuid.clone());
    button.connect_clicked(move |button| {
        let Some(check) = &actions.check else {
            return;
        };
        button.set_sensitive(false);
        let button = button.downgrade();
        let on_started = move |started: bool| {
            let Some(button) = button.upgrade() else {
                return;
            };
            button.set_sensitive(true);
            // The result is seen in the row, if it changes.
            let message = if started {
                tr!("Checking the availability")
            } else {
                tr!("Could not check the availability")
            };
            toast(&button, message.as_ref());
        };
        check(uuid.get(), Box::new(on_started));
    });
    button
}

/// What can be done with a package or link. Also returns the one with a text, which shows it in the
/// file manager or starts it, and the one for the list of links.
fn head_buttons(
    actions: &Rc<PackageActions>,
    uuid: &Rc<Cell<i64>>,
    is_link: bool,
    is_download: bool,
) -> (gtk4::Box, gtk4::Button, gtk4::Button) {
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    buttons.add_css_class("details-buttons");
    let open_folder = icon_button(icon_key::ICON_FOLDER_OPEN, tr!("Browse in Files").as_ref());
    let links = icon_button(icon_key::ICON_LIST, tr!("View Link List").as_ref());
    let main_button = if is_download {
        buttons.append(&open_folder);
        buttons.connect_map({
            let open = open_folder.clone();
            move |_| open.set_visible(!crate::jd::connection::is_remote())
        });
        open_folder
    } else {
        let text = if is_link { tr!("Download Link") } else { tr!("Download Package") };
        let start = icon_button(icon_key::ICON_DOWNLOAD, text.as_ref());
        start.add_css_class("suggested-action");
        let add = icon_button(icon_key::ICON_ADD, tr!("Add to Downloads").as_ref());
        for (button, action) in [
            (&start, (|a| a.start.as_deref()) as fn(&PackageActions) -> Option<&dyn Fn(i64)>),
            (&add, |a| a.add.as_deref()),
        ] {
            let (actions, uuid) = (actions.clone(), uuid.clone());
            button.connect_clicked(move |_| {
                if let Some(action) = action(&actions) {
                    action(uuid.get());
                }
            });
            buttons.append(button);
        }
        start
    };
    if actions.links.is_some() {
        buttons.append(&links);
    }
    let create_dlc = gtk4::Button::from_icon_name("document-new-symbolic");
    create_dlc.set_tooltip_text(Some(tr!("Create DLC…").as_ref()));
    create_dlc.set_valign(gtk4::Align::Center);
    create_dlc.set_action_name(Some("details.create-dlc"));
    // Like the others, also in the bar.
    create_dlc.add_css_class("raised");
    buttons.append(&create_dlc);
    if actions.remove.is_some() {
        let remove = icon_button(icon_key::ICON_REMOVE, tr!("Delete").as_ref());
        remove.add_css_class("remove-button");
        let (actions, uuid) = (actions.clone(), uuid.clone());
        remove.connect_clicked(move |_| {
            if let Some(remove) = &actions.remove {
                remove(uuid.get());
            }
        });
        buttons.append(&remove);
    }
    (buttons, main_button, links)
}
