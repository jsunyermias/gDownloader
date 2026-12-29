use std::sync::Arc;

use adw::prelude::*;

use super::config_rows::{ConfigRows, Store};
use crate::gui::components::rows;
use crate::jd::JdApi;

const STORE: Store = Store(
    "org.jdownloader.extensions.shutdown.ShutdownConfig",
    "cfg/org.jdownloader.extensions.shutdown.ShutdownExtension",
);
const MODES: [&str; 5] = ["SHUTDOWN", "STANDBY", "HIBERNATE", "LOGOFF", "CLOSE"];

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
            tr!("Log out").to_string(),
            tr!("Close JDownloader").to_string(),
        ],
    );
    let countdown = config.number(tr!("Seconds to cancel it").as_ref(), STORE, "CountdownTime", (0.0, 3600.0), 1);
    let always = config.switch(tr!("Keep it on the next time").as_ref(), STORE, "ShutdownActiveByDefaultEnabled");
    always.set_subtitle(tr!("Otherwise, it's off each time JDownloader starts").as_ref());
    let force = config.switch(tr!("Force the shutdown").as_ref(), STORE, "ForceShutdownEnabled");

    let page = rows::page(&[
        &rows::group("", "", &[active.upcast_ref(), mode.upcast_ref(), countdown.upcast_ref()]),
        &rows::group("", "", &[always.upcast_ref(), force.upcast_ref()]),
    ]);
    config.keep_updated(&page);
    page
}
