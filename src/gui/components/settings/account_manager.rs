use adw::prelude::*;
use std::cell::{Cell, OnceCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, AccountList, EditableList};
use crate::gui::spawn::{api_call, api_read, api_save};
use crate::gui::dialogs::web_login_dialog;
use crate::jd::{GeneralSettings, JdAccounts, JdApi, WebLogin};

pub struct AccountManagerPage;

impl AccountManagerPage {
    pub fn build() -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new());
        let general = GeneralSettings::new(Arc::clone(&api));
        let accounts = JdAccounts::new(Arc::clone(&api));

        let use_accounts = rows::switch_row(tr!("Use Account(s) to download").as_ref());
        let use_group = rows::group(
            "",
            tr!("Enter and manage all your Premium/Gold/Platinum accounts.").as_ref(),
            &[use_accounts.upcast_ref()],
        );
        let list = AccountList::build(&accounts);
        let logins = web_logins(&accounts);
        let page = rows::page(&[&use_group, &list, &logins.group]);
        load_when_shown(&page, move || accounts.web_logins(), move |list| logins.load(list));

        // What's in the row isn't the user's doing until it's read.
        let loading = Rc::new(Cell::new(true));
        use_accounts.connect_active_notify({
            let (general, loading) = (general.clone(), loading.clone());
            move |row| {
                if !loading.get() {
                    let (general, active) = (general.clone(), row.is_active());
                    api_save("premium accounts", move || general.set_use_available_accounts(active));
                }
            }
        });
        let load = move || {
            let (general, use_accounts, loading) = (general.clone(), use_accounts.clone(), loading.clone());
            api_read(
                move || {
                    let start = std::time::Instant::now();
                    while !general.is_ready() {
                        if start.elapsed() >= Duration::from_secs(60) {
                            return None;
                        }
                        thread::sleep(Duration::from_millis(500));
                    }
                    general.get_use_available_accounts().ok()
                },
                move |value| {
                    if let Some(value) = value {
                        loading.set(true);
                        use_accounts.set_active(value);
                        loading.set(false);
                    }
                },
            );
        };
        load();
        crate::gui::devices::on_change(load);

        page
    }
}

/// How to log in to the sites that ask for it by themselves.
fn web_logins(accounts: &JdAccounts) -> Rc<EditableList<WebLogin>> {
    // To load them again once saved, as JDownloader gives the new ones an id.
    let saved: Rc<OnceCell<Weak<EditableList<WebLogin>>>> = Rc::default();
    let logins = EditableList::new(
        tr!("Web Logins").as_ref(),
        ListActions {
            describe: |login: &WebLogin| (login.host.clone(), format!("{} · {}", login.kind, login.username)),
            is_enabled: |login| login.enabled,
            set_enabled: |login, enabled| login.enabled = enabled,
            create: WebLogin::new,
            edit: web_login_dialog,
            // JDownloader has them in no order.
            duplicate: None,
            save: Box::new({
                let (accounts, saved) = (accounts.clone(), saved.clone());
                move |logins| {
                    let (accounts, logins, saved) = (accounts.clone(), logins.to_vec(), saved.clone());
                    api_call(
                        move || {
                            if let Err(e) = accounts.set_web_logins(&logins) {
                                log::warn!("the web logins couldn't be changed: {e:#}");
                            }
                            accounts.web_logins()
                        },
                        move |logins| {
                            if let (Ok(logins), Some(list)) = (logins, saved.get().and_then(Weak::upgrade)) {
                                list.load(logins);
                            }
                        },
                    );
                }
            }),
        },
    );
    let _ = saved.set(Rc::downgrade(&logins));
    let about = tr!("For the sites that ask for a user name and a password in the browser, and for FTP servers.");
    logins.group.set_description(Some(about.as_ref()));
    logins
}
