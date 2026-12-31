//! A remote session has no local JAR, filesystem access or process lifecycle.
use super::spawn::api_call;
use crate::jd::{
    api::direct::remote::{Account, Action},
    connection,
};
use adw::prelude::*;
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub fn page() -> adw::ToolbarView {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    let panel = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    panel.set_valign(gtk4::Align::Center);
    panel.set_margin_start(20);
    panel.set_margin_end(20);
    let title = gtk4::Label::new(Some("MyJDownloader Remote"));
    title.add_css_class("title-1");
    panel.append(&title);
    let form = adw::PreferencesGroup::new();
    let email = adw::EntryRow::builder().title(tr!("E-Mail")).build();
    let password = adw::PasswordEntryRow::builder()
        .title(tr!("Password"))
        .build();
    form.add(&email);
    form.add(&password);
    panel.append(&form);
    let login = gtk4::Button::with_label(&tr!("Log In"));
    login.add_css_class("suggested-action");
    panel.append(&login);
    let devices = gtk4::DropDown::from_strings(&[]);
    let controls = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    controls.append(&devices);
    controls.set_visible(false);
    panel.append(&controls);
    let status = gtk4::Label::new(Some(&tr!(
        "Your credentials will only be used for this session."
    )));
    status.set_wrap(true);
    panel.append(&status);
    let account = Rc::new(RefCell::new(None::<Arc<Account>>));
    devices.connect_selected_notify({
        let status = status.clone();
        move |_| status.set_text(&tr!("Refresh to read the selected device."))
    });
    for (action, label) in [
        (Action::Refresh, tr!("Refresh")),
        (Action::Start, tr!("Start downloads")),
        (Action::TogglePause, tr!("Pause or resume")),
        (Action::Stop, tr!("Stop downloads")),
    ] {
        let button = gtk4::Button::with_label(&label);
        controls.append(&button);
        let (controls, account, status, devices) = (
            controls.downgrade(),
            account.clone(),
            status.clone(),
            devices.clone(),
        );
        button.connect_clicked(move |_| {
            let Some(user) = account.borrow().clone() else {
                return;
            };
            let index = devices.selected() as usize;
            let Some(controls) = controls.upgrade() else {
                return;
            };
            controls.set_sensitive(false);
            status.set_text(&tr!("Contacting device…"));
            let status = status.clone();
            api_call(
                move || user.run(index, action),
                move |result| {
                    controls.set_sensitive(true);
                    match result {
                        Ok((state, speed)) => status.set_text(&format!("{state} · {speed} B/s")),
                        Err(_) => status.set_text(&tr!(
                            "Unable to confirm device state. Refresh before retrying."
                        )),
                    }
                },
            );
        });
    }
    login.connect_clicked({
        let login = login.downgrade();
        let controls = controls.downgrade();
        move |_| {
            let (Some(button), Some(controls)) = (login.upgrade(), controls.upgrade()) else {
                return;
            };
            if !controls.is_sensitive() {
                return;
            }
            if account.borrow_mut().take().is_some() {
                controls.set_visible(false);
                devices.set_model(None::<&gtk4::StringList>);
                form.set_visible(true);
                button.set_label(&tr!("Log In"));
                status.set_text("");
                return;
            }
            let (user, secret) = (email.text().to_string(), password.text().to_string());
            password.set_text("");
            button.set_sensitive(false);
            form.set_sensitive(false);
            status.set_text(&tr!("Connecting…"));
            let (account, devices, status, form) = (
                account.clone(),
                devices.clone(),
                status.clone(),
                form.clone(),
            );
            api_call(
                move || Account::login(&user, &secret),
                move |result| {
                    button.set_sensitive(true);
                    form.set_sensitive(true);
                    match result {
                        Ok(user) => {
                            let names = gtk4::StringList::new(&[]);
                            for (id, name) in &user.devices {
                                names.append(&format!("{} · {}", name, &id[..8]));
                            }
                            devices.set_model(Some(&names));
                            devices.set_selected(0);
                            *account.borrow_mut() = Some(Arc::new(user));
                            form.set_visible(false);
                            controls.set_visible(true);
                            button.set_label(&tr!("Log Out"));
                            status.set_text(&tr!("Refresh to read the selected device."));
                        }
                        Err(_) => status
                            .set_text(&tr!("Check your login, network and connected devices.")),
                    }
                },
            );
        }
    });
    let change = gtk4::Button::with_label(&tr!("Change connection…"));
    change.connect_clicked(|button| {
        connection::choose_for_next_start(None);
        let _ = button.activate_action("win.restart", None);
    });
    panel.append(&change);
    let clamp = adw::Clamp::builder()
        .maximum_size(430)
        .child(&panel)
        .build();
    let scroll = gtk4::ScrolledWindow::builder().child(&clamp).build();
    view.set_content(Some(&scroll));
    view
}
