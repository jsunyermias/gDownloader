use adw::prelude::*;
use gtk4::glib;
use std::cell::OnceCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, AccountList, EditableList};
use crate::gui::spawn::{api_call, api_fire};
use crate::gui::dialogs::web_login_dialog;
use crate::jd::connection::{self, Connection};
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
            crate::gui::ENGINE_READY.wait();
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

fn restart(widget: &gtk4::Button) {
    if let Err(e) = widget.activate_action("win.restart", None) {
        log::warn!("couldn't restart: {e}");
    }
}

/// The account of MyJDownloader, to log out or to start using it.
fn my_jdownloader_group(api: &Arc<JdApi>) -> adw::PreferencesGroup {
    let service = MyJDownloader::new(Arc::clone(api));
    let row = adw::ActionRow::builder().use_markup(false).title(tr!("Not Connected")).build();
    // With the deprecated API it isn't the account that is used to talk to JDownloader. It may be
    // chosen after this is built.
    let is_used = || connection::current() == Connection::MyJDownloader;
    let button = gtk4::Button::new();
    button.set_valign(gtk4::Align::Center);
    button.set_sensitive(false);
    row.add_suffix(&button);
    let group = rows::group(
        "MyJDownloader",
        tr!("With a free account, captchas with an image can be answered here. It also lets you control JDownloader from my.jdownloader.org.").as_ref(),
        &[row.upcast_ref()],
    );

    let change = gtk4::Button::with_label(&tr!("Change connection…"));
    change.connect_clicked(|button| {
        connection::choose_for_next_start(None);
        restart(button);
    });
    group.add(&change);
    let refresh: Rc<dyn Fn()> = Rc::new({
        let service = service.clone();
        let (row, button) = (row.downgrade(), button.downgrade());
        move || {
            let service = service.clone();
            let (row, button) = (row.clone(), button.clone());
            if connection::is_remote() {
                if let Some(row) = row.upgrade() {
                    row.set_title("MyJDownloader Remote");
                    row.set_subtitle(&crate::jd::api::direct::remote::label().unwrap_or_default());
                }
                if let Some(button) = button.upgrade() {
                    button.set_label(&tr!("Log Out"));
                    button.set_sensitive(true);
                }
                return;
            }
            if connection::current() == Connection::Local {
                if let Some(row) = row.upgrade() { row.set_title("MyJDownloader Local"); }
                if let Some(button) = button.upgrade() { button.set_visible(false); }
                return;
            }
            if let Some(button) = button.upgrade() {
                button.set_label(&if is_used() { tr!("Log Out") } else { tr!("Use MyJDownloader…") });
            }
            api_call(
                move || service.status(),
                move |status| {
                    let (Ok(status), Some(row), Some(button)) = (status, row.upgrade(), button.upgrade()) else {
                        return;
                    };
                    button.set_sensitive(true);
                    let Some(status) = status else {
                        row.set_title(tr!("Not Connected").as_ref());
                        row.set_subtitle("");
                        return;
                    };
                    row.set_title(&status.email);
                    row.set_subtitle(status.error.map_or_else(|| tr!("Connected").to_string(), error_text).as_str());
                },
            );
        }
    });
    button.connect_clicked({
        let refresh = refresh.clone();
        move |button| {
            if connection::is_remote() {
                crate::jd::api::direct::remote::clear();
                connection::choose_for_next_start(None);
                restart(button);
                return;
            }
            let is_used = is_used();
            let (title, body, answer) = if is_used {
                let body = tr!("gJDownloader will restart, and will ask how to connect with JDownloader.");
                (tr!("Log out of MyJDownloader?"), body, tr!("Log Out"))
            } else {
                let body = tr!("gJDownloader will restart, and will ask for the account.");
                (tr!("Use MyJDownloader?"), body, tr!("Restart"))
            };
            let dialog = adw::AlertDialog::new(Some(title.as_ref()), Some(body.as_ref()));
            dialog.add_response("cancel", tr!("Cancel").as_ref());
            dialog.add_response("change", answer.as_ref());
            let look = if is_used { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested };
            dialog.set_response_appearance("change", look);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let (service, refresh, group) = (service.clone(), refresh.clone(), button.clone());
            dialog.connect_response(Some("change"), move |_, _| {
                if !is_used {
                    connection::choose_for_next_start(Some(Connection::MyJDownloader));
                    restart(&group);
                    return;
                }
                let (service, refresh, group) = (service.clone(), refresh.clone(), group.clone());
                api_call(
                    move || service.log_out(),
                    move |result| match result {
                        Ok(()) => {
                            connection::choose_for_next_start(None);
                            restart(&group);
                        }
                        Err(e) => {
                            log::warn!("couldn't log out of MyJDownloader: {e}");
                            refresh();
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
