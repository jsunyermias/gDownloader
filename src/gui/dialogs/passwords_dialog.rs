use adw::prelude::*;

use crate::gui::components::rows;
use crate::gui::dialogs::form_dialog;
use crate::gui::spawn::api_call;
use crate::jd::ExtractionSettings;

/// Edits the passwords that are tried with every archive, one per line. `on_saved` gets
/// how many there are.
pub fn passwords_dialog(
    parent: &impl IsA<gtk4::Widget>,
    settings: &ExtractionSettings,
    passwords: Vec<String>,
    on_saved: impl Fn(usize) + Clone + 'static,
) {
    let text = gtk4::TextView::builder()
        .monospace(true)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .input_hints(gtk4::InputHints::NO_SPELLCHECK | gtk4::InputHints::PRIVATE)
        .build();
    text.update_property(&[gtk4::accessible::Property::Label(tr!("Extraction Passwords").as_ref())]);
    let buffer = text.buffer();
    buffer.set_enable_undo(false);
    buffer.set_text(&passwords.join("\n"));
    buffer.set_enable_undo(true);
    buffer.place_cursor(&buffer.start_iter());
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&text)
        .vexpand(true)
        .min_content_height(300)
        .css_classes(["card"])
        .overflow(gtk4::Overflow::Hidden)
        .build();
    let group = rows::group(
        "",
        tr!("One per line. They are tried in this order with each archive that needs a password.").as_ref(),
        &[scroll.upcast_ref()],
    );
    let error = adw::Banner::new(tr!("The passwords couldn't be saved").as_ref());
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&error);
    let page = rows::page(&[&group]);
    page.set_vexpand(true);
    content.append(&page);

    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let dialog = form_dialog(tr!("Extraction Passwords").as_ref(), &save, &content, (460, 480));
    dialog.set_focus(Some(&text));
    save.connect_clicked({
        let (settings, dialog) = (settings.clone(), dialog.downgrade());
        move |save| {
            save.set_sensitive(false);
            error.set_revealed(false);
            let typed = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let new: Vec<String> = typed.lines().map(str::to_string).collect();
            let (settings, old) = (settings.clone(), passwords.clone());
            let (dialog, error, save, on_saved) = (dialog.clone(), error.clone(), save.clone(), on_saved.clone());
            api_call(
                move || settings.change_passwords(&old, &new),
                move |result| match result {
                    Ok(passwords) => {
                        on_saved(passwords.len());
                        if let Some(dialog) = dialog.upgrade() {
                            dialog.close();
                        }
                    }
                    Err(e) => {
                        log::warn!("extraction passwords not saved: {e}");
                        error.set_revealed(true);
                        save.set_sensitive(true);
                    }
                },
            );
        }
    });
    dialog.present(Some(parent));
}
