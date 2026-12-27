use adw::prelude::*;
use gtk4::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::jd::{FileExistsAction, JdApi, JdDialogs, PendingDialogInfo};

/// A dialog currently shown by [`start`], along with its own
/// answered-guard — see [`show_generic`]/[`show_file_exists`] — so a later
/// poll tick can dismiss it (see the `current`/staleness handling in
/// [`start`]) without racing whichever button the user might click at the
/// same time.
struct ShownDialog {
    dialog: adw::AlertDialog,
    answered: Rc<Cell<bool>>,
}

/// Polls JDownloader's `dialogs` RemoteAPI for dialogs it can't show
/// locally — it runs headless (no Swing/AWT display), since gDownloader
/// provides the GTK UI instead — and shows them as native dialogs,
/// answering back through the same API. Currently the only known source is
/// EventScripter's "allow this script to run a program?" prompt, but the
/// mechanism is generic to any headless-blocked JDownloader dialog.
pub fn start(api: Arc<JdApi>, window: adw::ApplicationWindow) {
    let dialogs = JdDialogs::new(api.clone());
    // Only one dialog is ever shown at a time (JDownloader itself requires
    // dialogs to be answered oldest-first), so skip fetching a new one while
    // one is up rather than racing a second fetch against it.
    let showing = Rc::new(Cell::new(false));
    // The id/window currently shown, if any — kept so a poll tick while
    // `showing` can check whether JDownloader still lists that id at all.
    // A dialog can be resolved server-side without ever going through our
    // own answer (e.g. the download or extraction it was blocking on got
    // cancelled, or otherwise completed, while the user was still deciding)
    // — answering it afterwards fails with a 400 "Invalid ID" from
    // `dialogs/answer`, so this dismisses it locally instead of waiting for
    // that error.
    let current: Rc<RefCell<Option<(i64, ShownDialog)>>> = Rc::new(RefCell::new(None));

    glib::source::timeout_add_local(Duration::from_millis(1500), move || {
        if showing.get() {
            let dialogs_fetch = dialogs.clone();
            let (tx, rx) = async_channel::bounded::<Vec<i64>>(1);
            std::thread::spawn(move || {
                let _ = tx.try_send(dialogs_fetch.list().unwrap_or_default());
            });

            let showing_c = showing.clone();
            let current_c = current.clone();
            glib::MainContext::default().spawn_local(async move {
                let Ok(ids) = rx.recv().await else {
                    return;
                };
                if !showing_c.get() {
                    // The user already answered it themselves while this
                    // `list()` fetch was in flight — nothing to dismiss.
                    return;
                }
                let stale = current_c
                    .borrow()
                    .as_ref()
                    .is_some_and(|(id, _)| !ids.contains(id));
                if stale {
                    if let Some((id, shown)) = current_c.borrow_mut().take() {
                        log::info!(
                            "JDownloader dialog {} resolved itself before it was answered; dismissing",
                            id
                        );
                        // Marked answered *before* closing so the
                        // close-request handling in show_generic/
                        // show_file_exists doesn't also try to answer an id
                        // JDownloader has already forgotten about.
                        shown.answered.set(true);
                        shown.dialog.force_close();
                    }
                    showing_c.set(false);
                }
            });
            return glib::ControlFlow::Continue;
        }

        let (tx, rx) =
            async_channel::bounded::<Option<(i64, PendingDialogInfo, FileExistsDetails)>>(1);
        let dialogs_fetch = dialogs.clone();
        let api_fetch = api.clone();
        std::thread::spawn(move || {
            let next = dialogs_fetch
                .list()
                .ok()
                .and_then(|ids| ids.into_iter().next())
                .and_then(|id| dialogs_fetch.get(id).ok().map(|info| (id, info)));
            let next = next.map(|(id, info)| {
                let details = if info.is_file_exists() {
                    FileExistsDetails::lookup(&api_fetch, &info)
                } else {
                    FileExistsDetails::default()
                };
                (id, info, details)
            });
            let _ = tx.try_send(next);
        });

        let showing_c = showing.clone();
        let current_c = current.clone();
        let dialogs_c = dialogs.clone();
        let window_c = window.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Ok(Some((id, info, details))) = rx.recv().await {
                showing_c.set(true);
                let shown = if info.is_file_exists() {
                    show_file_exists(&window_c, id, &info, details, dialogs_c, showing_c)
                } else {
                    show_generic(&window_c, id, &info, dialogs_c, showing_c)
                };
                *current_c.borrow_mut() = Some((id, shown));
            }
        });

        glib::ControlFlow::Continue
    });
}

