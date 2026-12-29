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

use std::collections::HashSet;

use adw::prelude::*;
use gtk4::gio;

/// Sends a notification to the user.
///
/// If the main window is visible, shows an in-app `adw::Toast`.
/// Otherwise sends a GNOME system notification via `gio::Notification`.
pub fn send(
    window: &adw::ApplicationWindow,
    app: &adw::Application,
    toast_overlay: &adw::ToastOverlay,
    title: &str,
    body: &str,
) {
    if window.is_visible() {
        let toast = adw::Toast::new(&format!("{}: {}", title, body));
        toast_overlay.add_toast(toast);
    } else {
        let notif = gio::Notification::new(title);
        notif.set_body(Some(body));
        notif.set_icon(&gio::ThemedIcon::new("io.github.jsunyermias.gjdownloader"));
        app.send_notification(Some("gjdownloader"), &notif);
    }
}

/// Like `send`, but attaches a button label + callback on the toast, which is only
/// used if the window has the focus: this is for what happens while using another one.
pub fn send_with_action(
    window: &adw::ApplicationWindow,
    app: &adw::Application,
    toast_overlay: &adw::ToastOverlay,
    notification_id: &str,
    title: &str,
    body: &str,
    button_label: &str,
    on_button: impl Fn() + 'static,
) {
    if window.is_active() {
        let toast = adw::Toast::new(&format!("{}: {}", title, body));
        toast.set_button_label(Some(button_label));
        toast.connect_button_clicked(move |_| on_button());
        toast_overlay.add_toast(toast);
    } else {
        let notif = gio::Notification::new(title);
        notif.set_body(Some(body));
        notif.set_icon(&gio::ThemedIcon::new("io.github.jsunyermias.gjdownloader"));
        app.send_notification(Some(notification_id), &notif);
    }
}

/// A download, for [`CompletionWatch`].
pub struct LinkProgress<'a> {
    pub uuid: &'a str,
    pub running: bool,
    pub finished: bool,
    /// Will be downloaded if the downloads go on.
    pub pending: bool,
}

/// Tells when all the downloads are complete, as opposed to stopped.
#[derive(Default)]
pub struct CompletionWatch {
    /// Something has finished since the last time they completed or were
    /// stopped.
    active: bool,
    /// The links that were finished in the last update.
    last: HashSet<String>,
    /// The finished links that aren't news, `None` until first updated.
    known: Option<HashSet<String>>,
}

impl CompletionWatch {
    /// Takes the current state of `links`, and whether JDownloader is
    /// downloading. When they have just completed, returns how many finished
    /// since the previous time.
    pub fn update(&mut self, links: &[LinkProgress], started: bool) -> Option<usize> {
        let finished: HashSet<String> =
            links.iter().filter(|l| l.finished).map(|l| l.uuid.to_string()).collect();
        let known = self.known.get_or_insert_with(|| {
            self.last = finished.clone();
            finished.clone()
        });
        // A link may be reset and downloaded again.
        known.retain(|uuid| finished.contains(uuid));

        // Not whether any is running: small files are over between updates.
        self.active |= !finished.is_subset(&self.last);
        self.last = finished.clone();

        if links.iter().any(|l| l.running) {
            return None;
        }
        if links.iter().any(|l| l.pending) {
            self.active &= started;
            return None;
        }
        if !std::mem::take(&mut self.active) {
            return None;
        }
        let count = finished.len() - known.len();
        *known = finished;
        (count > 0).then_some(count)
    }
}

#[cfg(test)]
mod tests {
    use super::{CompletionWatch, LinkProgress};

    /// Each link as a letter: running, finished, pending or error.
    fn update(watch: &mut CompletionWatch, links: &str, started: bool) -> Option<usize> {
        let uuids: Vec<String> = (0..links.len()).map(|i| i.to_string()).collect();
        let links: Vec<_> = links
            .chars()
            .zip(&uuids)
            .map(|(state, uuid)| LinkProgress {
                uuid,
                running: state == 'r',
                finished: state == 'f',
                pending: state == 'r' || state == 'p',
            })
            .collect();
        watch.update(&links, started)
    }

    #[test]
    fn completion_counts_what_finished_since_the_last_one() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "ffrp", true), None);
        // Between a link and the next.
        assert_eq!(update(&mut watch, "fffp", true), None);
        assert_eq!(update(&mut watch, "ffff", true), Some(2));
        assert_eq!(update(&mut watch, "ffff", false), None);
        // The first one, again.
        assert_eq!(update(&mut watch, "rfff", true), None);
        assert_eq!(update(&mut watch, "ffff", false), Some(1));
    }

    #[test]
    fn stopping_is_not_completing() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "frr", true), None);
        assert_eq!(update(&mut watch, "ffp", false), None);
        // The pending one is removed.
        assert_eq!(update(&mut watch, "ff", false), None);
        assert_eq!(update(&mut watch, "ffr", true), None);
        assert_eq!(update(&mut watch, "fff", false), Some(2));
    }

    #[test]
    fn small_files_may_not_be_seen_running() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "fp", false), None);
        assert_eq!(update(&mut watch, "ff", false), Some(1));
    }

    #[test]
    fn nothing_to_tell_if_all_failed() {
        let mut watch = CompletionWatch::default();
        assert_eq!(update(&mut watch, "fr", true), None);
        assert_eq!(update(&mut watch, "fe", false), None);
    }
}
