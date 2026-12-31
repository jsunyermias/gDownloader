use adw::prelude::*;

/// Shown while something that can't be cancelled is being done.
pub struct WaitDialog {
    dialog: adw::Dialog,
    detail: gtk4::Label,
}

impl WaitDialog {
    /// Without any text, for what is usually over in a moment.
    pub fn show_spinner(parent: &impl IsA<gtk4::Widget>) -> Self {
        Self::show(parent, "")
    }

    pub fn show(parent: &impl IsA<gtk4::Widget>, message: &str) -> Self {
        let spinner = adw::Spinner::new();
        spinner.set_size_request(32, 32);
        let label = gtk4::Label::new(Some(message));
        label.set_visible(!message.is_empty());
        label.set_wrap(true);
        label.set_justify(gtk4::Justification::Center);

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
        content.set_margin_start(36);
        content.set_margin_end(36);
        content.set_margin_top(36);
        content.set_margin_bottom(36);
        content.append(&spinner);
        content.append(&label);
        let detail = gtk4::Label::builder()
            .wrap(true)
            .justify(gtk4::Justification::Center)
            .css_classes(["dimmed", "caption"])
            .visible(false)
            .build();
        content.append(&detail);

        let dialog = adw::Dialog::builder()
            // What tells it to those who can't see it.
            .title(if message.is_empty() { "JDownloader" } else { message })
            .can_close(false)
            .presentation_mode(adw::DialogPresentationMode::Floating)
            .child(&content)
            .build();
        dialog.present(Some(parent));
        Self { dialog, detail }
    }

    /// Tells how it goes, below the message.
    pub fn set_detail(&self, text: &str) {
        self.detail.set_text(text);
        self.detail.set_visible(!text.is_empty());
    }

    pub fn close(&self) {
        self.dialog.force_close();
    }
}
