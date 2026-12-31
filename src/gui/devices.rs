//! Changes which JDownloader is controlled, when there are several in the account of MyJDownloader.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::{gio, glib};

use crate::gui::busy;
use crate::gui::components::rows;
use crate::gui::dialogs::WaitDialog;
use crate::gui::spawn::{api_call, wait_for_pending};
use crate::jd::api::direct::remote;
use crate::jd::connection;

/// How often it looks for those that have been started or closed.
const INTERVAL: Duration = Duration::from_secs(60);
const ACTION: &str = "switch-device";

thread_local! {
    static ON_CHANGE: RefCell<Vec<Rc<dyn Fn()>>> = RefCell::default();
}

/// Calls `load` each time that another JDownloader is controlled, for what is only read once.
pub fn on_change(load: impl Fn() + 'static) {
    ON_CHANGE.with_borrow_mut(|all| all.push(Rc::new(load)));
}

/// To call when there's another one.
pub fn changed() {
    let all = ON_CHANGE.with_borrow(Vec::clone);
    for load in all {
        load();
    }
}

struct Inner {
    window: glib::WeakRef<adw::ApplicationWindow>,
    /// The part of the main menu about JDownloader, where the submenu is while there are others.
    section: gio::Menu,
    submenu: gio::Menu,
    action: gio::SimpleAction,
    row: adw::ComboRow,
    known: RefCell<Option<Arc<remote::Devices>>>,
    popover: RefCell<Option<gtk4::Popover>>,
    /// What is in the row isn't the user's doing meanwhile.
    showing: Cell<bool>,
    asking: Cell<bool>,
    switching: Cell<bool>,
    on_switched: RefCell<Option<Rc<dyn Fn()>>>,
}

/// Offers them in the main menu and in the settings.
#[derive(Clone)]
pub struct Switcher(Rc<Inner>);

impl Switcher {
    pub fn new(window: &adw::ApplicationWindow) -> Self {
        let action = gio::SimpleAction::new_stateful(ACTION, Some(glib::VariantTy::STRING), &"".to_variant());
        window.add_action(&action);
        let row = rows::combo_row(tr!("Device").as_ref(), &[]);
        row.set_visible(false);
        let this = Self(Rc::new(Inner {
            window: window.downgrade(),
            section: gio::Menu::new(),
            submenu: gio::Menu::new(),
            action: action.clone(),
            row: row.clone(),
            known: RefCell::default(),
            popover: RefCell::default(),
            showing: Cell::default(),
            asking: Cell::default(),
            switching: Cell::default(),
            on_switched: RefCell::default(),
        }));
        action.connect_activate({
            let this = this.clone();
            move |_, id| {
                if let Some(id) = id.and_then(|id| id.str()) {
                    this.switch_to(id);
                }
            }
        });
        row.connect_selected_notify({
            let this = this.clone();
            move |row| {
                let id = this.ids().get(row.selected() as usize).cloned();
                if let Some(id) = id.filter(|_| !this.0.showing.get()) {
                    this.switch_to(&id);
                }
            }
        });
        glib::timeout_add_local(INTERVAL, {
            let this = this.clone();
            move || {
                this.refresh();
                glib::ControlFlow::Continue
            }
        });
        this
    }

    /// The part of the main menu about JDownloader, to add the rest to it.
    pub fn section(&self) -> &gio::Menu {
        &self.0.section
    }

    /// The row for the settings.
    pub fn row(&self) -> &adw::ComboRow {
        &self.0.row
    }

    /// The main menu, whose items don't change while it's open.
    pub fn set_popover(&self, popover: &gtk4::Popover) {
        let this = self.clone();
        popover.connect_closed(move |_| {
            let this = this.clone();
            // Once it's done closing.
            glib::idle_add_local_once(move || this.show());
        });
        self.0.popover.replace(Some(popover.clone()));
    }

    /// Calls `then` once there's another one.
    pub fn connect_switched(&self, then: impl Fn() + 'static) {
        self.0.on_switched.replace(Some(Rc::new(then)));
    }

    fn ids(&self) -> Vec<String> {
        self.0.known.borrow().as_ref().map(|known| known.ids()).unwrap_or_default()
    }

