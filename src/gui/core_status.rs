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

//! A dot that tells how JDownloader itself is, whatever its downloads do, with a menu to
//! restart it.

use std::path::PathBuf;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use gtk4::{gio, glib};
use adw::prelude::*;

use crate::gui::context_menu::{set_icon, show_icons};
use crate::gui::window_scale;
use crate::jd::connection::{self, Connection};
use crate::jd::{has_update_to_install, JdApi, JdProcess};

/// How often it's checked.
const PERIOD: Duration = Duration::from_secs(2);
/// For how long it can go without answering before it's taken for dead.
const PATIENCE: Duration = Duration::from_secs(30);
/// The same, since it was started. Longer, as it may have to update itself.
const START_PATIENCE: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoreStatus {
    Fine,
    /// Starting or closing.
    Changing,
    /// It's running, but doesn't answer.
    Trouble,
    Down,
}

impl CoreStatus {
    /// `alive` is whether it's running, `answered` how long ago it did for the last
    /// time since it was started, and `started` how long ago that was.
    fn when_silent(alive: bool, answered: Option<Duration>, started: Duration) -> Self {
        match answered {
            _ if !alive => Self::Down,
            None if started < START_PATIENCE => Self::Changing,
            Some(ago) if ago < PATIENCE => Self::Trouble,
            _ => Self::Down,
        }
    }

    fn css_class(self) -> &'static str {
        match self {
            Self::Fine => "fine",
            Self::Changing => "changing",
            Self::Trouble => "trouble",
            Self::Down => "down",
        }
    }

    fn description(self) -> String {
        match self {
            Self::Fine => tr!("JDownloader is working"),
            Self::Changing => tr!("JDownloader is starting or closing"),
            Self::Trouble => tr!("JDownloader is not responding"),
            Self::Down => tr!("JDownloader is not running"),
        }
        .to_string()
    }

    /// The same where it's already known to be about JDownloader.
    fn short_description(self) -> String {
        match self {
            Self::Fine => tr!("Working"),
            Self::Changing => tr!("Starting or closing"),
            Self::Trouble => tr!("Not responding"),
            Self::Down => tr!("Not running"),
        }
        .to_string()
    }
}

#[derive(Clone)]
pub struct CoreDot {
    /// Its button, which opens the menu.
    pub widget: gtk4::MenuButton,
    /// The speed of the downloads and how many rows are selected, next to the button. They aren't
    /// part of it.
    pub notes: gtk4::Box,
    speed: (gtk4::Revealer, gtk4::Label),
    count: gtk4::Revealer,
    selected: gtk4::Label,
    dot: gtk4::Box,
    /// The same as the dot, in the menu.
    status: gtk4::Label,
    /// The dot and the text of the row in the settings.
    row: (gtk4::Box, gtk4::Label),
}

impl CoreDot {
    pub fn new() -> Self {
        let circle = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        circle.add_css_class("core-status");
        let dot = gtk4::Box::builder().accessible_role(gtk4::AccessibleRole::Img).build();
        dot.set_valign(gtk4::Align::Center);
        circle.append(&dot);
        let note = |transition: gtk4::RevealerTransitionType| {
            let label = gtk4::Label::new(None);
            label.set_css_classes(&["corner-note", "numeric"]);
            let revealer =
                gtk4::Revealer::builder().transition_type(transition).transition_duration(200).child(&label).build();
            (revealer, label)
        };
        // It leaves its place to the other one.
        let speed = note(gtk4::RevealerTransitionType::SlideRight);
        let (count, selected) = note(gtk4::RevealerTransitionType::Crossfade);
        // The rows below them can be clicked.
        let notes = gtk4::Box::builder()
            .halign(gtk4::Align::Start)
            .valign(gtk4::Align::End)
            .can_target(false)
            .css_classes(["corner-notes"])
            .build();
        notes.append(&speed.0);
        notes.append(&count);
        let status = gtk4::Label::builder().xalign(0.0).build();
        let widget = gtk4::MenuButton::builder()
            .child(&circle)
            .popover(&menu(&status))
            .direction(gtk4::ArrowType::Up)
            .halign(gtk4::Align::Start)
            .valign(gtk4::Align::End)
            .css_classes(["core-button"])
            .build();
        let row_dot = gtk4::Box::builder().valign(gtk4::Align::Center).build();
        let row_text = gtk4::Label::new(None);
        let dot = Self { widget, notes, speed, count, selected, dot, status, row: (row_dot, row_text) };
        dot.show(CoreStatus::Changing);
        dot
    }

    fn show(&self, status: CoreStatus) {
        let description = status.description();
        self.dot.set_css_classes(&["core-dot", status.css_class()]);
        self.status.set_css_classes(&["core-menu-status", status.css_class()]);
        self.dot.update_property(&[gtk4::accessible::Property::Label(&description)]);
        self.status.set_label(&description);
        self.widget.set_tooltip_text(Some(&description));
        let (dot, text) = &self.row;
        dot.set_css_classes(&["core-dot", status.css_class()]);
        text.set_label(&status.short_description());
    }

