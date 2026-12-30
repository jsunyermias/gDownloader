use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;
use serde_json::Value;

use crate::gui::dialogs;
use crate::gui::downloads_panel::{password_of_archives, set_archives, ListKind};
use crate::jd::{JdApi, LinkgrabberSettings};

/// One archive found in the current selection, enough of
/// `ArchiveStatusStorable` to drive Extract Now/Abort's enabled state.
#[derive(Clone)]
struct ArchiveInfo {
    archive_id: String,
    controller_id: i64,
    controller_status: String,
}

#[derive(Default)]
struct ArchiveMenuState {
    link_ids: Vec<i64>,
    package_ids: Vec<i64>,
    archives: Vec<ArchiveInfo>,
}

impl ArchiveMenuState {
    fn abortable_controller_ids(&self) -> Vec<i64> {
        self.archives
            .iter()
            .filter(|a| {
                a.controller_id >= 0
                    && matches!(a.controller_status.as_str(), "RUNNING" | "QUEUED")
            })
            .map(|a| a.controller_id)
            .collect()
    }

    fn archive_ids(&self) -> Vec<String> {
        self.archives.iter().map(|a| a.archive_id.clone()).collect()
    }
}

/// The "Archive(s)" context-menu submenu shown for downloads-table
/// selections, mirroring JDownloader's `ArchivesSubMenu`
/// (`org.jdownloader.extensions.extraction.contextmenu`): Extract Now,
/// Abort extraction, Validate Archive(s), Auto Extract Enabled, Set
/// Extraction Path, Set Archive Password, and a nested "Cleanup after
/// Extraction" submenu.
///
/// JDownloader determines all of this asynchronously once a selection is
/// made (`ArchiveValidator.validate`, called from a `SelectionInfoCallback`)
/// — [`ArchiveMenu::refresh`] mirrors that: it disables the whole submenu
/// immediately, then re-enables it (and fills in the toggle rows' state)
/// once `extraction/getArchiveInfo` confirms the selection actually
/// contains archives.
pub struct ArchiveMenu {
    /// The submenu for the context menu.
    pub menu: gio::Menu,
    /// Has to be inserted as "archive" in the menu's parent.
    pub actions: gio::SimpleActionGroup,
    state: Rc<RefCell<ArchiveMenuState>>,
}

/// The settings of the archives that are on or off, with their actions' names.
const SETTINGS: [(&str, &str); 3] = [
    ("auto-extract", "autoExtract"),
    ("delete-files", "removeFilesAfterExtraction"),
    ("delete-links", "removeDownloadLinksAfterExtraction"),
];

/// Whether each of the [`SETTINGS`] is on for all the archives. Those without their own
/// value have the general one. Blocking.
fn read_settings(api: &Arc<JdApi>, archive_ids: &[String]) -> anyhow::Result<[bool; 3]> {
    let mut archives = Vec::new();
    for id in archive_ids {
        archives.extend(api.get_archive_settings(&[id])?);
    }
    let mut on = [false; 3];
    for (on, (name, setting)) in on.iter_mut().zip(SETTINGS) {
        let own: Vec<Option<bool>> =
            archives.iter().map(|archive| archive.get(setting).and_then(Value::as_bool)).collect();
        *on = !own.contains(&Some(false)) && (!own.contains(&None) || general_setting(api, name)?);
    }
    Ok(on)
}

/// Whether one of the [`SETTINGS`] is on for the archives without their own value.
fn general_setting(api: &Arc<JdApi>, name: &str) -> anyhow::Result<bool> {
    const INTERFACE: &str = "org.jdownloader.extensions.extraction.ExtractionConfig";
    const STORAGE: &str = "cfg/org.jdownloader.extensions.extraction.ExtractionExtension";
    let get = |key: &str| api.get_config_with_storage(INTERFACE, STORAGE, key);
    Ok(match name {
        "auto-extract" => LinkgrabberSettings::new(api.clone()).get_auto_extraction_enabled()?,
        // To the trash or for good.
        "delete-files" => get("DeleteArchiveFilesAfterExtractionAction")?.as_str().is_some_and(|how| how != "NO_DELETE"),
        _ => get("DeleteArchiveDownloadlinksAfterExtraction")?.as_bool().unwrap_or(false),
    })
}

