use adw::prelude::*;

/// Prompts for a password to apply to the selected archive(s), mirroring
/// the context menu's "Set Archive Password"
/// (`SetExtractPasswordAction`/`ArchivesSubMenu`).
pub struct ArchivePasswordDialog;

impl ArchivePasswordDialog {
    pub fn show(parent: &impl IsA<gtk4::Widget>, on_confirm: impl Fn(String) + 'static) {
        let entry = crate::gui::components::rows::password_row(tr!("Password").as_ref());
        entry.set_activates_default(true);
        let list = gtk4::ListBox::new();
        list.set_selection_mode(gtk4::SelectionMode::None);
        list.add_css_class("boxed-list");
        list.append(&entry);

        let dialog = adw::AlertDialog::new(Some(tr!("Set Archive Password").as_ref()), None);
        dialog.set_extra_child(Some(&list));
        dialog.add_response("cancel", tr!("Cancel").as_ref());
        dialog.add_response("save", tr!("Save").as_ref());
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("save", false);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        dialog.set_focus(Some(&entry));
        entry.connect_changed({
            let dialog = dialog.downgrade();
            move |entry| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.set_response_enabled("save", !entry.text().is_empty());
                }
            }
        });
        dialog.connect_response(Some("save"), move |_, _| on_confirm(entry.text().to_string()));
        dialog.present(Some(parent));
    }
}
