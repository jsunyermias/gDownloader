// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::jd::JdApi;

use super::autostart;
use serde_json::Value;

use super::header::is_on;
use super::link_grabber_panel::is_online;
use super::notifications::{Button, Kind, Notifier};
use super::tray::GDownloaderTray;

/// Sets up clipboard monitoring: detects URLs copied by the user, adds them to
/// JDownloader's link collector, and notifies via toast or tray blink.
///
/// Returns a channel sender that can be used to disable/enable clipboard
/// monitoring from outside (mirrors the menu item's state).
pub fn setup(
    api: &Arc<JdApi>,
    clipboard_toggle: &gio::SimpleAction,
    window: &adw::ApplicationWindow,
    app: &adw::Application,
    toast_overlay: &adw::ToastOverlay,
    tray_handle: &Arc<Mutex<Option<ksni::blocking::Handle<GDownloaderTray>>>>,
) {
    let (toast_tx, toast_rx) = async_channel::unbounded::<(usize, Vec<i64>, String)>();
    let last_clipboard = Rc::new(RefCell::new(String::new()));
    let display = gtk4::gdk::Display::default();

    // Seed `last_clipboard` with whatever's on the clipboard right now, so
    // pre-existing content isn't treated as newly copied the moment
    // monitoring starts (mirrors JDownloader's own clipboard watcher).
    if let Some(display) = &display {
        let last_clipboard = last_clipboard.clone();
        display
            .clipboard()
            .read_text_async(gtk4::gio::Cancellable::NONE, move |res| {
                if let Ok(Some(text)) = res {
                    last_clipboard.replace(text.to_string());
                }
            });
    }

    // If the text differs from `last_clipboard`, extracts links, notifies, and
    // adds them.
    let take_text: Rc<dyn Fn(&str)> = {
        let api = Arc::clone(api);
        let last_clipboard = last_clipboard.clone();
        let toast_tx = toast_tx.clone();
        let tray_handle = Arc::clone(tray_handle);
        let window = window.clone();
        Rc::new(move |text| {
            if text == *last_clipboard.borrow() {
                log::info!("Clipboard text unchanged, ignoring");
                return;
            }
            last_clipboard.replace(text.to_string());
            let links = extract_links(text);
            log::info!("Extracted {} bytes of links", links.len());
            if links.is_empty() {
                return;
            }
            let host = links
                .split("\r\n")
                .next()
                .and_then(|l| l.split('/').nth(2))
                .map(str::to_string)
                .unwrap_or_default();
            log::info!("Clipboard captured links from {}", host);
            let (api, toast_tx, tray_handle) = (api.clone(), toast_tx.clone(), tray_handle.clone());
            // Captured now (not re-checked after the wait below):
            // `ApplicationWindow` isn't `Send`, so it can't be read
            // from the background thread.
            let window_hidden = !window.is_visible();
            std::thread::spawn(move || {
                let _capture = Capture::new();
                let job_id = match api.add_links(&links) {
                    Ok(id) => id,
                    Err(e) => {
                        log::warn!("add_links failed: {}", e);
                        return;
                    }
                };
                if job_id == 0 {
                    log::warn!("add_links returned no job id, can't tell what was actually added");
                    return;
                }
                // Wait for crawling (container/redirect resolution,
                // dupe-checking) to settle before counting: links
                // JDownloader already had are dropped during this
                // phase and never end up queryable by job id.
                let start = std::time::Instant::now();
                while start.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(500));
                    if !api.is_collecting().unwrap_or(false) {
                        break;
                    }
                }
                // Once checked, those that are offline aren't offered to be downloaded.
                let added = loop {
                    let links = api.query_linkcollector_links_for_job(job_id).unwrap_or_default();
                    let is_checked = |link: &Value| link["availability"].as_str().is_some_and(|text| text != "UNKNOWN");
                    if links.iter().all(is_checked) || start.elapsed() >= Duration::from_secs(45) {
                        break links;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                };
                let usable = added.iter().filter(|link| is_online(link) != Some(false));
                let usable: Vec<i64> = usable.filter_map(|link| link["uuid"].as_i64()).collect();
                let added = added.len();
                if added == 0 {
                    log::info!("Clipboard links were all duplicates, not notifying");
                    return;
                }
                log::info!("Clipboard added {} link(s) from {}", added, host);
                if let Err(e) = toast_tx.try_send((added, usable, host)) {
                    log::warn!("toast send failed: {}", e);
                }
                // If the window is hidden, blink the tray icon.
                if window_hidden {
                    // Bound first so the lock isn't held while
                    // blinking: the UI thread takes it too.
                    let handle = tray_handle.lock().unwrap().clone();
                    if let Some(handle) = handle {
                        let _ = handle.update(|tray| {
                            tray.trigger_alert(Duration::from_secs(3));
                        });
                        for _ in 0..10 {
                            std::thread::sleep(Duration::from_millis(300));
                            if !handle.update(|tray| tray.tick_alert()).unwrap_or(false) {
                                break;
                            }
                        }
                    }
                }
            });
        })
    };

    // Shared by the "clipboard content changed" signal and by re-enabling
    // monitoring (see below).
    let check_clipboard: Rc<dyn Fn()> = {
        let take_text = take_text.clone();
        let display = display.clone();
        Rc::new(move || {
            let Some(display) = &display else {
                return;
            };
            let take_text = take_text.clone();
            display
                .clipboard()
                .read_text_async(gtk4::gio::Cancellable::NONE, move |res| match res {
                    Ok(Some(text)) => take_text(&text),
                    // Expected whenever the clipboard's new content isn't
                    // text (an image, a file, ...) — nothing to extract
                    // links from, so this isn't an error worth `warn!`.
                    _ => log::debug!("Clipboard change has no text content: {:?}", res),
                });
        })
    };

    if let Some(display) = &display {
        let clipboard_toggle = clipboard_toggle.clone();
        let check_clipboard = check_clipboard.clone();
        display.clipboard().connect_changed(move |_cb| {
            log::info!(
                "Clipboard changed; monitoring active={}",
                is_on(&clipboard_toggle)
            );
            if is_on(&clipboard_toggle) {
                check_clipboard();
            }
        });
    }

    // Disabling monitoring forgets the last-seen clipboard content;
    // re-enabling it re-checks the clipboard against that blank memory, so
    // whatever's on it is treated as freshly copied (mirrors JDownloader:
    // toggling the clipboard watcher off and back on always re-evaluates
    // current content).
    clipboard_toggle.connect_state_notify({
        let last_clipboard = last_clipboard.clone();
        let check_clipboard = check_clipboard.clone();
        let window = window.clone();
        move |action| {
            if is_on(action) {
                // In Wayland, without the focus it's still what was there the last
                // time that it had it. The extension sends the actual one.
                if window.is_active() || !autostart::has_indicator() {
                    check_clipboard();
                }
            } else {
                last_clipboard.replace(String::new());
            }
        }
    });

    // For the extension of GNOME Shell. It sees all that is copied, while in Wayland a
    // window is only told about it when it has the focus.
    let monitor = gio::SimpleAction::new("monitor-clipboard", Some(glib::VariantTy::BOOLEAN));
    monitor.connect_activate({
        let clipboard_toggle = clipboard_toggle.clone();
        move |_, active| {
            if let Some(active) = active {
                clipboard_toggle.change_state(active);
            }
        }
    });
    let copied = gio::SimpleAction::new("text-copied", Some(glib::VariantTy::STRING));
    copied.connect_activate({
        let clipboard_toggle = clipboard_toggle.clone();
        move |_, text| {
            if let Some(text) = text.and_then(|text| text.str()).filter(|_| is_on(&clipboard_toggle)) {
                take_text(text);
            }
        }
    });
    app.add_action(&monitor);
    app.add_action(&copied);

    // Toast/notification receiver loop.
    {
        let window = window.clone();
        let notifier = Notifier::new(&window, app, toast_overlay);
        glib::MainContext::default().spawn_local(async move {
            while let Ok((count, usable, host)) = toast_rx.recv().await {
                let title = if host.is_empty() {
                    tr!("New links from clipboard")
                } else {
                    tr!("New links from clipboard ({})", host)
                };
                let body = tr!("One link captured" | "{n} links captured" % count);
                log::info!(
                    "Showing notification: visible={}, title={}",
                    window.is_visible(),
                    title
                );
                let buttons = match usable.is_empty() {
                    true => Vec::new(),
                    false => vec![Button::Add(usable.clone()), Button::AddAndStart(usable)],
                };
                notifier.send(Kind::Clipboard, title.as_ref(), body.as_ref(), &buttons);
            }
        });
    }
}

/// How many times the links that were copied are being added.
static CAPTURES: AtomicUsize = AtomicUsize::new(0);

/// Whether new links may be those that were copied.
pub fn is_capturing() -> bool {
    CAPTURES.load(Ordering::Relaxed) > 0
}

struct Capture;

impl Capture {
    fn new() -> Self {
        CAPTURES.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // They may still have to show up in the list, and be checked.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(20));
            CAPTURES.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

/// Extracts whitespace/comma-separated HTTP(S)/FTP URLs from text.
///
/// Returns the links joined by CRLF, ready for JDownloader's `addLinks` call.
pub fn extract_links(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|s| {
            s.starts_with("http://")
                || s.starts_with("https://")
                || s.starts_with("ftp://")
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}
