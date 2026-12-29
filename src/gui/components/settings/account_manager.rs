use adw::prelude::*;
use gtk4::glib;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::components::{rows, AccountList};
use crate::gui::spawn::{api_call, api_fire};
use crate::gui::dialogs::log_in_dialog;
use crate::jd::{GeneralSettings, JdAccounts, JdApi, MyJDownloader, MyJdError, INTERNAL_JD_PORT};

pub struct AccountManagerPage;

impl AccountManagerPage {
    pub fn build() -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
        let general = GeneralSettings::new(Arc::clone(&api));
        let accounts = JdAccounts::new(Arc::clone(&api));

        let use_accounts = rows::switch_row(tr!("Use Account(s) to download").as_ref());
        let use_group = rows::group(
            "",
            tr!("Enter and manage all your Premium/Gold/Platinum accounts.").as_ref(),
            &[use_accounts.upcast_ref()],
        );
        let list = AccountList::build(&accounts);
        let page = rows::page(&[&use_group, &list, &my_jdownloader_group(&api)]);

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
                    button.set_sensitive(true);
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
                log_in_dialog(button, &service, move || refresh());
                return;
            }
            let dialog = adw::AlertDialog::new(
                Some(tr!("Log out of MyJDownloader?").as_ref()),
                Some(tr!("Captchas won't be asked any more: the downloads that need one will be skipped.").as_ref()),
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
                        }
                        refresh();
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
