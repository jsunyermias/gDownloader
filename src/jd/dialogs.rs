use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use serde::Deserialize;

use crate::jd::JdApi;

/// Interface class name of JDownloader's "file already exists" dialog
/// (`jd.controlling.downloadcontroller.IfFileExistsDialogInterface`) — unlike
/// the generic `ConfirmDialogInterface` (a plain OK/Cancel prompt), answering
/// this one requires an extra `action` field alongside `closereason`/
/// `dontshowagainselected` (see [`FileExistsAction`]); without it JDownloader
/// treats the answer as if `action` were unset and silently falls back to
/// skipping the file (`DownloadWatchDog.fileAlreadyExistsHandling`), no
/// matter which button was clicked.
const IF_FILE_EXISTS_TYPE: &str = "jd.controlling.downloadcontroller.IfFileExistsDialogInterface";

/// A dialog JDownloader wants to show but can't — it runs headless (no
/// local Swing/AWT display), since gDownloader provides the GTK UI
/// instead — so it queues the dialog and blocks the requesting thread
/// until answered via this RemoteAPI instead of showing it locally.
/// Mirrors `org.jdownloader.api.dialog.DialogApiInterface`'s `get()`.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct PendingDialogInfo {
    /// The dialog's interface class name (e.g.
    /// `org.appwork.uio.ConfirmDialogInterface`). Most dialog types are
    /// handled by a single generic Allow/Deny prompt regardless of this
    /// value, except [`IF_FILE_EXISTS_TYPE`] (see [`Self::is_file_exists`]),
    /// which needs its own UI and answer shape.
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default)]
    pub properties: HashMap<String, String>,
}

impl PendingDialogInfo {
    pub fn title(&self) -> &str {
        self.properties
            .get("title")
            .map(String::as_str)
            .unwrap_or_default()
    }

    pub fn message(&self) -> &str {
        self.properties
            .get("message")
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Whether it says the same as another one. There's more in them, such as the time
    /// that's left.
    pub fn is_like(&self, other: &Self) -> bool {
        let text = |info: &Self| (info.type_name.clone(), info.title().to_string(), info.message().to_string());
        text(self) == text(other)
    }

    /// Whether there's nothing to decide, just to read: it's one without the button to
    /// cancel.
    pub fn is_notice(&self) -> bool {
        const BUTTONS_HIDE_CANCEL: i64 = 1 << 4;
        let flags = self.properties.get("flags").and_then(|flags| flags.parse::<i64>().ok());
        flags.is_some_and(|flags| flags & BUTTONS_HIDE_CANCEL != 0)
    }

    /// Whether it's the warning before turning the computer off or suspending it, that it does if nobody
    /// answers.
    pub fn is_shutdown(&self) -> bool {
        self.type_name.starts_with("org.jdownloader.extensions.shutdown.")
    }

    /// The seconds there are to answer, if it tells.
    pub fn seconds(&self) -> Option<u32> {
        let time: u32 = self.properties.get("timeout")?.parse().ok()?;
        Some(time.div_ceil(1000)).filter(|seconds| *seconds > 0)
    }

    pub fn is_file_exists(&self) -> bool {
        self.type_name == IF_FILE_EXISTS_TYPE
    }

    /// Full destination path of the file being downloaded (only set for
    /// [`Self::is_file_exists`] dialogs).
    pub fn file_path(&self) -> &str {
        self.properties
            .get("filepath")
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Only set for [`Self::is_file_exists`] dialogs.
    pub fn package_name(&self) -> &str {
        self.properties
            .get("packagename")
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// The hoster the conflicting file was downloaded from. Only set for
    /// [`Self::is_file_exists`] dialogs, and only meaningful for a plain
    /// download conflict — JDownloader's extraction-conflict variant of this
    /// same dialog type implements the same `getHost()` accessor but its own
    /// UI never shows it.
    pub fn host(&self) -> &str {
        self.properties
            .get("host")
            .map(String::as_str)
            .unwrap_or_default()
    }
}

/// The user's choice on an [`IF_FILE_EXISTS_TYPE`] dialog — mirrors
/// `org.jdownloader.settings.IfFileExistsAction` (minus `ASK_FOR_EACH_FILE`,
/// which isn't a valid *answer*: it's the settings-panel option that makes
/// JDownloader raise this dialog in the first place).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileExistsAction {
    Overwrite,
    Skip,
    Rename,
}

impl FileExistsAction {
    fn as_jd_value(self) -> &'static str {
        match self {
            FileExistsAction::Overwrite => "OVERWRITE_FILE",
            FileExistsAction::Skip => "SKIP_FILE",
            FileExistsAction::Rename => "AUTO_RENAME",
        }
    }
}

/// What the user chose in a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogAnswer {
    /// `false` for the dialog's Cancel button, or closing it any other way. It makes
    /// JDownloader throw a `DialogCanceledException` client-side *before* it ever reads
    /// `action` — its own watchdog catches that and falls back to
    /// [`FileExistsAction::Skip`] (see `DownloadWatchDog.fileAlreadyExistsHandling`).
    pub allow: bool,
    pub dont_show_again: bool,
    /// Only of a [`PendingDialogInfo::is_file_exists`] dialog.
    pub action: Option<FileExistsAction>,
}

/// Accessor for JDownloader's `dialogs` RemoteAPI — the mechanism that lets
/// a headless JDownloader instance surface dialogs (e.g. the EventScripter
/// "allow this script to run a program?" prompt) for a client to answer
/// remotely, instead of the Swing dialog it would otherwise show.
#[derive(Clone)]
pub struct JdDialogs {
    api: Arc<JdApi>,
    choice: usize,
}

impl JdDialogs {
    pub fn new(api: Arc<JdApi>, choice: usize) -> Self {
        Self { api, choice }
    }

    fn call(&self, method: &str, params: &[&str]) -> Result<serde_json::Value> {
        self.api.call_for_choice(method, params, Some(self.choice))
    }

    /// IDs of dialogs currently waiting for an answer, newest first.
    /// JDownloader requires dialogs to be answered in this order — see
    /// [`Self::answer`].
    pub fn list(&self) -> Result<Vec<i64>> {
        let value = self.call("dialogs/list", &[])?;
        let mut ids: Vec<i64> = serde_json::from_value(value).unwrap_or_default();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        Ok(ids)
    }

    pub fn get(&self, id: i64) -> Result<PendingDialogInfo> {
        let value = self.call("dialogs/get", &[&id.to_string(), "false", "true"])?;
        Ok(serde_json::from_value(value)?)
    }

    /// Answers a pending dialog. JDownloader rejects answering a dialog while a newer
    /// one (higher id) is still pending (`BadOrderException`), so callers must process
    /// [`Self::list`]'s ids in order.
    pub fn answer(&self, id: i64, answer: &DialogAnswer) -> Result<()> {
        let mut data = serde_json::json!({
            "closereason": if answer.allow { "OK" } else { "CANCEL" },
            "dontshowagainselected": answer.dont_show_again,
        });
        if let Some(action) = answer.action {
            data["action"] = action.as_jd_value().into();
        }
        self.call("dialogs/answer", &[&id.to_string(), &data.to_string()])?;
        Ok(())
    }
}
