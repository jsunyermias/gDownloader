//! Keeps the program running, and so the downloads, when its window is closed.

use std::cell::Cell;

use adw::prelude::*;
use gtk4::gio;
use tr::tr;

use crate::config;
use crate::gui::autostart;
use crate::gui::notifications::Kind;

const SECTION: &str = "behavior";
const KEY: &str = "background";
/// Of the application.
const EXIT: &str = "exit";

thread_local! {
    static IS_EXITING: Cell<bool> = const { Cell::new(false) };
}

pub fn is_enabled() -> bool {
    config::get_bool_map(SECTION).get(KEY).copied().unwrap_or(true)
}

pub fn set_enabled(enabled: bool) {
    config::set_bool_entry(SECTION, KEY, enabled);
}

/// Ends the program, whatever closing the window does.
pub fn exit(window: &adw::ApplicationWindow) {
    IS_EXITING.set(true);
    // It can't be closed if it has never been shown.
    WidgetExt::realize(window);
    window.close();
}

/// For the window that is being closed: hides it instead if the program has to go on.
pub fn hide(window: &adw::ApplicationWindow, has_tray: bool) -> bool {
    // Otherwise there would be no way to know that it's open.
    if IS_EXITING.get() || !is_enabled() || !(has_tray || autostart::has_indicator()) {
        return false;
    }
    window.set_visible(false);
    if Kind::Background.is_enabled() {
        if let Some(app) = window.application() {
            let notification = gio::Notification::new(&Kind::Background.title());
            notification.add_button(tr!("Exit").as_ref(), &format!("app.{EXIT}"));
            app.send_notification(Some(Kind::Background.id()), &notification);
        }
    }
    true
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
