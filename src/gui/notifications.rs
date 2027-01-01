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

//! Tells what happens: in the window while it's in use, and with the notifications of the
//! system otherwise.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use adw::prelude::*;
use gtk4::{gio, glib};
use tr::tr;

use crate::config;
use crate::gui::header::{PAGE_COLLECTOR, PAGE_DOWNLOADS};
use crate::gui::{package_info, spawn};
use crate::jd::api::direct::remote;
use crate::jd::JdApi;

/// Of the settings.
const SECTION: &str = "notifications";
/// Those of the application, for the notifications of the system.
const SHOW_LIST: &str = "show-list";
const SHOW_FILE: &str = "show-file";
const OPEN_FILE: &str = "open-file";
const ADD_LINKS: &str = "add-links";
const START_LINKS: &str = "start-links";
const REMOVE_LINKS: &str = "remove-links";
const RETRY: &str = "retry-downloads";
const DOWNLOAD_AGAIN: &str = "download-again";
const EXTRACT_AGAIN: &str = "extract-again";
const START: &str = "start-downloads";
const STOP: &str = "stop-downloads";
const ACCOUNTS: &str = "show-accounts";
/// It's in `captchas`.
pub const SOLVE_CAPTCHA: &str = "solve-captcha";
const RESTART_JDOWNLOADER: &str = "restart-jdownloader";
/// How many names fit.
const MAX_NAMES: usize = 3;

/// What there's a setting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Complete,
    PackageComplete,
    FileComplete,
    Started,
    Stopped,
    Failed,
    Corrupt,
    NoSpace,
    Extracted,
    ExtractionFailed,
    Clipboard,
    NewLinks,
    Offline,
    Captcha,
    /// One that JDownloader skipped without asking for it.
    CaptchaSkipped,
    Question,
    Account,
    Unreachable,
    /// Sent by [`crate::gui::background`].
    Background,
}

impl Kind {
    pub const DOWNLOADS: &[Self] = &[
        Self::Complete,
        Self::PackageComplete,
        Self::FileComplete,
        Self::Started,
        Self::Stopped,
        Self::Failed,
        Self::Corrupt,
        Self::NoSpace,
    ];
    pub const EXTRACTION: &[Self] = &[Self::Extracted, Self::ExtractionFailed];
    pub const LINKS: &[Self] = &[Self::Clipboard, Self::NewLinks, Self::Offline];
    pub const JDOWNLOADER: &[Self] = &[Self::Captcha, Self::CaptchaSkipped, Self::Question, Self::Account, Self::Unreachable];
    pub const PROGRAM: &[Self] = &[Self::Background];

    fn all() -> impl Iterator<Item = Self> {
        [Self::DOWNLOADS, Self::EXTRACTION, Self::LINKS, Self::JDOWNLOADER, Self::PROGRAM].into_iter().flatten().copied()
    }

    /// That of its setting, and of its notification: a new one takes the place of the last.
    pub fn id(self) -> &'static str {
        match self {
            Self::Complete => "downloads-complete",
            Self::PackageComplete => "package-complete",
            Self::FileComplete => "file-complete",
            Self::Started => "downloads-started",
            Self::Stopped => "downloads-stopped",
            Self::Failed => "downloads-failed",
            Self::Corrupt => "file-corrupt",
            Self::NoSpace => "no-space",
            Self::Extracted => "extracted",
            Self::ExtractionFailed => "extraction-failed",
            Self::Clipboard => "clipboard-links",
            Self::NewLinks => "new-links",
            Self::Offline => "offline-links",
            Self::Captcha => "captcha",
            Self::CaptchaSkipped => "captcha-skipped",
            Self::Question => "question",
            Self::Account => "account",
            Self::Unreachable => "unreachable",
            Self::Background => "background",
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Complete => tr!("Downloads complete"),
            Self::PackageComplete => tr!("Package complete"),
            Self::FileComplete => tr!("File downloaded"),
            Self::Started => tr!("Downloads started"),
            Self::Stopped => tr!("Downloads stopped"),
            Self::Failed => tr!("Downloads failed"),
            Self::Corrupt => tr!("The file is not the expected one"),
            Self::NoSpace => tr!("Not enough disk space"),
            Self::Extracted => tr!("Extraction finished"),
            Self::ExtractionFailed => tr!("Extraction failed"),
            Self::Clipboard => tr!("New links from clipboard"),
            Self::NewLinks => tr!("New links"),
            Self::Offline => tr!("Links offline"),
            Self::Captcha => tr!("Captcha Needed"),
            Self::CaptchaSkipped => tr!("Skipped: Captcha Not Supported"),
            Self::Question => tr!("JDownloader has a question"),
            Self::Account => tr!("Problem with an account"),
            Self::Unreachable => tr!("JDownloader doesn't answer"),
            Self::Background => tr!("gJDownloader keeps running in the background"),
        }
        .to_string()
    }

    /// The list that has what it tells of.
    fn page(self) -> &'static str {
        if Self::LINKS.contains(&self) { PAGE_COLLECTOR } else { PAGE_DOWNLOADS }
    }

    /// Whether it says nothing that isn't seen in the window, or that wasn't done there.
    fn is_only_for_system(self) -> bool {
        matches!(self, Self::Started | Self::Stopped | Self::NewLinks | Self::Captcha | Self::Question)
    }

    /// Those that could come too often aren't until they're asked for.
    fn is_enabled_at_first(self) -> bool {
        !matches!(
            self,
            Self::PackageComplete | Self::FileComplete | Self::Started | Self::Stopped | Self::Extracted | Self::NewLinks
        )
    }

    pub fn is_enabled(self) -> bool {
        config::get_bool_map(SECTION).get(self.id()).copied().unwrap_or(self.is_enabled_at_first())
    }

    pub fn set_enabled(self, enabled: bool) {
        config::set_bool_entry(SECTION, self.id(), enabled);
    }
}

