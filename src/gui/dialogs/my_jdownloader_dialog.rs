use adw::prelude::*;

use crate::gui::components::rows;
use crate::gui::components::settings::error_text;
use crate::gui::dialogs::form_dialog;
use crate::gui::spawn::api_call;
use crate::jd::MyJdError;

/// Where the account is created, and the password recovered.
const SITE: &str = "https://my.jdownloader.org";

/// Asks for the account of MyJDownloader, and closes once JDownloader is connected with it.
/// `on_done` is called then.
pub fn log_in_dialog(parent: &impl IsA<gtk4::Widget>, jar: std::path::PathBuf, on_done: impl Fn() + 'static) {
    let email = rows::entry_row(tr!("E-Mail").as_ref());
    email.set_input_purpose(gtk4::InputPurpose::Email);
    let password = rows::password_row(tr!("Password").as_ref());
    let account = rows::group("", tr!("JDownloader keeps the account in this computer.").as_ref(), &[email.upcast_ref(), password.upcast_ref()]);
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
    let dialog = form_dialog("MyJDownloader", &log_in, &content, (420, 430));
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
        let dialog = dialog.downgrade();
        move |button| {
            error.set_revealed(false);
            button.set_sensitive(false);
            account.set_sensitive(false);
            label.set_visible_child_name("wait");
            let (jar, dialog, on_done) = (jar.clone(), dialog.clone(), on_done.clone());
            let (error, button) = (error.clone(), button.clone());
            let (account, label, password) = (account.clone(), label.clone(), password.clone());
            let (user, secret) = (email.text().trim().to_string(), password.text().to_string());
            api_call(
                move || crate::jd::api::direct::login(
                    jar.parent().expect("validated JAR directory"), &user, &secret),
                move |result| {
                    let Some(dialog) = dialog.upgrade() else { return };
                    let Err(e) = result else {
                        password.set_text("");
                        dialog.close();
                        on_done();
                        return;
                    };
                    let message = match e.downcast_ref::<MyJdError>() {
                        Some(MyJdError::Offline) | None => {
                            log::warn!("couldn't log in to MyJDownloader: {e}");
                            tr!("Can't connect with MyJDownloader. Check the Internet connection.").to_string()
                        }
                        Some(error) => error_text(*error),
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

/// Remote authentication ends at the same readiness transition as a local launch.
pub fn remote_login(parent: &impl IsA<gtk4::Widget>, on_done: impl Fn() + 'static) {
    use crate::jd::api::direct::remote::Account;
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    let email = rows::entry_row(tr!("E-Mail").as_ref());
    email.set_input_purpose(gtk4::InputPurpose::Email);
    let password = rows::password_row(tr!("Password").as_ref());
    password.set_activates_default(true);
    let form = rows::group("", &tr!("Your credentials will only be used for this session."),
        &[email.upcast_ref(), password.upcast_ref()]);
    let devices = adw::ComboRow::builder().title(tr!("Device")).use_markup(false).build();
    let picker = rows::group("", &tr!("Choose the device that will receive your commands."),
        &[devices.upcast_ref()]);
    picker.set_visible(false);
    let error = adw::Banner::new("");
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&error);
    content.append(&rows::page(&[&form, &picker]));
    let submit = gtk4::Button::with_label(&tr!("Log In"));
    submit.set_sensitive(false);
    for row in [email.upcast_ref::<gtk4::Editable>(), password.upcast_ref()] {
        let (button,email,password) = (submit.downgrade(),email.downgrade(),password.downgrade());
        row.connect_changed(move |_| {
            if let (Some(button), Some(email), Some(password)) = (button.upgrade(), email.upgrade(), password.upgrade()) {
                button.set_sensitive(email.text().contains('@') && !password.text().is_empty());
            }
        });
    }
    let dialog = form_dialog("MyJDownloader Remote", &submit, &content, (440, 350));
    dialog.set_focus(Some(&email));
    let account = Rc::new(RefCell::new(None::<Arc<Account>>));
    let on_done = Rc::new(on_done);
    submit.connect_clicked({
        let dialog = dialog.downgrade();
        move |button| {
            let (button, dialog, error, content) = (button.clone(), dialog.clone(), error.clone(), content.clone());
            error.set_revealed(false);
            button.set_sensitive(false);
            content.set_sensitive(false);
            if let Some(user) = account.borrow().clone() {
                let index = devices.selected() as usize;
                let on_done = on_done.clone();
                api_call(move || user.connect(index), move |result| {
                    let Some(dialog) = dialog.upgrade().filter(|d| d.is_mapped()) else { return };
                    if result.and_then(|device| device.activate()).is_ok() {
                        dialog.close();
                        on_done();
                    } else {
                        error.set_title(&tr!("Device unavailable. Choose a connected device or sign in again."));
                        error.set_revealed(true);
                        content.set_sensitive(true);
                        button.set_sensitive(true);
                    }
                });
            } else {
                let (user,secret) = (email.text().to_string(),password.text().to_string());
                password.set_text("");
                let (form,picker,devices,account) = (form.clone(),picker.clone(),devices.clone(),account.clone());
                api_call(move || Account::login(&user,&secret), move |result| {
                    if !dialog.upgrade().is_some_and(|d| d.is_mapped()) { return; }
                    content.set_sensitive(true);
                    match result {
                        Ok(user) => {
                            let names = gtk4::StringList::new(&[]);
                            for (id,name) in &user.devices {
                                names.append(&format!("{} · {}",name,&id[..8]));
                            }
                            devices.set_model(Some(&names));
                            devices.set_selected(0);
                            *account.borrow_mut() = Some(Arc::new(user));
                            form.set_visible(false);
                            picker.set_visible(true);
                            button.set_label(&tr!("Connect"));
                            button.set_sensitive(true);
                            devices.grab_focus();
                        }
                        Err(_) => {
                            error.set_title(&tr!("Check your login, network and connected devices."));
                            error.set_revealed(true);
                        }
                    }
                });
            }
        }
    });
    dialog.present(Some(parent));
}
