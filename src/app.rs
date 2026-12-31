use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::jd::connection;
use crate::jd::{JdApi, JdProcess, LogWatcher};

#[derive(Debug, Clone)]
pub enum JdMessage {
    Started,
    Login(PathBuf),
    RemoteLogin,
    Error(String),
    Status(String, f64),
}

pub fn start_jd(path: PathBuf, process: Arc<Mutex<JdProcess>>, tx: async_channel::Sender<JdMessage>) {
    let connection = connection::current();
    thread::spawn(move || {
        match process.lock().unwrap().start(&path, connection) {
            Ok(true) => {}
            Ok(false) => {
                let _ = tx.try_send(JdMessage::Login(path));
                return;
            }
            Err(e) => {
                let _ = tx.try_send(JdMessage::Error(e.to_string()));
                return;
            }
        }

        let api = JdApi::new();
        let log_root = path.parent().map(|p| p.join("logs")).unwrap_or_default();
        let watcher = LogWatcher::new(log_root);
        // It may have to download and install an update, so it's only given up on when it does nothing.
        let (start, mut active, mut size) = (Instant::now(), Instant::now(), 0);
        while active.elapsed() < Duration::from_secs(60) && start.elapsed() < Duration::from_secs(900) {
            let now = watcher.size();
            if std::mem::replace(&mut size, now) != now {
                active = Instant::now();
            }
            if let Some(st) = watcher.poll() {
                let _ = tx.try_send(JdMessage::Status(st.text, st.progress));
            }
            if api.is_ready() {
                let _ = tx.try_send(JdMessage::Started);
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }

        crate::jd::api::direct::clear();
        let _ = process.lock().unwrap().stop(false);
        let _ = tx.try_send(JdMessage::Error(
            tr!("JDownloader did not respond in time").to_string(),
        ));
    });
}