/// Up to [`MAX_NAMES`] of `names`, as GNOME puts all in a single line.
pub fn list_names(names: &[String]) -> String {
    let mut lines: Vec<&str> = names.iter().take(MAX_NAMES).map(String::as_str).collect();
    if names.len() > MAX_NAMES {
        lines.push("…");
    }
    lines.join(", ")
}

/// What can be done from a notification, without opening the window unless it's needed.
#[derive(Clone, Debug, PartialEq)]
pub enum Button {
    Browse(PathBuf),
    Open(PathBuf),
    /// Links of the collector, by their ids.
    Add(Vec<i64>),
    AddAndStart(Vec<i64>),
    Remove(Vec<i64>),
    /// Downloads, by their ids. What they have is kept.
    Retry(Vec<i64>),
    /// What was downloaded is deleted.
    DownloadAgain(Vec<i64>),
    ExtractAgain(Vec<i64>),
    Start,
    Stop,
    Accounts,
    RestartJDownloader,
    /// By its id.
    SolveCaptcha(i64),
}

impl Button {
    fn label(&self) -> String {
        match self {
            Self::Browse(_) => tr!("Browse in Files"),
            Self::Open(_) => tr!("Open"),
            Self::Add(_) => tr!("Add to Downloads"),
            Self::AddAndStart(_) => tr!("Add to Downloads and Start"),
            Self::Remove(_) => tr!("Remove"),
            Self::Retry(_) | Self::ExtractAgain(_) => tr!("Try Again"),
            Self::DownloadAgain(_) => tr!("Download Again"),
            Self::Start => tr!("Start downloads"),
            Self::Stop => tr!("Stop downloads"),
            Self::Accounts => tr!("Account Manager"),
            Self::RestartJDownloader => tr!("Restart JDownloader"),
            Self::SolveCaptcha(_) => tr!("Solve"),
        }
        .to_string()
    }

    /// That of the application.
    fn action(&self) -> &'static str {
        match self {
            Self::Browse(_) => SHOW_FILE,
            Self::Open(_) => OPEN_FILE,
            Self::Add(_) => ADD_LINKS,
            Self::AddAndStart(_) => START_LINKS,
            Self::Remove(_) => REMOVE_LINKS,
            Self::Retry(_) => RETRY,
            Self::DownloadAgain(_) => DOWNLOAD_AGAIN,
            Self::ExtractAgain(_) => EXTRACT_AGAIN,
            Self::Start => START,
            Self::Stop => STOP,
            Self::Accounts => ACCOUNTS,
            Self::RestartJDownloader => RESTART_JDOWNLOADER,
            Self::SolveCaptcha(_) => SOLVE_CAPTCHA,
        }
    }

    fn target(&self) -> Option<glib::Variant> {
        match self {
            Self::Browse(file) | Self::Open(file) => Some(file.to_string_lossy().as_ref().to_variant()),
            Self::Add(ids)
            | Self::AddAndStart(ids)
            | Self::Remove(ids)
            | Self::Retry(ids)
            | Self::DownloadAgain(ids)
            | Self::ExtractAgain(ids) => Some(device_target(ids)),
            Self::SolveCaptcha(id) => Some(device_target(&[*id])),
            Self::Start | Self::Stop => Some(device_target(&[])),
            Self::Accounts | Self::RestartJDownloader => None,
        }
    }
}

