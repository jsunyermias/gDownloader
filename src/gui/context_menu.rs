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

//! The menu of the packages and links of a list, about those that are selected.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};

use crate::gui::details_panel::{Details, Item};
use crate::gui::details_panel::toast;
use crate::gui::{dialogs, dlc, link_tags, save_to};
use crate::gui::downloads_panel::{
    chunk_limits, max_chunks_action,
    cleanup_rows, id_of, remove_links, set_link_hash, Cleanup, DownloadRow, ListKind, PackageRow, Refresh, Removed, ShownRows,
};
use crate::gui::list_sort::{moves_to_sort, By};
use crate::gui::package_info::show_in_files;
use crate::gui::capabilities;
use crate::gui::cells::variant_button::{self, Purpose};
use crate::gui::priority::{priority_icons, priority_name, PRIORITIES};
use crate::gui::row_click::RowFinder;
use crate::jd::JdApi;

/// Does something with what was chosen.
type Activate = Rc<dyn Fn(&Chosen)>;

/// The shortcuts of the actions, other than the one that removes, which are also those that
/// the menu shows.
const SHORTCUTS: [(&str, &str); 3] =
    [("properties", "<Alt>Return"), ("copy", "<Control>c"), ("rename", "F2")];

/// A collected link whose format can be chosen.
#[derive(Clone)]
struct WithFormats {
    name: String,
    current: variant_button::Current,
}

/// What the menu, or a shortcut, is about.
#[derive(Clone, Default)]
struct Chosen {
    links: Vec<i64>,
    packages: Vec<i64>,
    /// The one there is, if it's just one.
    only: Option<Item>,
    /// The name of the first one.
    name: String,
    /// Where the only one is.
    path: PathBuf,
    /// The folder of the first one.
    folder: String,
    /// The links, also those in the packages, other than the ones that the filter hides.
    all_links: Vec<i64>,
    /// Those of the links, also of the ones in the packages.
    urls: Vec<String>,
    /// If they all have the same.
    priority: Option<String>,
    some_enabled: bool,
    some_disabled: bool,
    /// Some is still to download.
    unfinished: bool,
    /// They all are downloaded.
    finished: bool,
    /// Some has something to download again.
    resettable: bool,
    has_archives: bool,
    /// Those with links from several hosters.
    mixed_packages: Vec<i64>,
    /// The last one that is still to download.
    last_unfinished: Option<i64>,
    /// The downloads stop after one of the links.
    has_stop_mark: bool,
    /// If they all have the same.
    comment: Option<String>,
    download_password: Option<String>,
    /// Those of all the links, separated by commas.
    tags: String,
    /// The one that the file should have, if it's just a link. Not for a package, as each file has its own.
    hash: Option<String>,
    /// If it's just a link, and it has several formats. Not for a package, as it's never clear which
    /// of its links it would be about.
    with_formats: Option<WithFormats>,
}

impl Chosen {
    fn selected(rows: &ShownRows) -> Self {
        Self::read(rows, &selected_rows(rows))
    }

    /// `chosen_rows` are in the order of the list.
    fn read(rows: &ShownRows, chosen_rows: &[gtk4::TreeListRow]) -> Self {
        let mut chosen = Self::default();
        let (mut priorities, mut comments, mut passwords, mut tags) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut links: Vec<glib::BoxedAnyObject> = Vec::new();
        for row in chosen_rows {
            let Some(row) = row.item().and_downcast::<glib::BoxedAnyObject>() else {
                continue;
            };
            let Some(item) = id_of(&row) else {
                continue;
            };
            chosen.only = (chosen_rows.len() == 1).then_some(item);
            let (name, save_to);
            if let Ok(package) = row.try_borrow::<PackageRow>() {
                chosen.packages.push(item.uuid);
                priorities.push(package.priority.clone());
                comments.push(package.comment.clone());
                if package.hosts.len() > 1 {
                    chosen.mixed_packages.push(item.uuid);
                }
                (name, save_to) = (package.name.clone(), package.save_to.clone());
                chosen.path = PathBuf::from(&save_to);
                let children = rows.child_stores.borrow().get(&item.uuid).cloned();
                let children = children.iter().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten());
                links.extend(children.filter(|link| rows.search.is_shown(link)));
            } else if let Ok(link) = row.try_borrow::<DownloadRow>() {
                chosen.links.push(item.uuid);
                priorities.push(link.priority.clone());
                comments.push(link.comment.clone());
                (name, save_to) = (link.name.clone(), link.save_to.clone());
                chosen.path = PathBuf::from(&save_to).join(&name);
                chosen.hash = chosen.only.map(|_| link.hash.clone());
                links.push(row.clone());
            } else {
                continue;
            }
            if chosen.folder.is_empty() {
                (chosen.name, chosen.folder) = (name, save_to);
            }
        }
        let common = |mut values: Vec<String>| {
            values.dedup();
            values.pop().filter(|_| values.is_empty())
        };
        chosen.priority = common(priorities);
        chosen.comment = common(comments);