impl ArchiveMenu {
    /// In the Link Collector there's nothing to extract yet, so it only has how it will be.
    pub fn build(
        list: ListKind,
        api: Arc<JdApi>,
        parent_window: gtk4::Window,
        toast_overlay: adw::ToastOverlay,
    ) -> Self {
        let state: Rc<RefCell<ArchiveMenuState>> = Rc::default();

        let append = |menu: &gio::Menu, label: &str, icon: &str, action: &str| {
            let item = gio::MenuItem::new(Some(label), Some(action));
            crate::gui::context_menu::set_icon(&item, icon);
            menu.append_item(&item);
        };
        let extraction = gio::Menu::new();
        append(&extraction, tr!("Extract Now").as_ref(), "gdl-archive-symbolic", "archive.extract");
        append(&extraction, tr!("Abort extraction").as_ref(), "process-stop-symbolic", "archive.abort");
        append(&extraction, tr!("Validate Archive(s)").as_ref(), "gdl-test-symbolic", "archive.validate");
        let cleanup = gio::Menu::new();
        cleanup.append(Some(tr!("Delete Archive Files").as_ref()), Some("archive.delete-files"));
        cleanup.append(
            Some(tr!("Remove Links from Downloadlist").as_ref()),
            Some("archive.delete-links"),
        );
        let settings = gio::Menu::new();
        append(&settings, tr!("Auto Extract").as_ref(), "gdl-wizard-symbolic", "archive.auto-extract");
        let password = format!("{}…", tr!("Extraction Password"));
        append(&settings, &password, "dialog-password-symbolic", "archive.set-password");
        let submenu = gio::MenuItem::new_submenu(Some(tr!("Cleanup after Extraction").as_ref()), &cleanup);
        crate::gui::context_menu::set_icon(&submenu, "edit-clear-all-symbolic");
        let menu = gio::Menu::new();
        if list == ListKind::Downloads {
            append(&settings, tr!("Set Extraction Path…").as_ref(), "folder-symbolic", "archive.set-path");
            settings.append_item(&submenu);
            menu.append_section(None, &extraction);
        }
        menu.append_section(None, &settings);

        let actions = gio::SimpleActionGroup::new();
        let add_action = |name: &str, activate: Box<dyn Fn()>| {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| activate());
            actions.add_action(&action);
        };