// Desktop notifications can outlive the app. A device counter alone restarts at zero.
static INSTANCE: LazyLock<String> = LazyLock::new(|| glib::uuid_string_random().to_string());
type DeviceTarget = (String, u64, Vec<i64>);

fn device_target(ids: &[i64]) -> glib::Variant {
    (INSTANCE.as_str(), remote::choice() as u64, ids).to_variant()
}

pub(super) fn device_action(name: &str, run: impl Fn(usize, Vec<i64>) + 'static) -> gio::SimpleAction {
    let action = gio::SimpleAction::new(name, Some(&DeviceTarget::static_variant_type()));
    action.connect_activate(move |_, target| {
        let Some((instance, choice, ids)) = target.and_then(|v| v.get::<DeviceTarget>()) else { return };
        let current = remote::choice();
        if instance == *INSTANCE && choice == current as u64 {
            run(current, ids);
        }
    });
    action
}

#[derive(Clone)]
pub struct Notifier {
    window: adw::ApplicationWindow,
    app: adw::Application,
    toast_overlay: adw::ToastOverlay,
}

impl Notifier {
    pub fn new(window: &adw::ApplicationWindow, app: &adw::Application, toast_overlay: &adw::ToastOverlay) -> Self {
        Self { window: window.clone(), app: app.clone(), toast_overlay: toast_overlay.clone() }
    }

    /// The window only has space for the first of the `buttons`.
    pub fn send(&self, kind: Kind, title: &str, body: &str, buttons: &[Button]) {
        let is_in_use = self.window.is_active();
        if !kind.is_enabled() || is_in_use && kind.is_only_for_system() {
            return;
        }
        log::info!("notification: {kind:?}, in the window: {is_in_use}");
        if !is_in_use {
            self.send_to_system(kind, title, body, buttons);
            return;
        }
        let text: Vec<&str> = [title, body].into_iter().filter(|text| !text.is_empty()).collect();
        let toast = adw::Toast::new(&text.join(" · "));
        toast.set_use_markup(false);
        let (label, action, target) = match buttons.first() {
            Some(button) => (button.label(), button.action(), button.target()),
            None => (tr!("Show").to_string(), SHOW_LIST, Some(kind.page().to_variant())),
        };
        toast.set_button_label(Some(&label));
        let app = self.app.clone();
        toast.connect_button_clicked(move |_| app.activate_action(action, target.as_ref()));
        self.toast_overlay.add_toast(toast);
    }

    /// The system shows the icon of the application by itself.
    fn send_to_system(&self, kind: Kind, title: &str, body: &str, buttons: &[Button]) {
        let notification = gio::Notification::new(title);
        if !body.is_empty() {
            notification.set_body(Some(body));
        }
        notification.set_default_action_and_target_value(&format!("app.{SHOW_LIST}"), Some(&kind.page().to_variant()));
        for button in buttons {
            let action = format!("app.{}", button.action());
            notification.add_button_with_target_value(&button.label(), &action, button.target().as_ref());
        }
        if matches!(kind, Kind::Captcha | Kind::Question) {
            // JDownloader doesn't wait for long.
            notification.set_priority(gio::NotificationPriority::High);
        }
        self.app.send_notification(Some(kind.id()), &notification);
    }

    pub fn withdraw(&self, kind: Kind) {
        self.app.withdraw_notification(kind.id());
    }
}