/// Extra context for a [`PendingDialogInfo::is_file_exists`] dialog, gathered
/// locally instead of from the dialog's own properties — JDownloader's
/// `IfFileExistsDialogInterface` only exposes `filepath`/`packagename`/
/// `packageid`/`host` over the RemoteAPI (verified against its SVN source:
/// the real Swing dialog computes sizes/archive name itself, client-side,
/// and never serializes them, and its rename text field isn't part of the
/// interface at all — `IfFileExistsDialog.getNewName()` only exists on the
/// concrete Swing class, so a remote answer's `action: AUTO_RENAME` always
/// gets JDownloader's own computed name regardless of what's sent).
/// gDownloader can still reconstruct all of this, since it always runs
/// alongside a local JDownloader instance sharing the same filesystem and
/// the same download queue.
#[derive(Debug, Clone, Default)]
struct FileExistsDetails {
    /// Total size of the incoming download, matched against
    /// `downloadsV2/queryLinks` by filename + package name. Only resolves
    /// for a download conflict — an extraction conflict's `filepath` is a
    /// member inside the archive, not a queued download's own destination.
    incoming: Option<i64>,
    /// Byte size of the file already on disk at `filepath` (or its `.part`
    /// twin), mirroring `IfFileExistsDialog`'s own fallback.
    existing: Option<u64>,
    /// The archive's own filename, for an extraction conflict: the first
    /// download in the same package (an archive's parts are downloaded like
    /// any other link, so its filename is already sitting in the queue).
    archive_name: Option<String>,
    /// Suggested free filename for `AUTO_RENAME`, computed with the exact
    /// same algorithm as `IfFileExistsDialog`'s constructor: append `_1`,
    /// `_2`, ... before the extension until a name that doesn't exist next
    /// to `filepath` is found.
    suggested_name: String,
}

impl FileExistsDetails {
    fn lookup(api: &JdApi, info: &PendingDialogInfo) -> Self {
        let links = api
            .query_downloads()
            .map(|(_, links)| links)
            .unwrap_or_default();
        Self {
            incoming: Self::incoming_size(&links, info),
            existing: Self::existing_size(info.file_path()),
            archive_name: Self::archive_name(&links, info),
            suggested_name: suggest_new_name(info.file_path()),
        }
    }

    fn existing_size(path: &str) -> Option<u64> {
        if path.is_empty() {
            return None;
        }
        std::fs::metadata(path)
            .or_else(|_| std::fs::metadata(format!("{path}.part")))
            .ok()
            .map(|m| m.len())
    }

    fn incoming_size(links: &[Value], info: &PendingDialogInfo) -> Option<i64> {
        let file_name = std::path::Path::new(info.file_path()).file_name()?.to_str()?;
        links
            .iter()
            .find(|link| {
                link.get("name").and_then(Value::as_str) == Some(file_name)
                    && link.get("packageName").and_then(Value::as_str)
                        == Some(info.package_name())
            })
            .and_then(|link| link.get("bytesTotal").and_then(Value::as_i64))
    }

    fn archive_name(links: &[Value], info: &PendingDialogInfo) -> Option<String> {
        if info.package_name().is_empty() {
            return None;
        }
        links
            .iter()
            .find(|link| {
                link.get("packageName").and_then(Value::as_str) == Some(info.package_name())
            })
            .and_then(|link| link.get("name").and_then(Value::as_str))
            .map(str::to_string)
    }
}

