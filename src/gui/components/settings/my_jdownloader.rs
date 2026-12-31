//! How this program works with JDownloader, and all about MyJDownloader.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::glib;

use crate::gui::components::rows;
use crate::gui::dialogs::{alert, open_my_jdownloader};
use crate::gui::spawn::api_call;
use crate::gui::welcome::{connection_name, connection_options, deprecated_warning};
use crate::jd::connection::{self, Connection};
use crate::jd::{JdApi, MyJDownloader, MyJdError};

/// How often it's checked whether it's connected, while it's shown.
const STATUS_INTERVAL: Duration = Duration::from_secs(5);

/// `device` chooses which JDownloader is controlled, when there are several in the account.
pub fn my_jdownloader_page(device: &adw::ComboRow) -> adw::PreferencesPage {
    rows::page(&[&modes(), &account(device)])
}

/// Changes how to talk to JDownloader, once it's confirmed, as both have to start again.
fn modes() -> adw::PreferencesGroup {
    let options = connection_options();
    let rows: Vec<&gtk4::Widget> = options.iter().map(|(_, row, _)| row.upcast_ref()).collect();
    let group = rows::group(
        tr!("Operation Mode").as_ref(),
        tr!("How gJDownloader talks to JDownloader.").as_ref(),
        &rows,
    );
    // What is marked isn't the user's doing meanwhile.
    let is_showing = Rc::new(Cell::new(false));
    let show: Rc<dyn Fn()> = Rc::new({
        let marks = options.each_ref().map(|(connection, _, mark)| (*connection, mark.downgrade()));
        let is_showing = is_showing.clone();
        move || {
            is_showing.set(true);
            for (connection, mark) in &marks {
                if let Some(mark) = mark.upgrade().filter(|_| *connection == connection::current()) {
                    mark.set_active(true);
                }
            }
            is_showing.set(false);
        }
    });
    for (connection, _, mark) in options {
        let (show, is_showing) = (show.clone(), is_showing.clone());
        mark.connect_toggled(move |mark| {
            if mark.is_active() && !is_showing.get() && connection != connection::current() {
                confirm_mode(mark, connection, show.clone());
            }
        });
    }
    // It may be chosen after this is built.
    group.connect_map(move |_| show());
    group
}

/// Calls `undo` if it isn't changed in the end.
fn confirm_mode(mark: &gtk4::CheckButton, connection: Connection, undo: Rc<dyn Fn()>) {
    let restarts = tr!("gJDownloader will restart to use “{}”.", connection_name(connection)).to_string();
    let body = match connection {
        Connection::DeprecatedApi => format!("{restarts}\n\n{}", deprecated_warning()),
        Connection::Remote => {
            format!("{restarts}\n\n{}", tr!("The downloads of this computer will wait until you choose another mode."))
        }
        Connection::Local | Connection::MyJDownloader => restarts,
    };
    let is_risky = connection == Connection::DeprecatedApi;
    ask_and_restart(
        mark,
        (tr!("Change the Operation Mode?").as_ref(), &body, tr!("Restart").as_ref()),
        is_risky,
        move || connection::choose_for_next_start(Some(connection)),
        undo,
    );
}

/// `texts` are the title, the body and the answer that does it. `save` leaves it for the next start.
fn ask_and_restart(
    widget: &impl IsA<gtk4::Widget>,
    (title, body, answer): (&str, &str, &str),
    is_destructive: bool,
    save: impl Fn() -> anyhow::Result<()> + 'static,
    undo: Rc<dyn Fn()>,
) {
    let dialog = alert(Some(title), Some(body));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("change", answer);
    let look = if is_destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested };
    dialog.set_response_appearance("change", look);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let widget: gtk4::Widget = widget.clone().upcast();
    dialog.connect_response(None, {
        let widget = widget.clone();
        move |_, response| {
            if response != "change" {
                undo();
                return;
            }
            if let Err(e) = save() {
                undo();
                let dialog = alert(Some(tr!("The login could not be changed").as_ref()), Some(&format!("{e:#}")));
                dialog.add_response("close", tr!("Close").as_ref());
                dialog.present(Some(&widget));
            } else if let Err(e) = widget.activate_action("win.restart", None) {
                log::warn!("couldn't restart: {e}");
            }
        }
    });
    dialog.present(Some(&widget));
}

