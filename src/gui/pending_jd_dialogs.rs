use adw::prelude::*;
use gtk4::glib;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::gui::notifications::{Kind, Notifier};
use crate::jd::api::direct::remote;
use crate::jd::{DialogAnswer, FileExistsAction, JdApi, JdDialogs, PendingDialogInfo};

/// The time that is shown when JDownloader doesn't tell it.
const UNKNOWN_SECONDS: u32 = 60;

/// A dialog currently shown by [`start`], along with its own
/// answered-guard — see [`show_generic`]/[`show_file_exists`] — so a later
/// poll tick can dismiss it (see the `current`/staleness handling in
/// [`start`]) without racing whichever button the user might click at the
/// same time.
struct ShownDialog {
    dialog: adw::AlertDialog,
    answered: Rc<Cell<bool>>,
}

/// The answers that JDownloader hasn't taken yet, by the id of their dialog.
type Answers = Arc<Mutex<HashMap<i64, DialogAnswer>>>;

/// The notices the user doesn't want to see again, with their answer. It's JDownloader who
/// remembers it, but there may already be more like them waiting.
type Silenced = Arc<Mutex<Vec<(PendingDialogInfo, DialogAnswer)>>>;

/// Replace both queues on a switch. Workers and callbacks already running keep
/// their own copies, so they cannot write back into the new device's queues.
struct DialogState {
    choice: usize,
    answers: Answers,
    silenced: Silenced,
    checking: Rc<Cell<bool>>,
}

impl DialogState {
    fn new(choice: usize) -> Self {
        Self { choice, answers: Answers::default(), silenced: Silenced::default(), checking: Rc::default() }
    }
}

/// What a check of the pending dialogs finds.
struct Pending {
    ids: Vec<i64>,
    /// The one to answer now, if there's any and it isn't the one being shown.
    next: Option<(i64, PendingDialogInfo, FileExistsDetails)>,
}

/// Sends the answers there are, in the order JDownloader takes them, until it finds a
/// dialog without any. Blocking.
fn check(api: &JdApi, dialogs: &JdDialogs, answers: &Answers, silenced: &Silenced, shown: Option<i64>) -> Option<Pending> {
    let ids = dialogs.list().ok()?;
    answers.lock().unwrap().retain(|id, _| ids.contains(id));
    let mut next = None;
    for &id in &ids {
        let known = answers.lock().unwrap().get(&id).copied();
        let answer = match known {
            Some(answer) => answer,
            None if shown == Some(id) => break,
            None => {
                let Ok(info) = dialogs.get(id) else {
                    break;
                };
                let known = answers.lock().unwrap().get(&id).copied();
                let same = known.or_else(|| silenced.lock().unwrap().iter().find(|(other, _)| other.is_like(&info)).map(|(_, answer)| *answer));
                let Some(answer) = same else {
                    let details =
                        if info.is_file_exists() { FileExistsDetails::lookup(api, &info) } else { Default::default() };
                    next = Some((id, info, details));
                    break;
                };
                answers.lock().unwrap().insert(id, answer);
                answer
            }
        };
        if let Err(e) = dialogs.answer(id, &answer) {
            // Perhaps there's a newer one since the list was made. It's tried again later.
            log::info!("JDownloader dialog {} not answered yet: {}", id, e);
            break;
        }
    }
    Some(Pending { ids, next })
}