/// Suggests a free filename for `AUTO_RENAME`, given the conflicting file's
/// full path. Mirrors `IfFileExistsDialog`'s constructor exactly
/// (`org.jdownloader.extensions.extraction.gui.iffileexistsdialog.
/// IfFileExistsDialog`): splits the name at its last `.`, then appends
/// `_1`, `_2`, ... before the extension until a candidate that doesn't
/// exist next to it is found.
fn suggest_new_name(path: &str) -> String {
    let path = std::path::Path::new(path);
    let dir = path.parent();
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let Some(file_name) = file_name else {
        return String::new();
    };
    let (stem, ext) = match path.extension().map(|e| e.to_string_lossy().into_owned()) {
        Some(ext) => (file_name[..file_name.len() - ext.len() - 1].to_string(), Some(ext)),
        None => (file_name, None),
    };
    let mut i = 1;
    loop {
        let candidate = match &ext {
            Some(ext) => format!("{stem}_{i}.{ext}"),
            None => format!("{stem}_{i}"),
        };
        let exists = match dir {
            Some(dir) => dir.join(&candidate).exists(),
            None => std::path::Path::new(&candidate).exists(),
        };
        if !exists {
            return candidate;
        }
        i += 1;
    }
}

/// Shows how long there's left to answer, which JDownloader does for some of its
/// dialogs. Shown for all here: JDownloader silently abandons *any*
/// headless-blocked dialog without its own countdown after a short SilentMode
/// background timeout (`RemoteAPIIOHandlerWrapper.showModeless`'s fallback,
/// ~10-30s depending on the instance's `SilentModeSettings` — confirmed against
/// the SVN and against a real "Invalid ID" failure this caused).
///
/// Purely visual — reaching zero doesn't do anything on its own; the
/// polling loop in [`start`] is what actually detects and dismisses a
/// dialog JDownloader has expired server-side (see [`ShownDialog`]).
/// It stops via `answered` as soon as the dialog is genuinely answered or
/// dismissed, however that happens.
fn countdown_bar(answered: &Rc<Cell<bool>>) -> gtk4::ProgressBar {
    const SECONDS: i32 = 60;

    let bar = gtk4::ProgressBar::new();
    bar.set_show_text(true);
    let remaining = Cell::new(SECONDS);
    let show = move |bar: &gtk4::ProgressBar, seconds: i32| {
        bar.set_fraction(f64::from(seconds) / f64::from(SECONDS));
        bar.set_text(Some(&format!("{seconds} s")));
    };
    show(&bar, SECONDS);
    glib::source::timeout_add_local(Duration::from_secs(1), {
        let (answered, bar) = (answered.clone(), bar.downgrade());
        move || {
            let Some(bar) = bar.upgrade().filter(|_| !answered.get()) else {
                return glib::ControlFlow::Break;
            };
            remaining.set(remaining.get() - 1);
            show(&bar, remaining.get());
            if remaining.get() > 0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        }
    });
    bar
}

/// A question with two responses, "cancel" and "accept". Dismissing it is the
/// former, as JDownloader's protocol has no answer of its own for that.
fn question(title: &str, message: &str, cancel: &str, accept: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(Some(title), Some(message));
    dialog.add_response("cancel", cancel);
    dialog.add_response("accept", accept);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    dialog
}