    /// Looks for those that are online.
    pub fn refresh(&self) {
        if !connection::is_remote() || remote::device_id().is_none() || self.0.asking.replace(true) {
            return;
        }
        let this = self.clone();
        api_call(remote::others, move |found| {
            this.0.asking.set(false);
            match found {
                Ok(found) => {
                    this.0.known.replace(Some(Arc::new(found)));
                    this.show();
                }
                Err(e) => log::debug!("the devices of the account: {e:#}"),
            }
        });
    }

    fn show(&self) {
        let inner = &self.0;
        let current = remote::device_id();
        let known = inner.known.borrow().clone();
        let (ids, names) = known.map(|known| (known.ids(), known.names())).unwrap_or_default();
        // The current one may have been closed.
        let are_others = current.is_some() && ids.iter().any(|id| Some(id) != current.as_ref());

        inner.showing.set(true);
        let names_now: Vec<&str> = names.iter().map(String::as_str).collect();
        let is_same = inner.row.model().and_downcast::<gtk4::StringList>().is_some_and(|model| {
            model.n_items() as usize == names.len() && (0..).zip(&names).all(|(n, name)| model.string(n).as_deref() == Some(name))
        });
        if !is_same {
            inner.row.set_model(Some(&gtk4::StringList::new(&names_now)));
        }
        let selected = ids.iter().position(|id| Some(id) == current.as_ref());
        inner.row.set_selected(selected.map_or(gtk4::INVALID_LIST_POSITION, |n| n as u32));
        inner.row.set_visible(are_others);
        inner.showing.set(false);

        inner.action.set_state(&current.unwrap_or_default().to_variant());
        if inner.popover.borrow().as_ref().is_some_and(|popover| popover.is_visible()) {
            return;
        }
        inner.submenu.remove_all();
        for (id, name) in ids.iter().zip(&names) {
            // Otherwise it would be the mark of its key.
            let item = gio::MenuItem::new(Some(&name.replace('_', "__")), None);
            item.set_action_and_target_value(Some(&format!("win.{ACTION}")), Some(&id.to_variant()));
            inner.submenu.append_item(&item);
        }
        let is_shown = inner.section.n_items() > 0 && inner.section.item_link(0, "submenu").is_some();
        if is_shown && !are_others {
            inner.section.remove(0);
        } else if are_others && !is_shown {
            inner.section.insert_submenu(0, Some(tr!("Switch to").as_ref()), &inner.submenu);
        }
    }

    fn switch_to(&self, id: &str) {
        let Some(window) = self.0.window.upgrade() else { return };
        let Some(known) = self.0.known.borrow().clone() else { return };
        let Some(index) = known.ids().iter().position(|each| each == id) else { return };
        if remote::device_id().as_deref() == Some(id) || self.0.switching.replace(true) {
            return;
        }
        let name = known.names().swap_remove(index);
        let wait = WaitDialog::show_spinner(&window);
        let this = self.clone();
        api_call(
            move || {
                let remote = known.connect(index)?;
                // What has just been changed is for the other one.
                let is_saved = wait_for_pending(Duration::from_secs(10));
                if is_saved {
                    remote.activate();
                }
                anyhow::Ok(is_saved)
            },
            move |result| {
                match result {
                    Ok(true) => {
                        let then = this.0.on_switched.borrow().clone();
                        if let Some(then) = then {
                            then();
                        }
                        changed();
                        // Not until what it has is seen.
                        let this = this.clone();
                        busy::until_updated(move || this.0.switching.set(false));
                        wait.close();
                    }
                    not_switched => {
                        this.0.switching.set(false);
                        wait.close();
                        let text = match not_switched {
                            Err(e) => {
                                log::warn!("the device couldn't be reached: {e:#}");
                                tr!("Could not reach this device. Choose another device or try again.")
                            }
                            Ok(_) => tr!("The latest changes are still being saved. Try again in a moment."),
                        };
                        let dialog = adw::AlertDialog::new(Some(&name), Some(text.as_ref()));
                        dialog.add_response("close", tr!("Close").as_ref());
                        dialog.present(Some(&window));
                        this.refresh();
                    }
                }
                this.show();
            },
        );
    }
}