        chosen.finished = !links.is_empty();
        for link in links {
            let link = link.borrow::<DownloadRow>();
            // The links of a package may be selected along with it.
            let Some(uuid) = link.uuid.parse().ok().filter(|uuid| !chosen.all_links.contains(uuid)) else {
                continue;
            };
            chosen.all_links.push(uuid);
            if !link.url.is_empty() {
                chosen.urls.push(link.url.clone());
            }
            passwords.push(link.download_password.clone());
            tags.push(link.tags.clone());
            chosen.some_enabled |= link.enabled;
            chosen.some_disabled |= !link.enabled;
            if link.enabled && !link.finished {
                chosen.unfinished = true;
                chosen.last_unfinished = Some(uuid);
            }
            chosen.has_stop_mark |= link.has_stop_mark;
            chosen.finished &= link.finished;
            chosen.resettable |= link.finished || link.skipped || link.bytes_loaded > 0;
            chosen.has_archives |= is_archive(&link.name);
            if let Some(variant) = link.variant.as_ref().filter(|_| chosen.only.is_some_and(|item| item.is_link)) {
                let current =
                    variant_button::Current { link: uuid, package: link.package_uuid, variant: variant.id.clone() };
                chosen.with_formats = Some(WithFormats { name: link.name.clone(), current });
            }
        }
        chosen.download_password = common(passwords);
        chosen.tags = link_tags::joined(tags.iter().map(String::as_str));
        chosen
    }
}

/// The ids of a link, or of all those of a package, and its name.
fn links_of(rows: &ShownRows, item: Item) -> Option<(Vec<i64>, String)> {
    let stores = rows.child_stores.borrow();
    if item.is_link {
        let mut links = stores.values().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten());
        let id = item.uuid.to_string();
        return links.find_map(|link| {
            let link = link.borrow::<DownloadRow>();
            (link.uuid == id).then(|| (vec![item.uuid], link.name.clone()))
        });
    }
    let name = rows.store.iter::<glib::BoxedAnyObject>().flatten().find_map(|row| {
        let package = row.try_borrow::<PackageRow>().ok()?;
        (package.uuid == item.uuid).then(|| package.name.clone())
    })?;
    let links = stores.get(&item.uuid)?.iter::<glib::BoxedAnyObject>().flatten();
    Some((links.filter_map(|link| link.borrow::<DownloadRow>().uuid.parse().ok()).collect(), name))
}

