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

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::glib;

use crate::jd::api::direct::forget_if_asked;
use crate::jd::{has_update_to_install, JdApi, JdProcess};

use super::background;
use super::dialogs::WaitDialog;

/// Registers the bundled symbolic icons and the JDownloader image directories
/// into the GTK icon theme.
pub fn setup_icon_theme() {
    let mut candidates = vec![
        PathBuf::from("data/resources/icons"),
        PathBuf::from("data/resources/jd/images"),
        PathBuf::from("data/resources/jd/images/logo"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("data/resources/icons"));
            // Where `cargo` leaves it, if it isn't started from the folder of the project.
            candidates.push(exe_dir.join("../../data/resources/icons"));
            candidates.push(exe_dir.join("../share/gjdownloader/data/resources/icons"));
            candidates.push(exe_dir.join("data/resources/jd/images"));
            candidates.push(exe_dir.join("data/resources/jd/images/logo"));
            candidates.push(exe_dir.join("../share/gjdownloader/data/resources/jd/images"));
            candidates.push(exe_dir.join("../share/gjdownloader/data/resources/jd/images/logo"));
        }
    }
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        for c in candidates {
            if c.is_dir() {
                theme.add_search_path(&c);
            }
        }
    }
}

/// Injects application-level CSS rules.
pub fn setup_css() {
    let window_css = gtk4::CssProvider::new();
    window_css.load_from_string(include_str!("../../data/resources/css/window.css"));
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &window_css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    super::cells::row_progress::install_css();
}

/// Creates the main application window.
pub fn create_main_window(
    app: &adw::Application,
    is_dev: bool,
) -> adw::ApplicationWindow {
    gtk4::Window::set_default_icon_name("io.github.jsunyermias.gjdownloader");
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("gJDownloader")
        .default_width(1100)
        .default_height(super::details_place::window_height())
        .width_request(500)
        .height_request(300)
        .build();
    if is_dev {
        window.add_css_class("devel");
    }
    window
}

/// What the window shows until JDownloader is ready, or if it can't start.
pub struct StartPage {
    pub widget: adw::ToolbarView,
    status: adw::StatusPage,
    progress: gtk4::ProgressBar,
    retry: gtk4::Button,
    pulsing: Rc<Cell<bool>>,
}

impl StartPage {
    pub fn build(on_retry: impl Fn() + 'static) -> Self {
        let progress = gtk4::ProgressBar::new();
        progress.set_pulse_step(0.1);
        progress.set_size_request(260, -1);
        progress.set_halign(gtk4::Align::Center);
        let retry = gtk4::Button::with_label(tr!("Try Again").as_ref());
        retry.set_halign(gtk4::Align::Center);
        retry.add_css_class("pill");
        retry.add_css_class("suggested-action");
        retry.connect_clicked(move |_| on_retry());
        let actions = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        actions.append(&progress);
        actions.append(&retry);
        // With another one it may start.
        let change = gtk4::Button::with_label(tr!("Change Connection…").as_ref());
        change.set_halign(gtk4::Align::Center);
        change.set_margin_top(12);
        change.add_css_class("pill");
        retry.bind_property("visible", &change, "visible").sync_create().build();
        change.connect_clicked(|button| {
            let changed = crate::jd::connection::choose_for_next_start(None)
                .and_then(|()| Ok(button.activate_action("win.restart", None)?));
            if let Err(e) = changed {
                log::warn!("the connection couldn't be changed: {e:#}");
            }
        });
        actions.append(&change);

        let status = adw::StatusPage::new();
        status.set_child(Some(&actions));
        let widget = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_title(false);
        widget.add_top_bar(&header);
        widget.set_content(Some(&status));

        let page =
            Self { widget, status, progress, retry, pulsing: Rc::new(Cell::new(false)) };
        page.show_progress(tr!("Starting JDownloader…").as_ref(), -1.0);
        page
    }

