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

//! Changes the folder where packages and links are saved.
//!
//! It belongs to the packages, so a link goes to a new one with the same name, as JDownloader
//! itself does. What's already downloaded either moves to the new folder or stays in its package,
//! with the old one: JDownloader would go on with a download from where it was, but in a new and
//! empty file, if its folder changed without it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use adw::prelude::*;
use gtk4::{gio, glib};
use serde_json::Value;

use crate::gui::downloads_panel::{ListKind, Refresh};
use crate::jd::JdApi;

const SETTINGS: &str = "org.jdownloader.settings.GeneralSettings";
/// Whether JDownloader moves the files when their folder changes.
const MOVES_FILES: &str = "MoveFilesIfDownloadDestinationChangesEnabled";

struct Link {
    uuid: i64,
    package: i64,
    /// Some of it is in the disk.
    has_data: bool,
}

struct Package {
    uuid: i64,
    name: String,
    folder: String,
}

/// The links to change of a package.
#[derive(Debug, PartialEq)]
struct Part {
    package: i64,
    name: String,
    /// They are all those of the package.
    is_whole: bool,
    with_data: Vec<i64>,
    others: Vec<i64>,
}

// Do not expand ~ or query the desktop filesystem for a path on another machine.
fn remote_folder(text: &str) -> Option<String> {
    let path = text.trim();
    let drive = path.as_bytes();
    let absolute = path.starts_with('/') || path.starts_with(r"\\")
        || matches!(drive, [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]);
    (absolute && !path.chars().any(char::is_control)).then(|| path.to_owned())
}

/// What `text` says if it can be a folder, with that of the user instead of `~`.
pub fn tidy(text: &str) -> Option<String> {
    if crate::jd::connection::is_remote() { return remote_folder(text); }
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            glib::home_dir().join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    };
    path.is_absolute().then(|| path.to_string_lossy().into_owned())
}

/// The same, if it's one where the program can save.
pub fn usable(text: &str) -> Option<String> {
    if crate::jd::connection::is_remote() { return remote_folder(text); }
    tidy(text).filter(|path| crate::sandbox::is_reachable(Path::new(path)))
}

