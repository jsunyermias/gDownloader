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

//! What the panel of the details (see `details_panel`) shows of a package or link, and
//! what it can do with them.

use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::gio;

use crate::gui::cells::package_parts::Parts;
use crate::gui::cells::variant_button;
use crate::gui::dialogs::links_dialog::Link;
use crate::gui::downloads_panel::Variant;
use crate::gui::file_hash;

#[derive(Clone)]
pub struct DetailValue {
    pub text: String,
    /// With the CSS class for its color, if any.
    pub icon: Option<(gio::Icon, &'static str)>,
    /// If it's a hoster, how many links of the package come from it.
    pub hoster_links: Option<usize>,
}

/// What the panel shows of a package or link.
#[derive(Default)]
pub struct PackageInfo {
    pub uuid: i64,
    pub name: String,
    /// Only of a package.
    pub save_to: String,
    /// How many of its links are online, or whether it is, if it's a link.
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
    /// Its size and how it's doing, in a line.
    pub summary: String,
    /// Up to 1, only while there's something left to download.
    pub progress: Option<f64>,
    /// Only of a package.
    pub parts: Parts,
    /// Empty if unknown.
    pub added: String,
    pub finished: String,
}

/// More of a package, empty if unknown.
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
    /// The lowest and highest chunk limits of the links. `None` if unknown.
    pub max_chunks: Option<(i64, i64)>,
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

/// Changes where a package or link is saved, asking about what's downloaded in a dialog over the
/// widget. Calls the function with whether it changed.
pub type SetDirectory = Box<dyn Fn(&gtk4::Widget, i64, String, Box<dyn FnOnce(bool)>)>;

/// Called with the uuid of a package, or of a link, and the new value when the
/// user edits it.
pub struct PackageActions {
    /// The buttons to change the format of a link, given what tells which one it is.
    /// It's just shown without them.
    pub media_buttons: Option<Box<dyn Fn(CurrentVariant) -> MediaButtons>>,
    pub set_name: Box<dyn Fn(i64, String)>,
    pub set_directory: SetDirectory,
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
    /// Of the package and all its links.
    pub set_enabled: Box<dyn Fn(i64, bool)>,
    /// Sets the chunk limit of a link, or of all those of a package, and calls the
    /// function with whether it could. They can't be edited without it.
    pub set_max_chunks: Option<Box<dyn Fn(i64, i64, Box<dyn FnOnce(bool)>)>>,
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
    /// The same with [`SavedDetails`].
    pub load_saved: Box<dyn Fn(i64, Box<dyn FnOnce(SavedDetails)>)>,
}

impl PackageActions {
    /// For what has no more than a name, a priority and a comment, and a folder
    /// if it's a package.
    pub fn new(
        set_name: Box<dyn Fn(i64, String)>,
        set_directory: SetDirectory,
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
            set_enabled: Box::new(|_, _| {}),
            set_max_chunks: None,
            start: None,
            add: None,
            links: None,
            remove: None,
            load_extras: Box::new(|_, on_loaded| on_loaded(PackageExtras::default())),
            load_saved: Box::new(|_, on_loaded| on_loaded(SavedDetails::default())),
        }
    }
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

/// Opens a file with its program.
pub(crate) fn open_file<W: IsA<gtk4::Widget>>(widget: &W, path: PathBuf) {
    let window = widget.as_ref().root().and_downcast::<gtk4::Window>().filter(|window| window.is_visible());
    if crate::jd::connection::is_remote() {
        return;
    }
    let launcher = gtk4::FileLauncher::new(Some(&gio::File::for_path(&path)));
    launcher.launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Err(e) = result {
            log::warn!("opening a file: {e}");
        }
    });
}

/// Shows a folder or file in the file manager, or the closest folder that exists:
/// JDownloader doesn't create them until it downloads something there.
pub(crate) fn show_in_files<W: IsA<gtk4::Widget>>(widget: &W, path: PathBuf) {
    if !crate::jd::connection::is_remote() {
        show_local(widget, path);
    }
}

/// The same for what is in this computer wherever JDownloader is.
pub(crate) fn show_local<W: IsA<gtk4::Widget>>(widget: &W, path: PathBuf) {
    // From a notification it may be hidden.
    let window = widget.as_ref().root().and_downcast::<gtk4::Window>().filter(|window| window.is_visible());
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
                    log::warn!("showing a file: {e}");
                }
            });
        } else if let Err(e) = gio::AppInfo::launch_default_for_uri(&file.uri(), Some(&context)) {
            log::warn!("opening a folder: {e}");
        }
    });
}

/// Tells the variant of a link when it's needed.
pub type CurrentVariant = Rc<dyn Fn() -> Option<variant_button::Current>>;

/// See [`PackageActions::media_buttons`].
pub struct MediaButtons {
    /// Shows the current variant, see [`variant_button::show`].
    pub choose: gtk4::MenuButton,
    pub add: gtk4::MenuButton,
}
