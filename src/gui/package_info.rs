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
//! Each link can be expanded too, one per package at a time. Its section ends
//! with it then, and its own strip is in the header of the next one.
//!
//! There are no section footers, but the header of the next section is in the
//! same place. For the last package to have a next section too, the model ends
//! with an item of its own, whose row can't be seen nor used.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{gio, glib};

use crate::gui::cells::variant_button;
use crate::gui::dialogs::links_dialog::{show_links, Link};
use crate::gui::downloads_panel::Variant;
use crate::gui::media_format;
use crate::gui::cells::row_columns::{Measurer, Style};
use crate::gui::downloads_panel::ListKind;
use crate::gui::file_hash;
use crate::gui::priority::{priority_icons, priority_name, PRIORITIES};

/// Marks the strip, for the style sheet and [`is_editing`].
const CSS_CLASS: &str = "package-info";
/// The same for the entry of the name, which is in the row of the package.
const NAME_CSS_CLASS: &str = "package-name";
const FOOTER_CSS_CLASS: &str = "package-footer";

/// Shown in place of an empty or unknown value.
const NOTHING: &str = "–";

/// The characters that are left at least of the texts of the block for the archives, with
/// the ellipsis: that of the switch, and that of the button.
const SWITCH_CHARS: i32 = 6;
const EXTRACT_CHARS: i32 = 8;

/// `chars`, or those of `text` if it's shorter.
fn least_chars(text: &str, chars: i32) -> i32 {
    chars.min(text.chars().count() as i32)
}

/// A label that can be shortened to `chars`.
fn shortened_label(text: &str, chars: i32) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    label.set_width_chars(least_chars(text, chars));
    label.set_xalign(0.0);
    label
}

/// The width that the block for the archives needs up to the password, from the edge of
/// the card. See `row_progress.css`.
pub fn least_archive_width(measurer: &mut Measurer) -> i32 {
    let shortened = [(tr!("Automatic"), SWITCH_CHARS), (tr!("Extract Now"), EXTRACT_CHARS)]
        .map(|(text, chars)| measurer.reserved_width(gtk4::pango::Weight::Normal, least_chars(&text, chars)));
    let texts = measurer.width(Style::Regular, tr!("Extraction").as_ref()) + shortened.iter().sum::<i32>();
    const CARD: i32 = 19 + 1;
    const TITLE: i32 = 2 * 7;
    const SWITCH: i32 = 9 + 6 + 36 + 5;
    const BUTTON: i32 = 2 * 6 + 16 + 4 + 5;
    // The password starts a bit after the bar.
    texts + CARD + TITLE + SWITCH + BUTTON - 8
}

fn or_nothing(text: &str) -> &str {
    if text.is_empty() { NOTHING } else { text }
}

mod imp {
    use super::*;

    /// Splits a `GtkTreeListModel` of packages and links in sections: one per
    /// package, and one for all the links of each expanded package, or two if
    /// one of them is expanded, which ends the first. Unless it's empty, there's
    /// one more at the end, with `tail`.
    #[derive(Default)]
    pub struct PackageSections {
        pub tree: std::cell::OnceCell<gtk4::TreeListModel>,
        pub tail: std::cell::OnceCell<glib::Object>,
        /// Reads the id of a package or link.
        pub id_of: std::cell::OnceCell<super::IdOf>,
        /// The expanded link of each package, by id. They may be gone.
        pub open: RefCell<HashMap<i64, i64>>,
        pub on_open_changed: RefCell<Vec<Rc<dyn Fn()>>>,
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
            let (start, end) = (start.min(position), (start + links).clamp(position + 1, n_rows));
            match self.obj().open_position(&package).map(|open| open + 1) {
                Some(split) if split > position => (start, split.min(end)),
                Some(split) => (split.max(start), end),
                None => (start, end),
            }
        }
    }
}

glib::wrapper! {
    pub struct PackageSections(ObjectSubclass<imp::PackageSections>)
        @implements gio::ListModel, gtk4::SectionModel;
}

/// Reads the id of a package or link.
type IdOf = Box<dyn Fn(&glib::BoxedAnyObject) -> Option<i64>>;

impl PackageSections {
    fn new(tree: gtk4::TreeListModel, id_of: IdOf) -> Self {
        let sections: Self = glib::Object::new();
        assert!(sections.imp().id_of.set(id_of).is_ok(), "just created");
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
                // The header of some links stays with the first one, even if it's gone or
                // it isn't the first any more. So that one is replaced too.
                let row = |position| tree.item(position).and_downcast::<gtk4::TreeListRow>();
                let starts_section = position.checked_sub(1).and_then(row).is_some_and(|previous| {
                    previous.depth() == 0 || sections.is_open(&previous)
                });
                let next_is_link = row(position + added).is_some_and(|next| next.depth() > 0);
                let first = u32::from(starts_section && next_is_link && position + added < rows);
                sections.items_changed(position, removed + first, added + first);
                // The section of the links may be split elsewhere now.
                if removed != added && !sections.imp().open.borrow().is_empty() {
                    let package = row(position)
                        .and_then(|row| row.parent())
                        .or_else(|| row(position.checked_sub(1)?).map(|row| row.parent().unwrap_or(row)));
                    if let Some(package) = package {
                        sections.links_changed(&package);
                    }
                }
            }
        });
        sections.imp().tree.set(tree).expect("just created");
        let tail = glib::BoxedAnyObject::new(()).upcast();
        sections.imp().tail.set(tail).expect("just created");
        sections
    }

    fn id_of(&self, row: &gtk4::TreeListRow) -> Option<i64> {
        self.imp().id_of.get()?(&row.item().and_downcast()?)
    }

    /// Where the expanded link of `package` is, if there's one.
    fn open_position(&self, package: &gtk4::TreeListRow) -> Option<u32> {
        let open = self.imp().open.borrow();
        if open.is_empty() || !package.is_expanded() {
            return None;
        }
        let link = open.get(&self.id_of(package)?)?;
        let id_of = self.imp().id_of.get()?;
        let links = package.children()?;
        // Once filtered or sorted, a list doesn't tell the type of what's in it.
        let index = links.iter::<glib::Object>().position(|row| {
            let row = row.ok().and_downcast::<glib::BoxedAnyObject>();
            row.and_then(|row| id_of(&row)).as_ref() == Some(link)
        })?;
        Some(package.position() + 1 + index as u32)
    }

    /// Whether `row` is a link that's expanded.
    pub fn is_open(&self, row: &gtk4::TreeListRow) -> bool {
        let ids = row.parent().and_then(|package| self.id_of(&package)).zip(self.id_of(row));
        ids.is_some_and(|(package, link)| self.imp().open.borrow().get(&package) == Some(&link))
    }

    /// Expands or collapses `row`. A link takes the place of the one of its
    /// package that was expanded.
    pub fn toggle(&self, row: &gtk4::TreeListRow) {
        let Some(package) = row.parent() else {
            row.set_expanded(!row.is_expanded());
            return;
        };
        let Some((package_id, link)) = self.id_of(&package).zip(self.id_of(row)) else {
            return;
        };
        if self.is_open(row) {
            self.imp().open.borrow_mut().remove(&package_id);
        } else {
            self.imp().open.borrow_mut().insert(package_id, link);
        }
        self.links_changed(&package);
        let callbacks = self.imp().on_open_changed.borrow().clone();
        for callback in callbacks {
            callback();
        }
    }

    /// Calls `callback` when the user expands or collapses a link.
    pub fn connect_open_changed(&self, callback: impl Fn() + 'static) {
        self.imp().on_open_changed.borrow_mut().push(Rc::new(callback));
    }

    /// Tells that the links of `package` may be in other sections.
    fn links_changed(&self, package: &gtk4::TreeListRow) {
        let links = package.children().filter(|_| package.is_expanded()).map_or(0, |l| l.n_items());
        let start = package.position() + 1;
        let links = links.min(self.imp().n_items().saturating_sub(start));
        if links > 0 {
            self.sections_changed(start, links);
        }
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
    /// If it's a hoster, how many links of the package come from it.
    pub hoster_links: Option<usize>,
}

impl Detail {
    /// Without a value if `text` is empty.
    pub fn new(label: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let values = match text.is_empty() {
            true => vec![],
            false => vec![DetailValue { text, icon: None, hoster_links: None }],
        };
        Self { label: label.into(), values }
    }
}

/// What the strip and the footer show of a package, or the strip of a link.
#[derive(Default)]
pub struct PackageInfo {
    pub uuid: i64,
    pub name: String,
    /// Only of a package.
    pub save_to: String,
    /// Only of a collected package: how many of its links are online, and so on.
    pub availability: String,
    /// Its folder or, if it's a link, its file. Perhaps it doesn't exist yet.
    pub path: PathBuf,
    /// Only of a link: its package, and which of its variants is chosen, if it has several.
    pub package: i64,
    pub variant: Option<Variant>,
    /// Only of a link.
    pub url: String,
    /// Only of a download: the one its file should have, and how its check went.
    pub hash: String,
    pub hash_status: file_hash::Status,
    /// Separated by commas. Those of a package are those of its links.
    pub tags: String,
    /// The one its hoster asks for. That of a package is that of its links.
    pub download_password: String,
    /// Whether the links of the package have different passwords, and so there's none
    /// to show.
    pub several_passwords: bool,
    /// One of [`PRIORITIES`], or empty if it can't be edited.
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
    /// Only of a link: that of a package is in [`SavedDetails`]. Empty if unknown.
    pub duration: String,
    /// The id of the variant that a link was downloaded with. Empty if it had just one.
    pub variant: String,
}

#[derive(Clone, Default)]
pub struct ArchiveOptions {
    pub password: String,
    pub auto_extract: bool,
}

