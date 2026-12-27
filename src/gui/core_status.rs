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
    pub widget: gtk4::Box,
}

impl CoreDot {
    pub fn new() -> Self {
        let widget = gtk4::Box::builder().accessible_role(gtk4::AccessibleRole::Img).build();
        widget.set_valign(gtk4::Align::Center);
        let dot = Self { widget };
        dot.show(CoreStatus::Changing);
        dot
    }

    fn show(&self, status: CoreStatus) {
        let description = status.description();
        self.widget.set_css_classes(&["core-dot", status.css_class()]);
        self.widget.update_property(&[gtk4::accessible::Property::Label(&description)]);
        self.widget.set_tooltip_text(Some(&description));
    }

    /// Keeps `dots` up to date from now on.
    pub fn watch(dots: Vec<Self>, api: Arc<JdApi>, process: Arc<Mutex<JdProcess>>) {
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
        glib::MainContext::default().spawn_local(async move {
            while let Ok(status) = rx.recv().await {
                for dot in &dots {
                    dot.show(status);
                }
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
