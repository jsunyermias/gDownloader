use adw::prelude::*;

/// A dialog to fill in, with the buttons to cancel and to finish in its header
/// bar. `finish` is a button, or something else that finishes it.
pub fn form_dialog(
    title: &str,
    finish: &impl IsA<gtk4::Widget>,
    content: &impl IsA<gtk4::Widget>,
    size: (i32, i32),
) -> adw::Dialog {
    let cancel = gtk4::Button::with_label(tr!("Cancel").as_ref());
    finish.add_css_class("suggested-action");
    let header = adw::HeaderBar::new();
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    header.pack_start(&cancel);
    header.pack_end(finish);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(content));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(size.0)
        .content_height(size.1)
        .child(&view)
        .build();
    if finish.is::<gtk4::Button>() {
        dialog.set_default_widget(Some(finish));
    }
    cancel.connect_clicked({
        let dialog = dialog.downgrade();
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    dialog
}