/// How often the extras and the footers are loaded again while in sight.
const EXTRAS_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Called with the uuid of a package, or of a link, and the new value when the
/// user edits it.
pub struct PackageActions {
    /// The buttons to change the format of a link, given what tells which one it is.
    /// It's just shown without them.
    pub media_buttons: Option<Box<dyn Fn(CurrentVariant) -> MediaButtons>>,
    pub set_name: Box<dyn Fn(i64, String)>,
    pub set_directory: Box<dyn Fn(i64, String)>,
    pub set_priority: Box<dyn Fn(i64, String)>,
    pub set_comment: Box<dyn Fn(i64, String)>,
    /// The one its file should have. Only of a download.
    pub set_hash: Box<dyn Fn(i64, String)>,
    /// Those of a package are for all its links.
    pub set_tags: Box<dyn Fn(i64, String)>,
    pub set_download_password: Box<dyn Fn(i64, String)>,
    /// Sets the extraction password and whether to extract automatically, those
    /// that aren't `None`.
    pub set_archive: Box<dyn Fn(i64, Option<String>, Option<bool>)>,
    /// Extracts the archives, and calls the function with whether it could start.
    pub extract: Box<dyn Fn(i64, Box<dyn FnOnce(bool)>)>,
    /// Checks again whether a link, or those of a package, are online, and calls the function with whether it could
    /// start. There's no button without it.
    pub check: Option<Box<dyn Fn(i64, Box<dyn FnOnce(bool)>)>>,
    /// Of the package and all its links. There's no button without it.
    pub set_enabled: Option<Box<dyn Fn(i64, bool)>>,
    /// Downloads a package or link. There's no button without it.
    pub start: Option<Box<dyn Fn(i64)>>,
    /// Takes a collected package or link to the downloads, without starting it.
    pub add: Option<Box<dyn Fn(i64)>>,
    /// Those of a collected package.
    pub links: Option<Box<dyn Fn(i64) -> Vec<Link>>>,
    /// Asks before. There's no button without it.
    pub remove: Option<Box<dyn Fn(i64)>>,
    /// Reads the extras in the background and passes them to the function.
    pub load_extras: Box<dyn Fn(i64, Box<dyn FnOnce(PackageExtras)>)>,
    /// The same with those of the footer.
    pub load_saved: Box<dyn Fn(i64, Box<dyn FnOnce(SavedDetails)>)>,
}

impl PackageActions {
    /// For what has no more than a name, a priority and a comment, and a folder
    /// if it's a package.
    pub fn new(
        set_name: Box<dyn Fn(i64, String)>,
        set_directory: Box<dyn Fn(i64, String)>,
        set_priority: Box<dyn Fn(i64, String)>,
        set_comment: Box<dyn Fn(i64, String)>,
    ) -> Self {
        Self {
            media_buttons: None,
            set_name,
            set_directory,
            set_priority,
            set_comment,
            set_hash: Box::new(|_, _| {}),
            set_tags: Box::new(|_, _| {}),
            set_download_password: Box::new(|_, _| {}),
            set_archive: Box::new(|_, _, _| {}),
            extract: Box::new(|_, on_started| on_started(false)),
            check: None,
            set_enabled: None,
            start: None,
            add: None,
            links: None,
            remove: None,
            load_extras: Box::new(|_, on_loaded| on_loaded(PackageExtras::default())),
            load_saved: Box::new(|_, on_loaded| on_loaded(SavedDetails::default())),
        }
    }
}

/// Reads a package or link.
type ReadInfo = Box<dyn Fn(&glib::BoxedAnyObject) -> Option<PackageInfo>>;

/// What the details of a list are, see [`show_package_info`].
pub struct Source {
    pub id_of: IdOf,
    pub package: ReadInfo,
    pub package_actions: PackageActions,
    pub link: ReadInfo,
    pub link_actions: PackageActions,
    /// Those of the Link Collector have no archives, nor a file to check, but can be
    /// started.
    pub list: ListKind,
}

/// Returned by [`show_package_info`].
#[derive(Clone)]
pub struct Details {
    /// To call when a package or link changes without the model telling about it.
    pub update: Rc<dyn Fn()>,
    pub sections: PackageSections,
    packages: Rc<PackageEditor>,
    links: Rc<PackageEditor>,
}

impl Details {
    /// Shows `name`, or the user's while it's being edited, in `list_item`, the
    /// row of the package or link `uuid`. `list_item` must belong to a column
    /// built by `package_tree::build_name_column`.
    pub fn show_name(&self, list_item: &gtk4::ListItem, is_link: bool, uuid: i64, name: &str) {
        let editor = if is_link { &self.links } else { &self.packages };
        if let Some(widgets) = crate::gui::package_tree::row_name(list_item) {
            editor.show_name(list_item, widgets, uuid, name);
        }
    }

    /// To call when `list_item` stops showing a package or link.
    pub fn forget_name(&self, list_item: &gtk4::ListItem) {
        self.packages.forget_name(list_item);
        self.links.forget_name(list_item);
    }
}

/// Whether `focus`, the widget with the keyboard focus, is in a strip or in the
/// name of a package.
pub fn is_editing(focus: &gtk4::Widget) -> bool {
    std::iter::successors(Some(focus.clone()), |widget| widget.parent())
        .any(|widget| widget.has_css_class(CSS_CLASS) || widget.has_css_class(NAME_CSS_CLASS))
}

/// The widgets of a section's header.
struct Header {
    /// For the links of a package, if they are next.
    strip: Rc<Strip>,
    /// For the link before, if it's expanded.
    link: Rc<Strip>,
    /// For what follows the links of a package.
    footer: Rc<Footer>,
}

/// Where the section of `header` starts. Not `header.start()`: it isn't updated
/// when what changes is before it.
fn section_start(header: &gtk4::ListHeader, model: Option<&gtk4::SelectionModel>) -> u32 {
    match header.item().and_downcast::<gtk4::TreeListRow>() {
        Some(row) => row.position(),
        None => model.map_or(0, |model| model.n_items().saturating_sub(1)),
    }
}

impl Header {
    fn update(
        &self,
        header: &gtk4::ListHeader,
        model: Option<&gtk4::SelectionModel>,
        sections: &PackageSections,
        source: &(ReadInfo, ReadInfo),
    ) {
        let (package_info, link_info) = source;
        let previous = section_start(header, model)
            .checked_sub(1)
            .and_then(|previous| model?.item(previous))
            .and_downcast::<gtk4::TreeListRow>();
        let package_of = |row: Option<&gtk4::TreeListRow>| row.and_then(|row| row.parent());
        let next = package_of(header.item().and_downcast().as_ref());
        let read = |row: &gtk4::TreeListRow, info: &ReadInfo| info(&row.item().and_downcast()?);

        let strip = next
            .as_ref()
            .filter(|_| previous.as_ref().is_some_and(|previous| previous.depth() == 0))
            .and_then(|package| read(package, package_info));
        let link = previous
            .as_ref()
            .filter(|previous| sections.is_open(previous))
            .and_then(|link| read(link, link_info));
        let footer = package_of(previous.as_ref())
            .filter(|_| next.is_none())
            .and_then(|package| read(&package, package_info));
        for (strip, info) in [(&self.strip, strip), (&self.link, link)] {
            strip.widget.set_visible(info.is_some());
            strip.set_info(&info.unwrap_or_default());
        }
        self.footer.widget.set_visible(footer.is_some());
        self.footer.set_info(&footer.unwrap_or_default());
    }

    fn strips(&self) -> [&Rc<Strip>; 2] {
        [&self.strip, &self.link]
    }
}

