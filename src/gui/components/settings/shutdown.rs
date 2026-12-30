use std::sync::Arc;

use adw::prelude::*;

use super::config_rows::{ConfigRows, Store};
use crate::gui::components::rows;
use crate::jd::JdApi;
use crate::power::{self, Can};

const STORE: Store = Store(
    "org.jdownloader.extensions.shutdown.ShutdownConfig",
    "cfg/org.jdownloader.extensions.shutdown.ShutdownExtension",
);
// It can also log out, but not in Linux.
const MODES: [&str; 4] = ["SHUTDOWN", "STANDBY", "HIBERNATE", "CLOSE"];
/// What each is for the system.
const ACTIONS: [&str; 4] = ["Shutdown", "Suspend", "Hibernate", ""];

/// What to do with the computer once everything is downloaded.
pub fn shutdown_page(api: &Arc<JdApi>) -> adw::PreferencesPage {
    let config = ConfigRows::new(api);
    let active = config.switch(tr!("Turn off when the downloads finish").as_ref(), STORE, "ShutdownActive");
    let mode = config.choice(
        tr!("What to do").as_ref(),
        STORE,
        "ShutdownMode",
        &MODES,
        &[
            tr!("Shut down the computer").to_string(),
            tr!("Suspend the computer").to_string(),
            tr!("Hibernate the computer").to_string(),
            tr!("Close JDownloader").to_string(),
        ],
    );
    show_whether_it_can(&mode);
    mode.connect_selected_notify(show_whether_it_can);
    let countdown = config.number(tr!("Seconds to cancel it").as_ref(), STORE, "CountdownTime", (5.0, 600.0), 1);
    let always = config.switch(tr!("Keep it on the next time").as_ref(), STORE, "ShutdownActiveByDefaultEnabled");
    always.set_subtitle(tr!("Otherwise, it's off each time JDownloader starts").as_ref());

    let page = rows::page(&[
        &rows::group("", "", &[active.upcast_ref(), mode.upcast_ref(), countdown.upcast_ref()]),
        &rows::group("", "", &[always.upcast_ref()]),
    ]);
    config.keep_updated(&page);
    page
}

fn show_whether_it_can(mode: &adw::ComboRow) {
    let selected = mode.selected();
    let action = ACTIONS.get(selected as usize).copied().unwrap_or_default();
    let mode = mode.clone();
    power::can(action, move |can| {
        // It may have been changed since.
        if mode.selected() != selected {
            return;
        }
        mode.set_subtitle(&match can {
            Can::Yes => String::new(),
            Can::IfAllowed => tr!("The system will ask for the password").to_string(),
            Can::No => tr!("This computer can't do it").to_string(),
        });
    });
}