/// What the notifications can do, and when there's no more need for them.
/// `show_accounts` opens their settings.
pub fn setup(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    stack: &adw::ViewStack,
    api: &Arc<JdApi>,
    show_accounts: impl Fn() + 'static,
) {
    let show_list = gio::SimpleAction::new(SHOW_LIST, Some(glib::VariantTy::STRING));
    show_list.connect_activate({
        let (window, stack) = (window.downgrade(), stack.downgrade());
        move |_, page| {
            let Some((window, stack)) = window.upgrade().zip(stack.upgrade()) else {
                return;
            };
            if let Some(page) = page.and_then(|page| page.str()).filter(|page| stack.child_by_name(page).is_some()) {
                stack.set_visible_child_name(page);
            }
            window.present();
        }
    });
    app.add_action(&show_list);
    for (name, show) in [
        (SHOW_FILE, package_info::show_in_files as fn(&adw::ApplicationWindow, PathBuf)),
        (OPEN_FILE, package_info::open_file),
    ] {
        let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
        let window = window.downgrade();
        action.connect_activate(move |_, file| {
            if let Some((window, file)) = window.upgrade().zip(file.and_then(|file| file.str())) {
                show(&window, PathBuf::from(file));
            }
        });
        app.add_action(&action);
    }

    type OnLinks = fn(&JdApi, &[i64]) -> anyhow::Result<()>;
    let on_links: [(&str, OnLinks); 6] = [
        (ADD_LINKS, |api, ids| api.move_linkgrabber_to_downloadlist(ids)),
        (START_LINKS, |api, ids| {
            let ids: Vec<u64> = ids.iter().map(|&id| id as u64).collect();
            api.start_linkgrabber_downloads(&ids).map(|_| ())
        }),
        (REMOVE_LINKS, |api, ids| api.remove_linkgrabber_links(ids)),
        (RETRY, |api, ids| api.resume_downloads(ids).and_then(|_| download_now(api, ids))),
        (DOWNLOAD_AGAIN, |api, ids| api.reset_downloads(ids).and_then(|_| download_now(api, ids))),
        (EXTRACT_AGAIN, |api, ids| api.start_extraction_now(ids, &[]).map(|_| ())),
    ];
    for (name, run) in on_links {
        let api = api.clone();
        let action = device_action(name, move |choice, ids| {
            // For JDownloader, none could be all of them.
            if ids.is_empty() {
                return;
            }
            let api = api.for_choice(choice);
            spawn::api_save(name, move || run(&api, &ids));
        });
        app.add_action(&action);
    }
    for (name, starts) in [(START, true), (STOP, false)] {
        let api = api.clone();
        let action = device_action(name, move |choice, _| {
            let api = api.for_choice(choice);
            spawn::api_save(name, move || {
                if starts { api.start_all_downloads() } else { api.stop_all_downloads() }.map(|_| ())
            });
        });
        app.add_action(&action);
    }
    let accounts = gio::SimpleAction::new(ACCOUNTS, None);
    accounts.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                window.present();
                show_accounts();
            }
        }
    });
    app.add_action(&accounts);
    let restart = gio::SimpleAction::new(RESTART_JDOWNLOADER, None);
    restart.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                let _ = gtk4::prelude::WidgetExt::activate_action(&window, "win.restart-jdownloader", None);
            }
        }
    });
    app.add_action(&restart);

    let withdraw_all = |app: &adw::Application| Kind::all().for_each(|kind| app.withdraw_notification(kind.id()));
    super::devices::on_change({
        let app = app.downgrade();
        move || {
            if let Some(app) = app.upgrade() {
                withdraw_all(&app);
            }
        }
    });
    window.connect_is_active_notify({
        let app = app.downgrade();
        move |window| {
            // They have been seen, or what they tell of is there.
            if let Some(app) = app.upgrade().filter(|_| window.is_active()) {
                withdraw_all(&app);
            }
        }
    });
    // There would be nobody to do what they offer.
    app.connect_shutdown(withdraw_all);
}

/// While JDownloader isn't downloading they would only wait. The others aren't started, as
/// it may have been stopped on purpose.
fn download_now(api: &JdApi, ids: &[i64]) -> anyhow::Result<()> {
    if api.get_toolbar_status()?.running { Ok(()) } else { api.force_downloads(ids, &[]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_original_device_can_handle_a_notification() {
        use std::{cell::RefCell, rc::Rc};
        for button in [Button::Stop, Button::Retry(vec![1, 2]), Button::SolveCaptcha(42)] {
            let received = Rc::new(RefCell::new(Vec::new()));
            let calls = received.clone();
            let action = device_action(button.action(), move |choice, ids| calls.borrow_mut().push((choice, ids)));
            let target = button.target().unwrap();
            let (instance, choice, ids) = target.get::<DeviceTarget>().unwrap();
            action.activate(Some(&("previous session", choice, &ids).to_variant()));
            action.activate(Some(&(instance, choice.wrapping_add(1), &ids).to_variant()));
            assert!(received.borrow().is_empty());
            action.activate(Some(&target));
            assert_eq!(*received.borrow(), [(remote::choice(), ids)]);
        }
    }

    #[test]
    fn only_some_names_are_listed() {
        let names: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(list_names(&names[..3]), "a, b, c");
        assert_eq!(list_names(&names), "a, b, c, …");
    }

    #[test]
    fn each_kind_has_its_own_setting() {
        let mut ids: Vec<&str> = Kind::all().map(Kind::id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), Kind::all().count());
        assert_eq!(Kind::all().count(), Kind::Background as usize + 1);
    }
}
