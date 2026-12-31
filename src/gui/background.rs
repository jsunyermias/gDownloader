//! Keeps the program running, and so the downloads, when its window is closed.

use std::cell::Cell;

use adw::prelude::*;
use gtk4::gio;
use tr::tr;

use crate::config;
use crate::gui::notifications::Kind;

const SECTION: &str = "behavior";
const KEY: &str = "background";
/// Of the application.
const EXIT: &str = "exit";

thread_local! {
    static IS_EXITING: Cell<bool> = const { Cell::new(false) };
    static IS_ASKING: Cell<bool> = const { Cell::new(false) };
}

/// What was chosen, or `None` if it has to be asked.
pub fn choice() -> Option<bool> {
    config::get_bool_map(SECTION).get(KEY).copied()
}

/// Asks again the next time that the window is closed.
pub fn forget_choice() {
    config::remove_entry(SECTION, KEY);
}

pub fn set_enabled(enabled: bool) {
    config::set_bool_entry(SECTION, KEY, enabled);
}

/// Ends the program, whatever closing the window does.
pub fn exit(window: &adw::ApplicationWindow) {
    IS_EXITING.set(true);
    // It can't be closed if it has never been shown.
    WidgetExt::realize(window);
    // With one of them open, closing the window would only close it.
    while let Some(dialog) = window.visible_dialog() {
        dialog.force_close();
    }
    window.close();
}

/// For the window that is being closed: tells whether it has to stay open, as it has been hidden
/// for the program to go on or it's being asked.
pub fn keep(window: &adw::ApplicationWindow) -> bool {
    if IS_EXITING.get() || super::welcome::is_shown() || choice() == Some(false) {
        return false;
    }
    if choice().is_some() {
        hide(window);
    } else if !IS_ASKING.replace(true) {
        ask(window);
    }
    true
}

fn ask(window: &adw::ApplicationWindow) {
    let dialog = crate::gui::dialogs::alert(
        Some(tr!("Keep Running in the Background?").as_ref()),
        Some(tr!("The downloads will go on. Open gJDownloader again to get its window back.").as_ref()),
    );
    let remember = gtk4::CheckButton::with_label(tr!("Remember my choice").as_ref());
    remember.set_halign(gtk4::Align::Center);
    dialog.set_extra_child(Some(&remember));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("exit", tr!("Exit").as_ref());
    dialog.add_response("keep", tr!("Keep Running").as_ref());
    dialog.set_response_appearance("exit", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("keep", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("keep"));
    dialog.set_close_response("cancel");
    dialog.connect_response(None, {
        let window = window.downgrade();
        move |_, response| {
            IS_ASKING.set(false);
            let Some(window) = window.upgrade().filter(|_| response != "cancel") else { return };
            let keeps = response == "keep";
            if remember.is_active() {
                set_enabled(keeps);
            }
            if keeps {
                hide(&window);
            } else {
                exit(&window);
            }
        }
    });
    dialog.present(Some(window));
}

fn hide(window: &adw::ApplicationWindow) {
    window.set_visible(false);
    if Kind::Background.is_enabled() {
        if let Some(app) = window.application() {
            let notification = gio::Notification::new(&Kind::Background.title());
            notification.add_button(tr!("Exit").as_ref(), &format!("app.{EXIT}"));
            app.send_notification(Some(Kind::Background.id()), &notification);
        }
    }
}

pub fn setup(app: &adw::Application, window: &adw::ApplicationWindow) {
    let action = gio::SimpleAction::new(EXIT, None);
    action.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                exit(&window);
            }
        }
    });
    app.add_action(&action);
    let withdraw = |app: &adw::Application| app.withdraw_notification(Kind::Background.id());
    window.connect_show({
        let app = app.downgrade();
        move |_| {
            if let Some(app) = app.upgrade() {
                withdraw(&app);
            }
        }
    });
    app.connect_shutdown(withdraw);
}
