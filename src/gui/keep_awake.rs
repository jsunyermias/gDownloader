//! Keeps the computer from being suspended by itself while there are downloads.

use std::cell::Cell;

use adw::prelude::*;

use crate::config;

const SECTION: &str = "behavior";
const KEY: &str = "keep_awake";

pub fn is_enabled() -> bool {
    config::get_bool_map(SECTION).get(KEY).copied().unwrap_or(true)
}

/// The request to the desktop, that lasts while there's something under way.
pub struct KeepAwake {
    app: adw::Application,
    /// Zero if the desktop didn't take it.
    request: Cell<Option<u32>>,
}

thread_local! {
    /// Read once, as it's needed all the time.
    static ENABLED: Cell<bool> = Cell::new(is_enabled());
}

/// It takes effect the next time that the downloads are checked.
pub fn set_enabled(enabled: bool) {
    config::set_bool_entry(SECTION, KEY, enabled);
    ENABLED.set(enabled);
}

impl KeepAwake {
    pub fn new(app: &adw::Application) -> Self {
        Self { app: app.clone(), request: Cell::new(None) }
    }

    /// Takes whether there's anything under way.
    pub fn update(&self, is_busy: bool) {
        match (is_busy && ENABLED.get(), self.request.get()) {
            (true, None) => {
                // Without a window, as it may be hidden in the tray.
                let request = self.app.inhibit(
                    None::<&gtk4::Window>,
                    gtk4::ApplicationInhibitFlags::SUSPEND,
                    Some(tr!("Downloading files").as_ref()),
                );
                if request == 0 {
                    log::warn!("the desktop can't be asked not to suspend");
                }
                self.request.set(Some(request));
            }
            (false, Some(request)) => {
                if request != 0 {
                    self.app.uninhibit(request);
                }
                self.request.set(None);
            }
            _ => {}
        }
    }
}