        add_action("extract", {
            let (api, state) = (api.clone(), state.clone());
            Box::new(move || {
                let s = state.borrow();
                let (link_ids, package_ids) = (s.link_ids.clone(), s.package_ids.clone());
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    let _ = api.start_extraction_now(&link_ids, &package_ids);
                });
            })
        });
        add_action("abort", {
            let (api, state) = (api.clone(), state.clone());
            Box::new(move || {
                let controller_ids = state.borrow().abortable_controller_ids();
                let api = api.clone();
                crate::gui::spawn::api_fire(move || {
                    for id in controller_ids {
                        let _ = api.cancel_extraction(id);
                    }
                });
            })
        });
        // JDownloader opens a dedicated `DummyArchiveDialog` here, showing
        // each part's checksum/presence check interactively — not exposed
        // over the RemoteAPI at all. This instead summarizes
        // `getArchiveInfo`'s own per-file `states` as a toast, which is the
        // same completeness information (`COMPLETE`/`INCOMPLETE`/`MISSING`)
        // without needing a from-scratch validation UI.
        add_action("validate", {
            let (api, state) = (api.clone(), state.clone());
            Box::new(move || {
                let s = state.borrow();
                let (link_ids, package_ids) = (s.link_ids.clone(), s.package_ids.clone());
                let api = api.clone();
                let toast_overlay = toast_overlay.clone();
                crate::gui::spawn::api_call(
                    move || api.get_archive_info(&link_ids, &package_ids).unwrap_or_default(),
                    move |archives| {
                        toast_overlay.add_toast(adw::Toast::new(&validation_message(&archives)));
                    },
                );
            })
        });
        add_action("set-path", {
            let (api, state, parent_window) = (api.clone(), state.clone(), parent_window.clone());
            Box::new(move || {
                let archive_ids = state.borrow().archive_ids();
                let (api, parent_window) = (api.clone(), parent_window.clone());
                let file_dialog = gtk4::FileDialog::new();
                file_dialog.set_title(tr!("Set Extraction Path").as_ref());
                glib::MainContext::default().spawn_local(async move {
                    let folder = file_dialog.select_folder_future(Some(&parent_window)).await;
                    let Some(path) = folder.ok().and_then(|folder| folder.path()) else {
                        return;
                    };
                    let path = crate::sandbox::chosen(path).to_string_lossy().to_string();
                    set_all(&api, archive_ids, serde_json::json!({ "extractPath": path }));
                });
            })
        });
        add_action("set-password", {
            let (api, state) = (api.clone(), state.clone());
            Box::new(move || {
                let (api, parent_window) = (api.clone(), parent_window.clone());
                let ids = state.borrow().archive_ids();
                let read = {
                    let (api, ids) = (api.clone(), ids.clone());
                    move || password_of_archives(&api, &ids)
                };
                crate::gui::spawn::api_call(read, move |password| {
                    let password = match password {
                        Ok(password) => password,
                        Err(e) => return log::warn!("reading the password of the archives: {e}"),
                    };
                    let title = tr!("Extraction Password");
                    dialogs::ask_text(&parent_window, title.as_ref(), Some(&password), true, move |password| {
                        let (api, ids) = (api.clone(), ids.clone());
                        crate::gui::spawn::api_fire(move || {
                            if let Err(e) = set_archives(&api, &ids, Some(password.clone()), None) {
                                log::warn!("setting the password of the archives: {e}");
                            }
                            if !password.is_empty() {
                                let _ = api.add_archive_password(&password);
                            }
                        });
                    });
                });
            })
        });
        for (name, setting) in SETTINGS {
            let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            // Only when the user changes it, unlike `set_state`.
            action.connect_change_state({
                let (api, state) = (api.clone(), state.clone());
                move |action, value| {
                    let Some(value) = value else { return };
                    action.set_state(value);
                    let on = value.get::<bool>().unwrap_or(false);
                    set_all(&api, state.borrow().archive_ids(), serde_json::json!({ setting: on }));
                }
            });
            actions.add_action(&action);
        }

        let archive_menu = Self { menu, actions, state };
        archive_menu.set_enabled(false, false);
        archive_menu
    }

    fn set_enabled(&self, any: bool, abortable: bool) {
        set_enabled(&self.actions, any, abortable);
    }

    /// Recomputes whether `link_ids`/`package_ids` contain any archives —
    /// call right before showing the parent context menu. Disables
    /// everything in the submenu until the async `getArchiveInfo`/`getArchiveSettings`
    /// round-trip comes back, mirroring JDownloader's own
    /// `ArchiveValidator` callback timing.
    pub fn refresh(&self, api: &Arc<JdApi>, link_ids: Vec<i64>, package_ids: Vec<i64>) {
        self.set_enabled(false, false);
        *self.state.borrow_mut() = ArchiveMenuState {
            link_ids: link_ids.clone(),
            package_ids: package_ids.clone(),
            archives: Vec::new(),
        };
        if link_ids.is_empty() && package_ids.is_empty() {
            return;
        }

        let api = api.clone();
        let actions = self.actions.clone();
        let state = self.state.clone();

        crate::gui::spawn::api_call(
            {
                let api = api.clone();
                move || api.get_archive_info(&link_ids, &package_ids).unwrap_or_default()
            },
            move |archives_json: Vec<Value>| {
                let archives: Vec<ArchiveInfo> = archives_json
                    .iter()
                    .filter_map(|a| {
                        Some(ArchiveInfo {
                            archive_id: a.get("archiveId")?.as_str()?.to_string(),
                            controller_id: a.get("controllerId").and_then(Value::as_i64).unwrap_or(-1),
                            controller_status: a
                                .get("controllerStatus")
                                .and_then(Value::as_str)
                                .unwrap_or("NA")
                                .to_string(),
                        })
                    })
                    .collect();
                if archives.is_empty() {
                    return;
                }
                let has_abortable = archives.iter().any(|a| {
                    a.controller_id >= 0 && matches!(a.controller_status.as_str(), "RUNNING" | "QUEUED")
                });
                set_enabled(&actions, true, has_abortable);
                let ids: Vec<String> = archives.iter().map(|archive| archive.archive_id.clone()).collect();
                state.borrow_mut().archives = archives;

                let read = ids.clone();
                crate::gui::spawn::api_call(
                    move || read_settings(&api, &read),
                    move |settings| {
                        let settings = match settings {
                            // The menu may have been opened for others since.
                            Ok(settings) if state.borrow().archive_ids() == ids => settings,
                            Ok(_) => return,
                            Err(e) => return log::warn!("reading the settings of the archives: {e}"),
                        };
                        for (on, (name, _)) in settings.into_iter().zip(SETTINGS) {
                            if let Some(action) =
                                actions.lookup_action(name).and_downcast::<gio::SimpleAction>()
                            {
                                action.set_state(&on.to_variant());
                            }
                        }
                    },
                );
            },
        );
    }
}

fn set_enabled(actions: &gio::SimpleActionGroup, any: bool, abortable: bool) {
    for name in actions.list_actions() {
        if let Some(action) = actions.lookup_action(&name).and_downcast::<gio::SimpleAction>() {
            action.set_enabled(if name == "abort" { abortable } else { any });
        }
    }
}

/// Changes a setting of all the archives.
fn set_all(api: &Arc<JdApi>, archive_ids: Vec<String>, settings: Value) {
    let api = api.clone();
    crate::gui::spawn::api_fire(move || {
        for id in archive_ids {
            let _ = api.set_archive_settings(&id, settings.clone());
        }
    });
}

fn validation_message(archives: &[Value]) -> String {
    let (mut complete, mut incomplete, mut missing) = (0i64, 0i64, 0i64);
    let states = archives.iter().filter_map(|archive| archive.get("states")?.as_object());
    for state in states.flat_map(|states| states.values()) {
        match state.as_str() {
            Some("COMPLETE") => complete += 1,
            Some("INCOMPLETE") => incomplete += 1,
            Some("MISSING") => missing += 1,
            _ => {}
        }
    }
    if incomplete == 0 && missing == 0 {
        tr!("Archive validated: {} file(s) present", complete).to_string()
    } else {
        tr!(
            "Archive incomplete: {} present, {} incomplete, {} missing",
            complete,
            incomplete,
            missing
        )
        .to_string()
    }
}