/// By its name, also if it's a part of one.
fn is_archive(name: &str) -> bool {
    let Some((_, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let extension = extension.to_lowercase();
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let kinds = ["rar", "zip", "7z", "tar", "gz", "bz2", "xz", "tgz", "tbz", "lz"];
    kinds.contains(&extension.as_str())
        || extension.len() == 3 && (is_number(&extension) || extension.strip_prefix(['r', 'z']).is_some_and(is_number))
}

/// The menu of a list, and what to call before it opens.
pub(crate) struct ContextMenu {
    pub menu: gio::Menu,
    pub update: Box<dyn Fn()>,
}

/// `archives` is the submenu about them, only in the downloads. The actions of the menu are
/// added to the view of the list, other than `remove`, which is the name of the one that
/// removes what's selected.
pub(crate) fn build(
    list: ListKind,
    api: &Arc<JdApi>,
    rows: &Rc<ShownRows>,
    finder: &RowFinder,
    details: &Rc<Details>,
    refresh: &Refresh,
    archives: Option<gio::Menu>,
    remove: &'static str,
) -> ContextMenu {
    let chosen: Rc<RefCell<Chosen>> = Rc::default();
    let actions = gio::SimpleActionGroup::new();
    let shortcuts: Rc<RefCell<Vec<(&'static str, Activate)>>> = Rc::default();
    let is_download = list == ListKind::Downloads;

    let add = |name: &'static str, activate: Box<dyn Fn(&Chosen)>| {
        let activate: Activate = activate.into();
        shortcuts.borrow_mut().push((name, activate.clone()));
        let action = gio::SimpleAction::new(name, None);
        let chosen = chosen.clone();
        action.connect_activate(move |_, _| {
            let chosen = chosen.borrow().clone();
            activate(&chosen);
        });
        actions.add_action(&action);
        action
    };
    // One that JDownloader does.
    type Call = fn(&JdApi, &[i64], &[i64]) -> anyhow::Result<()>;
    let ask = |call: Call| -> Box<dyn Fn(&Chosen)> {
        let (api, refresh) = (api.clone(), refresh.clone());
        Box::new(move |chosen| run(&api, &refresh, chosen, call))
    };
    add("properties", {
        let details = details.clone();
        Box::new(move |chosen| details.show(chosen.only))
    });
    add("browse", {
        let view = rows.view.clone();
        Box::new(move |chosen| show_in_files(&view, chosen.path.clone()))
    });
    add("copy", {
        let view = rows.view.clone();
        Box::new(move |chosen| view.clipboard().set_text(&chosen.urls.join("\n")))
    });
    let open = add("open", {
        let view = rows.view.clone();
        Box::new(move |chosen| open_file(&view, &chosen.path))
    });
    add("rename", {
        let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let Some(item) = chosen.only else {
                return;
            };
            let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
            let (heading, accept, name) = (tr!("Rename"), tr!("Rename"), chosen.name.clone());
            dialogs::ask_name(&view, heading.as_ref(), accept.as_ref(), &name, item.is_link, move |name| {
                run(&api, &refresh, &chosen, move |api, _, _| match (is_download, item.is_link) {
                    (true, true) => api.rename_download_link(item.uuid, &name),
                    (true, false) => api.rename_download_package(item.uuid, &name),
                    (false, true) => api.rename_linkgrabber_link(item.uuid, &name),
                    (false, false) => api.rename_linkgrabber_package(item.uuid, &name),
                });
            });
        })
    });
    add("hash", {
        let (view, refresh) = (rows.view.clone(), refresh.clone());
        Box::new(move |chosen| {
            let Some((item, hash)) = chosen.only.zip(chosen.hash.as_ref()) else {
                return;
            };
            let set_hash = set_link_hash(&refresh);
            dialogs::ask_hash(&view, hash, move |hash| set_hash(item.uuid, hash));
        })
    });
    add("comment", {
        let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
            let comment = chosen.comment.clone();
            dialogs::ask_text(&view, tr!("Comment").as_ref(), comment.as_deref(), false, move |comment| {
                run(&api, &refresh, &chosen, move |api, links, packages| {
                    if is_download {
                        api.set_download_comment(links, packages, false, &comment)
                    } else {
                        api.set_linkgrabber_comment(links, packages, false, &comment)
                    }
                });
            });
        })
    });
    add("tags", {
        let (view, refresh) = (rows.view.clone(), refresh.clone());
        Box::new(move |chosen| {
            let (refresh, before) = (refresh.clone(), chosen.tags.clone());
            let links: Vec<String> = chosen.all_links.iter().map(i64::to_string).collect();
            dialogs::ask_text(&view, tr!("Tags").as_ref(), Some(&chosen.tags), false, move |tags| {
                link_tags::set_joined(&links, &before, &tags);
                refresh.now();
            });
        })
    });
    add("download-password", {
        let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
            let password = chosen.download_password.clone();
            dialogs::ask_text(&view, tr!("Download Password").as_ref(), password.as_deref(), true, move |password| {
                run(&api, &refresh, &chosen, move |api, links, packages| {
                    if is_download {
                        api.set_download_password(links, packages, &password)
                    } else {
                        api.set_linkgrabber_password(links, packages, &password)
                    }
                });
            });
        })
    });
    if is_download {
        let (api, rows) = (api.clone(), Rc::downgrade(rows));
        add(
            "chunks",
            Box::new(move |chosen| {
                if let Some((rows, item)) = rows.upgrade().zip(chosen.only) {
                    ask_chunks(&api, &rows, item);
                }
            }),
        );
    }
    add("new-package", {
        let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
            let (heading, accept) = if chosen.packages.len() > 1 {
                (tr!("Merge Packages"), tr!("Merge"))
            } else {
                (tr!("Move to New Package"), tr!("Move"))
            };
            // That of a file would have its extension.
            let name = if chosen.packages.is_empty() { String::new() } else { chosen.name.clone() };
            dialogs::ask_name(&view, heading.as_ref(), accept.as_ref(), &name, false, move |name| {
                let (links, folder) = (chosen.all_links.clone(), chosen.folder.clone());
                run(&api, &refresh, &chosen, move |api, _, _| {
                    if is_download {
                        api.move_downloads_to_new_package(&links, &name, &folder)
                    } else {
                        api.move_linkgrabber_to_new_package(&links, &name, &folder)
                    }
                });
            });
        })
    });
    add("save-to", {
        let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let (view, api, refresh, chosen) = (view.clone(), api.clone(), refresh.clone(), chosen.clone());
            let (parent, folder) = (view.clone(), chosen.folder.clone());
            save_to::choose(&parent, &folder, move |folder| {
                let (links, packages) = (chosen.links, chosen.packages);
                save_to::change(&view, list, &api, &refresh, links, packages, folder, |_| {});
            });
        })
    });
    add("split", {
        let (api, refresh) = (api.clone(), refresh.clone());
        Box::new(move |chosen| {
            let packages = chosen.mixed_packages.clone();
            run(&api, &refresh, chosen, move |api, _, _| {
                if is_download {
                    api.split_download_packages(&packages)
                } else {
                    api.split_linkgrabber_packages(&packages)
                }
            });
        })
    });
    add("create-dlc", {
        let rows = Rc::downgrade(rows);
        Box::new(move |chosen| {
            if let Some(rows) = rows.upgrade() {
                dlc::save(&rows.view, &rows, &chosen.all_links, &chosen.name);
            }
        })
    });
    // For the button in the properties.
    let create_dlc = gio::SimpleAction::new("create-dlc", None);
    create_dlc.connect_activate({
        let (rows, details) = (Rc::downgrade(rows), Rc::downgrade(details));
        move |_, _| {
            let Some((rows, details)) = rows.upgrade().zip(details.upgrade()) else {
                return;
            };
            if let Some((links, name)) = details.shown().and_then(|item| links_of(&rows, item)) {
                dlc::save(&details.widget, &rows, &links, &name);
            }
        }
    });
    let details_actions = gio::SimpleActionGroup::new();
    details_actions.add_action(&create_dlc);
    details.set_actions(&details_actions);
    if is_download {
        add("reset", {
            let (view, api, refresh) = (rows.view.clone(), api.clone(), refresh.clone());
            Box::new(move |chosen| {
                let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
                dialogs::confirm_reset(&view, chosen.all_links.len(), move || {
                    let links = chosen.all_links.clone();
                    run(&api, &refresh, &chosen, move |api, _, _| api.reset_downloads(&links));
                });
            })
        });
        add("check", {
            let (api, refresh) = (api.clone(), refresh.clone());
            Box::new(move |chosen| {
                let links = chosen.all_links.clone();
                run(&api, &refresh, chosen, move |api, _, _| api.check_downloads_availability(&links, &[]));
            })
        });
        add("stop-after", {
            let (api, refresh) = (api.clone(), refresh.clone());
            Box::new(move |chosen| {
                let mark = chosen.last_unfinished.filter(|_| !chosen.has_stop_mark);
                run(&api, &refresh, chosen, move |api, _, _| api.set_stop_mark(mark));
            })
        });
        add("force", ask(|api, links, packages| api.force_downloads(links, packages)));
        add("enable", ask(|api, links, packages| api.set_downloads_enabled(true, links, packages)));
        add("disable", ask(|api, links, packages| api.set_downloads_enabled(false, links, packages)));
    } else {
        add("check", ask(|api, links, packages| api.check_linkgrabber_availability(links, packages)));
        add("enable", ask(|api, links, packages| api.set_linkgrabber_enabled(true, links, packages)));
        add("disable", ask(|api, links, packages| api.set_linkgrabber_enabled(false, links, packages)));
    }
    let priority = gio::SimpleAction::new_stateful("priority", Some(glib::VariantTy::STRING), &"".to_variant());
    priority.connect_activate({
        let (api, refresh, chosen) = (api.clone(), refresh.clone(), chosen.clone());
        move |_, key| {
            let Some(key) = key.and_then(|key| key.get::<String>()) else {
                return;
            };
            run(&api, &refresh, &chosen.borrow(), move |api, links, packages| {
                if is_download {
                    api.set_download_priority(links, packages, &key)
                } else {
                    api.set_linkgrabber_priority(links, packages, &key)
                }
            });
        }
    });
    actions.add_action(&priority);
    if !is_download {
        for (name, purpose) in [("format", Purpose::Change), ("add-format", Purpose::Add)] {
            let (api, refresh, rows) = (api.clone(), refresh.clone(), Rc::downgrade(rows));
            add(
                name,
                Box::new(move |chosen| {
                    if let Some((rows, link)) = rows.upgrade().zip(chosen.with_formats.as_ref()) {
                        choose_format(&api, &refresh, &rows, link, purpose);
                    }
                }),
            );
        }
    }
    let sort_links = gio::SimpleAction::new("sort-links", Some(glib::VariantTy::STRING));
    sort_links.connect_activate({
        let (api, refresh, rows, chosen) = (api.clone(), refresh.clone(), Rc::downgrade(rows), chosen.clone());
        move |_, by| {
            let by = by.and_then(|by| by.get::<String>());
            let by = By::for_links(list).find(|other| Some(other.id()) == by);
            let Some((rows, by)) = rows.upgrade().zip(by) else {
                return;
            };
            let chosen = chosen.borrow();
            let stores = rows.child_stores.borrow();
            let moves: Vec<_> = chosen
                .packages
                .iter()
                .filter_map(|package| Some((*package, moves_to_sort(stores.get(package)?, by))))
                .collect();
            run(&api, &refresh, &chosen, move |api, _, _| {
                for (package, moves) in &moves {
                    for (link, after) in moves {
                        if is_download {
                            api.move_download_links(&[*link], *after, *package)?;
                        } else {
                            api.move_linkgrabber_links(&[*link], *after, *package)?;
                        }
                    }
                }
                Ok(())
            });
        }
    });
    actions.add_action(&sort_links);
    // As those that clean up the whole list, but only in the packages.
    let cleanups: Vec<(Cleanup, gio::SimpleAction)> = Cleanup::every(list)
        .iter()
        .map(|&links| {
            let action = gio::SimpleAction::new(&format!("cleanup-{links:?}").to_lowercase(), None);
            action.connect_activate({
                let (api, rows, chosen) = (api.clone(), Rc::downgrade(rows), chosen.clone());
                move |_, _| {
                    let Some(rows) = rows.upgrade() else {
                        return;
                    };
                    let chosen = chosen.borrow().clone();
                    let removed = cleanup_rows(links, &rows.child_stores, &rows.search, Some(&chosen.packages));
                    let what = Removed::Cleanup(links, chosen.only.map(|_| chosen.name.as_str()));
                    let (selection, position) = (&rows.selection, rows.selection.selection().minimum());
                    remove_links(list, &api, selection, &rows.store, &rows.child_stores, &rows.view, removed, position, what);
                }
            });
            actions.add_action(&action);
            (links, action)
        })
        .collect();
    rows.view.insert_action_group("rows", Some(&actions));

    connect_shortcuts(rows, finder, shortcuts.take());

    let priorities = gio::Menu::new();
    for key in PRIORITIES {
        let item = gio::MenuItem::new(Some(&priority_name(key)), None);
        item.set_action_and_target_value(Some("rows.priority"), Some(&key.to_variant()));
        set_icon(&item, priority_symbol(key));
        priorities.append_item(&item);
    }

    let criteria = gio::Menu::new();
    for by in By::for_links(list) {
        criteria.append(Some(&by.title()), Some(&format!("rows.sort-links::{}", by.id())));
    }

    let menu = gio::Menu::new();
    let update = {
        let (menu, rows) = (menu.clone(), rows.clone());
        move || {
            let now = Chosen::selected(&rows);
            priority.set_state(&now.priority.as_deref().unwrap_or_default().to_variant());

            menu.remove_all();
            let section = |items: &[(bool, &str, &str, &str)]| {
                let section = gio::Menu::new();
                for (_, label, icon, action) in items.iter().filter(|(applies, ..)| *applies) {
                    let item = gio::MenuItem::new(Some(label), Some(action));
                    set_icon(&item, icon);
                    let shortcut = SHORTCUTS.iter().find(|(name, _)| action.strip_prefix("rows.") == Some(*name));
                    let shortcut = shortcut.map(|(_, keys)| *keys).or((*action == remove).then_some("Delete"));
                    if let Some(keys) = shortcut {
                        item.set_attribute_value("accel", Some(&keys.to_variant()));
                    }
                    section.append_item(&item);
                }
                section
            };
            let is_one = now.only.is_some();
            let local = !crate::jd::connection::is_remote();
            let is_file = local && is_download && now.finished && now.only.is_some_and(|item| item.is_link);
            if is_file {
                // It may have been deleted, or be in a slow disk.
                open.set_enabled(false);
                let (path, open) = (now.path.clone(), open.clone());
                crate::gui::spawn::api_call(move || path.is_file(), move |exists| open.set_enabled(exists));
            }
            menu.append_section(
                None,
                &section(&[
                    (is_file, tr!("Open").as_ref(), "adw-external-link-symbolic", "rows.open"),
                    (!is_download, tr!("Add to Downloads and Start").as_ref(), "folder-download-symbolic", "confirm.start-selected"),
                    (!is_download, tr!("Add to Downloads").as_ref(), "list-add-symbolic", "confirm.add-selected"),
                    // The links have nothing in the disk yet.
                    (local && is_download && is_one, tr!("Browse in Files").as_ref(), "folder-open-symbolic", "rows.browse"),
                ]),
            );
            let change = section(&[
                (is_download && now.unfinished, tr!("Download Now").as_ref(), "media-seek-forward-symbolic", "rows.force"),
                (!is_download || now.unfinished, tr!("Check Availability").as_ref(), "view-refresh-symbolic", "rows.check"),
            ]);
            // That of the priority they have.
            let key = now.priority.as_deref().unwrap_or("DEFAULT");
            let submenu = gio::MenuItem::new_submenu(Some(tr!("Priority").as_ref()), &priorities);
            set_icon(&submenu, priority_symbol(key));
            change.append_item(&submenu);
            if now.with_formats.is_some() && capabilities::has_ffmpeg() {
                let formats = section(&[
                    (true, &format!("{}…", tr!("Format")), "video-x-generic-symbolic", "rows.format"),
                    (true, &format!("{}…", tr!("Add Format")), "list-add-symbolic", "rows.add-format"),
                ]);
                for position in 0..formats.n_items() {
                    change.append_item(&gio::MenuItem::from_model(&formats, position));
                }
            }
            if let Some(archives) = archives.as_ref().filter(|_| now.has_archives && capabilities::extracts()) {
                let submenu = gio::MenuItem::new_submenu(Some(tr!("Extraction").as_ref()), archives);
                set_icon(&submenu, "gdl-archive-symbolic");
                change.append_item(&submenu);
            }
            menu.append_section(None, &change);
            let links = now.urls.len();
            let new_package = if now.packages.len() > 1 { tr!("Merge Packages…") } else { tr!("Move to New Package…") };
            let texts = section(&[
                (links > 0, tr!("Copy Link" | "Copy Links" % links).as_ref(), "edit-copy-symbolic", "rows.copy"),
                (is_one, tr!("Rename…").as_ref(), "document-edit-symbolic", "rows.rename"),
                (!now.all_links.is_empty(), tr!("Save To…").as_ref(), "folder-symbolic", "rows.save-to"),
            ]);
            let some_has_several = || {
                let stores = rows.child_stores.borrow();
                now.packages.iter().filter_map(|package| stores.get(package)).any(|links| links.n_items() > 1)
            };
            if now.links.is_empty() && some_has_several() {
                // It wouldn't show if the list has another order.
                sort_links.set_enabled(!rows.sort.is_sorted());
                let submenu = gio::MenuItem::new_submenu(Some(tr!("Sort Links By").as_ref()), &criteria);
                set_icon(&submenu, "view-sort-ascending-symbolic");
                texts.append_item(&submenu);
            }
            // What's used less.
            let more = section(&[
                (
                    is_download && is_one && now.unfinished && !now.has_stop_mark,
                    tr!("Stop After This").as_ref(),
                    "gdl-stop-sign-symbolic",
                    "rows.stop-after",
                ),
                (is_download && now.has_stop_mark, tr!("Remove Stop Mark").as_ref(), "gdl-stop-sign-symbolic", "rows.stop-after"),
                (now.some_disabled, tr!("Enable").as_ref(), "gdl-status-ok-symbolic", "rows.enable"),
                (now.some_enabled, tr!("Disable").as_ref(), "action-unavailable-symbolic", "rows.disable"),
                (true, &format!("{}…", tr!("Comment")), "chat-message-new-symbolic", "rows.comment"),
                (!now.all_links.is_empty(), &format!("{}…", tr!("Tags")), "user-bookmarks-symbolic", "rows.tags"),
                (
                    !now.all_links.is_empty(),
                    &format!("{}…", tr!("Download Password")),
                    "dialog-password-symbolic",
                    "rows.download-password",
                ),
                (
                    is_download && is_one && now.unfinished,
                    &format!("{}…", tr!("Max. Chunks per Download")),
                    "view-grid-symbolic",
                    "rows.chunks",
                ),
                (local && now.hash.is_some(), "Hash…", "auth-fingerprint-symbolic", "rows.hash"),
                (links > 0, tr!("Create DLC…").as_ref(), "document-new-symbolic", "rows.create-dlc"),
                (!now.all_links.is_empty(), new_package.as_ref(), "folder-new-symbolic", "rows.new-package"),
                (!now.mixed_packages.is_empty(), tr!("Split by Hoster").as_ref(), "gdl-layers-symbolic", "rows.split"),
            ]);
            let submenu = gio::MenuItem::new_submenu(Some(tr!("More").as_ref()), &more);
            set_icon(&submenu, "view-more-horizontal-symbolic");
            texts.append_item(&submenu);
            menu.append_section(None, &texts);
            let removal =
                section(&[(is_download && now.resettable, tr!("Reset…").as_ref(), "edit-undo-symbolic", "rows.reset")]);
            if !now.packages.is_empty() && now.links.is_empty() {
                let (some, all) = (gio::Menu::new(), gio::Menu::new());
                for (links, action) in &cleanups {
                    let count = cleanup_rows(*links, &rows.child_stores, &rows.search, Some(&now.packages)).len();
                    action.set_enabled(count > 0);
                    let part = if *links == Cleanup::All { &all } else { &some };
                    let title = format!("{} ({count})", links.title());
                    part.append(Some(&title), Some(&format!("rows.{}", action.name())));
                }
                let cleanup = gio::Menu::new();
                cleanup.append_section(None, &some);
                cleanup.append_section(None, &all);
                let submenu = gio::MenuItem::new_submenu(Some(tr!("Clean Up").as_ref()), &cleanup);
                set_icon(&submenu, "user-trash-full-symbolic");
                removal.append_item(&submenu);
            }
            let delete = section(&[(true, tr!("Delete…").as_ref(), "user-trash-symbolic", remove)]);
            removal.append_item(&gio::MenuItem::from_model(&delete, 0));
            menu.append_section(None, &removal);
            chosen.replace(now);
        }
    };
    ContextMenu { menu, update: Box::new(update) }
}

