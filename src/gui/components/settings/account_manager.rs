use adw::prelude::*;
use gtk4::glib;
use std::cell::{Cell, OnceCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, AccountList, EditableList};
use crate::gui::spawn::{api_call, api_fire};
use crate::gui::dialogs::web_login_dialog;
use crate::jd::{GeneralSettings, JdAccounts, JdApi, MyJDownloader, MyJdError, WebLogin};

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
        let page = rows::page(&[&use_group, &list, &logins.group, &my_jdownloader_group(&api)]);
        load_when_shown(&page, move || accounts.web_logins(), move |list| logins.load(list));

        let (tx, rx) = async_channel::bounded::<bool>(1);
        let general_for_load = general.clone();
        thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(60) {
                if general_for_load.is_ready() {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
            if !general_for_load.is_ready() {
                return;
            }
            if let Ok(value) = general_for_load.get_use_available_accounts() {
                let _ = tx.try_send(value);
            }
        });

        glib::MainContext::default().spawn_local(async move {
            if let Ok(value) = rx.recv().await {
                use_accounts.set_active(value);
            }
            use_accounts.connect_active_notify(move |row| {
                let (general, active) = (general.clone(), row.is_active());
                api_fire(move || {
                    let _ = general.set_use_available_accounts(active);
                });
            });
        });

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

/// How often it's checked whether it's connected, while it's shown.
const STATUS_INTERVAL: Duration = Duration::from_secs(5);

/// The account of MyJDownloader, to log in or out.
fn my_jdownloader_group(api: &Arc<JdApi>) -> adw::PreferencesGroup {
    let service = MyJDownloader::new(Arc::clone(api));
    let row = adw::ActionRow::builder().use_markup(false).title(tr!("Not Connected")).build();
    let button = gtk4::Button::with_label(tr!("Log In…").as_ref());
    button.set_valign(gtk4::Align::Center);
    button.set_sensitive(false);
    row.add_suffix(&button);
    let group = rows::group(
        "MyJDownloader",
        tr!("With a free account, captchas with an image can be answered here. It also lets you control JDownloader from my.jdownloader.org.").as_ref(),
        &[row.upcast_ref()],
    );

    let is_logged_in = Rc::new(Cell::new(false));
    let refresh: Rc<dyn Fn()> = Rc::new({
        let (service, is_logged_in) = (service.clone(), is_logged_in.clone());
        let (row, button) = (row.downgrade(), button.downgrade());
        move || {
            let service = service.clone();
            let (is_logged_in, row, button) = (is_logged_in.clone(), row.clone(), button.clone());
            api_call(
                move || service.status(),
                move |status| {
                    let (Ok(status), Some(row), Some(button)) = (status, row.upgrade(), button.upgrade()) else {
                        return;
                    };
                    button.set_sensitive(status.is_some());
                    is_logged_in.set(status.is_some());
                    let Some(status) = status else {
                        row.set_title(tr!("Not Connected").as_ref());
                        row.set_subtitle("");
                        button.set_label(tr!("Log In…").as_ref());
                        return;
                    };
                    row.set_title(&status.email);
                    row.set_subtitle(status.error.map_or_else(|| tr!("Connected").to_string(), error_text).as_str());
                    button.set_label(tr!("Log Out").as_ref());
                },
            );
        }
    });
    button.connect_clicked({
        let refresh = refresh.clone();
        move |button| {
            let (service, refresh) = (service.clone(), refresh.clone());
            if !is_logged_in.get() {
                return;
            }
            let dialog = adw::AlertDialog::new(
                Some(tr!("Log out of MyJDownloader?").as_ref()),
                Some(tr!("This will close gJDownloader. Log in again to continue.").as_ref()),
            );
            dialog.add_response("cancel", tr!("Cancel").as_ref());
            dialog.add_response("log-out", tr!("Log Out").as_ref());
            dialog.set_response_appearance("log-out", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("log-out"), move |_, _| {
                let (service, refresh) = (service.clone(), refresh.clone());
                api_call(
                    move || service.log_out(),
                    move |result| {
                        if let Err(e) = result {
                            log::warn!("couldn't log out of MyJDownloader: {e}");
                            refresh();
                        } else if let Some(app) = gtk4::gio::Application::default() {
                            crate::jd::api::direct::clear();
                            app.quit();
                        }
                    },
                );
            });
            dialog.present(Some(button));
        }
    });
    group.connect_map({
        let refresh = refresh.clone();
        move |_| refresh()
    });
    glib::timeout_add_local(STATUS_INTERVAL, {
        let group = group.downgrade();
        move || {
            let Some(group) = group.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if group.is_mapped() {
                refresh();
            }
            glib::ControlFlow::Continue
        }
    });
    group
}

pub fn error_text(error: MyJdError) -> String {
    match error {
        MyJdError::BadLogins => tr!("The e-mail or the password is wrong"),
        MyJdError::Unconfirmed => tr!("The account isn't confirmed yet: follow the link in the e-mail you were sent"),
        MyJdError::Outdated => tr!("JDownloader has to be updated to connect"),
        MyJdError::Offline => tr!("Can't connect now. JDownloader will keep trying"),
    }
    .to_string()
}
