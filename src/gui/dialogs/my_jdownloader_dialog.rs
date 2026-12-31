use adw::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::gui::components::rows;
use crate::gui::components::settings::error_text;
use crate::gui::dialogs::form_dialog;
use crate::gui::spawn::api_call;
use crate::jd::api::direct::{self, remote};
use crate::jd::MyJdError;

enum Step {
    Local(direct::Login),
    Choose(remote::Devices),
    Connected(remote::Remote),
}

/// Where the account is created, and the password recovered.
const SITE: &str = "https://my.jdownloader.org";

/// With the handler of the desktop, independent of the private captcha browser.
pub fn open_my_jdownloader(parent: &gtk4::Window) {
    gtk4::UriLauncher::new(SITE).launch(Some(parent), gtk4::gio::Cancellable::NONE, |result| {
        if let Err(e) = result {
            crate::gui::spawn::failed("opening MyJDownloader", e.to_string());
        }
    });
}

/// Asks for the account of MyJDownloader, and closes once JDownloader is connected with it.
/// Without a local JAR the user picks a remote device instead. Only call `on_done` after
/// the selected device has answered or the local account has been saved.
pub fn log_in_dialog(parent: &impl IsA<gtk4::Widget>, jar: Option<std::path::PathBuf>, on_done: impl Fn() + 'static) {
    let email = rows::entry_row(tr!("E-Mail").as_ref());
    email.set_input_purpose(gtk4::InputPurpose::Email);
    let password = rows::password_row(tr!("Password").as_ref());
    let note = if jar.is_none() {
        tr!("Sign in to choose a running JDownloader. Your password is not saved on this computer.")
    } else {
        tr!("JDownloader keeps the account in this computer.")
    };
    let account = rows::group("", &note, &[email.upcast_ref(), password.upcast_ref()]);
    let devices = Rc::new(RefCell::new(None::<Arc<remote::Devices>>));
    let selector = rows::combo_row(&tr!("Device"), &[]);
    let selection = rows::group("", &tr!("Downloads stay on the selected device."), &[selector.upcast_ref()]);
    selection.set_visible(false);
    let create = gtk4::LinkButton::with_label(SITE, tr!("Create an Account").as_ref());
    create.set_halign(gtk4::Align::Center);
    let link = rows::group("", "", &[create.upcast_ref()]);
    let error = adw::Banner::new("");

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&error);
    let page = rows::page(&[&account, &link, &selection]);
    page.set_vexpand(true);
    content.append(&page);

    let log_in = gtk4::Button::new();
    let label = gtk4::Stack::new();
    let action = gtk4::Label::new(Some(tr!("Log In").as_ref()));
    label.add_named(&action, Some("text"));
    label.add_named(&adw::Spinner::new(), Some("wait"));
    log_in.set_child(Some(&label));
    log_in.set_sensitive(false);
    let title = if jar.is_some() { "MyJDownloader".to_string() } else { tr!("MyJDownloader Remote").to_string() };
    let dialog = form_dialog(&title, &log_in, &content, (450, 430));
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
    let on_done = Rc::new(on_done);
    let is_closed = Rc::new(std::cell::Cell::new(false));
    dialog.connect_closed({
        let is_closed = is_closed.clone();
        move |_| is_closed.set(true)
    });
    log_in.connect_clicked({
        let dialog = dialog.downgrade();
        move |button| {
            button.grab_focus();
            error.set_revealed(false);
            button.set_sensitive(false);
            account.set_sensitive(false);
            selection.set_sensitive(false);
            label.set_visible_child_name("wait");
            let (jar, dialog, on_done) = (jar.clone(), dialog.clone(), on_done.clone());
            let (error, button, is_closed) = (error.clone(), button.clone(), is_closed.clone());
            let (account, label, password) = (account.clone(), label.clone(), password.clone());
            let (user, secret) = (email.text().trim().to_string(), password.text().to_string());
            let (selector, selection, devices) = (selector.clone(), selection.clone(), devices.clone());
            let (action, link) = (action.clone(), link.clone());
            let choice = devices.borrow().clone();
            let index = selector.selected() as usize;
            api_call(
                move || {
                    if let Some(jar) = jar {
                        direct::check(jar.parent().expect("validated JAR directory"), &user, &secret).map(Step::Local)
                    } else if let Some(list) = choice {
                        list.connect(index).map(Step::Connected)
                    } else {
                        remote::devices(&user, &secret).map(Step::Choose)
                    }
                },
                move |result| {
                    let Some(dialog) = dialog.upgrade().filter(|d| !is_closed.get() && d.is_mapped()) else { return };
                    // Not before, as it may have been cancelled while it was checked.
                    label.set_visible_child_name("text");
                    selection.set_sensitive(true);
                    let result = result.and_then(|step| match step {
                        Step::Local(login) => login.save().map(|_| None),
                        Step::Connected(remote) => {
                            remote.activate();
                            Ok(None)
                        }
                        Step::Choose(list) => Ok(Some(list)),
                    });
                    let message = match result {
                        Ok(None) => {
                            password.set_text("");
                            dialog.close();
                            on_done();
                            return;
                        }
                        Ok(Some(list)) => {
                            let names = list.names();
                            if !names.is_empty() {
                                let model = gtk4::StringList::new(&[]);
                                for name in names {
                                    model.append(&name);
                                }
                                selector.set_model(Some(&model));
                                devices.replace(Some(Arc::new(list)));
                                password.set_text("");
                                account.set_visible(false);
                                link.set_visible(false);
                                selection.set_visible(true);
                                action.set_label(&tr!("Connect"));
                                button.set_sensitive(true);
                                selector.grab_focus();
                                return;
                            }
                            tr!("No devices online. Start JDownloader and sign in to the same account there, then try again.").to_string()
                        }
                        Err(_) if devices.borrow().is_some() => {
                            button.set_sensitive(true);
                            error.set_title(&tr!("Could not reach this device. Choose another device or try again."));
                            error.set_revealed(true);
                            return;
                        }
                        Err(e) => match e.downcast_ref::<MyJdError>() {
                            Some(MyJdError::Offline) | None => {
                                log::warn!("couldn't log in to MyJDownloader: {e}");
                                tr!("Can't connect with MyJDownloader. Check the Internet connection.").to_string()
                            }
                            Some(error) => error_text(*error),
                        },
                    };
                    error.set_title(&message);
                    error.set_revealed(true);
                    account.set_sensitive(true);
                    button.set_sensitive(true);
                    password.grab_focus();
                },
            );
        }
    });
    dialog.present(Some(parent));
}
