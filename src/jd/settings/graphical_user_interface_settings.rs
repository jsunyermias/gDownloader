use std::sync::Arc;

use crate::jd::JdApi;
use serde_json::Value;

const INTERFACE: &str = "org.jdownloader.settings.GraphicalUserInterfaceSettings";
const CLIPBOARD_MONITORED_KEY: &str = "ClipboardMonitored";

#[derive(Clone)]
/// Accessor for JDownloader's GraphicalUserInterfaceSettings.
pub struct GraphicalUserInterfaceSettings {
    api: Arc<JdApi>,
}

impl GraphicalUserInterfaceSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    /// Returns true when the JDownloader internal API is reachable.
    pub fn is_ready(&self) -> bool {
        self.api.is_ready()
    }

    /// Returns whether the clipboard is being monitored.
    pub fn get_clipboard_monitored(&self) -> anyhow::Result<bool> {
        Ok(self
            .api
            .get_config(INTERFACE, CLIPBOARD_MONITORED_KEY)?
            .as_bool()
            .unwrap_or(true))
    }

    /// Sets whether the clipboard is being monitored.
    pub fn set_clipboard_monitored(&self, value: bool) -> anyhow::Result<bool> {
        self.api
            .set_config(INTERFACE, CLIPBOARD_MONITORED_KEY, &Value::Bool(value))
    }
}
