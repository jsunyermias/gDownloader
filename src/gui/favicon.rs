//! The icons of the hosters. They're those of JDownloader, which also draws one with the
//! initials of the hosters that have none.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use crate::gui::{icon_key, jd_icon};
use crate::jd::JdApi;

/// When to look, after asking JDownloader for an icon, whether it has downloaded the one
/// of the site. Until then it gives the one it draws.
const CHECKS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];

#[derive(Default)]
struct Icons {
    known: HashMap<String, gio::Icon>,
    requested: HashSet<String>,
    on_changed: Vec<Rc<dyn Fn()>>,
}

thread_local! {
    static ICONS: RefCell<Icons> = RefCell::default();
}

/// That of `host`, or a generic one while it isn't known.
pub fn icon(host: &str) -> gio::Icon {
    ICONS
        .with_borrow(|icons| icons.known.get(host).cloned())
        .or_else(|| jd_icon::resolve_path(host).map(from_file))
        .unwrap_or_else(|| jd_icon::resolve(icon_key::ICON_BROWSE))
}

/// Calls `callback` when [`icon`] gives another one for some hoster.
pub fn connect_changed(callback: impl Fn() + 'static) {
    ICONS.with_borrow_mut(|icons| icons.on_changed.push(Rc::new(callback)));
}

/// Gets the icon of `host` in the background, unless it's been done.
pub fn request(api: &Arc<JdApi>, host: &str) {
    if host.is_empty() || !ICONS.with_borrow_mut(|icons| icons.requested.insert(host.to_string())) {
        return;
    }
    if let Some(path) = jd_icon::resolve_path(host) {
        // Not to look for it each time.
        ICONS.with_borrow_mut(|icons| icons.known.insert(host.to_string(), from_file(path)));
        return;
    }
    let (api, host) = (api.clone(), host.to_string());
    let asked = host.clone();
    crate::gui::spawn::api_call(
        move || api.fetch_favicon(&asked),
        move |result| match result {
            Ok(image) => {
                set(&host, gio::BytesIcon::new(&glib::Bytes::from_owned(image)).upcast());
                for wait in CHECKS {
                    let host = host.clone();
                    glib::timeout_add_local_once(wait, move || {
                        if let Some(path) = jd_icon::resolve_path(&host) {
                            set(&host, from_file(path));
                        }
                    });
                }
            }
            Err(e) => {
                log::warn!("icon of {}: {}", host, e);
                // To try again the next time that it's shown.
                ICONS.with_borrow_mut(|icons| icons.requested.remove(&host));
            }
        },
    );
}

fn from_file(path: PathBuf) -> gio::Icon {
    gio::FileIcon::new(&gio::File::for_path(path)).upcast()
}

fn set(host: &str, icon: gio::Icon) {
    let callbacks = ICONS.with_borrow_mut(|icons| {
        let before = icons.known.insert(host.to_string(), icon.clone());
        let is_same = before.is_some_and(|before| before.equal(Some(&icon)));
        if is_same { Vec::new() } else { icons.on_changed.clone() }
    });
    for callback in callbacks {
        callback();
    }
}