/// Lets the user choose a folder, from `current` on.
pub fn choose(parent: &impl IsA<gtk4::Widget>, current: &str, on_chosen: impl FnOnce(String) + 'static) {
    if crate::jd::connection::is_remote() {
        let entry = crate::gui::components::rows::entry_row(&tr!("Path on the remote device"));
        entry.set_text(current);
        entry.set_activates_default(true);
        let confirm = gtk4::Button::with_label(&tr!("Apply"));
        let group = crate::gui::components::rows::group("", "", &[entry.upcast_ref()]);
        let dialog = crate::gui::dialogs::form_dialog(&tr!("Remote folder"), &confirm,
            &crate::gui::components::rows::page(&[&group]), (440, 190));
        confirm.set_sensitive(remote_folder(current).is_some());
        entry.connect_changed({
            let confirm = confirm.downgrade();
            move |entry| {
                if let Some(confirm) = confirm.upgrade() {
                    confirm.set_sensitive(remote_folder(&entry.text()).is_some());
                }
            }
        });
        let done = std::cell::RefCell::new(Some(on_chosen));
        confirm.connect_clicked({
            let dialog = dialog.downgrade();
            move |_| {
                if let (Some(folder), Some(done)) = (remote_folder(&entry.text()), done.take()) {
                    if let Some(dialog) = dialog.upgrade() { dialog.close(); }
                    done(folder);
                }
            }
        });
        dialog.present(Some(parent));
        return;
    }
    let dialog = gtk4::FileDialog::new();
    dialog.set_title(tr!("Select Folder").as_ref());
    // The nearest one that there is, as JDownloader creates it with the first download.
    if let Some(folder) = Path::new(current).ancestors().find(|folder| folder.is_dir()) {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let window = parent.as_ref().root().and_downcast::<gtk4::Window>();
    dialog.select_folder(window.as_ref(), None::<&gio::Cancellable>, move |folder| {
        if let Some(path) = folder.ok().and_then(|folder| folder.path()) {
            on_chosen(crate::sandbox::chosen(path).to_string_lossy().into_owned());
        }
    });
}

/// Saves `links` and `packages` in `folder`, asking before if something of them is already
/// downloaded. `on_done` is called with whether all of them changed.
pub fn change(
    parent: &impl IsA<gtk4::Widget>,
    list: ListKind,
    api: &Arc<JdApi>,
    refresh: &Refresh,
    links: Vec<i64>,
    packages: Vec<i64>,
    folder: String,
    on_done: impl FnOnce(bool) + 'static,
) {
    let (parent, refresh) = (parent.as_ref().clone(), refresh.clone());
    let (api, set_api) = (api.clone(), api.clone());
    let read_folder = folder.clone();
    let read = move || read_parts(&api, list, &links, &packages, &read_folder);
    crate::gui::spawn::api_call(read, move |parts| {
        let parts = match parts {
            Ok(parts) => parts,
            Err(e) => {
                tell_error(&parent, &e);
                on_done(false);
                return;
            }
        };
        let set = {
            let parent = parent.clone();
            move |parts: Vec<Part>, moves: bool| {
                let call = move || set_folder(&set_api, list, &parts, &folder, moves);
                crate::gui::spawn::api_call(call, move |result| {
                    if let Err(e) = &result {
                        tell_error(&parent, e);
                    }
                    refresh.now();
                    on_done(result.is_ok() && moves);
                });
            }
        };
        if parts.iter().all(|part| part.with_data.is_empty()) {
            set(parts, true);
            return;
        }
        let has_others = parts.iter().any(|part| !part.others.is_empty());
        confirm_move(&parent, has_others, move |moves| match moves {
            Some(moves) => set(parts, moves),
            // As if nothing had been done, for `on_done` to be called.
            None => set(Vec::new(), false),
        });
    });
}

/// `on_answer` is given whether to move what's downloaded, or `None` to change nothing.
fn confirm_move(
    parent: &gtk4::Widget,
    has_others: bool,
    on_answer: impl FnOnce(Option<bool>) + 'static,
) {
    let mut body = tr!("There are already files, finished or not, in the current folder.").to_string();
    if has_others {
        body.push(' ');
        body.push_str(
            tr!("If they aren't moved, they stay there in their own package, and only the rest is saved in the new folder.")
                .as_ref(),
        );
    }
    let dialog = adw::AlertDialog::new(Some(tr!("Move What Was Downloaded?").as_ref()), Some(&body));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    if has_others {
        dialog.add_response("keep", tr!("Don't Move").as_ref());
    }
    dialog.add_response("move", tr!("Move").as_ref());
    dialog.set_response_appearance("move", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("move"));
    dialog.set_close_response("cancel");
    dialog.choose(Some(parent), None::<&gio::Cancellable>, move |response| {
        on_answer(match response.as_str() {
            "move" => Some(true),
            "keep" => Some(false),
            _ => None,
        })
    });
}

fn tell_error(parent: &gtk4::Widget, error: &anyhow::Error) {
    log::warn!("changing the folder: {}", error);
    let overlay = parent.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
    if let Some(overlay) = overlay {
        let toast = adw::Toast::new(&error.to_string());
        toast.set_use_markup(false);
        overlay.add_toast(toast);
    }
}

fn read_parts(api: &JdApi, list: ListKind, links: &[i64], packages: &[i64], folder: &str) -> Result<Vec<Part>> {
    let (all_links, all_packages) = match list {
        ListKind::Downloads => (api.query_downloads_links()?, api.query_downloads_packages()?),
        _ => (api.query_linkcollector_links()?, api.query_linkcollector_packages()?),
    };
    let id = |value: &Value, key: &str| value.get(key).and_then(Value::as_i64);
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let all_links: Vec<Link> = all_links
        .iter()
        .filter_map(|link| {
            Some(Link {
                uuid: id(link, "uuid")?,
                package: id(link, "packageUUID")?,
                has_data: list == ListKind::Downloads && id(link, "bytesLoaded").unwrap_or(0) > 0,
            })
        })
        .collect();
    let all_packages: Vec<Package> = all_packages
        .iter()
        .filter_map(|package| {
            Some(Package { uuid: id(package, "uuid")?, name: text(package, "name"), folder: text(package, "saveTo") })
        })
        .collect();
    Ok(parts(&all_links, &all_packages, links, packages, folder))
}

/// Those of the packages that aren't already in `folder`.
fn parts(all_links: &[Link], all_packages: &[Package], links: &[i64], packages: &[i64], folder: &str) -> Vec<Part> {
    let changing = all_packages.iter().filter(|package| Path::new(&package.folder) != Path::new(folder));
    changing
        .filter_map(|package| {
            let own: Vec<&Link> = all_links.iter().filter(|link| link.package == package.uuid).collect();
            let is_chosen = |link: &&&Link| packages.contains(&package.uuid) || links.contains(&link.uuid);
            let chosen: Vec<&Link> = own.iter().filter(is_chosen).copied().collect();
            let ids = |has_data: bool| chosen.iter().copied().filter(move |link| link.has_data == has_data).map(|link| link.uuid);
            (!chosen.is_empty()).then(|| Part {
                package: package.uuid,
                name: package.name.clone(),
                is_whole: chosen.len() == own.len(),
                with_data: ids(true).collect(),
                others: ids(false).collect(),
            })
        })
        .collect()
}

/// Leaves what's downloaded where it is unless `moves`.
fn set_folder(api: &JdApi, list: ListKind, parts: &[Part], folder: &str, moves: bool) -> Result<()> {
    if moves && parts.iter().any(|part| !part.with_data.is_empty()) {
        // It's on unless the user turned it off, and it has to stay so: it's looked at once each
        // file is moved, which for those being downloaded is when they finish or stop.
        let is_on = api.get_config(SETTINGS, MOVES_FILES)?.as_bool().unwrap_or(true);
        if !is_on {
            api.set_config(SETTINGS, MOVES_FILES, &Value::Bool(true))?;
        }
    }
    for part in parts {
        if part.is_whole && (moves || part.with_data.is_empty()) {
            match list {
                ListKind::Downloads => api.set_download_directory(folder, &[part.package])?,
                _ => api.set_linkgrabber_directory(folder, &[part.package])?,
            }
            continue;
        }
        let mut links = part.others.clone();
        if moves {
            links.extend(&part.with_data);
        }
        if links.is_empty() {
            continue;
        }
        match list {
            ListKind::Downloads => api.move_downloads_to_new_package(&links, &part.name, folder)?,
            _ => api.move_linkgrabber_to_new_package(&links, &part.name, folder)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_directories_are_not_resolved_locally() {
        for path in ["/srv/downloads", r"D:\Downloads", r"\\nas\downloads"] {
            assert_eq!(super::remote_folder(path).as_deref(), Some(path));
        }
        for path in ["~/personal", "relative", "D:relative", "/tmp/abc\0def"] {
            assert!(super::remote_folder(path).is_none());
        }
    }

    #[test]
    fn takes_only_absolute_folders() {
        assert_eq!(tidy(" /srv/films "), Some("/srv/films".to_string()));
        assert_eq!(tidy("films"), None);
        assert_eq!(tidy("  "), None);
        assert_eq!(tidy("~other/films"), None);
        assert_eq!(tidy("~/films"), Some(glib::home_dir().join("films").to_string_lossy().into_owned()));
    }

    #[test]
    fn tells_apart_what_is_downloaded() {
        let link = |uuid, package, has_data| Link { uuid, package, has_data };
        let links = [link(1, 10, true), link(2, 10, false), link(3, 20, false), link(4, 30, false)];
        let package = |uuid, folder: &str| Package { uuid, name: "P".to_string(), folder: folder.to_string() };
        let packages = [package(10, "/a"), package(20, "/a"), package(30, "/b/")];
        let part = |package, is_whole, with_data: &[i64], others: &[i64]| Part {
            package,
            name: "P".to_string(),
            is_whole,
            with_data: with_data.to_vec(),
            others: others.to_vec(),
        };
        assert_eq!(
            parts(&links, &packages, &[3], &[10], "/b"),
            [part(10, true, &[1], &[2]), part(20, true, &[], &[3])]
        );
        assert_eq!(parts(&links, &packages, &[2], &[], "/b"), [part(10, false, &[], &[2])]);
        // It's already there.
        assert_eq!(parts(&links, &packages, &[4], &[30], "/b"), []);
    }
}