/// Asks for the chunk limit of a link, or of those of a package.
fn ask_chunks(api: &Arc<JdApi>, rows: &Rc<ShownRows>, item: Item) {
    let Some((links, _)) = links_of(rows, item) else {
        return;
    };
    let read = {
        let (api, links) = (api.clone(), links.clone());
        move || chunk_limits(&api, &links)
    };
    let set = max_chunks_action(api, item.is_link, move |_| links.clone());
    let view = rows.view.clone();
    crate::gui::spawn::api_call(read, move |limits| {
        let Some(((current, _), set)) = limits.zip(set) else {
            return;
        };
        let parent = view.clone();
        dialogs::ask_number(&parent, tr!("Max. Chunks per Download").as_ref(), current, 20, move |chunks| {
            let view = view.clone();
            let on_set = move |set: bool| {
                if !set {
                    toast(&view, tr!("The maximum number of chunks could not be changed").as_ref());
                }
            };
            set(item.uuid, chunks, Box::new(on_set));
        });
    });
}

/// Lets the user choose another format of a link, or one more.
fn choose_format(api: &Arc<JdApi>, refresh: &Refresh, rows: &Rc<ShownRows>, link: &WithFormats, purpose: Purpose) {
    let on_chosen = {
        let (refresh, search) = (refresh.clone(), Rc::downgrade(&rows.search));
        move |added: Option<(i64, i64)>| {
            if let Some(((package, link), search)) = added.zip(search.upgrade()) {
                search.mark_added(package, link);
            }
            refresh.now();
        }
    };
    variant_button::ask_variant(&rows.view, api, &link.name, link.current.clone(), purpose, on_chosen);
}