/// Polls JDownloader's `dialogs` RemoteAPI for dialogs it can't show
/// locally — it runs headless (no Swing/AWT display), since gDownloader
/// provides the GTK UI instead — and shows them as native dialogs,
/// answering back through the same API. They are EventScripter's "allow this
/// script to run a program?" prompt, notices such as that of a captcha it can't solve,
/// and files that already exist, but the mechanism is generic to any
/// headless-blocked JDownloader dialog.
///
/// Only one is shown at a time. As JDownloader only takes the answer to the newest one,
/// what the user answers is kept until it does.
pub fn start(api: Arc<JdApi>, window: adw::ApplicationWindow, notifier: Notifier) {
    let state = Rc::new(RefCell::new(DialogState::new(remote::choice())));
    // The one currently shown, if any. A dialog can be resolved server-side
    // without ever going through our own answer (e.g. the download or
    // extraction it was blocking on got cancelled, or otherwise completed, while
    // the user was still deciding), so it's dismissed once it's no longer listed.
    let current: Rc<RefCell<Option<(i64, ShownDialog)>>> = Rc::default();
    crate::gui::devices::on_change({
        let (state, current, notifier) = (state.clone(), current.clone(), notifier.clone());
        move || {
            state.replace(DialogState::new(remote::choice()));
            if let Some((_, shown)) = current.take() {
                shown.answered.set(true);
                shown.dialog.force_close();
                notifier.withdraw(Kind::Question);
            }
        }
    });

    glib::source::timeout_add_local(Duration::from_millis(1500), move || {
        let state = state.borrow();
        let choice = state.choice;
        if choice != remote::choice() || state.checking.replace(true) {
            return glib::ControlFlow::Continue;
        }
        let shown = current.borrow().as_ref().filter(|(_, shown)| !shown.answered.get()).map(|(id, _)| *id);
        let (api, dialogs) = (api.clone(), JdDialogs::new(api.clone(), choice));
        let (current, checking, window) = (current.clone(), state.checking.clone(), window.clone());
        let notifier = notifier.clone();
        let (answers, silenced) = (state.answers.clone(), state.silenced.clone());
        let (on_answers, on_silenced) = (answers.clone(), silenced.clone());
        crate::gui::spawn::api_call(
            move || check(&api, &dialogs, &answers, &silenced, shown),
            move |pending| {
                checking.set(false);
                let Some(Pending { ids, next }) = pending.filter(|_| choice == remote::choice()) else {
                    return;
                };
                let stale = current.borrow().as_ref().is_some_and(|(id, _)| !ids.contains(id));
                let old = if stale { current.take() } else { None };
                if let Some((id, shown)) = old.filter(|(_, shown)| !shown.answered.get()) {
                    log::info!("JDownloader dialog {} resolved itself before it was answered; dismissing", id);
                    // Marked answered *before* closing so that it isn't also
                    // answered, as JDownloader has already forgotten about it.
                    shown.answered.set(true);
                    shown.dialog.force_close();
                    notifier.withdraw(Kind::Question);
                }
                let is_showing = current.borrow().as_ref().is_some_and(|(_, shown)| !shown.answered.get());
                let Some((id, info, details)) = next.filter(|_| !is_showing) else {
                    return;
                };
                // Answered while this was being checked.
                if on_answers.lock().unwrap().contains_key(&id) {
                    return;
                }
                let on_answer = {
                    let info = info.clone();
                    move |answer: DialogAnswer| {
                        if choice != remote::choice() {
                            return;
                        }
                        if info.is_notice() && answer.dont_show_again {
                            on_silenced.lock().unwrap().push((info.clone(), answer));
                        }
                        on_answers.lock().unwrap().insert(id, answer);
                    }
                };
                notifier.send(Kind::Question, &Kind::Question.title(), info.title(), &[]);
                let shown = if info.is_file_exists() {
                    show_file_exists(&window, &info, details, on_answer)
                } else {
                    show_generic(&window, &info, on_answer)
                };
                current.replace(Some((id, shown)));
            },
        );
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
/// Only local connections share the filesystem. For remote downloads,
/// use the queue and leave the existing size and rename suggestion blank.
#[derive(Debug, Clone, Default)]
struct FileExistsDetails {
    file_name: String,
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
        Self::from_queue(&links, info, crate::jd::connection::is_remote())
    }

    fn from_queue(links: &[Value], info: &PendingDialogInfo, remote: bool) -> Self {
        let path = info.file_path();
        // Windows drive paths and UNC shares can be reported by remote devices.
        let windows = remote && (path.starts_with(r"\\") || path.get(1..3) == Some(":\\"));
        let file_name = if windows {
            path.rsplit(['/', '\\']).next().unwrap_or(path)
        } else {
            std::path::Path::new(path).file_name().and_then(|name| name.to_str()).unwrap_or(path)
        };
        let (existing, suggested_name) = if remote {
            (None, String::new())
        } else {
            (Self::existing_size(path), suggest_new_name(path))
        };
        Self {
            file_name: file_name.to_owned(),
            incoming: Self::incoming_size(links, info, file_name),
            existing,
            archive_name: Self::archive_name(links, info),
            suggested_name,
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

    fn incoming_size(links: &[Value], info: &PendingDialogInfo, file_name: &str) -> Option<i64> {
        if file_name.is_empty() {
            return None;
        }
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
/// Purely visual but for `on_end` — reaching zero doesn't answer it; the
/// polling loop in [`start`] is what actually detects and dismisses a
/// dialog JDownloader has expired server-side (see [`ShownDialog`]).
/// It stops via `answered` as soon as the dialog is genuinely answered or
/// dismissed, however that happens.
fn countdown_bar(answered: &Rc<Cell<bool>>, total: u32, on_end: impl Fn() + 'static) -> gtk4::ProgressBar {

    let bar = gtk4::ProgressBar::new();
    bar.set_show_text(true);
    let remaining = Cell::new(total);
    let show = move |bar: &gtk4::ProgressBar, seconds: u32| {
        bar.set_fraction(f64::from(seconds) / f64::from(total));
        bar.set_text(Some(&format!("{seconds} s")));
    };
    show(&bar, total);
    glib::source::timeout_add_local(Duration::from_secs(1), {
        let (answered, bar) = (answered.clone(), bar.downgrade());
        move || {
            let Some(bar) = bar.upgrade().filter(|_| !answered.get()) else {
                return glib::ControlFlow::Break;
            };
            remaining.set(remaining.get() - 1);
            show(&bar, remaining.get());
            if remaining.get() > 0 {
                return glib::ControlFlow::Continue;
            }
            on_end();
            glib::ControlFlow::Break
        }
    });
    bar
}

/// Shows the window too if it's hidden, as JDownloader waits for the answer.
fn present(dialog: &adw::AlertDialog, window: &adw::ApplicationWindow) {
    if !window.is_visible() {
        window.present();
    }
    dialog.present(Some(window));
}

/// A question with two responses, "cancel" and "accept". Dismissing it is the
/// former, as JDownloader's protocol has no answer of its own for that.
fn question(title: &str, message: &str, cancel: &str, accept: &str) -> adw::AlertDialog {
    let dialog = crate::gui::dialogs::alert(Some(title), Some(message));
    dialog.add_response("cancel", cancel);
    dialog.add_response("accept", accept);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    dialog
}

/// The text of a dialog as markup. That of some is HTML, of which it keeps the links.
fn message_markup(message: &str) -> String {
    let Some(html) = message.trim().strip_prefix("<html>") else {
        return glib::markup_escape_text(message.trim()).to_string();
    };
    let text = |text: &str| {
        let plain = [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
            .iter()
            .fold(text.to_string(), |text, (entity, char)| text.replace(entity, char));
        glib::markup_escape_text(&plain).to_string()
    };
    let mut pieces = html.split('<');
    let mut markup = text(pieces.next().unwrap_or_default());
    let mut in_link = false;
    for piece in pieces {
        let (tag, rest) = piece.split_once('>').unwrap_or(("", piece));
        let href = tag.strip_prefix("a ").and_then(|tag| tag.split("href=\"").nth(1)?.split('"').next());
        if let Some(href) = href.filter(|href| href.starts_with("https://") && !in_link) {
            markup += &format!("<a href=\"{}\">", text(href));
            in_link = true;
        } else if tag == "/a" && in_link {
            markup += "</a>";
            in_link = false;
        } else if matches!(tag.trim_end_matches(['/', ' ']), "br" | "p" | "/p") {
            markup.push('\n');
        }
        markup += &text(rest);
    }
    if in_link {
        markup += "</a>";
    }
    markup.trim().to_string()
}

/// Shows any dialog except [`PendingDialogInfo::is_file_exists`] (see
/// [`show_file_exists`]): an Allow/Deny prompt or, if it's a notice, just its text.
fn show_generic(
    parent: &adw::ApplicationWindow,
    info: &PendingDialogInfo,
    on_answer: impl Fn(DialogAnswer) + 'static,
) -> ShownDialog {
    let title = if info.title().is_empty() {
        tr!("JDownloader").to_string()
    } else {
        info.title().to_string()
    };
    let message = message_markup(info.message());
    let is_notice = info.is_notice();
    let (dialog, dont_show_again) = if is_notice {
        let dialog = crate::gui::dialogs::alert(Some(&title), Some(&message));
        dialog.add_response("close", tr!("Close").as_ref());
        dialog.set_close_response("close");
        (dialog, tr!("Don't show this again"))
    } else if info.is_shutdown() {
        return show_shutdown(parent, info, on_answer);
    } else {
        let dialog = question(&title, &message, tr!("Deny").as_ref(), tr!("Allow").as_ref());
        (dialog, tr!("Don't ask again for this"))
    };
    dialog.set_body_use_markup(true);

    let dont_show_again = gtk4::CheckButton::with_label(dont_show_again.as_ref());
    let answered = Rc::new(Cell::new(false));
    let extra = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
    extra.append(&dont_show_again);
    if !is_notice {
        extra.append(&countdown_bar(&answered, UNKNOWN_SECONDS, || ()));
    }
    dialog.set_extra_child(Some(&extra));

    dialog.connect_response(None, {
        let answered = answered.clone();
        move |_, response| {
            if answered.replace(true) {
                return;
            }
            on_answer(DialogAnswer {
                allow: is_notice || response == "accept",
                dont_show_again: dont_show_again.is_active(),
                action: None,
            });
        }
    });
    present(&dialog, parent);
    ShownDialog { dialog, answered }
}

/// Shows the warning before turning the computer off. JDownloader does it once the time ends, and only
/// tells the title, in English.
fn show_shutdown(
    parent: &adw::ApplicationWindow,
    info: &PendingDialogInfo,
    on_answer: impl Fn(DialogAnswer) + 'static,
) -> ShownDialog {
    let title = match info.title() {
        "Shutdown?" => tr!("Shut down the computer").to_string(),
        "Standby?" => tr!("Suspend the computer").to_string(),
        "Hibernate?" => tr!("Hibernate the computer").to_string(),
        "Close JD?" => tr!("Close JDownloader").to_string(),
        other => other.to_string(),
    };
    let message = tr!("Everything is downloaded.");
    let dialog = question(&title, message.as_ref(), tr!("Cancel").as_ref(), tr!("Do it now").as_ref());
    // Not by pressing Enter by chance.
    dialog.set_default_response(Some("cancel"));
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Destructive);
    let answered = Rc::new(Cell::new(false));
    let on_answer = Rc::new(on_answer);
    let answer = {
        let answered = answered.clone();
        move |allow| {
            if !answered.replace(true) {
                on_answer(DialogAnswer { allow, dont_show_again: false, action: None });
            }
        }
    };
    let bar = countdown_bar(&answered, info.seconds().unwrap_or(UNKNOWN_SECONDS), {
        let (answer, dialog) = (answer.clone(), dialog.downgrade());
        move || {
            answer(true);
            if let Some(dialog) = dialog.upgrade() {
                dialog.force_close();
            }
        }
    });
    dialog.set_extra_child(Some(&bar));
    dialog.connect_response(None, move |_, response| answer(response == "accept"));
    present(&dialog, parent);
    ShownDialog { dialog, answered }
}

/// Shows JDownloader's "file already exists" dialog, mirroring the real
/// client's `IfFileExistsDialog` (skip/overwrite/auto-rename radio buttons).
/// Answering this one needs an `action` alongside `closereason`/
/// `dontshowagainselected` — see [`DialogAnswer::action`] — which
/// the generic Allow/Deny prompt used for every other dialog type has no way
/// to provide, so without this JDownloader silently falls back to skipping
/// the file no matter which button was clicked.
fn show_file_exists(
    parent: &adw::ApplicationWindow,
    info: &PendingDialogInfo,
    details: FileExistsDetails,
    on_answer: impl Fn(DialogAnswer) + 'static,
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

    let file_name = &details.file_name;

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
    // algorithm for local files. The remote device chooses its own free name.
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
    extra.append(&countdown_bar(&answered, UNKNOWN_SECONDS, || ()));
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
            // `allow` is true (see `DialogAnswer::allow`).
            let allow = response == "accept";
            let action = if allow && overwrite.is_active() {
                FileExistsAction::Overwrite
            } else if allow && rename.is_active() {
                FileExistsAction::Rename
            } else {
                FileExistsAction::Skip
            };
            on_answer(DialogAnswer { allow, dont_show_again: dont_show_again.is_active(), action: Some(action) });
        }
    });
    present(&dialog, parent);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_dialog_answer_and_silenced_notice_stay_with_the_old_device() {
        let mut state = DialogState::new(1);
        state.checking.set(true);
        let old = std::mem::replace(&mut state, DialogState::new(2));
        let answer = DialogAnswer { allow: true, dont_show_again: true, action: Some(FileExistsAction::Overwrite) };
        old.answers.lock().unwrap().insert(42, answer);
        old.silenced.lock().unwrap().push((PendingDialogInfo::default(), answer));
        assert!(!state.answers.lock().unwrap().contains_key(&42));
        assert!(state.silenced.lock().unwrap().is_empty());
        assert!(!state.checking.get());
    }

    #[test]
    fn keeps_the_links_of_a_message() {
        let html = "<html>It 'can't' be solved &amp; so on.<br><br>See:<br><a href=\"https://a.org/b?c&d\">https://a.org/b</a></html>";
        let expected = "It &apos;can&apos;t&apos; be solved &amp; so on.\n\nSee:\n<a href=\"https://a.org/b?c&amp;d\">https://a.org/b</a>";
        assert_eq!(message_markup(html), expected);
        assert_eq!(message_markup("Run a < b & c?"), "Run a &lt; b &amp; c?");
        assert_eq!(message_markup("<html><b>x<a href=\"file:///y\">y</a>"), "xy");
    }

    #[test]
    fn tells_notices_from_questions() {
        let info = |flags: &str| PendingDialogInfo {
            properties: [("flags".to_string(), flags.to_string())].into(),
            ..Default::default()
        };
        assert!(info("180").is_notice());
        assert!(info("48").is_notice());
        assert!(!info("36").is_notice());
        assert!(!PendingDialogInfo::default().is_notice());
    }

    #[test]
    fn remote_conflicts_never_borrow_local_file_details() {
        let path = std::env::current_exe().unwrap();
        let info = PendingDialogInfo {
            properties: [("filepath".into(), path.to_str().unwrap().into())].into(),
            ..Default::default()
        };
        let local = FileExistsDetails::from_queue(&[], &info, false);
        assert_eq!(local.existing, Some(path.metadata().unwrap().len()));
        assert!(!local.suggested_name.is_empty());
        let remote = FileExistsDetails::from_queue(&[], &info, true);
        assert_eq!(remote.existing, None);
        assert!(remote.suggested_name.is_empty());
    }

    #[test]
    fn remote_conflicts_match_the_download_on_windows_and_unix() {
        let links = [serde_json::json!({"name":"file.zip","packageName":"Files","bytesTotal":123})];
        for path in [r"C:\Downloads\file.zip", r"\\server\share\file.zip", "/home/downloads/file.zip"] {
            let info = PendingDialogInfo {
                properties: [("filepath".into(), path.into()), ("packagename".into(), "Files".into())].into(),
                ..Default::default()
            };
            let details = FileExistsDetails::from_queue(&links, &info, true);
            assert_eq!(details.file_name, "file.zip");
            assert_eq!(details.incoming, Some(123));
        }
    }
}
