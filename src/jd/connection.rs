//! How this program talks to JDownloader, which the user chooses the first time.

use std::sync::Mutex;

use crate::config;

const KEY: &str = "connection";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    /// Encrypted, with the account of the user. See [`super::api::direct`].
    MyJDownloader,
    Local,
    Remote,
    /// Without an account, as long as JDownloader has it. See [`super::api::deprecated`].
    DeprecatedApi,
}

impl Connection {
    fn name(self) -> &'static str {
        match self {
            Self::Local => "myjd_local",
            Self::Remote => "myjd_remote",
            Self::MyJDownloader => "my_jdownloader",
            Self::DeprecatedApi => "deprecated_api",
        }
    }

    fn named(name: &str) -> Option<Self> {
        [Self::MyJDownloader, Self::Local, Self::Remote, Self::DeprecatedApi].into_iter().find(|each| each.name() == name)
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
    choose_for_next_start(Some(connection));
    *CHOSEN.lock().unwrap() = Some(Some(connection));
}

/// Not for the JDownloader that is running, which still has to be told to close. With `None` it's
/// asked again.
pub fn choose_for_next_start(connection: Option<Connection>) {
    // The one of now, before it changes.
    chosen();
    config::set_string(KEY, connection.map_or("", Connection::name));
}

// Only used in the opt-in headless integration process. Never writes user settings.
#[cfg(test)]
pub(crate) fn with_remote_for_test<T>(check: impl FnOnce() -> T) -> T {
    let before = CHOSEN.lock().unwrap().replace(Some(Connection::Remote));
    let result = check();
    *CHOSEN.lock().unwrap() = before;
    result
}

#[cfg(test)]
mod tests {
    use super::Connection;

    #[test]
    fn names_are_read_back() {
        for each in [Connection::MyJDownloader, Connection::Local, Connection::Remote, Connection::DeprecatedApi] {
            assert_eq!(Connection::named(each.name()), Some(each));
        }
        assert_eq!(Connection::named(""), None);
    }
}
