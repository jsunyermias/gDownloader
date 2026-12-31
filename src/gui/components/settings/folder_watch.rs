use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use anyhow::Result;
use gtk4::glib;
use serde_json::json;

use super::config_rows::{load_when_shown, ConfigRows, Store};
use crate::gui::components::rows;
use crate::gui::spawn::api_fire;
use crate::jd::JdApi;

const STORE: Store = Store(
    "org.jdownloader.extensions.folderwatchV2.FolderWatchConfig",
    "cfg/org.jdownloader.extensions.folderwatchV2.FolderWatchExtension",
);
const FOLDERS: &str = "Folders";
const INTERVAL: &str = "CheckInterval";

/// The folders whose files with links JDownloader adds.
struct Folders {
    api: Arc<JdApi>,
    /// Where those that aren't absolute are.
    home: PathBuf,
    group: adw::PreferencesGroup,
    add_row: adw::ButtonRow,
    folders: RefCell<Vec<String>>,
    rows: RefCell<Vec<adw::ActionRow>>,
}

impl Folders {
    fn load(self: &Rc<Self>, folders: Vec<String>) {
        self.folders.replace(folders);
        for row in self.rows.take() {
            self.group.remove(&row);
        }
        // After the rows.
        self.group.remove(&self.add_row);
        let rows: Vec<_> = self.folders.borrow().iter().map(|folder| self.build_row(folder)).collect();
        for row in &rows {
            self.group.add(row);
        }
        self.group.add(&self.add_row);
        self.rows.replace(rows);
    }

    fn change(self: &Rc<Self>, folders: Vec<String>) {
        let (api, value) = (self.api.clone(), json!(folders));
        api_fire(move || match api.set_config_with_storage(STORE.0, STORE.1, FOLDERS, &value) {
            Ok(true) => {}
            result => log::warn!("the watched folders couldn't be changed: {result:?}"),
        });
        self.load(folders);
    }

    fn build_row(self: &Rc<Self>, folder: &str) -> adw::ActionRow {
        let path = if crate::jd::connection::is_remote() { PathBuf::from(folder) } else { self.home.join(folder) };
        let row = adw::ActionRow::builder().use_markup(false).title(path.to_string_lossy()).build();
        let open = rows::icon_button("folder-open-symbolic", tr!("Browse in Files").as_ref());
        open.connect_clicked(move |button| crate::gui::package_info::show_in_files(button, path.clone()));
        let remove = rows::icon_button("user-trash-symbolic", tr!("Remove").as_ref());
        remove.connect_clicked({
            let (list, folder) = (Rc::downgrade(self), folder.to_string());
            move |_| {
                if let Some(list) = list.upgrade() {
                    let mut folders = list.folders.borrow().clone();
                    folders.retain(|other| *other != folder);
                    list.change(folders);
                }
            }
        });
        if !crate::jd::connection::is_remote() { row.add_suffix(&open); }
        row.add_suffix(&remove);
        row
    }

    fn ask(self: &Rc<Self>) {
        let dialog = gtk4::FileDialog::new();
        dialog.set_title(tr!("Select Folder").as_ref());
        let (list, window) = (self.clone(), self.group.root().and_downcast::<gtk4::Window>());
        glib::MainContext::default().spawn_local(async move {
            let Ok(folder) = dialog.select_folder_future(window.as_ref()).await else {
                return;
            };
            let Some(path) = folder.path().map(|path| crate::sandbox::chosen(path).to_string_lossy().to_string()) else {
                return;
            };
            let mut folders = list.folders.borrow().clone();
            if !folders.contains(&path) {
                folders.push(path);
                list.change(folders);
            }
        });
    }
}

pub fn folder_watch_page(api: &Arc<JdApi>, home: Option<&Path>) -> adw::PreferencesPage {
    let add_row =
        adw::ButtonRow::builder().title(tr!("Add").to_string()).start_icon_name("list-add-symbolic").build();
    add_row.set_sensitive(!crate::jd::connection::is_remote());
    let group = rows::group(
        tr!("Folders").as_ref(),
        tr!("The links of the DLC and .crawljob files that are put in them are added.").as_ref(),
        &[add_row.upcast_ref()],
    );
    let folders = Rc::new(Folders {
        api: Arc::clone(api),
        home: home.map(Path::to_path_buf).unwrap_or_default(),
        group: group.clone(),
        add_row: add_row.clone(),
        folders: RefCell::default(),
        rows: RefCell::default(),
    });
    // They keep the list for as long as the widgets.
    add_row.connect_activated({
        let folders = folders.clone();
        move |_| folders.ask()
    });
    let load = {
        let api = Arc::clone(api);
        move || -> Result<Vec<String>> {
            api.require_config(STORE.0, STORE.1, INTERVAL)?;
            let folders = api.get_config_with_storage(STORE.0, STORE.1, FOLDERS)?;
            Ok(serde_json::from_value::<Option<Vec<String>>>(folders)?.unwrap_or_default())
        }
    };
    load_when_shown(&group, load, move |list| folders.load(list));

    let config = ConfigRows::new(api);
    let interval = config.number(tr!("Seconds between checks").as_ref(), STORE, INTERVAL, (1.0, 3600.0), 1000);
    let page = rows::page(&[&group, &rows::group("", "", &[interval.upcast_ref()])]);
    config.keep_updated(&page);
    page
}