    /// How far the start is, from 0 to 1, or less than 0 if it's not known.
    pub fn show_progress(&self, message: &str, fraction: f64) {
        self.status.set_icon_name(Some("io.github.jsunyermias.gjdownloader"));
        self.status.set_title("gJDownloader");
        self.status.set_description(Some(&glib::markup_escape_text(message)));
        self.progress.set_visible(true);
        self.retry.set_visible(false);
        if fraction >= 0.0 {
            self.pulsing.set(false);
            self.progress.set_fraction(fraction);
        } else if !self.pulsing.replace(true) {
            let (pulsing, progress) = (self.pulsing.clone(), self.progress.downgrade());
            glib::source::timeout_add_local(Duration::from_millis(250), move || {
                match progress.upgrade().filter(|_| pulsing.get()) {
                    Some(progress) => {
                        progress.pulse();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                }
            });
        }
    }

    pub fn show_error(&self, message: &str) {
        self.pulsing.set(false);
        self.status.set_icon_name(Some("dialog-warning-symbolic"));
        self.status.set_title(tr!("JDownloader Could Not Start").as_ref());
        self.status.set_description(Some(&glib::markup_escape_text(message)));
        self.progress.set_visible(false);
        self.retry.set_visible(true);
    }

    /// Once it's not shown anymore.
    pub fn finish(&self) {
        self.pulsing.set(false);
    }
}

/// Wires up the main window's close button to gracefully shut down JDownloader, or to keep
/// running in the background.
pub fn setup_close_handler(
    window: &adw::ApplicationWindow,
    api: Arc<JdApi>,
    process: Arc<Mutex<JdProcess>>,
) {
    let closing = Rc::new(Cell::new(false));
    window.connect_close_request({
        let window = window.clone();
        move |_| {
            if closing.get() {
                return glib::Propagation::Proceed;
            }
            if background::keep(&window) {
                return glib::Propagation::Stop;
            }
            closing.set(true);

            let remote = crate::jd::connection::is_remote();
            let message = if remote { tr!("Disconnecting…") } else { tr!("Waiting for JDownloader to exit...") };
            // There's nobody to tell if it's hidden.
            let wait = window.is_visible().then(|| WaitDialog::show(&window, message.as_ref()));

            let folder = process.try_lock().ok().and_then(|process| process.folder().map(ToOwned::to_owned));
            let (tx, rx) = async_channel::bounded(1);
            let api_thread = api.clone();
            let process_thread = process.clone();
            std::thread::spawn(move || {
                crate::gui::spawn::wait_for_pending(Duration::from_secs(3));
                if remote {
                    crate::jd::api::direct::remote::clear();
                    let _ = tx.try_send(());
                    return;
                }
                // It may be closed before JDownloader is up.
                let exiting = api_thread.system_exit().is_ok();
                if let Ok(mut p) = process_thread.lock() {
                    let folder = p.folder().map(ToOwned::to_owned);
                    let _ = p.close(exiting);
                    if let Some(Err(e)) = folder.filter(|_| !p.is_alive()).map(|folder| forget_if_asked(&folder)) {
                        log::warn!("the account couldn't be forgotten: {e:#}");
                    }
                }
                let _ = tx.try_send(());
            });

            let window2 = window.clone();
            glib::MainContext::default().spawn_local(async move {
                // If it takes longer than usual, it's because of that.
                const USUAL: Duration = Duration::from_secs(5);
                if glib::future_with_timeout(USUAL, rx.recv()).await.is_err() {
                    if let Some(wait) = wait.as_ref().filter(|_| folder.as_deref().is_some_and(has_update_to_install)) {
                        wait.set_detail(tr!("JDownloader is installing an update").as_ref());
                    }
                    let _ = rx.recv().await;
                }
                if let Some(wait) = wait {
                    wait.close();
                }
                window2.close();
            });

            glib::Propagation::Stop
        }
    });
}