pub(crate) fn priority_symbol(key: &str) -> &'static str {
    let icon = PRIORITIES.iter().zip(priority_icons()).find(|(priority, _)| **priority == key);
    icon.and_then(|(_, icon)| crate::gui::jd_icon::symbolic_name(icon)).unwrap_or("gdl-prio-default-symbolic")
}

/// It's only seen after [`show_icons`].
pub(crate) fn set_icon(item: &gio::MenuItem, name: &str) {
    item.set_icon(&gio::ThemedIcon::new(name));
}

/// Shows the icons of the items of a menu, and of its submenus, along with their text: GTK
/// only does it with one or the other. The mark of those that are on goes after the text,
/// for the icons to be the only column before it. To call each time that the menu changes.
pub(crate) fn show_icons(menu: &impl IsA<gtk4::Widget>) {
    let children = || std::iter::successors(menu.as_ref().first_child(), |child| child.next_sibling());
    if menu.as_ref().css_name() == "modelbutton" {
        let text = children().find(|child| child.is::<gtk4::Label>() && child.get_visible());
        let icon = children().find(|child| child.is::<gtk4::Image>()).and_downcast::<gtk4::Image>();
        let icon = icon.filter(|icon| icon.storage_type() != gtk4::ImageType::Empty);
        if let Some((icon, text)) = icon.zip(text.as_ref()) {
            icon.set_margin_end(10);
            icon.set_visible(true);
            // The arrow of a submenu goes at the end.
            text.set_hexpand(true);
            text.set_halign(gtk4::Align::Start);
        }
        let is_mark = |widget: &gtk4::Widget| matches!(widget.css_name().as_str(), "check" | "radio");
        let mark = children().filter_map(|child| child.first_child()).find(is_mark);
        if let Some((mark, text)) = mark.zip(text) {
            text.set_hexpand(true);
            text.set_halign(gtk4::Align::Start);
            mark.unparent();
            mark.insert_after(menu.as_ref(), Some(&text));
            mark.add_css_class("at-end");
        }
    }
    for child in children() {
        show_icons(&child);
    }
}

