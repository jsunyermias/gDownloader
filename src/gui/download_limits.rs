use std::cell::RefCell;
use crate::jd::connection::both;
use std::rc::Rc;
use std::sync::Arc;

use gtk4::glib;

use crate::jd::{GeneralSettings, JdApi};

/// The download limits shown in Settings > General.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DownloadLimits {
    pub max_chunks: i32,
    pub max_simultaneous: i32,
    pub max_simultaneous_per_host_enabled: bool,
    pub max_simultaneous_per_host: i32,
    pub speed_limit_enabled: bool,
    /// Bytes/s (JDownloader's own unit) — divide by 1024 for a KiB/s UI.
    pub speed_limit: i32,
    /// The one while the downloads are paused, which JDownloader slows down.
    pub pause_speed: i32,
}

type Change = Box<dyn FnOnce(&mut DownloadLimits)>;

struct Inner {
    /// `None` until JDownloader tells them.
    state: Option<DownloadLimits>,
    loading: bool,
    /// Those made before they were known.
    waiting: Vec<Change>,
    /// How many there have been.
    changes: u32,
    observers: Vec<Rc<dyn Fn(DownloadLimits)>>,
}

/// Single shared cache for [`DownloadLimits`], so every UI surface that
/// shows these settings reads and writes the same state instead of each
/// independently polling JDownloader (which never changes them on its
/// own — only gDownloader's own UI does, through [`Self::update`]).
#[derive(Clone)]
pub struct DownloadLimitsCache {
    api: GeneralSettings,
    inner: Rc<RefCell<Inner>>,
}

impl DownloadLimitsCache {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self {
            api: GeneralSettings::new(api),
            inner: Rc::new(RefCell::new(Inner {
                state: None,
                loading: false,
                waiting: Vec::new(),
                changes: 0,
                observers: Vec::new(),
            })),
        }
    }

    /// Registers `observer` to be called with the current values right
    /// away (or as soon as they're first loaded), and again every time
    /// [`Self::update`] changes them from *any* surface — this is how a
    /// surface that's currently visible (e.g. Settings > General left
    /// open) stays live-updated without needing to be re-shown first.
    /// Never unregistered — callers are expected to subscribe once from
    /// widgets that live for the whole app session, not from something
    /// rebuilt on every open.
    pub fn subscribe(&self, observer: impl Fn(DownloadLimits) + 'static) {
        let observer: Rc<dyn Fn(DownloadLimits)> = Rc::new(observer);
        let mut inner = self.inner.borrow_mut();
        inner.observers.push(observer.clone());
        if let Some(state) = inner.state {
            drop(inner);
            observer(state);
            return;
        }
        drop(inner);
        self.reload();
    }

    /// Reads them again, as they may have changed: JDownloader has started again or hasn't
    /// taken a change.
    pub fn reload(&self) {
        if !std::mem::replace(&mut self.inner.borrow_mut().loading, true) {
            self.load();
        }
    }

    fn load(&self) {
        let api = self.api.clone();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            // The very first load typically fires while building the UI, well before
            // JDownloader's own RemoteAPI is actually up, which may take minutes.
            while !api.is_ready() {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            // After what is yet to be written.
            super::spawn::api_after(move || {
                let _ = tx.try_send(read(&api));
            });
        });
        let this = self.clone();
        let changes = self.inner.borrow().changes;
        let asked = super::spawn::Unchanged::since_now();
        glib::MainContext::default().spawn_local(async move {
            let state = match rx.recv().await {
                // Unless one has been changed meanwhile, and this may be from before.
                Ok(Ok(state)) => {
                    (this.inner.borrow().changes == changes && asked.is_current()).then_some(state)
                },
                Ok(Err(e)) => {
                    log::warn!("the limits couldn't be read: {e:#}");
                    None
                }
                Err(_) => None,
            };
            let Some(state) = state else {
                glib::timeout_future(std::time::Duration::from_secs(1)).await;
                this.load();
                return;
            };
            let waiting = {
                let mut inner = this.inner.borrow_mut();
                inner.state = Some(state);
                inner.loading = false;
                std::mem::take(&mut inner.waiting)
            };
            this.notify_observers(state);
            super::busy::updated(super::busy::Part::Limits);
            for change in waiting {
                this.update(change);
            }
        });
    }

    fn notify_observers(&self, state: DownloadLimits) {
        let observers = self.inner.borrow().observers.clone();
        for observer in observers {
            observer(state);
        }
    }

    /// The one write accessor: applies `f` to the cached state, then
    /// persists to JDownloader exactly the fields `f` actually changed.
    pub fn update(&self, f: impl FnOnce(&mut DownloadLimits) + 'static) {
        let mut inner = self.inner.borrow_mut();
        let Some(old) = inner.state else {
            inner.waiting.push(Box::new(f));
            return;
        };
        let mut new = old;
        f(&mut new);
        inner.state = Some(new);
        inner.changes += u32::from(old != new);
        drop(inner);

        if old != new {
            self.notify_observers(new);
        }

        // Routed through `api_save` (rather than a bare `thread::spawn`) so
        // the app's shutdown handler can wait for this write to actually
        // land before asking JDownloader to exit — see
        // `crate::gui::spawn::wait_for_pending`.
        let api = self.api.clone();
        if old.max_chunks != new.max_chunks {
            let v = new.max_chunks;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_max_chunks_per_file(v));
        }
        if old.max_simultaneous != new.max_simultaneous {
            let v = new.max_simultaneous;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_max_simultane_downloads(v));
        }
        if old.max_simultaneous_per_host_enabled != new.max_simultaneous_per_host_enabled {
            let v = new.max_simultaneous_per_host_enabled;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_max_downloads_per_host_enabled(v));
        }
        if old.max_simultaneous_per_host != new.max_simultaneous_per_host {
            let v = new.max_simultaneous_per_host;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_max_simultane_downloads_per_host(v));
        }
        if old.speed_limit_enabled != new.speed_limit_enabled {
            let v = new.speed_limit_enabled;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_download_speed_limit_enabled(v));
        }
        if old.pause_speed != new.pause_speed {
            let v = new.pause_speed;
            let api = api.clone();
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_pause_speed(v));
        }
        if old.speed_limit != new.speed_limit {
            let v = new.speed_limit;
            crate::gui::spawn::api_save("a limit of the downloads", move || api.set_download_speed_limit(v));
        }
    }
}

fn read(api: &GeneralSettings) -> anyhow::Result<DownloadLimits> {
    let (max_chunks, (max_simultaneous, (per_host, speed))) = both(
        || api.get_max_chunks_per_file(),
        || {
            both(
                || api.get_max_simultane_downloads(),
                || {
                    both(
                        || both(|| api.get_max_downloads_per_host_enabled(), || api.get_max_simultane_downloads_per_host()),
                        || {
                            both(
                                || api.get_download_speed_limit_enabled(),
                                || both(|| api.get_download_speed_limit(), || api.get_pause_speed()),
                            )
                        },
                    )
                },
            )
        },
    );
    Ok(DownloadLimits {
        max_chunks: max_chunks?,
        max_simultaneous: max_simultaneous?,
        max_simultaneous_per_host_enabled: per_host.0?,
        max_simultaneous_per_host: per_host.1?,
        speed_limit_enabled: speed.0?,
        speed_limit: speed.1.0?,
        pause_speed: speed.1.1?,
    })
}