    /// The same in the settings, with what chooses, opens and restarts JDownloader. Only once, as it
    /// has the widgets that are kept up to date.
    pub fn settings_group(&self, device: &adw::ComboRow) -> adw::PreferencesGroup {
        let status = adw::ActionRow::builder().title(tr!("Status").to_string()).build();
        let (dot, text) = &self.row;
        let suffix = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        suffix.append(dot);
        suffix.append(text);
        status.add_suffix(&suffix);

        let buttons = gtk4::Box::builder()
            .homogeneous(true)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let open = gtk4::Button::builder().action_name("win.open-jdownloader").build();
        let restart = gtk4::Button::builder().label(tr!("Restart").to_string()).action_name("win.restart-jdownloader").build();
        buttons.append(&open);
        buttons.append(&restart);
        buttons.connect_map(move |_| {
            let remote = connection::is_remote();
            open.set_label(&if remote { tr!("Open MyJDownloader") } else { tr!("Open") });
            restart.set_visible(!remote);
        });
        let buttons = adw::PreferencesRow::builder().activatable(false).focusable(false).child(&buttons).build();
        // The one in another computer has no window here.
        let scale = window_scale::row();

        let group = adw::PreferencesGroup::builder().title("JDownloader").build();
        group.add(device);
        group.add(&status);
        group.add(&scale);
        group.add(&buttons);
        group.connect_map(move |_| scale.set_visible(!connection::is_remote()));
        group
    }

    /// Shows the speed of all the downloads, or nothing if there are none.
    pub fn show_speed(&self, speed: Option<&str>) {
        let (revealer, label) = &self.speed;
        // Otherwise it keeps the text while it disappears.
        if let Some(speed) = speed {
            label.set_text(speed);
        }
        revealer.set_reveal_child(speed.is_some());
    }

    /// Tells how many rows are selected in the list that `stack` shows, while its button
    /// to select is active. `lists` have the name of their page.
    pub fn count_selected(
        &self,
        stack: &adw::ViewStack,
        lists: Vec<(&'static str, gtk4::ToggleButton, gtk4::MultiSelection)>,
    ) {
        let update = {
            let (this, stack, lists) = (self.clone(), stack.downgrade(), lists.clone());
            move || {
                let page = stack.upgrade().and_then(|stack| stack.visible_child_name());
                let shown = lists.iter().find(|(name, ..)| page.as_deref() == Some(*name));
                let selection = shown.filter(|(_, select, _)| select.is_active()).map(|(.., selection)| selection);
                // Otherwise it keeps the text while it disappears.
                if let Some(selection) = selection {
                    let count = selection.selection().size();
                    this.selected.set_text(tr!("{n} selected" | "{n} selected" % count).as_ref());
                }
                this.count.set_reveal_child(selection.is_some());
            }
        };
        // Once the list is done updating, as its rows are unselected and selected again.
        let scheduled = Rc::new(Cell::new(false));
        let schedule = move || {
            if scheduled.replace(true) {
                return;
            }
            let (update, scheduled) = (update.clone(), scheduled.clone());
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                scheduled.set(false);
                update();
                glib::ControlFlow::Break
            });
        };
        for (_, select, selection) in &lists {
            let on_toggled = schedule.clone();
            select.connect_toggled(move |_| on_toggled());
            let on_selected = schedule.clone();
            selection.connect_selection_changed(move |_, _, _| on_selected());
            let on_items = schedule.clone();
            selection.connect_items_changed(move |_, _, _, _| on_items());
        }
        stack.connect_visible_child_name_notify(move |_| schedule());
    }

    /// Keeps it up to date from now on. Tells `on_replace` when JDownloader starts itself again, as it
    /// does to update, and when it's over, and `on_install` the same about installing an update.
    pub fn watch(
        &self,
        api: Arc<JdApi>,
        process: Arc<Mutex<JdProcess>>,
        on_replace: impl Fn(bool) + 'static,
        on_install: impl Fn(bool) + 'static,
    ) {
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let mut watch = Watch::default();
            let mut last = None;
            loop {
                let status = watch.check(&api, &process);
                let is_changing = status == CoreStatus::Changing;
                let status = (status, is_changing && watch.is_replacing(), is_changing && watch.is_installing());
                if last.replace(status) != Some(status) && tx.send_blocking(status).is_err() {
                    return;
                }
                std::thread::sleep(PERIOD);
            }
        });
        let dot = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let (mut was_replacing, mut was_installing) = (false, false);
            while let Ok((status, is_replacing, is_installing)) = rx.recv().await {
                dot.show(status);
                if std::mem::replace(&mut was_replacing, is_replacing) != is_replacing {
                    on_replace(is_replacing);
                }
                if std::mem::replace(&mut was_installing, is_installing) != is_installing {
                    on_install(is_installing);
                }
            }
        });
    }
}