/// Closes `menu` with a click anywhere else in the window. GTK already does it, but not
/// after one of its submenus has been open.
pub(crate) fn close_on_outside_clicks(menu: &gtk4::PopoverMenu) {
    // While it's open, those in the window also come to it. Gestures ignore them, for being
    // out of it.
    let events = gtk4::EventControllerLegacy::new();
    events.set_propagation_phase(gtk4::PropagationPhase::Capture);
    events.connect_event({
        let menu = menu.downgrade();
        move |_, event| {
            let is_press = matches!(event.event_type(), gdk::EventType::ButtonPress | gdk::EventType::TouchBegin);
            let Some(menu) = menu.upgrade().filter(|menu| is_press && menu.is_visible()) else {
                return glib::Propagation::Proceed;
            };
            let window = menu.root().and_then(|root| root.native()).and_then(|window| window.surface());
            if event.surface() != window {
                return glib::Propagation::Proceed;
            }
            menu.popdown();
            glib::Propagation::Stop
        }
    });
    menu.add_controller(events);
}

/// Goes back from the submenus of `menu` with the arrow. GTK closes all of it, as it does when
/// something is chosen in a submenu. To call each time that the menu changes.
pub(crate) fn go_back_from_submenus(menu: &gtk4::PopoverMenu) {
    const CONTROLLER: &str = "go-back";
    let mut widgets = vec![menu.clone().upcast::<gtk4::Widget>()];
    while let Some(widget) = widgets.pop() {
        widgets.extend(std::iter::successors(widget.first_child(), |child| child.next_sibling()));
        let Some(submenu) = widget.downcast_ref::<gtk4::PopoverMenu>().filter(|submenu| *submenu != menu) else {
            continue;
        };
        let controllers = submenu.observe_controllers();
        let mut controllers =
            (0..controllers.n_items()).filter_map(|i| controllers.item(i).and_downcast::<gtk4::EventController>());
        if controllers.any(|controller| controller.name().as_deref() == Some(CONTROLLER)) {
            continue;
        }
        // The keys don't go further than the submenu.
        let keys = gtk4::EventControllerKey::new();
        keys.set_name(Some(CONTROLLER));
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed(|keys, key, _, _| {
            let submenu = keys.widget();
            let menu = submenu.as_ref().and_then(|submenu| submenu.parent()?.ancestor(gtk4::PopoverMenu::static_type()));
            let Some((submenu, menu)) = submenu.zip(menu) else {
                return glib::Propagation::Proceed;
            };
            let is_back = match submenu.direction() {
                gtk4::TextDirection::Rtl => matches!(key, gdk::Key::Right | gdk::Key::KP_Right),
                _ => matches!(key, gdk::Key::Left | gdk::Key::KP_Left),
            };
            if !is_back {
                return glib::Propagation::Proceed;
            }
            submenu.set_visible(false);
            // GTK forgets the submenu and goes to its item.
            menu.child_focus(gtk4::DirectionType::Left);
            glib::Propagation::Stop
        });
        submenu.add_controller(keys);
    }
}

