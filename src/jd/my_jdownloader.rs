use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use crate::jd::JdApi;

const SETTINGS: &str = "org.jdownloader.api.myjdownloader.MyJDownloaderSettings";
/// How long it takes to connect, at most.
const TIMEOUT: Duration = Duration::from_secs(25);

/// Whether there's an account, once it's known. JDownloader only waits for the answer to a
/// captcha if there is.
static HAS_ACCOUNT: Mutex<Option<bool>> = Mutex::new(None);
/// Until when what JDownloader says of the connection is told where the user logs in,
/// rather than with the notice that it has for it.
static QUIET_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// How long the notice may take to come once it's known.
const NOTICE_DELAY: Duration = Duration::from_secs(5);

/// What keeps JDownloader from connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MyJdError {
    BadLogins,
    Unconfirmed,
    Outdated,
    /// It keeps trying.
    Offline,
}

impl MyJdError {
    /// Whether it won't connect until the user does something.
    pub fn is_final(self) -> bool {
        self != Self::Offline
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyJdStatus {
    pub email: String,
    pub error: Option<MyJdError>,
}

/// The account of MyJDownloader that JDownloader connects to.
#[derive(Clone)]
pub struct MyJDownloader {
    api: Arc<JdApi>,
}

impl MyJDownloader {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    /// `None` if there's no account.
    pub fn status(&self) -> Result<Option<MyJdStatus>> {
        let email = self.api.get_config(SETTINGS, "email")?;
        let email = email.as_str().unwrap_or_default().to_string();
        *HAS_ACCOUNT.lock().unwrap() = Some(!email.is_empty());
        if email.is_empty() {
            return Ok(None);
        }
        Ok(Some(MyJdStatus { email, error: error_of(&self.api.get_config(SETTINGS, "latesterror")?) }))
    }

    /// Blocks until JDownloader connects, or it's known that it can't. The account is only
    /// kept if it's right, or it can't be told.
    pub fn log_in(&self, email: &str, password: &str) -> Result<Option<MyJdError>> {
        *QUIET_UNTIL.lock().unwrap() = Some(Instant::now() + TIMEOUT * 2);
        let result = self.connect(email, password);
        if !matches!(&result, Ok(error) if error.is_none_or(|error| !error.is_final())) {
            if let Err(e) = self.log_out() {
                log::warn!("couldn't forget the account of MyJDownloader: {e}");
            }
        }
        *QUIET_UNTIL.lock().unwrap() = Some(Instant::now() + NOTICE_DELAY);
        result
    }

    fn connect(&self, email: &str, password: &str) -> Result<Option<MyJdError>> {
        self.api.set_secret_config(SETTINGS, "null", "email", &json!(email))?;
        self.api.set_secret_config(SETTINGS, "null", "password", &json!(password))?;
        // It's set once it's known.
        self.api.set_config(SETTINGS, "latesterror", &json!("UNKNOWN"))?;
        self.restart()?;
        *HAS_ACCOUNT.lock().unwrap() = Some(true);
        let start = Instant::now();
        while start.elapsed() < TIMEOUT {
            std::thread::sleep(Duration::from_millis(500));
            let state = self.api.get_config(SETTINGS, "latesterror")?;
            if state != "UNKNOWN" {
                return Ok(error_of(&state));
            }
        }
        Ok(Some(MyJdError::Offline))
    }

    pub fn log_out(&self) -> Result<()> {
        self.api.set_secret_config(SETTINGS, "null", "email", &Value::Null)?;
        self.api.set_secret_config(SETTINGS, "null", "password", &Value::Null)?;
        self.restart()?;
        *HAS_ACCOUNT.lock().unwrap() = Some(false);
        Ok(())
    }

    /// JDownloader only looks at the account when this changes. It connects, or
    /// disconnects if there's none, when it's turned on.
    fn restart(&self) -> Result<()> {
        self.api.set_config(SETTINGS, "autoconnectenabledv2", &json!(false))?;
        self.api.set_config(SETTINGS, "autoconnectenabledv2", &json!(true))?;
        Ok(())
    }
}

/// Whether there's an account, if it's known.
pub fn has_account() -> Option<bool> {
    *HAS_ACCOUNT.lock().unwrap()
}

/// To call when JDownloader starts, as the user may have changed it in its own window.
pub fn forget_account() {
    *HAS_ACCOUNT.lock().unwrap() = None;
}

/// Whether the user is, or was just now, logging in from here.
pub fn is_logging_in() -> bool {
    QUIET_UNTIL.lock().unwrap().is_some_and(|until| Instant::now() < until)
}

fn error_of(state: &Value) -> Option<MyJdError> {
    match state.as_str().unwrap_or("NONE") {
        "NONE" => None,
        "BAD_LOGINS" | "EMAIL_INVALID" => Some(MyJdError::BadLogins),
        "ACCOUNT_UNCONFIRMED" => Some(MyJdError::Unconfirmed),
        "OUTDATED" => Some(MyJdError::Outdated),
        _ => Some(MyJdError::Offline),
    }
}
