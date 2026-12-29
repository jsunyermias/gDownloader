use adw::prelude::*;

use crate::gui::components::rows;
use crate::gui::components::settings::error_text;
use crate::gui::dialogs::form_dialog;
use crate::gui::spawn::api_call;
use crate::jd::MyJDownloader;

/// Where the account is created, and the password recovered.
const SITE: &str = "https://my.jdownloader.org";

/// Asks for the account of MyJDownloader, and closes once JDownloader is connected with it.
/// `on_done` is called then.
pub fn log_in_dialog(parent: &impl IsA<gtk4::Widget>, service: &MyJDownloader, on_done: impl Fn() + 'static) {
    let email = rows::entry_row(tr!("E-Mail").as_ref());
    email.set_input_purpose(gtk4::InputPurpose::Email);
    let password = rows::password_row(tr!("Password").as_ref());
    let account = rows::group("", "", &[email.upcast_ref(), password.upcast_ref()]);
    let create = gtk4::LinkButton::with_label(SITE, tr!("Create an Account").as_ref());
    create.set_halign(gtk4::Align::Center);
    let link = rows::group("", "", &[create.upcast_ref()]);
    let error = adw::Banner::new("");

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&error);
    let page = rows::page(&[&account, &link]);
    page.set_vexpand(true);
    content.append(&page);

    let log_in = gtk4::Button::new();
    let label = gtk4::Stack::new();
    label.add_named(&gtk4::Label::new(Some(tr!("Log In").as_ref())), Some("text"));
    label.add_named(&adw::Spinner::new(), Some("wait"));
    log_in.set_child(Some(&label));
    log_in.set_sensitive(false);
    let dialog = form_dialog("MyJDownloader", &log_in, &content, (420, 330));
    dialog.set_focus(Some(&email));

    for row in [email.upcast_ref::<gtk4::Editable>(), password.upcast_ref()] {
        let (log_in, email, password) = (log_in.downgrade(), email.downgrade(), password.downgrade());
        row.connect_changed(move |_| {
            if let (Some(log_in), Some(email), Some(password)) =
                (log_in.upgrade(), email.upgrade(), password.upgrade())
            {
                log_in.set_sensitive(email.text().contains('@') && !password.text().is_empty());
            }
        });
    }
    email.set_activates_default(true);
    password.set_activates_default(true);
    let on_done = std::rc::Rc::new(on_done);
    log_in.connect_clicked({
        let (service, dialog) = (service.clone(), dialog.downgrade());
        move |button| {
            error.set_revealed(false);
            button.set_sensitive(false);
            account.set_sensitive(false);
            label.set_visible_child_name("wait");
            let (service, dialog, on_done) = (service.clone(), dialog.clone(), on_done.clone());
            let (error, button) = (error.clone(), button.clone());
            let (account, label, password) = (account.clone(), label.clone(), password.clone());
            let (user, secret) = (email.text().trim().to_string(), password.text().to_string());
            api_call(
                move || service.log_in(&user, &secret),
                move |result| {
                    on_done();
                    let message = match result {
                        Ok(Some(error)) if error.is_final() => error_text(error),
                        Ok(_) => {
                            if let Some(dialog) = dialog.upgrade() {
                                dialog.close();
                            }
                            return;
                        }
                        Err(e) => {
                            log::warn!("couldn't log in to MyJDownloader: {e}");
                            tr!("JDownloader doesn't answer").to_string()
                        }
                    };
                    error.set_title(&message);
                    error.set_revealed(true);
                    label.set_visible_child_name("text");
                    account.set_sensitive(true);
                    button.set_sensitive(true);
                    password.grab_focus();
                },
            );
        }
    });
    dialog.present(Some(parent));
}