/// Puts the marks back where GTK expects them, to call once the menu closes: it takes them
/// from there when the menu changes.
pub(crate) fn restore_marks(menu: &impl IsA<gtk4::Widget>) {
    let children: Vec<_> =
        std::iter::successors(menu.as_ref().first_child(), |child| child.next_sibling()).collect();
    if menu.as_ref().css_name() == "modelbutton" {
        let mark = children.iter().find(|child| child.has_css_class("at-end"));
        let place = children.iter().find_map(|child| child.downcast_ref::<gtk4::Box>());
        if let Some((mark, place)) = mark.zip(place) {
            mark.remove_css_class("at-end");
            mark.unparent();
            place.append(mark);
            return;
        }
    }
    for child in &children {
        restore_marks(child);
    }
}

/// They are about what's selected or, if there's nothing, the row with the focus.
fn connect_shortcuts(rows: &Rc<ShownRows>, finder: &RowFinder, actions: Vec<(&'static str, Activate)>) {
    let shortcuts = gtk4::ShortcutController::new();
    for (name, activate) in actions {
        let Some((_, keys)) = SHORTCUTS.iter().find(|(action, _)| *action == name) else {
            continue;
        };
        // The view has the controller.
        let (rows, finder) = (Rc::downgrade(rows), finder.clone());
        let action = gtk4::CallbackAction::new(move |_, _| {
            let Some(rows) = rows.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let mut chosen = Chosen::selected(&rows);
            if chosen.all_links.is_empty() {
                let focused = focused_point(&rows.view).and_then(|(x, y)| finder.row_at(x, y));
                chosen = Chosen::read(&rows, focused.as_slice());
            }
            let applies = if name == "copy" { !chosen.urls.is_empty() } else { chosen.only.is_some() };
            if !applies {
                return glib::Propagation::Proceed;
            }
            activate(&chosen);
            glib::Propagation::Stop
        });
        shortcuts.add_shortcut(gtk4::Shortcut::new(gtk4::ShortcutTrigger::parse_string(keys), Some(action)));
    }
    rows.view.add_controller(shortcuts);
    connect_expand_shortcut(rows, finder);
}

/// Expands or collapses the packages of what's selected or, if there's nothing, that of the
/// row with the focus.
fn connect_expand_shortcut(rows: &Rc<ShownRows>, finder: &RowFinder) {
    let (rows_of, finder) = (Rc::downgrade(rows), finder.clone());
    let action = gtk4::CallbackAction::new(move |_, _| {
        let Some(rows) = rows_of.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let focused = focused_point(&rows.view).and_then(|(x, y)| finder.row_at(x, y));
        let mut chosen = selected_rows(&rows);
        if chosen.is_empty() {
            chosen.extend(focused.clone());
        }
        let mut packages: Vec<gtk4::TreeListRow> = Vec::new();
        for row in chosen {
            let package = row.parent().unwrap_or(row);
            if package.is_expandable() && !packages.contains(&package) {
                packages.push(package);
            }
        }
        // All the same way.
        let expand = packages.iter().any(|package| !package.is_expanded());
        for package in &packages {
            package.set_expanded(expand);
        }
        // The link with the focus is no longer there.
        if let Some(package) = focused.and_then(|row| row.parent()).filter(|package| !package.is_expanded()) {
            rows.view.scroll_to(package.position(), None, gtk4::ListScrollFlags::FOCUS, None);
        }
        glib::Propagation::Stop
    });
    let shortcuts = gtk4::ShortcutController::new();
    // Before the rows, where it's another way to select them.
    shortcuts.set_propagation_phase(gtk4::PropagationPhase::Capture);
    shortcuts.add_shortcut(gtk4::Shortcut::new(gtk4::ShortcutTrigger::parse_string("<Control>space"), Some(action)));
    rows.view.add_controller(shortcuts);
}

fn selected_rows(rows: &ShownRows) -> Vec<gtk4::TreeListRow> {
    let selected = rows.selection.selection();
    let row = |i| rows.selection.item(selected.nth(i as u32)).and_downcast();
    (0..selected.size()).filter_map(row).collect()
}

/// The middle of the row with the focus.
pub(crate) fn focused_point(view: &gtk4::ColumnView) -> Option<(f64, f64)> {
    let row = view.root()?.focus().filter(|row| row.is_ancestor(view))?;
    let middle = gtk4::graphene::Point::new(row.width() as f32 / 2.0, row.height() as f32 / 2.0);
    let point = row.compute_point(view, &middle)?;
    Some((point.x().into(), point.y().into()))
}

/// With the app it's usually opened with.
fn open_file(view: &gtk4::ColumnView, path: &std::path::Path) {
    if crate::jd::connection::is_remote() {
        return;
    }
    let window = view.root().and_downcast::<gtk4::Window>();
    let path = path.to_path_buf();
    let launcher = gtk4::FileLauncher::new(Some(&gio::File::for_path(&path)));
    launcher.launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Err(e) = result {
            log::warn!("opening a file: {e}");
        }
    });
}

fn run(
    api: &Arc<JdApi>,
    refresh: &Refresh,
    chosen: &Chosen,
    call: impl FnOnce(&JdApi, &[i64], &[i64]) -> anyhow::Result<()> + Send + 'static,
) {
    let (api, refresh) = (api.clone(), refresh.clone());
    let (links, packages) = (chosen.links.clone(), chosen.packages.clone());
    let work = move || {
        if let Err(e) = call(&api, &links, &packages) {
            log::warn!("from the menu, with links {:?} and packages {:?}: {}", links, packages, e);
        }
    };
    crate::gui::spawn::api_call(work, move |()| refresh.now());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_archives() {
        for name in ["a.rar", "a.part1.RAR", "a.r00", "a.z01", "a.7z.001", "a.tar.gz"] {
            assert!(is_archive(name), "{name}");
        }
        for name in ["a.mkv", "a.srt", "a", "a.2026", "a.raw"] {
            assert!(!is_archive(name), "{name}");
        }
    }
}
