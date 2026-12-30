use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{json, Value};

use crate::jd::JdApi;

const SETTINGS: &str = "org.jdownloader.api.myjdownloader.MyJDownloaderSettings";
/// Whether there's an account, once it's known. JDownloader only waits for the answer to a
/// captcha if there is.
static HAS_ACCOUNT: Mutex<Option<bool>> = Mutex::new(None);
/// What keeps JDownloader from connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MyJdError {
    BadLogins,
    Unconfirmed,
    Outdated,
    /// It keeps trying.
    Offline,
}

impl std::fmt::Display for MyJdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for MyJdError {}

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

    pub fn log_out(&self) -> Result<()> {
        self.api.set_secret_config(SETTINGS, "null", "email", &Value::Null)?;
        self.api.set_secret_config(SETTINGS, "null", "password", &Value::Null)?;
        self.api.set_config(SETTINGS, "autoconnectenabledv2", &json!(false))?;
        *HAS_ACCOUNT.lock().unwrap() = Some(false);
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

fn error_of(state: &Value) -> Option<MyJdError> {
    match state.as_str().unwrap_or("NONE") {
        "NONE" => None,
        "BAD_LOGINS" | "EMAIL_INVALID" => Some(MyJdError::BadLogins),
        "ACCOUNT_UNCONFIRMED" => Some(MyJdError::Unconfirmed),
        "OUTDATED" => Some(MyJdError::Outdated),
        _ => Some(MyJdError::Offline),
    }
}
