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
use std::sync::Arc;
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

/// Only the host belongs in the notification, even for addresses with no path.
fn notification_host(links: &str) -> Option<String> {
    let url = reqwest::Url::parse(links.lines().next()?).ok()?;
    match url.scheme() {
        "http" | "https" | "ftp" => url.host_str().map(str::to_owned),
        _ => None,
    }
}

/// Sets up clipboard monitoring: detects URLs copied by the user, adds them to
/// JDownloader's link collector, and notifies.
///
/// Returns a channel sender that can be used to disable/enable clipboard
/// monitoring from outside (mirrors the menu item's state).
pub fn setup(
    api: &Arc<JdApi>,
    clipboard_toggle: &gio::SimpleAction,
    window: &adw::ApplicationWindow,
    app: &adw::Application,
    toast_overlay: &adw::ToastOverlay,
) {
    let (toast_tx, toast_rx) = async_channel::unbounded::<(usize, usize, Vec<i64>, String)>();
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
            let host = notification_host(&links).unwrap_or_default();
            let choice = crate::jd::api::direct::remote::choice();
            let (api, toast_tx) = (api.for_choice(choice), toast_tx.clone());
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
                log::info!("Clipboard added {} link(s)", added);
                if let Err(e) = toast_tx.try_send((choice, added, usable, host)) {
                    log::warn!("toast send failed: {}", e);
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
                if window.is_active() || !autostart::has_extension() {
                    check_clipboard();
                }
            } else {
                last_clipboard.replace(String::new());
            }
        }
    });

    // For the extension of GNOME Shell. It sees all that is copied, while in Wayland a
    // window is only told about it when it has the focus.
    // Its state tells whether to read the clipboard at all.
    let is_monitored = is_on(clipboard_toggle).to_variant();
    let monitor = gio::SimpleAction::new_stateful("monitor-clipboard", Some(glib::VariantTy::BOOLEAN), &is_monitored);
    clipboard_toggle.connect_state_notify({
        let monitor = monitor.downgrade();
        move |toggle| {
            if let Some(monitor) = monitor.upgrade() {
                monitor.set_state(&is_on(toggle).to_variant());
            }
        }
    });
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
            while let Ok((choice, count, usable, host)) = toast_rx.recv().await {
                if choice != crate::jd::api::direct::remote::choice() {
                    continue;
                }
                let title = if host.is_empty() {
                    tr!("New links from clipboard")
                } else {
                    tr!("New links from clipboard ({})", host)
                };
                let body = tr!("One link captured" | "{n} links captured" % count);
                let buttons = match usable.is_empty() {
                    true => Vec::new(),
                    false => vec![Button::Add(usable.clone()), Button::AddAndStart(usable)],
                };
                notifier.send(Kind::Clipboard, title.as_ref(), body.as_ref(), &buttons);
            }
        });
    }
}

#[cfg(test)]
#[test]
fn notification_only_shows_the_first_host() {
    for link in [
        "ftp://user:example@example.invalid:21/file",
        "https://example.invalid?token=example",
        "https://example.invalid#private",
        "https://example.invalid/a\r\nhttps://second.invalid/b",
    ] {
        assert_eq!(notification_host(link).as_deref(), Some("example.invalid"));
    }
    for link in ["", "http://", "ftp://user@", "magnet:?xt=example"] {
        assert_eq!(notification_host(link), None);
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

fn starts_link(text: &str) -> bool {
    ["http://", "https://", "ftp://", "magnet:?"].iter().any(|scheme| {
        text.get(..scheme.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
    })
}

/// Keep commas in paths and queries. A comma separates links when another
/// supported address follows it, with or without whitespace. One at the end is of the text around.
pub fn extract_links(text: &str) -> String {
    let mut links = Vec::new();
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        let mut start = 0;
        for (index, _) in word.match_indices(',') {
            let tail = &word[index + 1..];
            if starts_link(tail) || (tail.is_empty() && words.peek().is_some_and(|next| starts_link(next))) {
                let link = word[start..index].trim_end_matches(',');
                if starts_link(link) {
                    links.push(link);
                }
                start = index + 1;
            }
        }
        let link = word[start..].trim_end_matches(',');
        if starts_link(link) {
            links.push(link);
        }
    }
    links.join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::extract_links;

    #[test]
    fn keeps_url_data_and_recognizes_the_same_schemes_as_the_extension() {
        let links = [
            "HTTPS://example.invalid/d?a=1,2&b=3",
            "fTp://example.invalid/ñ,a.zip",
            "MaGnEt:?xt=urn:example:123&dn=a,b",
            "http://example.invalid/last",
        ];
        for separator in [",", ", ", " ", "\r\n"] {
            let text = format!("other text {} end", links.join(separator));
            assert_eq!(extract_links(&text), links.join("\r\n"));
        }
        assert_eq!(extract_links("abc,https://example.invalid/a,b"), "https://example.invalid/a,b");
        assert_eq!(extract_links("https://example.invalid/a, thanks"), "https://example.invalid/a");
        assert_eq!(extract_links("example.invalid file:///tmp/a ñ,文字"), "");
    }
}