/// Shows the generic Allow/Deny prompt used for every dialog type except
/// [`PendingDialogInfo::is_file_exists`] (see [`show_file_exists`]).
fn show_generic(
    parent: &adw::ApplicationWindow,
    id: i64,
    info: &PendingDialogInfo,
    dialogs: JdDialogs,
    showing: Rc<Cell<bool>>,
) -> ShownDialog {
    let title = if info.title().is_empty() {
        tr!("JDownloader").to_string()
    } else {
        info.title().to_string()
    };
    let dialog = question(&title, info.message(), tr!("Deny").as_ref(), tr!("Allow").as_ref());

    let dont_show_again = gtk4::CheckButton::with_label(tr!("Don't ask again for this").as_ref());
    let answered = Rc::new(Cell::new(false));
    let extra = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    extra.append(&dont_show_again);
    extra.append(&countdown_bar(&answered));
    dialog.set_extra_child(Some(&extra));

    dialog.connect_response(None, {
        let answered = answered.clone();
        move |_, response| {
            if answered.replace(true) {
                return;
            }
            let (dialogs, allow) = (dialogs.clone(), response == "accept");
            let dont_show = dont_show_again.is_active();
            std::thread::spawn(move || {
                if let Err(e) = dialogs.answer(id, allow, dont_show) {
                    log::warn!("failed to answer JDownloader dialog {}: {}", id, e);
                }
            });
            showing.set(false);
        }
    });
    dialog.present(Some(parent));
    ShownDialog { dialog, answered }
}

