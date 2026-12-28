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

//! A dot that tells how JDownloader itself is, whatever its downloads do.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use gtk4::glib;
use gtk4::prelude::*;

use crate::jd::{JdApi, JdProcess};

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
}

#[derive(Clone)]
pub struct CoreDot {
    /// The circle around it.
    pub widget: gtk4::Box,
    dot: gtk4::Box,
    /// With `selected`, it makes the circle a pill.
    revealer: gtk4::Revealer,
    /// How many rows are selected.
    selected: gtk4::Label,
}

impl CoreDot {
    pub fn new() -> Self {
        let widget = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        widget.set_halign(gtk4::Align::Start);
        widget.set_valign(gtk4::Align::End);
        widget.add_css_class("core-status");
        let dot = gtk4::Box::builder().accessible_role(gtk4::AccessibleRole::Img).build();
        dot.set_valign(gtk4::Align::Center);
        widget.append(&dot);
        let selected = gtk4::Label::new(None);
        selected.add_css_class("numeric");
        let revealer = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::SlideRight)
            .child(&selected)
            .build();
        widget.append(&revealer);
        let dot = Self { widget, dot, revealer, selected };
        dot.show(CoreStatus::Changing);
        dot
    }

    fn show(&self, status: CoreStatus) {
        let description = status.description();
        self.dot.set_css_classes(&["core-dot", status.css_class()]);
        self.dot.update_property(&[gtk4::accessible::Property::Label(&description)]);
        self.widget.set_tooltip_text(Some(&description));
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
                if let Some(selection) = selection {
                    let count = selection.selection().size();
                    this.selected.set_text(tr!("{n} selected" | "{n} selected" % count).as_ref());
                    this.widget.add_css_class("selecting");
                } else {
                    // It keeps the text while it shrinks.
                    this.widget.remove_css_class("selecting");
                }
                this.revealer.set_reveal_child(selection.is_some());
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

    /// Keeps it up to date from now on.
    pub fn watch(&self, api: Arc<JdApi>, process: Arc<Mutex<JdProcess>>) {
        let (tx, rx) = async_channel::unbounded();
        std::thread::spawn(move || {
            let mut watch = Watch::default();
            let mut last = None;
            loop {
                let status = watch.check(&api, &process);
                if last.replace(status) != Some(status) && tx.send_blocking(status).is_err() {
                    return;
                }
                std::thread::sleep(PERIOD);
            }
        });
        let dot = self.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Ok(status) = rx.recv().await {
                dot.show(status);
            }
        });
    }
}

#[derive(Default)]
struct Watch {
    /// When it was started, and whether that process is the one that's running, as it
    /// replaces itself by another one to update.
    run: Option<(Instant, bool)>,
    /// When this run was first seen.
    since: Option<Instant>,
    answered: Option<Instant>,
}

impl Watch {
    fn check(&mut self, api: &JdApi, process: &Mutex<JdProcess>) -> CoreStatus {
        let (run, alive) = match process.try_lock() {
            Ok(mut process) => (process.run(), process.is_alive()),
            // It's locked for as long as it takes to start or to close.
            Err(TryLockError::WouldBlock) => return CoreStatus::Changing,
            Err(TryLockError::Poisoned(_)) => return CoreStatus::Trouble,
        };
        if run.is_none() {
            // It has to be downloaded first.
            return CoreStatus::Changing;
        }
        if self.run != run {
            *self = Self { run, since: Some(Instant::now()), answered: None };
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
