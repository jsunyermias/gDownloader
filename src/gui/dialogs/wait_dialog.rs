use adw::prelude::*;

/// Shown while something that can't be cancelled is being done.
pub struct WaitDialog {
    dialog: adw::Dialog,
}

impl WaitDialog {
    pub fn show(parent: &impl IsA<gtk4::Widget>, message: &str) -> Self {
        let spinner = adw::Spinner::new();
        spinner.set_size_request(32, 32);
        let label = gtk4::Label::new(Some(message));
        label.set_wrap(true);
        label.set_justify(gtk4::Justification::Center);

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
        content.set_margin_start(36);
        content.set_margin_end(36);
        content.set_margin_top(36);
        content.set_margin_bottom(36);
        content.append(&spinner);
        content.append(&label);

        let dialog = adw::Dialog::builder()
            .title(message)
            .can_close(false)
            .presentation_mode(adw::DialogPresentationMode::Floating)
            .child(&content)
            .build();
        dialog.present(Some(parent));
        Self { dialog }
    }

    pub fn close(&self) {
        self.dialog.force_close();
    }
}