/// Shows the strip and the footer of the expanded packages of `view`, and the
/// strip of the expanded links. The `selection` of `view` must be over a
/// `GtkTreeListModel`.
pub fn show_package_info(
    view: &gtk4::ColumnView,
    selection: &gtk4::MultiSelection,
    source: Source,
) -> Details {
    let Source { id_of, package, package_actions, link, link_actions, list } = source;
    view.add_css_class("detail-rows");
    let tree = selection.model().and_downcast::<gtk4::TreeListModel>().expect("a list of packages");
    let sections = PackageSections::new(tree, id_of);
    selection.set_model(Some(&sections));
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
    activate_with_enter(view);

    let update = Rc::new({
        let (view, sections) = (view.downgrade(), sections.clone());
        let source = (package, link);
        move |list_header: &gtk4::ListHeader, header: &Header| {
            let model = view.upgrade().and_then(|view| view.model());
            header.update(list_header, model.as_ref(), &sections, &source);
        }
    });

    let actions = Rc::new(package_actions);
    let editor = PackageEditor::new(actions.clone());
    let link_editor = PackageEditor::new(Rc::new(link_actions));
    let known_saved: Rc<RefCell<HashMap<i64, SavedDetails>>> = Rc::default();
    let headers: Rc<RefCell<HashMap<gtk4::ListHeader, Rc<Header>>>> = Rc::default();
    let factory = gtk4::SignalListItemFactory::new();
    factory.connect_setup({
        let (headers, editor, link_editor) = (headers.clone(), editor.clone(), link_editor.clone());
        move |_, list_header| {
            let list_header = list_header.downcast_ref::<gtk4::ListHeader>().unwrap();
            let header = Header {
                strip: Strip::build(list_header, editor.clone(), false, list),
                link: Strip::build(list_header, link_editor.clone(), true, list),
                footer: Footer::build(actions.clone(), known_saved.clone()),
            };
            let child = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
            child.append(&header.link.widget);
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
    view.connect_root_notify(release_hidden_focus);

    let update_all: Rc<dyn Fn()> = Rc::new({
        let (headers, editors) = (headers.clone(), [editor.clone(), link_editor.clone()]);
        move || {
            for editor in &editors {
                editor.show_names();
            }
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
    for editor in [&editor, &link_editor] {
        editor.update.replace(Some(update_all.clone()));
    }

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
                for strip in header.strips() {
                    if strip.widget.is_mapped() {
                        strip.load_extras();
                    }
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
    let schedule = {
        let update_all = update_all.clone();
        move || {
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
    };
    selection.connect_items_changed({
        let schedule = schedule.clone();
        move |_, _, _, _| schedule()
    });
    sections.connect_open_changed(schedule);
    Details { update: update_all, sections, packages: editor, links: link_editor }
}

/// When the field with the focus is scrolled out of the screen, GTK gives the
/// focus to its row, which is hidden too, and then to another one, which it
/// scrolls to. So the list would jump whenever the user scrolls while editing.
fn release_hidden_focus(view: &gtk4::ColumnView) {
    let Some(root) = view.root() else {
        return;
    };
    let view = view.downgrade();
    let was_editing = Cell::new(false);
    root.connect_notify_local(Some("focus-widget"), move |root, _| {
        let focus = root.focus();
        let was_editing = was_editing.replace(focus.as_ref().is_some_and(is_editing));
        let is_hidden = |focus: &gtk4::Widget| {
            !focus.is_mapped() && view.upgrade().is_some_and(|view| focus.is_ancestor(&view))
        };
        if was_editing && focus.as_ref().is_some_and(is_hidden) {
            root.set_focus(gtk4::Widget::NONE);
        }
    });
}

/// With the keyboard, the focus goes to what's in the first cell of a row, where
/// GTK doesn't activate the row with Enter.
fn activate_with_enter(view: &gtk4::ColumnView) {
    use gtk4::gdk::{Key, ModifierType};

    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(|keys, key, _, modifiers| {
        let is_enter = matches!(key, Key::Return | Key::KP_Enter | Key::ISO_Enter)
            && !modifiers.intersects(ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK | ModifierType::ALT_MASK);
        let view = keys.widget().and_downcast::<gtk4::ColumnView>().filter(|_| is_enter);
        let focus = view.as_ref().and_then(|view| view.root()?.focus());
        let row = focus.and_downcast::<gtk4::TreeExpander>().and_then(|expander| expander.list_row());
        let Some((view, row)) = view.zip(row) else {
            return glib::Propagation::Proceed;
        };
        view.emit_by_name::<()>("activate", &[&row.position()]);
        glib::Propagation::Stop
    });
    view.add_controller(keys);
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
    finished_value: gtk4::Label,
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
        let (finished_date, finished_value) = finished_field();
        let (duration, duration_value) = duration_field();
        let start = download_button(tr!("Download Package").as_ref());
        let below_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        // Not to share the space left with the dates.
        below_bar.set_hexpand(false);
        below_bar.add_css_class("bar-footer");
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        widget.add_css_class(FOOTER_CSS_CLASS);
        if actions.start.is_some() {
            let centered = gtk4::Overlay::new();
            centered.set_child(Some(&dates));
            centered.add_overlay(&start);
            widget.append(&centered);
        } else {
            below_bar.append(&finished_date);
            below_bar.append(&duration);
            widget.append(&dates);
            widget.append(&below_bar);
        }
        let remove = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_REMOVE);
        remove.set_tooltip_text(Some(tr!("Delete").as_ref()));
        remove.add_css_class("delete");
        remove.set_valign(gtk4::Align::Center);
        widget.append(&side_slot(&remove));
        let footer = Rc::new(Self {
            widget,
            dates,
            finished_value,
            duration_value,
            uuid: Cell::new(0),
            added: RefCell::default(),
            finished: RefCell::default(),
            saved: RefCell::default(),
            known_saved,
            actions,
        });
        start.connect_clicked({
            let footer = Rc::downgrade(&footer);
            move |_| {
                if let Some(footer) = footer.upgrade() {
                    if let Some(start) = &footer.actions.start {
                        start(footer.uuid.get());
                    }
                }
            }
        });
        remove.connect_clicked({
            let footer = Rc::downgrade(&footer);
            move |_| {
                if let Some(footer) = footer.upgrade() {
                    if let Some(remove) = &footer.actions.remove {
                        remove(footer.uuid.get());
                    }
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
        let added = self.added.borrow();
        // Those of the downloads are always there. In the Link Collector most are unknown.
        let details = match self.actions.start {
            Some(_) => vec![Detail::new(tr!("Added"), added.as_str())],
            None => vec![
                Detail::new(tr!("Added"), or_nothing(&added)),
                Detail::new(tr!("Modified"), or_nothing(&saved.modified)),
            ],
        };
        show_details(&self.dates, details.iter());
        self.finished_value.set_text(or_nothing(&self.finished.borrow()));
        self.duration_value.set_text(or_nothing(&saved.duration));
    }
}

/// What can be edited of a package.
#[derive(Clone, Default)]
struct Values {
    name: String,
    save_to: String,
    comment: String,
    hash: String,
    tags: String,
    download_password: String,
    /// Position in [`PRIORITIES`].
    priority: u32,
    password: String,
    auto_extract: bool,
    enabled: bool,
}

/// How long what was saved is shown instead of what JDownloader says, which may
/// not know about it yet.
const SAVED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

/// A package or link being edited.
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
        update(&mut original.name, &mut edited.name, &values.name);
        update(&mut original.save_to, &mut edited.save_to, &values.save_to);
        update(&mut original.comment, &mut edited.comment, &values.comment);
        update(&mut original.hash, &mut edited.hash, &values.hash);
        update(&mut original.tags, &mut edited.tags, &values.tags);
        let password = &values.download_password;
        update(&mut original.download_password, &mut edited.download_password, password);
        update(&mut original.priority, &mut edited.priority, &values.priority);
        update(&mut original.password, &mut edited.password, &values.password);
        update(&mut original.auto_extract, &mut edited.auto_extract, &values.auto_extract);
        update(&mut original.enabled, &mut edited.enabled, &values.enabled);
    }
}

/// Shared by all the strips and the rows with the names, either of the packages
/// or of the links, which are called packages here too. The list may show one in
/// others at any time, or in none, and what the user is typing has to survive.
struct PackageEditor {
    actions: Rc<PackageActions>,
    /// By package.
    drafts: RefCell<HashMap<i64, Draft>>,
    /// Those on screen, by row.
    names: RefCell<HashMap<gtk4::ListItem, Rc<NameCell>>>,
    /// The last extras of each package, to show until they are loaded.
    known_extras: RefCell<HashMap<i64, PackageExtras>>,
    /// Counts the changes that make the extras being loaded out of date.
    edits: Cell<u32>,
    /// Shows all the packages again.
    update: RefCell<Option<Rc<dyn Fn()>>>,
}

/// The name of a package in its row.
struct NameCell {
    label: gtk4::Label,
    entry: gtk4::Entry,
    uuid: i64,
    /// What JDownloader says.
    name: RefCell<String>,
    /// Set while the entry is changed from here rather than by the user.
    loading: Cell<bool>,
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
    keys: gtk4::EventControllerKey,
}

impl PackageEditor {
    fn new(actions: Rc<PackageActions>) -> Rc<Self> {
        Rc::new(Self {
            actions,
            drafts: RefCell::default(),
            names: RefCell::default(),
            known_extras: RefCell::default(),
            edits: Cell::new(0),
            update: RefCell::default(),
        })
    }

    /// See [`Details::show_name`]. `widgets` are to show it and to edit it.
    fn show_name(
        self: &Rc<Self>,
        list_item: &gtk4::ListItem,
        widgets: (gtk4::Label, gtk4::Entry),
        uuid: i64,
        name: &str,
    ) {
        let known = self.names.borrow().get(list_item).filter(|cell| cell.uuid == uuid).cloned();
        let cell = known.unwrap_or_else(|| {
            self.forget_name(list_item);
            let cell = self.name_cell(list_item, widgets, uuid);
            self.names.borrow_mut().insert(list_item.clone(), cell.clone());
            cell
        });
        cell.name.replace(name.to_string());
        self.show_name_cell(&cell);
    }

    /// To call when `list_item` stops showing a package.
    fn forget_name(&self, list_item: &gtk4::ListItem) {
        let Some(cell) = self.names.borrow_mut().remove(list_item) else {
            return;
        };
        for handler in cell.handlers.take() {
            cell.entry.disconnect(handler);
        }
        cell.entry.remove_controller(&cell.keys);
        cell.entry.set_visible(false);
        cell.label.set_visible(true);
    }

    fn name_cell(
        self: &Rc<Self>,
        list_item: &gtk4::ListItem,
        (label, entry): (gtk4::Label, gtk4::Entry),
        uuid: i64,
    ) -> Rc<NameCell> {
        entry.add_css_class(NAME_CSS_CLASS);
        let finish = {
            let (editor, list_item) = (Rc::downgrade(self), list_item.downgrade());
            move |save: bool| {
                let Some((editor, list_item)) = editor.upgrade().zip(list_item.upgrade()) else {
                    return;
                };
                let view = editor
                    .names
                    .borrow()
                    .get(&list_item)
                    .and_then(|cell| cell.entry.ancestor(gtk4::ColumnView::static_type()))
                    .and_downcast::<gtk4::ColumnView>();
                editor.finish(uuid, save);
                // Back to the list, for its shortcuts to work.
                if let Some(view) = view {
                    view.scroll_to(list_item.position(), None, gtk4::ListScrollFlags::FOCUS, None);
                }
            }
        };
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let finish = finish.clone();
            move |_, key, _, _| {
                use gtk4::gdk::Key;

                match key {
                    Key::Escape => finish(false),
                    Key::Tab | Key::ISO_Left_Tab => return glib::Propagation::Proceed,
                    // See the ones of the strip.
                    _ => {}
                }
                glib::Propagation::Stop
            }
        });
        entry.add_controller(keys.clone());
        let cell = Rc::new(NameCell {
            label,
            entry,
            uuid,
            name: RefCell::default(),
            loading: Cell::new(false),
            handlers: RefCell::default(),
            keys,
        });
        let changed = cell.entry.connect_changed({
            let (editor, cell) = (Rc::downgrade(self), Rc::downgrade(&cell));
            move |entry| {
                let is_loading = cell.upgrade().is_none_or(|cell| cell.loading.get());
                if let Some(editor) = editor.upgrade().filter(|_| !is_loading) {
                    editor.edit(uuid, |values| values.name = entry.text().into());
                }
            }
        });
        let activated = cell.entry.connect_activate(move |_| finish(true));
        cell.handlers.replace(vec![changed, activated]);
        cell
    }

    fn show_names(&self) {
        let cells: Vec<_> = self.names.borrow().values().cloned().collect();
        for cell in cells {
            self.show_name_cell(&cell);
        }
    }

    fn show_name_cell(&self, cell: &NameCell) {
        let (name, editing) = self
            .with_draft(cell.uuid, |draft| (draft.edited.name.clone(), draft.saved.is_none()))
            .unwrap_or_else(|| (cell.name.borrow().clone(), false));
        cell.label.set_text(&name);
        cell.label.set_tooltip_text(Some(&name));
        // Not to move the cursor.
        if cell.entry.text() != name {
            cell.loading.set(true);
            cell.entry.set_text(&name);
            cell.loading.set(false);
        }
        cell.label.set_visible(!editing);
        cell.entry.set_visible(editing);
    }

    /// Calls `read` with the draft of `package`, if there's one.
    fn with_draft<T>(&self, package: i64, read: impl FnOnce(&mut Draft) -> T) -> Option<T> {
        let mut drafts = self.drafts.borrow_mut();
        let is_over = |draft: &Draft| draft.saved.is_some_and(|saved| saved.elapsed() > SAVED_FOR);
        if drafts.get(&package).is_some_and(is_over) {
            drafts.remove(&package);
        }
        drafts.get_mut(&package).map(read)
    }

    fn is_being_edited(&self, package: i64) -> bool {
        self.with_draft(package, |draft| draft.saved.is_none()).unwrap_or(false)
    }

    /// To call when the user changes something.
    fn edit(&self, package: i64, change: impl FnOnce(&mut Values)) {
        self.with_draft(package, |draft| {
            if draft.saved.is_none() {
                change(&mut draft.edited);
            }
        });
    }

    fn update(&self) {
        let update = self.update.borrow().clone();
        if let Some(update) = update {
            update();
        }
    }

    /// Lets the user edit `package`, which has `values`.
    fn start(&self, package: i64, values: Values) {
        // Unless they have just been saved.
        let values = self.with_draft(package, |draft| draft.edited.clone()).unwrap_or(values);
        let draft = Draft { original: values.clone(), edited: values, saved: None };
        self.drafts.borrow_mut().insert(package, draft);
        self.update();
    }

    /// Applies what the user has changed in `package`, or forgets it.
    fn finish(&self, package: i64, save: bool) {
        if !self.is_being_edited(package) {
            return;
        }
        let Some(mut draft) = self.drafts.borrow_mut().remove(&package) else {
            return;
        };
        if save {
            self.save(package, &mut draft);
            draft.saved = Some(std::time::Instant::now());
            self.drafts.borrow_mut().insert(package, draft);
        }
        self.update();
    }

    fn save(&self, package: i64, Draft { original, edited, .. }: &mut Draft) {
        // These can't be empty.
        for (original, edited) in
            [(&original.name, &mut edited.name), (&original.save_to, &mut edited.save_to)]
        {
            if edited.trim().is_empty() {
                edited.clone_from(original);
            }
        }
        let actions = &self.actions;
        if edited.name != original.name {
            (actions.set_name)(package, edited.name.clone());
        }
        if edited.save_to != original.save_to {
            (actions.set_directory)(package, edited.save_to.clone());
        }
        if edited.comment != original.comment {
            (actions.set_comment)(package, edited.comment.clone());
        }
        if !edited.hash.trim().is_empty() {
            let hash = file_hash::parse(&edited.hash).map(|(_, hash)| hash);
            edited.hash = hash.unwrap_or_else(|| original.hash.clone());
        }
        if edited.hash.trim() != original.hash {
            (actions.set_hash)(package, edited.hash.trim().to_string());
        }
        edited.tags = crate::gui::link_tags::tidy(&edited.tags);
        if edited.tags != original.tags {
            (actions.set_tags)(package, edited.tags.clone());
        }
        if edited.download_password != original.download_password {
            (actions.set_download_password)(package, edited.download_password.clone());
        }
        if edited.priority != original.priority {
            if let Some(key) = PRIORITIES.get(edited.priority as usize) {
                (actions.set_priority)(package, key.to_string());
            }
        }
        if edited.enabled != original.enabled {
            if let Some(set_enabled) = &actions.set_enabled {
                set_enabled(package, edited.enabled);
            }
        }
        if edited.password != original.password || edited.auto_extract != original.auto_extract {
            self.edits.set(self.edits.get() + 1);
            self.known_extras.borrow_mut().remove(&package);
            let password = Some(&edited.password).filter(|password| **password != original.password);
            let auto_extract =
                Some(edited.auto_extract).filter(|enabled| *enabled != original.auto_extract);
            (actions.set_archive)(package, password.cloned(), auto_extract);
        }
    }

    /// Returns whether it could.
    fn focus_name(&self, package: i64) -> bool {
        let entry = self
            .names
            .borrow()
            .values()
            .find(|cell| cell.uuid == package && cell.entry.is_mapped())
            .map(|cell| cell.entry.clone());
        entry.is_some_and(|entry| {
            let has_focus = entry.grab_focus_without_selecting();
            entry.set_position(-1);
            has_focus
        })
    }
}

fn entry() -> gtk4::Entry {
    let entry = gtk4::Entry::new();
    entry.set_hexpand(true);
    entry.set_width_chars(1);
    entry
}

/// The details of a package, or of a link.
struct Strip {
    widget: gtk4::Box,
    is_link: bool,
    is_download: bool,
    /// What it's in.
    list_header: glib::WeakRef<gtk4::ListHeader>,
    uuid: Rc<Cell<i64>>,
    /// Whether it's in use.
    bound: Cell<bool>,
    /// See [`PackageInfo::path`].
    path: RefCell<PathBuf>,
    save_to: gtk4::Entry,
    availability: gtk4::Label,
    /// The same in a link, which can't have one of its own.
    folder: gtk4::Label,
    browse: gtk4::Button,
    /// Of a link, in place of the folder.
    url: gtk4::Label,
    url_field: gtk4::Box,
    /// The one that the file of a link should have, below what kind it is, and
    /// before how its check went.
    hash: gtk4::Entry,
    hash_caption: gtk4::Label,
    hash_icon: gtk4::Image,
    hash_status: RefCell<file_hash::Status>,
    tags: gtk4::Entry,
    download_password: gtk4::Entry,
    several_passwords: Cell<bool>,
    comment: gtk4::Entry,
    priority: gtk4::DropDown,
    /// Shown when the package has something to extract.
    archive: gtk4::Box,
    /// Only of a link.
    media: Option<MediaBlock>,
    media_link: Rc<RefCell<Option<variant_button::Current>>>,
    password: gtk4::Entry,
    auto_extract: gtk4::Switch,
    extract: gtk4::Button,
    /// Starts and finishes editing.
    edit: gtk4::Button,
    /// Of a collected link. Off if its address isn't one for a browser.
    browser: gtk4::Button,
    /// On while the package is enabled, which the caption tells too.
    enabled: gtk4::Switch,
    /// In the menu of the button with the dots.
    max_chunks: gtk4::Label,
    hosters: adw::WrapBox,
    details: adw::WrapBox,
    /// Only of a link: those of a package are in the footer.
    added: adw::WrapBox,
    finished: gtk4::Label,
    duration: gtk4::Label,
    /// What JDownloader says.
    values: RefCell<Values>,
    /// Set while the fields are changed from here rather than by the user.
    loading: Cell<bool>,
    editor: Rc<PackageEditor>,
}

impl Strip {
    fn build(
        list_header: &gtk4::ListHeader,
        editor: Rc<PackageEditor>,
        is_link: bool,
        list: ListKind,
    ) -> Rc<Self> {
        let is_download = list == ListKind::Downloads;
        let uuid = Rc::new(Cell::new(0));
        let (save_to_entry, password_entry, comment_entry) = (entry(), entry(), entry());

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

        let url = gtk4::Label::new(None);
        url.set_xalign(0.0);
        url.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let copy = gtk4::Button::from_icon_name("edit-copy-symbolic");
        copy.set_tooltip_text(Some(tr!("Copy").as_ref()));
        copy.add_css_class("flat");
        // The list would take it for the row's.
        copy.set_focus_on_click(false);
        copy.connect_clicked({
            let url = url.clone();
            move |button| button.clipboard().set_text(&url.text())
        });
        let url_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        url_box.add_css_class("field-line");
        url_box.append(&url);
        url_box.append(&copy);

        let labels = gtk4::StringList::new(&[]);
        for key in PRIORITIES {
            labels.append(&priority_name(key));
        }
        let priority = crate::gui::fields::icon_dropdown(labels, priority_icons());

        let auto_extract = gtk4::Switch::new();
        auto_extract.set_halign(gtk4::Align::Start);
        auto_extract.set_valign(gtk4::Align::Center);
        let extract_icon = crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_EXTRACT);
        let extract_content = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        extract_content.append(&gtk4::Image::from_gicon(&extract_icon));
        extract_content.append(&shortened_label(tr!("Extract Now").as_ref(), EXTRACT_CHARS));
        let extract = gtk4::Button::new();
        extract.add_css_class("archive-extract");
        extract.set_child(Some(&extract_content));
        extract.set_halign(gtk4::Align::Start);
        extract.set_tooltip_text(Some(tr!("Extract Now").as_ref()));
        let extract_now = {
            let editor = editor.clone();
            let uuid = uuid.clone();
            move |button: &gtk4::Button| {
                let package = uuid.get();
                let button = button.downgrade();
                let on_started = move |started: bool| {
                    let overlay = button
                        .upgrade()
                        .and_then(|button| button.ancestor(adw::ToastOverlay::static_type()))
                        .and_downcast::<adw::ToastOverlay>();
                    if let Some(overlay) = overlay.filter(|_| !started) {
                        let message = tr!("There is no complete archive to extract");
                        overlay.add_toast(adw::Toast::new(message.as_ref()));
                    }
                };
                (editor.actions.extract)(package, Box::new(on_started));
            }
        };
        // Their whole names are only here, as the block has a title.
        for (field, name) in [
            (auto_extract.upcast_ref::<gtk4::Widget>(), tr!("Auto Extract")),
            (password_entry.upcast_ref(), tr!("Extraction Password")),
        ] {
            field.set_tooltip_text(Some(name.as_ref()));
            field.update_property(&[gtk4::accessible::Property::Label(name.as_ref())]);
        }
        password_entry.set_placeholder_text(Some(tr!("Extraction Password").as_ref()));
        let archive = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        archive.add_css_class("archive-block");
        // For its parts to have its round corners.
        archive.set_overflow(gtk4::Overflow::Hidden);
        archive.set_visible(false);
        let title = gtk4::Label::new(Some(tr!("Extraction").as_ref()));
        title.add_css_class("archive-title");
        archive.append(&title);
        let auto_extract_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        auto_extract_box.append(&shortened_label(tr!("Automatic").as_ref(), SWITCH_CHARS));
        auto_extract_box.append(&auto_extract);
        let block = gtk4::Box::new(gtk4::Orientation::Horizontal, 5);
        block.add_css_class("archive-fields");
        block.append(&auto_extract_box);
        // Takes the space left up to the password, which is below the comment.
        extract.set_hexpand(true);
        block.append(&extract);
        let password_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        password_box.add_css_class("archive-password");
        password_box.set_hexpand(false);
        password_box.append(&password_entry);
        block.append(&password_box);
        archive.append(&block);

        let media_link: Rc<RefCell<Option<variant_button::Current>>> = Rc::default();
        let media = is_link.then(|| {
            let current = media_link.clone();
            let buttons = editor.actions.media_buttons.as_ref();
            MediaBlock::build(buttons.map(|build| build(Rc::new(move || current.borrow().clone()))))
        });
        let (hosters, details) = (details_box(), details_box());

        let enabled = gtk4::Switch::new();
        enabled.set_active(true);
        enabled.set_halign(gtk4::Align::Start);
        enabled.set_valign(gtk4::Align::Center);
        // The list would take it for the row's.
        enabled.set_focus_on_click(false);
        let enabled_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        enabled_box.add_css_class("field-line");
        enabled_box.append(&enabled);
        let enabled_field = captioned(tr!("Active").as_ref(), &enabled_box);
        enabled_field.add_css_class("enabled-field");
        let enabled_caption = enabled_field.first_child().and_downcast::<gtk4::Label>();

        let save_to_field = captioned(tr!("Save To").as_ref(), &save_to_box);
        let folder = gtk4::Label::new(None);
        folder.set_xalign(0.0);
        folder.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        folder.add_css_class("field-line");
        let folder_field = captioned(tr!("Save To").as_ref(), &folder);
        let url_field = captioned(tr!("Source").as_ref(), &url_box);
        let priority_field = captioned(tr!("Priority").as_ref(), &priority);
        let comment_field = captioned(tr!("Comment").as_ref(), &comment_entry);
        let (hash, hash_icon) = (entry(), gtk4::Image::new());
        let hash_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        hash_box.append(&hash);
        hash_box.append(&hash_icon);
        let hash_field = captioned("Hash", &hash_box);
        let hash_caption = hash_field.first_child().and_downcast::<gtk4::Label>().unwrap_or_default();
        hash_caption.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let hash_field = hash_field.upcast::<gtk4::Widget>();
        let (tags, download_password) = (entry(), entry());
        let tags_field = captioned(tr!("Tags").as_ref(), &tags);
        let download_password_field = captioned(tr!("Download Password").as_ref(), &download_password);
        let added = details_box();
        let (finished_date, finished) = finished_field();
        let (duration_field, duration) = duration_field();
        let below_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        for (field, value) in [(&finished_date, &finished), (&duration_field, &duration)] {
            // In line with the other date.
            value.add_css_class("field-line");
            below_bar.append(field);
        }
        let place = if is_link { &url_field } else { &save_to_field }.upcast_ref::<gtk4::Widget>();
        // Together, as what's next to the switch needs all the space it leaves.
        let place_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 18);
        place_row.add_css_class("place-row");
        if let Some(caption) = &enabled_caption {
            // Not to move the rest when it changes.
            let texts = [tr!("Active"), tr!("Inactive")];
            let longest = texts.iter().map(|text| text.chars().count()).max();
            caption.set_width_chars(longest.unwrap_or(0) as i32);
        }
        enabled_field.set_hexpand(false);
        // Of what's yet to be downloaded, what isn't wanted is just removed.
        if is_download {
            place_row.append(&enabled_field);
        }
        let next = if is_link { &hash_field } else { place };
        next.set_hexpand(true);
        place_row.append(next);
        // The address of a link already tells its hoster.
        let origin = if is_link { place } else { hosters.upcast_ref() };
        let (priority_cell, place_cell) = (Some(priority_field.upcast_ref()), Some(place_row.upcast_ref()));
        let comment_cell = Some(comment_field.upcast_ref());
        // Takes its space even when there's no date.
        let added_cell = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        if is_link && !is_download {
            added_cell.append(&added);
        }
        let download = download_button(tr!("Download Link").as_ref());
        download.connect_clicked({
            let (editor, uuid) = (editor.clone(), uuid.clone());
            move |_| {
                if let Some(start) = &editor.actions.start {
                    start(uuid.get());
                }
            }
        });
        let (check_field, availability) = check_field(&editor, &uuid);
        let mut rows: Vec<[Option<&gtk4::Widget>; 3]> = match (is_download, is_link) {
            (true, _) => vec![
                [priority_cell, Some(details.upcast_ref()), Some(origin)],
                [place_cell, None, comment_cell],
            ],
            // The rows of the Link Collector already tell the hoster and, with their
            // color, the availability.
            (false, true) => vec![
                [priority_cell, Some(check_field.upcast_ref()), Some(origin)],
                [Some(folder_field.upcast_ref()), None, comment_cell],
            ],
            (false, false) => vec![
                [priority_cell, Some(check_field.upcast_ref()), None],
                [place_cell, None, comment_cell],
            ],
        };
        rows.push([Some(download_password_field.upcast_ref()), None, Some(tags_field.upcast_ref())]);
        // The blocks that only some have, and then the dates. Those of a package are in the
        // footer.
        if let Some(media) = &media {
            rows.push([Some(media.widget.upcast_ref()), None, None]);
        }
        if is_link && is_download {
            rows.push([Some(added.upcast_ref()), None, Some(below_bar.upcast_ref())]);
        } else if is_link {
            rows.push([Some(added_cell.upcast_ref()), None, None]);
        } else {
            rows.push([Some(archive.upcast_ref()), None, None]);
        }
        let is_block = |cell: &gtk4::Widget| {
            let media = media.as_ref().map(|media| media.widget.upcast_ref::<gtk4::Widget>());
            cell == archive.upcast_ref::<gtk4::Widget>() || Some(cell) == media
        };
        let fields = gtk4::Grid::new();
        fields.add_css_class("fields");
        fields.set_hexpand(true);
        fields.set_row_spacing(10);
        fields.set_column_spacing(8);
        // Where every field spans more columns, there would be nothing to tell the grid that
        // only the second one is to grow.
        let filler = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        filler.set_hexpand(true);
        filler.set_can_target(false);
        fields.attach(&filler, 1, 0, 1, 1);
        // The last column is as wide as the progress bar, and the second one takes
        // what the first leaves of the rest.
        let last_row = rows.len() as i32 - 1;
        for (row, cells) in rows.into_iter().enumerate() {
            for (column, cell) in cells.into_iter().enumerate() {
                let Some(cell) = cell else {
                    continue;
                };
                cell.set_valign(gtk4::Align::Start);
                // Not to widen the column in narrow windows.
                let caption = cell.first_child().and_downcast::<gtk4::Label>();
                // That of the archives gives up the text of its button instead.
                if let Some(caption) = caption.filter(|_| !is_block(cell)) {
                    caption.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                }
                let is_archive = is_block(cell);
                let is_wide = is_archive || column == 0 && [&place_row, &download_password_field, &folder_field].iter().any(|wide| cell == wide.upcast_ref::<gtk4::Widget>());
                cell.set_hexpand(column == 1 || is_wide);
                match column {
                    0 if is_wide => {}
                    0 => cell.add_css_class("first-field"),
                    _ => {}
                }
                // That of a collected package has a summary, with nothing next to it.
                let is_summary = !is_link && cell == check_field.upcast_ref::<gtk4::Widget>();
                if is_summary {
                    // Like that of the comment.
                    cell.set_margin_end(8);
                }
                let width = match (is_archive, is_wide || is_summary) {
                    (true, _) => 3,
                    (_, true) => 2,
                    _ => 1,
                };
                if column == 2 {
                    let cell = with_least_width(cell);
                    cell.add_css_class("bar-field");
                    fields.attach(&cell, column as i32, row as i32, width, 1);
                } else {
                    fields.attach(cell, column as i32, row as i32, width, 1);
                }
            }
        }
        if is_link && !is_download {
            // In the middle of the whole row, over the empty space next to the date.
            fields.attach(&download, 0, last_row, 3, 1);
        }
        for details in [&details, &hosters] {
            details.set_natural_line_length(1);
        }

        // Below the button that expands the row, each next to a row of fields.
        let edit = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_EDIT);
        let buttons = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        buttons.add_css_class("side-slot");
        buttons.set_valign(gtk4::Align::Start);
        buttons.append(&field_side_slot(&edit));
        let open_folder = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_FOLDER_OPEN);
        open_folder.add_css_class("plain");
        open_folder.set_tooltip_text(Some(tr!("Browse in Files").as_ref()));
        let more = gtk4::MenuButton::new();
        more.set_icon_name("view-more-symbolic");
        more.set_tooltip_text(Some(tr!("More").as_ref()));
        more.set_has_frame(false);
        more.add_css_class("circular");
        more.add_css_class("side-button");
        more.add_css_class("plain");
        more.set_halign(gtk4::Align::Center);
        let max_chunks = gtk4::Label::new(None);
        max_chunks.set_halign(gtk4::Align::Start);
        let browser = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_BROWSE);
        browser.add_css_class("plain");
        browser.set_tooltip_text(Some(tr!("Open in Browser").as_ref()));
        browser.connect_clicked({
            let url = url.clone();
            move |button| {
                let window = button.root().and_downcast::<gtk4::Window>();
                let launcher = gtk4::UriLauncher::new(&url.text());
                launcher.launch(window.as_ref(), gio::Cancellable::NONE, |result| {
                    if let Err(e) = result {
                        log::warn!("opening the address of a link: {}", e);
                    }
                });
            }
        });
        let links = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_LIST);
        links.add_css_class("plain");
        links.set_tooltip_text(Some(tr!("View Link List").as_ref()));
        let second = match (is_download, is_link) {
            (true, _) => &open_folder,
            (false, true) => &browser,
            (false, false) => &links,
        };
        buttons.append(&field_side_slot(second));
        buttons.append(&field_side_slot(&more));
        if is_download {
            let options = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            options.add_css_class("package-options");
            options.append(&captioned(tr!("Max. Chunks per Download").as_ref(), &max_chunks));
            let popover = gtk4::Popover::new();
            popover.set_child(Some(&options));
            more.set_popover(Some(&popover));
        } else {
            let actions = gio::SimpleActionGroup::new();
            let menu = gio::Menu::new();
            menu.append(Some(tr!("Add to Download List").as_ref()), Some("details.add"));
            let action = gio::SimpleAction::new("add", None);
            action.connect_activate({
                let (editor, uuid) = (editor.clone(), uuid.clone());
                move |_, _| {
                    if let Some(add) = &editor.actions.add {
                        add(uuid.get());
                    }
                }
            });
            actions.add_action(&action);
            more.insert_action_group("details", Some(&actions));
            more.set_menu_model(Some(&menu));
        }
        if is_link && editor.actions.remove.is_some() {
            // That of a package is in the footer.
            let remove = side_button(gtk4::Button::new(), crate::gui::icon_key::ICON_REMOVE);
            remove.set_tooltip_text(Some(tr!("Delete").as_ref()));
            remove.add_css_class("delete");
            remove.connect_clicked({
                let (editor, uuid) = (editor.clone(), uuid.clone());
                move |_| {
                    if let Some(remove) = &editor.actions.remove {
                        remove(uuid.get());
                    }
                }
            });
            if let Some(media) = &media {
                // For it to be next to the dates, below the block.
                let space = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
                media.widget.bind_property("visible", &space, "visible").sync_create().build();
                let same_height = gtk4::SizeGroup::new(gtk4::SizeGroupMode::Vertical);
                same_height.add_widget(&media.widget);
                same_height.add_widget(&space);
                buttons.append(&space);
            }
            buttons.append(&field_side_slot(&remove));
        }

        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        widget.add_css_class(CSS_CLASS);
        if is_link {
            widget.add_css_class("link-info");
        }
        widget.append(&fields);
        widget.append(&buttons);

        let strip = Rc::new(Self {
            widget,
            is_link,
            is_download,
            list_header: list_header.downgrade(),
            uuid,
            path: RefCell::default(),
            bound: Cell::new(false),
            save_to: save_to_entry,
            availability,
            folder,
            browse,
            url,
            url_field,
            hash,
            hash_caption,
            hash_icon,
            hash_status: RefCell::default(),
            tags,
            download_password,
            several_passwords: Cell::new(false),
            comment: comment_entry,
            priority,
            archive,
            media,
            media_link,
            password: password_entry,
            auto_extract,
            extract,
            edit,
            browser,
            enabled,
            max_chunks,
            hosters,
            details,
            added,
            finished,
            duration,
            values: RefCell::default(),
            loading: Cell::new(false),
            editor,
        });

        let on_change = {
            let strip = Rc::downgrade(&strip);
            move || {
                if let Some(strip) = strip.upgrade().filter(|strip| !strip.loading.get()) {
                    strip.keep_changes();
                }
            }
        };
        let entries =
            [&strip.save_to, &strip.password, &strip.comment, &strip.hash, &strip.tags, &strip.download_password];
        for entry in entries {
            let on_change = on_change.clone();
            entry.connect_changed(move |_| on_change());
            let strip = Rc::downgrade(&strip);
            entry.connect_activate(move |_| {
                if let Some(strip) = strip.upgrade() {
                    strip.finish_editing(true);
                }
            });
        }
        strip.priority.connect_selected_notify({
            let on_change = on_change.clone();
            move |_| on_change()
        });
        for switch in [&strip.auto_extract, &strip.enabled] {
            let on_change = on_change.clone();
            switch.connect_active_notify(move |_| on_change());
        }
        strip.enabled.connect_active_notify({
            let caption = enabled_caption.clone();
            move |switch| {
                if let Some(caption) = &caption {
                    let text = if switch.is_active() { tr!("Active") } else { tr!("Inactive") };
                    caption.set_text(text.as_ref());
                }
            }
        });
        strip.extract.connect_clicked({
            let strip = Rc::downgrade(&strip);
            move |button| {
                let editing = strip.upgrade().filter(|strip| strip.is_being_edited());
                // It may have a new password.
                if let Some(strip) = editing {
                    strip.finish_editing(true);
                }
                extract_now(button);
            }
        });
        links.connect_clicked({
            let strip = Rc::downgrade(&strip);
            move |button| {
                let Some(strip) = strip.upgrade() else {
                    return;
                };
                if let Some(links) = &strip.editor.actions.links {
                    let name = strip.values.borrow().name.clone();
                    show_links(button, &name, &links(strip.uuid.get()));
                }
            }
        });
        open_folder.connect_clicked({
            let strip = Rc::downgrade(&strip);
            move |button| {
                if let Some(strip) = strip.upgrade() {
                    show_in_files(button, strip.path.borrow().clone());
                }
            }
        });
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

        strip
    }

    fn set_info(self: &Rc<Self>, info: &PackageInfo) {
        let same_package = self.uuid.replace(info.uuid) == info.uuid;
        let priority = PRIORITIES.iter().position(|key| *key == info.priority);
        // JDownloader leaves it out when it's this one.
        let default = PRIORITIES.iter().position(|key| *key == "DEFAULT");
        {
            let mut values = self.values.borrow_mut();
            values.name.clone_from(&info.name);
            values.save_to.clone_from(&info.save_to);
            values.comment.clone_from(&info.comment);
            values.hash.clone_from(&info.hash);
            values.tags.clone_from(&info.tags);
            values.download_password.clone_from(&info.download_password);
            values.priority = priority.or(default).unwrap_or(0) as u32;
            values.enabled = info.enabled;
        }
        set_dimmed(&self.widget, !info.enabled);
        self.path.replace(info.path.clone());
        self.url.set_text(&info.url);
        self.url.set_tooltip_text(Some(&info.url));
        self.url_field.set_visible(!info.url.is_empty());
        self.browser.set_sensitive(info.url.starts_with("http://") || info.url.starts_with("https://"));
        self.availability.set_text(&info.availability);
        self.availability.set_tooltip_text(Some(info.availability.as_str()).filter(|text| !text.is_empty()));
        self.folder.set_text(or_nothing(&info.save_to));
        self.folder.set_tooltip_text(Some(info.save_to.as_str()).filter(|folder| !folder.is_empty()));
        self.hash_status.replace(info.hash_status.clone());
        self.several_passwords.set(info.several_passwords);

        let hosters = Detail { label: tr!("Hoster").to_string(), values: info.hosters.clone() };
        show_details(&self.hosters, [&hosters].into_iter());
        show_details(&self.details, info.details.iter());
        if self.is_link {
            let date = if self.is_download { or_nothing(&info.added) } else { &info.added };
            show_details(&self.added, [Detail::new(tr!("Added"), date)].iter());
            // Otherwise the empty row would take its spacing.
            self.added.set_visible(!date.is_empty());
            self.finished.set_text(or_nothing(&info.finished));
        }
        if let Some(media) = self.media.as_ref().filter(|_| !self.is_download) {
            let id = info.variant.as_ref().map(|variant| variant.id.clone()).unwrap_or_default();
            media.show(&id, info.variant.as_ref());
            let current = variant_button::Current { link: info.uuid, package: info.package, variant: id };
            self.media_link.replace(Some(current));
        }
        if !same_package {
            let known = self.editor.known_extras.borrow().get(&info.uuid).cloned();
            self.set_extras(known.unwrap_or_default());
            self.load_extras();
        } else {
            self.show_values();
        }
    }

    fn is_being_edited(&self) -> bool {
        self.editor.is_being_edited(self.uuid.get())
    }

    /// Shows the values, or the user's if the package is being edited.
    fn show_values(&self) {
        let (values, editing) = self
            .editor
            .with_draft(self.uuid.get(), |draft| {
                draft.update(&self.values.borrow());
                (draft.edited.clone(), draft.saved.is_none())
            })
            .unwrap_or_else(|| (self.values.borrow().clone(), false));
        self.loading.set(true);
        // Not to move the cursor.
        let entries = [
            (&self.save_to, &values.save_to),
            (&self.password, &values.password),
            (&self.comment, &values.comment),
            (&self.hash, &values.hash),
            (&self.tags, &values.tags),
            (&self.download_password, &values.download_password),
        ];
        for (entry, text) in entries {
            if entry.text() != *text {
                entry.set_text(text);
            }
        }
        self.priority.set_selected(values.priority);
        self.auto_extract.set_active(values.auto_extract);
        self.enabled.set_active(values.enabled);
        self.loading.set(false);

        if editing {
            self.widget.add_css_class("editing");
        } else {
            self.widget.remove_css_class("editing");
        }
        let entries =
            [&self.save_to, &self.password, &self.comment, &self.hash, &self.tags, &self.download_password];
        for entry in entries {
            entry.set_editable(editing);
            entry.set_can_focus(editing);
            entry.set_can_target(editing);
        }
        for entry in [&self.comment, &self.hash, &self.tags, &self.download_password] {
            entry.set_placeholder_text(Some(NOTHING).filter(|_| !editing));
        }
        if self.several_passwords.get() {
            self.download_password.set_placeholder_text(Some(tr!("Several passwords").as_ref()));
        }
        self.show_hash(&values.hash, editing);
        if !editing {
            // It would stay where the user left it, usually at the end.
            for entry in [&self.hash, &self.tags, &self.download_password] {
                entry.set_position(0);
            }
        }
        self.browse.set_visible(editing);
        self.priority.set_can_focus(editing);
        self.priority.set_can_target(editing);
        for switch in [&self.auto_extract, &self.enabled] {
            switch.set_sensitive(editing);
        }
        // They may not fit.
        let fields = [
            (self.save_to.parent().and_then(|parent| parent.parent()), &values.save_to),
            (self.comment.parent(), &values.comment),
            (self.tags.parent(), &values.tags),
            (self.download_password.parent(), &values.download_password),
        ];
        for (field, text) in fields {
            if let Some(field) = field {
                field.set_tooltip_text(Some(text.as_str()).filter(|text| !editing && !text.is_empty()));
            }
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

    /// To call when the user changes a field.
    fn keep_changes(&self) {
        self.editor.edit(self.uuid.get(), |values| {
            values.save_to = self.save_to.text().into();
            values.comment = self.comment.text().into();
            values.hash = self.hash.text().into();
            values.tags = self.tags.text().into();
            values.download_password = self.download_password.text().into();
            values.priority = self.priority.selected();
            values.password = self.password.text().into();
            values.auto_extract = self.auto_extract.is_active();
            values.enabled = self.enabled.is_active();
        });
        self.show_hash(&self.hash.text(), true);
    }

    /// Whether what's in the field can be saved.
    fn has_valid_hash(&self) -> bool {
        let hash = self.hash.text();
        hash.trim().is_empty() || file_hash::parse(&hash).is_some()
    }

    /// Shows what kind of hash it is, and how its check went.
    fn show_hash(&self, hash: &str, editing: bool) {
        use crate::gui::icon_key::{ICON_ERROR, ICON_OK, ICON_WAIT};
        use file_hash::Status;

        let kind = file_hash::parse(hash).map(|(kind, _)| kind.name());
        self.hash_caption.set_text(&kind.map_or("Hash".to_string(), |kind| format!("Hash ({kind})")));
        let is_valid = self.has_valid_hash();
        if is_valid {
            self.hash.remove_css_class("error");
        } else {
            self.hash.add_css_class("error");
        }
        self.edit.set_sensitive(!editing || is_valid);

        let (text, icon, class) = match &*self.hash_status.borrow() {
            Status::None => (String::new(), "", ""),
            Status::Waiting => (tr!("Will be checked once downloaded").to_string(), ICON_WAIT, "dimmed"),
            Status::Checking => (tr!("Checking the file").to_string(), ICON_WAIT, "accent"),
            Status::Matches => (tr!("The file is correct").to_string(), ICON_OK, "success"),
            Status::Differs => (tr!("The file is not the expected one").to_string(), ICON_ERROR, "error"),
            Status::Unreadable(e) => (e.clone(), ICON_ERROR, "warning"),
        };
        self.hash_icon.set_visible(!editing && !text.is_empty());
        self.hash_icon.set_from_gicon(&crate::gui::jd_icon::resolve(icon));
        self.hash_icon.set_css_classes(&[class]);
        let tooltip = if editing {
            "CRC32, MD5, SHA-1, SHA-256, SHA-512".to_string()
        } else {
            [text.as_str(), hash].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
        };
        if let Some(field) = self.hash.parent() {
            field.set_tooltip_text(Some(tooltip.as_str()).filter(|tooltip| !tooltip.is_empty()));
        }
    }

    fn start_editing(&self) {
        let values = self.values.borrow().clone();
        self.editor.start(self.uuid.get(), values);
        if !self.editor.focus_name(self.uuid.get()) {
            self.save_to.grab_focus_without_selecting();
            self.save_to.set_position(-1);
        }
    }

    /// Applies what the user has changed, or forgets it.
    fn finish_editing(&self, save: bool) {
        if save && !self.has_valid_hash() {
            return;
        }
        let focus = self.widget.root().and_then(|root| root.focus());
        let had_focus = focus.is_some_and(|focus| is_editing(&focus));
        self.editor.finish(self.uuid.get(), save);
        if had_focus {
            self.focus_link();
        }
    }

    /// Gives the focus back to the list, for its shortcuts to work: to the link,
    /// or to the first one of the package.
    fn focus_link(&self) {
        let view = self.widget.ancestor(gtk4::ColumnView::static_type()).and_downcast::<gtk4::ColumnView>();
        let Some((view, header)) = view.zip(self.list_header.upgrade()) else {
            return;
        };
        let start = section_start(&header, view.model().as_ref());
        let link = if self.is_link { start.saturating_sub(1) } else { start };
        view.scroll_to(link, None, gtk4::ListScrollFlags::FOCUS, None);
    }

    fn load_extras(self: &Rc<Self>) {
        let uuid = self.uuid.get();
        if uuid == 0 {
            return;
        }
        let (strip, edits) = (Rc::downgrade(self), self.editor.edits.get());
        let on_loaded = move |extras: PackageExtras| {
            let Some(strip) = strip.upgrade() else {
                return;
            };
            if strip.uuid.get() == uuid && strip.editor.edits.get() == edits {
                strip.editor.known_extras.borrow_mut().insert(uuid, extras.clone());
                strip.set_extras(extras);
            }
        };
        (self.editor.actions.load_extras)(uuid, Box::new(on_loaded));
    }

    fn set_extras(&self, extras: PackageExtras) {
        self.archive.set_visible(extras.archive.is_some());
        let archive = extras.archive.clone().unwrap_or_default();
        {
            let mut values = self.values.borrow_mut();
            values.password = archive.password;
            values.auto_extract = archive.auto_extract;
        }
        self.show_values();
        if let Some(media) = self.media.as_ref().filter(|_| self.is_download) {
            media.show(&extras.variant, None);
        }
        self.max_chunks.set_text(or_nothing(&extras.max_chunks));
        self.duration.set_text(or_nothing(&extras.duration));
    }
}

/// When a download finished, and the label with it.
fn finished_field() -> (gtk4::Box, gtk4::Label) {
    let value = gtk4::Label::new(None);
    value.set_halign(gtk4::Align::Start);
    (captioned(tr!("Finished").as_ref(), &value), value)
}

/// How long a download took, at the end of the space there is, and the label with it.
fn duration_field() -> (gtk4::Box, gtk4::Label) {
    let value = gtk4::Label::new(None);
    value.set_halign(gtk4::Align::End);
    let field = captioned(tr!("Duration").as_ref(), &value);
    field.set_hexpand(true);
    if let Some(caption) = field.first_child() {
        caption.set_halign(gtk4::Align::End);
    }
    (field, value)
}

fn details_box() -> adw::WrapBox {
    let details = adw::WrapBox::new();
    details.set_child_spacing(24);
    details.set_line_spacing(6);
    details
}

mod least_width {
    use adw::subclass::prelude::*;
    use gtk4::{glib, prelude::*};

    #[derive(Default)]
    pub struct LeastWidth;

    #[glib::object_subclass]
    impl ObjectSubclass for LeastWidth {
        const NAME: &'static str = "GjdLeastWidth";
        type Type = super::LeastWidth;
        type ParentType = gtk4::LayoutManager;
    }

    impl ObjectImpl for LeastWidth {}
    impl LayoutManagerImpl for LeastWidth {
        fn request_mode(&self, _: &gtk4::Widget) -> gtk4::SizeRequestMode {
            gtk4::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            holder: &gtk4::Widget,
            orientation: gtk4::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let Some(child) = holder.first_child() else {
                return (0, 0, -1, -1);
            };
            let measured = child.measure(orientation, for_size);
            match orientation {
                gtk4::Orientation::Horizontal => (measured.0, measured.0, -1, -1),
                _ => measured,
            }
        }

        fn allocate(&self, holder: &gtk4::Widget, width: i32, height: i32, baseline: i32) {
            if let Some(child) = holder.first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    /// Asks for no more width than the only child of a widget needs at least.
    pub struct LeastWidth(ObjectSubclass<least_width::LeastWidth>) @extends gtk4::LayoutManager;
}

/// Holds `widget` with [`LeastWidth`]. Otherwise a long text would make its column wider,
/// and move it away from the progress bar.
fn with_least_width(widget: &impl IsA<gtk4::Widget>) -> adw::Bin {
    let holder = adw::Bin::new();
    holder.set_child(Some(widget));
    holder.set_hexpand(false);
    holder.set_valign(gtk4::Align::Start);
    holder.set_layout_manager(Some(glib::Object::new::<LeastWidth>()));
    holder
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
    widget.set_visible(widget.first_child().is_some() || widget.hexpands());
}

/// Fills `widget` with `values`, side by side, reusing what's already there. Each hoster
/// has a frame, with how many links come from it at the end if there are several.
pub(crate) fn show_values(widget: &gtk4::Box, values: &[DetailValue]) {
    let mut next = widget.first_child();
    for value in values {
        let child = next.take().unwrap_or_else(|| {
            let label = gtk4::Label::new(None);
            label.set_xalign(0.0);
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            let child = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            child.append(&gtk4::Image::new());
            child.append(&label);
            let count = gtk4::Label::new(None);
            count.add_css_class("hoster-count");
            child.append(&count);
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
        let label = child.first_child().and_then(|image| image.next_sibling());
        if let Some(label) = label.and_downcast::<gtk4::Label>() {
            label.set_text(&value.text);
            label.set_visible(!value.text.is_empty());
        }
        if let Some(count) = child.last_child().and_downcast::<gtk4::Label>() {
            let links = value.hoster_links.filter(|links| *links > 1);
            count.set_text(&links.map(|links| links.to_string()).unwrap_or_default());
            count.set_visible(links.is_some());
        }
        for (class, applies) in [
            ("counted", value.hoster_links.is_some_and(|links| links > 1)),
            ("nameless", value.text.is_empty()),
        ] {
            if applies {
                child.add_css_class(class);
            } else {
                child.remove_css_class(class);
            }
        }
        if value.hoster_links.is_some() {
            child.add_css_class("hoster");
            child.set_valign(gtk4::Align::Center);
        } else {
            child.remove_css_class("hoster");
        }
        next = child.next_sibling();
    }
    while let Some(child) = next {
        next = child.next_sibling();
        widget.remove(&child);
    }
}

/// Shows a folder or file in the file manager, or the closest folder that exists:
/// JDownloader doesn't create them until it downloads something there.
fn show_in_files(widget: &impl IsA<gtk4::Widget>, path: PathBuf) {
    let window = widget.as_ref().root().and_downcast::<gtk4::Window>();
    let context = widget.as_ref().display().app_launch_context();
    let closest = move || {
        // The name it has until it's complete.
        let mut partial = path.clone().into_os_string();
        partial.push(".part");
        let partial = PathBuf::from(partial);
        let candidates = [path.as_path(), partial.as_path()].into_iter().chain(path.ancestors().skip(1));
        let mut candidates = candidates.filter(|path| path.is_absolute());
        candidates.find(|path| path.exists()).map(|path| (path.to_path_buf(), path.is_dir()))
    };
    crate::gui::spawn::api_call(closest, move |found| {
        let Some((path, is_folder)) = found else {
            return;
        };
        let file = gio::File::for_path(&path);
        if !is_folder {
            let launcher = gtk4::FileLauncher::new(Some(&file));
            launcher.open_containing_folder(window.as_ref(), gio::Cancellable::NONE, move |result| {
                if let Err(e) = result {
                    log::warn!("showing {}: {}", path.display(), e);
                }
            });
        } else if let Err(e) = gio::AppInfo::launch_default_for_uri(&file.uri(), Some(&context)) {
            log::warn!("opening {}: {}", path.display(), e);
        }
    });
}

/// The characters left at least of the texts of the block for the format of a link.
const FORMAT_CHARS: i32 = 4;
/// The same of the button to check the availability.
const CHECK_CHARS: i32 = 4;

/// The button to check again whether a link, or those of a package, are online, and the
/// label next to it for the summary. Hidden if it can't be.
fn check_field(editor: &Rc<PackageEditor>, uuid: &Rc<Cell<i64>>) -> (gtk4::Box, gtk4::Label) {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.append(&gtk4::Image::from_gicon(&crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_REFRESH)));
    content.append(&shortened_label(tr!("Check").as_ref(), CHECK_CHARS));
    let button = gtk4::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("check-button");
    button.set_halign(gtk4::Align::Start);
    button.set_valign(gtk4::Align::Center);
    let name = tr!("Check Availability");
    button.set_tooltip_text(Some(name.as_ref()));
    button.update_property(&[gtk4::accessible::Property::Label(name.as_ref())]);
    button.connect_clicked({
        let (editor, uuid) = (editor.clone(), uuid.clone());
        move |button| {
            let Some(check) = &editor.actions.check else {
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
                let overlay = button.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
                if let Some(overlay) = overlay {
                    overlay.add_toast(adw::Toast::new(message.as_ref()));
                }
            };
            check(uuid.get(), Box::new(on_started));
        }
    });
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    line.add_css_class("field-line");
    line.append(&button);
    let summary = gtk4::Label::new(None);
    summary.set_xalign(0.0);
    summary.set_hexpand(true);
    summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    // Takes the space there is, instead of asking for more.
    summary.set_max_width_chars(1);
    line.set_spacing(10);
    line.append(&summary);
    let field = captioned(tr!("Availability").as_ref(), &line);
    field.set_visible(editor.actions.check.is_some());
    (field, summary)
}

/// Tells the variant of a link when it's needed.
pub type CurrentVariant = Rc<dyn Fn() -> Option<variant_button::Current>>;

/// See [`PackageActions::media_buttons`].
pub struct MediaButtons {
    /// Shows the current variant, see [`variant_button::show`].
    pub choose: gtk4::MenuButton,
    pub add: gtk4::MenuButton,
}

/// The format of a video or a song, among those that JDownloader can get with ffmpeg. It
/// can only be changed before downloading it.
struct MediaBlock {
    widget: gtk4::Box,
    /// If it can be changed, with all of it as its text.
    choose: Option<gtk4::MenuButton>,
    /// If it can't, with a frame for each of its parts.
    parts: gtk4::Box,
}

impl MediaBlock {
    fn build(buttons: Option<MediaButtons>) -> Self {
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        widget.add_css_class("archive-block");
        widget.add_css_class("media-block");
        // For its parts to have its round corners.
        widget.set_overflow(gtk4::Overflow::Hidden);
        widget.set_visible(false);
        let title = gtk4::Label::new(Some(tr!("Multimedia").as_ref()));
        title.add_css_class("archive-title");
        widget.append(&title);
        let block = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        block.add_css_class("archive-fields");
        let parts = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        parts.set_valign(gtk4::Align::Center);
        parts.set_tooltip_text(Some(tr!("Format").as_ref()));
        let choose = match buttons {
            Some(MediaButtons { choose, add }) => {
                choose.set_tooltip_text(Some(tr!("Format").as_ref()));
                let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
                let icon = crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_ADD);
                content.append(&gtk4::Image::from_gicon(&icon));
                content.append(&shortened_label(tr!("Add Format").as_ref(), FORMAT_CHARS));
                add.set_child(Some(&content));
                add.set_tooltip_text(Some(tr!("Download it in another format too").as_ref()));
                block.append(&choose);
                block.append(&add);
                Some(choose)
            }
            None => {
                block.append(&parts);
                None
            }
        };
        widget.append(&block);
        Self { widget, choose, parts }
    }

    /// `variant` is needed for it to be changed. Hides it if there's nothing to tell.
    fn show(&self, id: &str, variant: Option<&Variant>) {
        let format = media_format::parse(id);
        // What can be chosen may also be an image or the language of the subtitles.
        self.widget.set_visible(format.is_some() || self.choose.is_some() && !id.is_empty());
        if let Some(choose) = &self.choose {
            // JDownloader's own name if it isn't a known one.
            let name = match &format {
                Some(format) => format.parts().collect::<Vec<_>>().join(" · "),
                None => variant.map(|variant| variant.name.clone()).unwrap_or_default(),
            };
            let variant = variant.map(|variant| Variant { name, ..variant.clone() });
            variant_button::show(choose, variant.as_ref());
            return;
        }
        while let Some(part) = self.parts.first_child() {
            self.parts.remove(&part);
        }
        for part in format.iter().flat_map(|format| format.parts()) {
            let label = shortened_label(part, FORMAT_CHARS);
            label.add_css_class("media-format");
            self.parts.append(&label);
        }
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

/// To download what's collected.
fn download_button(text: &str) -> gtk4::Button {
    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    let icon = crate::gui::jd_icon::resolve(crate::gui::icon_key::ICON_DOWNLOAD);
    content.append(&gtk4::Image::from_gicon(&icon));
    content.append(&gtk4::Label::new(Some(text)));
    content.set_halign(gtk4::Align::Center);
    let button = gtk4::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("start-button");
    button.set_halign(gtk4::Align::Center);
    button.set_valign(gtk4::Align::Center);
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

/// The same, with the button in the middle of the height of a [`captioned`] field.
fn field_side_slot(button: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    button.as_ref().set_valign(gtk4::Align::Center);
    // Only to be as high as the fields.
    let line = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    line.add_css_class("field-line");
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&captioned("", &line)));
    overlay.add_overlay(button);
    let slot = side_slot(&overlay);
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

/// `widget` under a small label, like a caption.
fn captioned(text: &str, widget: &impl IsA<gtk4::Widget>) -> gtk4::Box {
    let label = gtk4::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("caption");
    label.add_css_class("dimmed");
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