/// The account of MyJDownloader, and what can be done with it.
fn account(device: &adw::ComboRow) -> adw::PreferencesGroup {
    let service = MyJDownloader::new(Arc::new(JdApi::new()));
    let row = adw::ActionRow::builder().use_markup(false).title(tr!("Not Connected")).build();
    let log_out = gtk4::Button::builder().label(tr!("Log Out").to_string()).valign(gtk4::Align::Center).build();
    row.add_suffix(&log_out);
    log_out.connect_clicked(|button| {
        ask_and_restart(
            button,
            (
                tr!("Log out of MyJDownloader?").as_ref(),
                tr!("gJDownloader will restart, and will ask how to connect with JDownloader.").as_ref(),
                tr!("Log Out").as_ref(),
            ),
            true,
            || {
                if connection::is_remote() {
                    // That account isn't kept, and the one of the JDownloader of this computer is another matter.
                    connection::choose_for_next_start(None)
                } else {
                    connection::log_out_for_next_start()
                }
            },
            Rc::new(|| ()),
        );
    });

    let firefox = adw::ActionRow::builder()
        .title(tr!("MyJDownloader in Firefox"))
        .subtitle(tr!("Sign in to the extension once per account. Firefox keeps this profile for future captchas."))
        .activatable(true)
        .build();
    firefox.add_suffix(&gtk4::Image::from_icon_name("adw-external-link-symbolic"));
    firefox.connect_activated(crate::gui::captchas::configure_extension);

    let site = adw::ActionRow::builder()
        .title(tr!("Open MyJDownloader"))
        .subtitle("my.jdownloader.org")
        .activatable(true)
        .build();
    site.add_suffix(&gtk4::Image::from_icon_name("adw-external-link-symbolic"));
    site.connect_activated(|row| {
        if let Some(window) = row.root().and_downcast::<gtk4::Window>() {
            open_my_jdownloader(&window);
        }
    });

    let group = rows::group(
        "MyJDownloader",
        tr!("With a free account, captchas with an image can be answered here. It also lets you control JDownloader from my.jdownloader.org.").as_ref(),
        &[row.upcast_ref(), device.upcast_ref(), firefox.upcast_ref(), site.upcast_ref()],
    );

    let refresh: Rc<dyn Fn()> = Rc::new({
        let row = row.downgrade();
        move || {
            let Some(shown) = row.upgrade() else { return };
            match connection::current() {
                Connection::Remote => {
                    shown.set_title(&tr!("MyJDownloader Remote"));
                    shown.set_subtitle(&crate::jd::api::direct::remote::device_name().unwrap_or_default());
                }
                // JDownloader has an account too, but only for this.
                Connection::Local => {
                    shown.set_title(&tr!("Not Connected"));
                    shown.set_subtitle(&tr!("Without an account"));
                }
                Connection::MyJDownloader | Connection::DeprecatedApi => {
                    let (service, row) = (service.clone(), row.clone());
                    api_call(
                        move || service.status(),
                        move |status| {
                            let Some((status, row)) = status.ok().zip(row.upgrade()) else { return };
                            let Some(status) = status else {
                                row.set_title(tr!("Not Connected").as_ref());
                                row.set_subtitle("");
                                return;
                            };
                            row.set_title(&status.email);
                            row.set_subtitle(&status.error.map_or_else(|| tr!("Connected").to_string(), error_text));
                        },
                    );
                }
            }
        }
    });
    group.connect_map({
        let refresh = refresh.clone();
        move |_| {
            let current = connection::current();
            log_out.set_visible(matches!(current, Connection::MyJDownloader | Connection::Remote));
            firefox.set_visible(connection::is_remote() && crate::jd::web_captcha::firefox::is_supported());
            refresh();
        }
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
