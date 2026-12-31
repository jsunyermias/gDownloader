//! Keeps the user from doing anything while a JDownloader in another computer makes a change, and until
//! what it's like then is shown: it takes much longer than one in this computer, and what is done
//! meanwhile would be about what isn't there anymore.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::glib;

use crate::gui::dialogs::WaitDialog;
use crate::jd::api::direct::remote;

/// What is shown of JDownloader, which has to be read again after a change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Downloads,
    Links,
    Status,
    /// These two are only read again when there's another JDownloader.
    Limits,
    Settings,
}

/// How long to wait for what is shown to be updated, as JDownloader may have been closed.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long to wait for another change, as some of them are made one after the other.
const PAUSE: Duration = Duration::from_millis(150);

type Block = Rc<dyn Fn(bool)>;

#[derive(Default)]
struct State {
    window: Option<glib::WeakRef<adw::ApplicationWindow>>,
    block: Option<Block>,
    refresh: Vec<(Part, Rc<dyn Fn()>)>,
    /// How many changes are being made.
    changes: usize,
    /// If any of them was of something shown.
    is_old: bool,
    /// What is still to be read again.
    pending: Vec<Part>,
    /// The same of what isn't asked from here.
    settings: Vec<Part>,
    /// For those that wait to know if something has started since.
    turn: usize,
    wait: Option<WaitDialog>,
    then: Vec<Box<dyn FnOnce()>>,
}

impl State {
    fn is_done(&self) -> bool {
        self.pending.is_empty() && self.settings.is_empty()
    }

    fn begin(&mut self) {
        self.changes += 1;
        self.turn += 1;
        // It will be asked again, also if only the settings are missing: how long they are waited
        // for counts from then.
        self.is_old |= !self.is_done();
        self.pending.clear();
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn with<T>(run: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(run)
}

/// Calls `refresh` when `part` has to be read again, which has to call [`updated`] once it's shown.
pub fn on_refresh(part: Part, refresh: Rc<dyn Fn()>) {
    with(|state| state.refresh.push((part, refresh)));
}

/// `block` turns off what can be done without the mouse, and on again.
pub fn set_up(window: &adw::ApplicationWindow, block: impl Fn(bool) + 'static) {
    with(|state| {
        state.window = Some(window.downgrade());
        state.block = Some(Rc::new(block));
    });
    glib::MainContext::default().spawn_local(async {
        while let Ok(event) = remote::changes().recv().await {
            match event {
                remote::Change::Begun => {
                    with(State::begin);
                    show();
                }
                remote::Change::Ended { is_shown } => {
                    let (is_last, is_old) = with(|state| {
                        state.changes = state.changes.saturating_sub(1);
                        state.is_old |= is_shown;
                        (state.changes == 0, state.is_old)
                    });
                    if is_last && is_old {
                        refresh();
                    } else if is_last {
                        finish();
                    }
                }
            }
        }
    });
}

/// Shows that it's waiting for another JDownloader, whose settings are already being read, until all
/// that is shown is read, and calls `then`.
pub fn until_updated(then: impl FnOnce() + 'static) {
    with(|state| {
        state.then.push(Box::new(then));
        state.settings = vec![Part::Limits, Part::Settings];
    });
    show();
    if with(|state| state.changes == 0) {
        refresh();
    } else {
        with(|state| state.is_old = true);
    }
}

/// To call when what is shown is how JDownloader is now.
pub fn updated(part: Part) {
    let is_done = with(|state| {
        let was_pending = !state.is_done();
        state.pending.retain(|each| *each != part);
        state.settings.retain(|each| *each != part);
        was_pending && state.is_done() && state.changes == 0
    });
    if is_done {
        finish();
    }
}

fn refresh() {
    let (all, turn) = with(|state| {
        state.is_old = false;
        state.turn += 1;
        state.pending = state.refresh.iter().map(|(part, _)| *part).collect();
        (state.refresh.clone(), state.turn)
    });
    for (_, refresh) in all {
        refresh();
    }
    glib::timeout_add_local_once(PATIENCE, move || {
        let is_late = with(|state| {
            let is_late = state.turn == turn && !state.is_done();
            if is_late {
                state.pending.clear();
                state.settings.clear();
            }
            is_late
        });
        if is_late {
            finish();
        }
    });
}

fn show() {
    let (window, block) = with(|state| (state.window.as_ref().and_then(|window| window.upgrade()), state.block.clone()));
    let Some(window) = window.filter(|window| window.is_visible() && with(|state| state.wait.is_none())) else {
        return;
    };
    // A menu would stay over it.
    let focused = gtk4::prelude::RootExt::focus(&window);
    if let Some(menu) = focused.and_then(|focused| focused.ancestor(gtk4::Popover::static_type())) {
        if let Some(menu) = menu.downcast_ref::<gtk4::Popover>() {
            menu.popdown();
        }
    }
    if let Some(block) = block {
        block(true);
    }
    let wait = WaitDialog::show_spinner(&window);
    with(|state| state.wait = Some(wait));
}

fn finish() {
    let turn = with(|state| state.turn);
    glib::timeout_add_local_once(PAUSE, move || {
        let done = with(|state| {
            let is_done = state.turn == turn && state.changes == 0 && state.is_done();
            is_done.then(|| (state.wait.take(), std::mem::take(&mut state.then), state.block.clone()))
        });
        let Some((wait, then, block)) = done else { return };
        if let Some(wait) = wait {
            wait.close();
            if let Some(block) = block {
                block(false);
            }
        }
        for then in then {
            then();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_asks_again_for_whatever_is_missing() {
        for (pending, settings, is_old) in [
            (vec![], vec![], false),
            (vec![Part::Links], vec![], true),
            (vec![], vec![Part::Settings], true),
        ] {
            let mut state = State { pending, settings, ..Default::default() };
            state.begin();
            assert_eq!((state.is_old, state.changes, state.turn), (is_old, 1, 1));
            assert!(state.pending.is_empty());
        }
    }
}