/// What restarts JDownloader and the program, and how the former is.
fn menu(status: &gtk4::Label) -> gtk4::PopoverMenu {
    let (informs, restarts) = (gio::Menu::new(), gio::Menu::new());
    let item = gio::MenuItem::new(None, None);
    item.set_attribute_value("custom", Some(&"status".to_variant()));
    informs.append_item(&item);
    // The last one has a paler icon.
    for (label, action) in [
        (tr!("Restart JDownloader"), "win.restart-jdownloader"),
        (tr!("Restart gJDownloader"), "win.restart"),
    ] {
        let item = gio::MenuItem::new(Some(label.as_ref()), Some(action));
        set_icon(&item, "view-refresh-symbolic");
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        restarts.append_item(&item);
    }
    let model = gio::Menu::new();
    model.append_section(None, &restarts);
    model.append_section(None, &informs);
    let popover = gtk4::PopoverMenu::from_model(Some(&model));
    let row = gtk4::Box::builder().spacing(10).css_classes(["core-menu-row"]).build();
    row.append(&connection_icon());
    row.append(status);
    popover.add_child(&row, "status");
    popover.add_css_class("core-menu");
    popover.connect_map(show_icons);
    // For the arrow to reach the dot, past the round corner.
    popover.set_halign(gtk4::Align::Start);
    popover.set_offset(-10, 0);
    popover
}

const MY_JDOWNLOADER: &[u8] = include_bytes!("../../data/resources/jd/images/logo/myjdownloader.png");

/// How the program talks to JDownloader, as tall as the text. Each time that it's shown, as it may be chosen later.
fn connection_icon() -> gtk4::Image {
    let icon = gtk4::Image::builder().pixel_size(14).margin_start(1).build();
    icon.connect_map(|icon| {
        let description = match connection::current() {
            Connection::Local => {
                icon.set_icon_name(Some("computer-symbolic"));
                tr!("Local Connection").to_string()
            }
            Connection::MyJDownloader => {
                icon.set_from_gicon(&gio::BytesIcon::new(&glib::Bytes::from_static(MY_JDOWNLOADER)));
                "MyJDownloader".to_string()
            }
            Connection::Remote => {
                icon.set_icon_name(Some("network-server-symbolic"));
                tr!("MyJDownloader Remote").to_string()
            }
            Connection::DeprecatedApi => {
                icon.set_icon_name(Some("gdl-code-symbolic"));
                icon.add_css_class("deprecated-api");
                tr!("Deprecated API").to_string()
            }
        };
        icon.set_tooltip_text(Some(&description));
        icon.update_property(&[gtk4::accessible::Property::Label(&description)]);
    });
    icon
}

#[derive(Default)]
struct Watch {
    /// When it was started, and the process that has replaced that one, as it does to update.
    run: Option<(Instant, Option<u32>)>,
    /// When this run was first seen.
    since: Option<Instant>,
    answered: Option<Instant>,
    folder: Option<PathBuf>,
}

impl Watch {
    /// If it's starting or closing, which is when it does it.
    fn is_installing(&self) -> bool {
        self.folder.as_deref().is_some_and(has_update_to_install)
    }

    /// Whether another process has taken the place of the one that was started, and isn't ready.
    fn is_replacing(&self) -> bool {
        self.run.is_some_and(|(_, replaced_by)| replaced_by.is_some()) && self.answered.is_none()
    }

    fn check(&mut self, api: &JdApi, process: &Mutex<JdProcess>) -> CoreStatus {
        if connection::is_remote() {
            return if crate::jd::api::direct::remote::device_name().is_none() {
                CoreStatus::Changing
            } else if api.is_ready() {
                CoreStatus::Fine
            } else {
                CoreStatus::Trouble
            };
        }
        let (run, alive) = match process.try_lock() {
            Ok(mut process) => {
                self.folder = process.folder().map(Into::into);
                (process.run(), process.is_alive())
            }
            // It's locked for as long as it takes to start or to close.
            Err(TryLockError::WouldBlock) => return CoreStatus::Changing,
            Err(TryLockError::Poisoned(_)) => return CoreStatus::Trouble,
        };
        if run.is_none() {
            // It has to be downloaded first.
            return CoreStatus::Changing;
        }
        if self.run != run {
            *self = Self { run, since: Some(Instant::now()), answered: None, folder: self.folder.take() };
        }
        if api.is_ready() {
            self.answered = Some(Instant::now());
            return CoreStatus::Fine;
        }
        let started = self.since.map_or(Duration::ZERO, |since| since.elapsed());
        CoreStatus::when_silent(alive, self.answered.map(|at| at.elapsed()), started)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_silences_apart() {
        let secs = Duration::from_secs;
        let status = CoreStatus::when_silent;
        assert_eq!(status(true, None, secs(20)), CoreStatus::Changing);
        assert_eq!(status(true, None, secs(600)), CoreStatus::Down);
        assert_eq!(status(true, Some(secs(4)), secs(600)), CoreStatus::Trouble);
        assert_eq!(status(true, Some(secs(60)), secs(600)), CoreStatus::Down);
        assert_eq!(status(false, Some(secs(1)), secs(600)), CoreStatus::Down);
    }
}
