//! How this program talks to JDownloader, which the user chooses the first time.

use std::sync::Mutex;

use super::api::direct::FORGET_ACCOUNT;
use crate::config;

const KEY: &str = "connection";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    /// Encrypted, without an account. See [`super::api::direct::local`].
    Local,
    /// Encrypted, with the account of the user. See [`super::api::direct`].
    MyJDownloader,
    /// Without an account, as long as JDownloader has it. See [`super::api::deprecated`].
    DeprecatedApi,
    /// An existing device over the MyJDownloader HTTPS relay only.
    Remote,
}

impl Connection {
    fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::MyJDownloader => "my_jdownloader",
            Self::DeprecatedApi => "deprecated_api",
            Self::Remote => "my_jdownloader_remote",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::Local, Self::MyJDownloader, Self::DeprecatedApi, Self::Remote]
            .into_iter()
            .find(|each| each.name() == name)
    }
}

/// The outer `None` until it's read, as it's needed in each request.
static CHOSEN: Mutex<Option<Option<Connection>>> = Mutex::new(None);

/// `None` if it hasn't been chosen yet.
pub fn chosen() -> Option<Connection> {
    *CHOSEN
        .lock()
        .unwrap()
        .get_or_insert_with(|| config::get_string(KEY).and_then(|name| Connection::named(&name)))
}

/// The one to use if none has been chosen is that of MyJDownloader.
pub fn current() -> Connection {
    chosen().unwrap_or(Connection::MyJDownloader)
}

pub fn is_remote() -> bool {
    current() == Connection::Remote
}

pub fn choose(connection: Connection) {
    // It's asked again the next time if it can't be saved.
    if let Err(e) = choose_for_next_start(Some(connection)) {
        log::warn!("the connection couldn't be saved: {e}");
    }
    *CHOSEN.lock().unwrap() = Some(Some(connection));
}

/// Not for the JDownloader that is running, which still has to be told to close. With `None` it's
/// asked again.
pub fn choose_for_next_start(connection: Option<Connection>) -> anyhow::Result<()> {
    // The one of now, before it changes.
    chosen();
    config::try_set_strings(&[(KEY, connection.map_or("", Connection::name))])
}

/// The same with `None`, and the account of MyJDownloader is forgotten once JDownloader ends. Neither
/// is done if they can't be saved.
pub fn log_out_for_next_start() -> anyhow::Result<()> {
    chosen();
    config::try_set_strings(&[FORGET_ACCOUNT, (KEY, "")])
}

/// Whether what is asked from time to time should wait for the next one, as JDownloader is in another
/// computer and has yet to answer a lot.
pub fn is_crowded() -> bool {
    is_remote() && crate::jd::api::direct::remote::is_crowded()
}

/// Runs both at once if JDownloader is in another computer, as each answer takes a while to come,
/// and otherwise one after the other.
pub fn both<A: Send, B: Send>(first: impl FnOnce() -> A, second: impl FnOnce() -> B + Send) -> (A, B) {
    if !is_remote() {
        return (first(), second());
    }
    std::thread::scope(|scope| {
        let second = scope.spawn(second);
        let first = first();
        (first, second.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}

#[cfg(test)]
mod tests {
    use super::Connection;

    #[test]
    fn names_are_read_back() {
        for each in [Connection::Local, Connection::MyJDownloader, Connection::DeprecatedApi, Connection::Remote] {
            assert_eq!(Connection::named(each.name()), Some(each));
        }
        assert_eq!(Connection::named(""), None);
    }
}