/// Shows JDownloader's "file already exists" dialog, mirroring the real
/// client's `IfFileExistsDialog` (skip/overwrite/auto-rename radio buttons).
/// Answering this one needs an `action` alongside `closereason`/
/// `dontshowagainselected` — see [`JdDialogs::answer_file_exists`] — which
/// the generic Allow/Deny prompt used for every other dialog type has no way
/// to provide, so without this JDownloader silently falls back to skipping
/// the file no matter which button was clicked.
fn show_file_exists(
    parent: &adw::ApplicationWindow,
    id: i64,
    info: &PendingDialogInfo,
    details: FileExistsDetails,
    dialogs: JdDialogs,
    showing: Rc<Cell<bool>>,
) -> ShownDialog {
    // Two different JDownloader Swing dialogs share this exact same
    // RemoteAPI type/contract (`jd.controlling.downloadcontroller.
    // IfFileExistsDialogInterface`): one for a plain download conflict
    // (`jd.controlling.downloadcontroller.IfFileExistsDialog`) and one for
    // an archive-extraction conflict (`org.jdownloader.extensions.
    // extraction.gui.iffileexistsdialog.IfFileExistsDialog`), with
    // different wording/fields and a rename-name field only the extraction
    // one has. The RemoteAPI gives no way to tell them apart directly (both
    // expose the exact same `@Out` properties), so this infers it from
    // `details.incoming`: a download conflict's `filepath` is a queued
    // download's own destination file (so it has a match there); an
    // extraction conflict's `filepath` is a member inside an archive, which
    // never matches a queued download's destination.
    let is_download = details.incoming.is_some();

    let title = if info.title().is_empty() {
        tr!("File already exists").to_string()
    } else {
        info.title().to_string()
    };
    // Matches `_JDT.T.jd_controlling_SingleDownloadController_askexists3()`
    // (download) / `T.T.file_exists_message()` (extraction) verbatim —
    // neither dialog sends its body text over the RemoteAPI (only the
    // window title is an `@Out` property), so it's hardcoded here like
    // JDownloader itself hardcodes it client-side.
    let message = if is_download {
        tr!("There is a problem downloading a file!\nThe file already exists on disk. What do you want to do?")
            .to_string()
    } else {
        tr!("There is a problem extracting an archive.\nThe file to extract already exists on your harddisk. Please choose what to do:")
            .to_string()
    };
    let dialog = question(&title, &message, tr!("Cancel").as_ref(), tr!("Continue").as_ref());

    let file_name = std::path::Path::new(info.file_path())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| info.file_path().to_string());

    // The same as `IfFileExistsDialog.layoutDialogContent()` shows for whichever
    // variant this is: they only differ in the last one.
    let size = |bytes: Option<i64>| {
        bytes.map(crate::gui::downloads_panel::format_size_jd).unwrap_or_default()
    };
    let last = if is_download {
        (tr!("Hoster"), info.host().to_string())
    } else {
        (tr!("Archive"), details.archive_name.clone().unwrap_or_default())
    };
    let fields: Vec<String> = [
        (tr!("New File's size"), size(details.incoming)),
        (tr!("Existing File's size"), size(details.existing.map(|bytes| bytes as i64))),
        (tr!("Package"), info.package_name().to_string()),
        last,
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(field, value)| format!("{field}: {value}"))
    .collect();
    let details_list = boxed_list();
    details_list.append(
        &adw::ActionRow::builder()
            .use_markup(false)
            .title(file_name)
            .subtitle(fields.join("\n"))
            .build(),
    );

    let choices_list = boxed_list();
    // The first is JDownloader's own default when no prior choice is
    // remembered (`IfFileExistsDialog`'s fallback when
    // `CFG_GUI.getLastIfFileExists()` is unset).
    let skip = choice_row(&choices_list, tr!("Skip file").as_ref(), "", None);
    let overwrite =
        choice_row(&choices_list, tr!("Overwrite existing file").as_ref(), "", Some(&skip));
    // Only the extraction-conflict variant says the new name — the
    // download-conflict dialog has no such field at all. It can't be edited:
    // JDownloader's RemoteAPI has no way to receive a custom name back (see
    // `FileExistsDetails`'s doc comment). It's still exactly the name
    // JDownloader itself will pick, since `suggest_new_name` mirrors its own
    // algorithm.
    let new_name = if is_download { "" } else { details.suggested_name.as_str() };
    let rename = choice_row(&choices_list, tr!("Rename file").as_ref(), new_name, Some(&skip));
    skip.set_active(true);
    dialog.set_prefer_wide_layout(true);

    // `IfFileExistsDialog.getDontShowAgainLabelText()`: the download
    // conflict remembers the choice per-package, the extraction one per
    // archive — different enough in meaning that JDownloader gives them
    // distinct labels rather than sharing one generic string.
    let dont_show_again_label = if is_download {
        tr!("Remember selection for this Package")
    } else {
        tr!("Don't show again for this archive")
    };
    let dont_show_again = gtk4::CheckButton::with_label(dont_show_again_label.as_ref());

    let answered = Rc::new(Cell::new(false));
    let extra = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    extra.append(&details_list);
    extra.append(&choices_list);
    extra.append(&dont_show_again);
    extra.append(&countdown_bar(&answered));
    dialog.set_extra_child(Some(&extra));

    dialog.connect_response(None, {
        let answered = answered.clone();
        move |_, response| {
            if answered.replace(true) {
                return;
            }
            // JDownloader itself never reads `action` when the dialog is
            // cancelled — `throwCloseExceptions()` throws before its own
            // watchdog ever calls `getAction()`, so this only matters when
            // `allow` is true (see `JdDialogs::answer_file_exists`).
            let allow = response == "accept";
            let action = if allow && overwrite.is_active() {
                FileExistsAction::Overwrite
            } else if allow && rename.is_active() {
                FileExistsAction::Rename
            } else {
                FileExistsAction::Skip
            };
            let dialogs = dialogs.clone();
            let dont_show = dont_show_again.is_active();
            std::thread::spawn(move || {
                if let Err(e) = dialogs.answer_file_exists(id, allow, action, dont_show) {
                    log::warn!("failed to answer JDownloader dialog {}: {}", id, e);
                }
            });
            showing.set(false);
        }
    });
    dialog.present(Some(parent));
    ShownDialog { dialog, answered }
}

fn boxed_list() -> gtk4::ListBox {
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");
    list
}

/// Adds a row with a radio button, of the same group as `group`'s.
fn choice_row(
    list: &gtk4::ListBox,
    title: &str,
    subtitle: &str,
    group: Option<&gtk4::CheckButton>,
) -> gtk4::CheckButton {
    let radio = gtk4::CheckButton::new();
    radio.set_valign(gtk4::Align::Center);
    radio.set_group(group);
    let row = adw::ActionRow::builder().use_markup(false).title(title).subtitle(subtitle).build();
    row.add_prefix(&radio);
    row.set_activatable_widget(Some(&radio));
    list.append(&row);
    radio
}
