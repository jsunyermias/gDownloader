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
use crate::gui::spawn::{api_call, api_read, api_save};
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
    // With the others it isn't the account that is used to talk to JDownloader. It may be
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

    let setup = adw::ActionRow::builder()
        .title(tr!("MyJDownloader in Firefox"))
        .subtitle(tr!("Sign in to the extension once per account. Firefox keeps this profile for future captchas."))
        .activatable(true)
        .build();
    setup.add_suffix(&gtk4::Image::from_icon_name("adw-external-link-symbolic"));
    setup.connect_activated(crate::gui::captchas::configure_extension);
    group.add(&setup);
    group.connect_map(move |_| {
        setup.set_visible(connection::is_remote() && crate::jd::web_captcha::firefox::is_supported());
    });

    let refresh: Rc<dyn Fn()> = Rc::new({
        let service = service.clone();
        let (row, button) = (row.downgrade(), button.downgrade());
        move || {
            let service = service.clone();
            let (row, button) = (row.clone(), button.clone());
            if let Some(button) = button.upgrade() {
                button.set_label(&if is_used() { tr!("Log Out") } else { tr!("Change Connection…") });
            }
            if connection::is_remote() {
                if let Some((row, button)) = row.upgrade().zip(button.upgrade()) {
                    row.set_title(&tr!("MyJDownloader Remote"));
                    row.set_subtitle(&crate::jd::api::direct::remote::device_name().unwrap_or_default());
                    button.set_sensitive(true);
                }
                return;
            }
            // JDownloader has an account too, but only for this.
            if connection::current() == Connection::Local {
                if let Some((row, button)) = row.upgrade().zip(button.upgrade()) {
                    row.set_title(&tr!("Local Connection"));
                    row.set_subtitle(&tr!("Without an account"));
                    button.set_sensitive(true);
                }
                return;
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
        move |button| {
            let is_used = is_used();
            let (title, answer) = if is_used {
                (tr!("Log out of MyJDownloader?"), tr!("Log Out"))
            } else {
                (tr!("Change the Connection?"), tr!("Restart"))
            };
            let body = tr!("gJDownloader will restart, and will ask how to connect with JDownloader.");
            let dialog = crate::gui::dialogs::alert(Some(title.as_ref()), Some(body.as_ref()));
            dialog.add_response("cancel", tr!("Cancel").as_ref());
            dialog.add_response("change", answer.as_ref());
            let look = if is_used { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested };
            dialog.set_response_appearance("change", look);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let button = button.clone();
            dialog.connect_response(Some("change"), {
                let button = button.clone();
                move |_, _| {
                    let saved = if is_used {
                        connection::log_out_for_next_start()
                    } else {
                        connection::choose_for_next_start(None)
                    };
                    match saved {
                        Ok(()) => restart(&button),
                        Err(e) => {
                            let dialog = crate::gui::dialogs::alert(
                                Some(tr!("The login could not be changed").as_ref()),
                                Some(&format!("{e:#}")),
                            );
                            dialog.add_response("close", tr!("Close").as_ref());
                            dialog.present(Some(&button));
                        }
                    }
                }
            });
            dialog.present(Some(&button));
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
