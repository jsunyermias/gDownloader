use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

/// All the dialogs that ask something must be built with this one, rather than with that of Adwaita, which measures
/// the big heading for less width than it needs before showing the small one instead, and GTK complains.
pub fn alert(heading: Option<&str>, body: Option<&str>) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(heading, body);
    // It isn't among those of the dialog until it's shown.
    let mut widgets: Vec<gtk4::Widget> = AdwDialogExt::child(&dialog).into_iter().collect();
    while let Some(widget) = widgets.pop() {
        if let Some(label) = widget.downcast_ref::<gtk4::Label>().filter(|label| label.has_css_class("title-2")) {
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            break;
        }
        widgets.extend(std::iter::successors(widget.first_child(), |child| child.next_sibling()));
    }
    dialog
}

/// Asks for confirmation before a destructive action, then calls `on_confirm`
/// with the index of the chosen entry of `choices` (0 when there are none).
///
/// Each dialog has its own `skip_key`: ticking "Don't show this again" there
/// makes later calls go straight ahead with the first choice, so that one
/// must be the least destructive. Those without one always ask.
pub fn confirm(
    parent: &impl IsA<gtk4::Widget>,
    skip_key: impl Into<Option<&'static str>>,
    heading: &str,
    body: &str,
    choices: &[String],
    on_confirm: impl FnOnce(usize) + 'static,
) {
    let skip_key = skip_key.into();
    let skip = skip_key
        .is_some_and(|key| crate::config::get_bool_map("dialog_prefs").get(key).copied().unwrap_or(false));
    if skip {
        on_confirm(0);
        return;
    }

    let extra = gtk4::Box::new(gtk4::Orientation::Vertical, 6);

    let chosen = Rc::new(Cell::new(0));
    let mut group: Option<gtk4::CheckButton> = None;
    for (index, choice) in choices.iter().enumerate() {
        let label = gtk4::Label::new(Some(choice));
        label.set_wrap(true);
        label.set_xalign(0.0);
        let radio = gtk4::CheckButton::new();
        radio.set_child(Some(&label));
        radio.set_group(group.as_ref());
        radio.set_active(index == 0);
        radio.connect_toggled({
            let chosen = chosen.clone();
            move |r| {
                if r.is_active() {
                    chosen.set(index);
                }
            }
        });
        extra.append(&radio);
        group.get_or_insert(radio);
    }
    // Apart from the choices.
    let dont_show_again = gtk4::CheckButton::with_label(tr!("Don't show this again").as_ref());
    dont_show_again.set_margin_top(if choices.is_empty() { 0 } else { 12 });
    if skip_key.is_some() {
        extra.append(&dont_show_again);
    }

    let dialog = alert(Some(heading), Some(body));
    if extra.first_child().is_some() {
        dialog.set_extra_child(Some(&extra));
    }
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("delete", tr!("Delete").as_ref());
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    // Not the destructive one, for Enter not to do it by accident.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose(Some(parent), None::<&gtk4::gio::Cancellable>, move |response| {
        if response != "delete" {
            return;
        }
        if let Some(key) = skip_key.filter(|_| dont_show_again.is_active()) {
            crate::config::set_bool_entry("dialog_prefs", key, true);
        }
        on_confirm(chosen.get());
    });
}

/// Asks before downloading `links` again from the start, deleting their files.
pub fn confirm_reset(parent: &impl IsA<gtk4::Widget>, links: usize, on_confirm: impl Fn() + 'static) {
    let body = tr!(
        "What was downloaded of {n} link will be deleted from disk, to download it again from the start."
            | "What was downloaded of {n} links will be deleted from disk, to download them again from the start."
            % links
    );
    let dialog = alert(Some(tr!("Reset Selected Downloads?").as_ref()), Some(body.as_ref()));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("reset", tr!("Reset").as_ref());
    dialog.set_response_appearance("reset", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("reset"), move |_, _| on_confirm());
    dialog.present(Some(parent));
}

/// Asks before closing the program to open JDownloader with its own window.
pub fn confirm_open_jdownloader(parent: &impl IsA<gtk4::Widget>, on_confirm: impl Fn() + 'static) {
    let body = tr!(
        "gJDownloader will close, as both use the same downloads. Open it again once you have closed JDownloader."
    );
    let dialog = alert(Some(tr!("Open JDownloader").as_ref()), Some(body.as_ref()));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("open", tr!("Open").as_ref());
    dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("open"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("open"), move |_, _| on_confirm());
    dialog.present(Some(parent));
}

/// Tells that the language that was chosen needs the program to restart.
pub fn offer_restart(parent: &impl IsA<gtk4::Widget>) {
    let body = tr!("The language will change the next time gJDownloader starts.");
    let dialog = alert(Some(tr!("Restart gJDownloader").as_ref()), Some(body.as_ref()));
    dialog.add_response("later", tr!("Later").as_ref());
    dialog.add_response("restart", tr!("Restart").as_ref());
    dialog.set_response_appearance("restart", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("restart"));
    dialog.set_close_response("later");
    let widget = parent.clone().upcast::<gtk4::Widget>();
    dialog.connect_response(Some("restart"), move |_, _| {
        let _ = widget.activate_action("win.restart", None);
    });
    dialog.present(Some(parent));
}
