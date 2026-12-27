use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

/// Asks for confirmation before a destructive action, then calls `on_confirm`
/// with the index of the chosen entry of `choices` (0 when there are none).
///
/// Each dialog has its own `skip_key`: ticking "Don't show this again" there
/// makes later calls go straight ahead with the first choice, so that one
/// must be the least destructive.
pub fn confirm(
    parent: &impl IsA<gtk4::Widget>,
    skip_key: &'static str,
    heading: &str,
    body: &str,
    choices: &[String],
    on_confirm: impl FnOnce(usize) + 'static,
) {
    let skip = crate::config::get_bool_map("dialog_prefs")
        .get(skip_key)
        .copied()
        .unwrap_or(false);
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
    if !choices.is_empty() {
        extra.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    }
    let dont_show_again = gtk4::CheckButton::with_label(tr!("Don't show this again").as_ref());
    extra.append(&dont_show_again);

    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.set_extra_child(Some(&extra));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("delete", tr!("Delete").as_ref());
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("delete"));
    dialog.set_close_response("cancel");
    dialog.choose(Some(parent), None::<&gtk4::gio::Cancellable>, move |response| {
        if response != "delete" {
            return;
        }
        if dont_show_again.is_active() {
            crate::config::set_bool_entry("dialog_prefs", skip_key, true);
        }
        on_confirm(chosen.get());
    });
}
