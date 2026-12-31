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

use crate::jd::api::direct::remote;
use crate::jd::connection;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

/// Count of `api_fire` background writes still in flight, so
/// [`wait_for_pending`] can let them finish before JDownloader is asked to
/// shut down (see its own doc comment for why that race matters).
fn pending() -> &'static AtomicUsize {
    static PENDING: OnceLock<AtomicUsize> = OnceLock::new();
    PENDING.get_or_init(|| AtomicUsize::new(0))
}

/// How many times [`api_fire`] has been called.
static FIRED: AtomicUsize = AtomicUsize::new(0);

/// Tells whether something is written meanwhile, or another JDownloader is chosen, so that what was read may be old.
pub struct Unchanged {
    fired: usize,
    device: usize,
    step: usize,
}

impl Unchanged {
    pub fn since_now() -> Self {
        Self { fired: FIRED.load(Ordering::SeqCst), device: remote::choice(), step: remote::step() }
    }

    pub fn is_true(&self) -> bool {
        self.is_current() && pending().load(Ordering::SeqCst) == 0 && FIRED.load(Ordering::SeqCst) == self.fired
    }

    /// Whether it's still about the same JDownloader and, if it's in another computer, without a
    /// change since then.
    pub fn is_current(&self) -> bool {
        self.device == remote::choice() && self.step == remote::step()
    }
}

/// Runs a blocking operation in a background thread (fire-and-forget), after all the
/// previous ones: of two changes of the same setting, the last one has to stay.
///
/// Use this for API `set_*` calls where the result doesn't need to update the UI.
pub fn api_fire<F>(work: F)
where
    F: FnOnce() + Send + 'static,
{
    pending().fetch_add(1, Ordering::SeqCst);
    FIRED.fetch_add(1, Ordering::SeqCst);
    let is_queued = api_after(move || {
        // Also if it panics.
        let _done = Done;
        work();
    });
    if !is_queued {
        pending().fetch_sub(1, Ordering::SeqCst);
    }
}

struct Done;

impl Drop for Done {
    fn drop(&mut self) {
        pending().fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs what only reads after the changes that are yet to be made. Tells whether it will.
pub fn api_after(work: impl FnOnce() + Send + 'static) -> bool {
    type Work = Box<dyn FnOnce() + Send>;
    static QUEUE: OnceLock<mpsc::Sender<Work>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (queue, works) = mpsc::channel::<Work>();
        std::thread::spawn(move || {
            for work in works {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
                    log::error!("a change couldn't be made");
                }
            }
        });
        queue
    });
    queue.send(Box::new(work)).is_ok()
}

/// What JDownloader answers to a change.
pub trait Answer {
    fn is_done(&self) -> bool;
}

impl Answer for () {
    fn is_done(&self) -> bool {
        true
    }
}

/// Whether it has taken it.
impl Answer for bool {
    fn is_done(&self) -> bool {
        *self
    }
}

/// Like [`api_fire`], for what the user does, who is told if it fails. `what` is for the log.
pub fn api_save<A: Answer>(what: &'static str, work: impl FnOnce() -> anyhow::Result<A> + Send + 'static) {
    // From now, as it may read something first.
    let changing = connection::is_remote().then(|| remote::Changing::begin(false));
    api_fire(move || {
        match work() {
            Ok(answer) if answer.is_done() => {}
            Ok(_) => failed(what, "JDownloader refused it"),
            Err(e) => failed(what, format!("{e:#}")),
        }
        drop(changing);
    });
}

fn failures() -> &'static (async_channel::Sender<()>, async_channel::Receiver<()>) {
    static FAILURES: OnceLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> = OnceLock::new();
    // One is enough for several at once.
    FAILURES.get_or_init(|| async_channel::bounded(1))
}

/// Tells the user that something that they did hasn't been done.
pub fn failed(what: &str, why: impl std::fmt::Display) {
    log::warn!("{what}: {why}");
    let _ = failures().0.try_send(());
}

/// Calls `tell` in the GTK main thread each time that something has [`failed`].
pub fn on_failed(tell: impl Fn() + 'static) {
    gtk4::glib::MainContext::default().spawn_local(async move {
        while failures().1.recv().await.is_ok() {
            tell();
        }
    });
}

/// Blocks the calling thread until every in-flight [`api_fire`] write has
/// completed, or `timeout` elapses. Tells whether they have.
///
/// JDownloader delays config writes to disk when running headless (how
/// gDownloader always launches it) and only flushes them on its own
/// graceful shutdown — see [`crate::jd::JdProcess::stop`]. But a setting
/// changed right before the window is closed is written via a detached
/// `api_fire` background thread that isn't guaranteed to have even sent
/// its HTTP request yet by the time the close handler asks JDownloader to
/// exit, let alone finished — silently dropping that last change. Call
/// this right before `JdApi::system_exit` to close that race.
pub fn wait_for_pending(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while pending().load(Ordering::SeqCst) > 0 {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Runs a blocking operation in a background thread, then calls `on_done` on
/// the GTK main thread with the result.
///
/// Use this when the API result must update the UI (e.g. triggering a refresh).
pub fn api_call<F, T, C>(work: F, on_done: C)
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
    C: FnOnce(T) + 'static,
{
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.try_send(work());
    });
    gtk4::glib::MainContext::default().spawn_local(async move {
        if let Ok(result) = rx.recv().await {
            on_done(result);
        }
    });
}

/// Like [`api_call`], for what is read of JDownloader: `on_done` isn't called if another one has been
/// chosen meanwhile, when [`super::devices::on_change`] has already asked for it again.
pub fn api_read<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, on_done: impl FnOnce(T) + 'static) {
    let choice = remote::choice();
    api_call(work, move |result| {
        if choice == remote::choice() {
            on_done(result);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn changes_are_made_in_order() {
        let made: Arc<Mutex<Vec<i32>>> = Arc::default();
        let unchanged = Unchanged::since_now();
        for n in 0..20 {
            let made = made.clone();
            api_fire(move || {
                // The first ones take longer.
                std::thread::sleep(Duration::from_millis(20 - n as u64));
                assert!(n != 3, "one that goes wrong doesn't stop the others");
                made.lock().unwrap().push(n);
            });
        }
        assert!(!unchanged.is_true());
        assert!(!wait_for_pending(Duration::ZERO), "there are some left");
        assert!(wait_for_pending(Duration::from_secs(10)));
        assert_eq!(*made.lock().unwrap(), (0..20).filter(|n| *n != 3).collect::<Vec<_>>());
        assert!(!unchanged.is_true());
    }

    #[test]
    fn failures_are_told_once() {
        api_save("nothing", || Ok(()));
        api_save("a setting", || Ok(false));
        api_save("another", || -> anyhow::Result<()> { anyhow::bail!("no answer") });
        wait_for_pending(Duration::from_secs(10));
        assert!(failures().1.try_recv().is_ok());
        assert!(failures().1.try_recv().is_err());
    }
}
