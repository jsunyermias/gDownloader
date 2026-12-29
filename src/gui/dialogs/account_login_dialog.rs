use std::rc::Rc;

use adw::prelude::*;

use crate::gui::components::rows;
use crate::gui::dialogs::{form_dialog, WaitDialog};
use crate::gui::spawn::api_call;
use crate::jd::plugins::hoster::builder_for;
use crate::jd::{host_of, AccountStorable, JdAccounts, WebLogin};

/// Changes the user name and the password of an account.
pub fn account_login_dialog(
    parent: &impl IsA<gtk4::Widget>,
    accounts: &JdAccounts,
    account: &AccountStorable,
    on_changed: Rc<dyn Fn()>,
) {
    let builder = builder_for(&account.hostname);
    builder.set_username(account.username.as_deref().unwrap_or_default());
    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let error = adw::Banner::new(tr!("The login could not be changed").as_ref());
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&error);
    content.append(&rows::page(&[&builder.group()]));
    let dialog = form_dialog(&account.hostname, &save, &content, (460, 270));
    // JDownloader would forget the one it has.
    save.set_sensitive(false);
    let passwords = builder.password_rows();
    dialog.set_focus(passwords.first());
    for row in passwords {
        let (save, builder) = (save.downgrade(), Rc::downgrade(&builder));
        row.connect_changed(move |_| {
            if let Some((save, builder)) = save.upgrade().zip(builder.upgrade()) {
                save.set_sensitive(!builder.credentials().1.is_empty());
            }
        });
    }

    save.connect_clicked({
        let (dialog, accounts, id) = (dialog.downgrade(), accounts.clone(), account.uuid);
        move |button| {
            error.set_revealed(false);
            let (username, password) = builder.credentials();
            if password.is_empty() {
                return;
            }
            let wait = WaitDialog::show(button, tr!("Change Login").as_ref());
            let accounts = accounts.clone();
            let (dialog, error, on_changed) = (dialog.clone(), error.clone(), on_changed.clone());
            api_call(
                move || accounts.change_login(id, &username, &password),
                move |result| {
                    wait.close();
                    if let Err(e) = result {
                        log::warn!("the login of the account couldn't be changed: {e:#}");
                        error.set_revealed(true);
                        return;
                    }
                    if let Some(dialog) = dialog.upgrade() {
                        dialog.close();
                    }
                    on_changed();
                },
            );
        }
    });
    dialog.present(Some(parent));
}

const KINDS: [&str; 2] = ["HTTP", "FTP"];

/// Edits how to log in to a site or an FTP server.
pub fn web_login_dialog(parent: &gtk4::Widget, login: WebLogin, on_save: Rc<dyn Fn(WebLogin)>) {
    let kind = rows::combo_row(tr!("Protocol").as_ref(), &KINDS.map(String::from));
    rows::select_value(&kind, &KINDS, &login.kind);
    let host = rows::entry_row(tr!("Server").as_ref());
    host.set_text(&login.host);
    let username = rows::entry_row(tr!("Username").as_ref());
    username.set_text(&login.username);
    let password = rows::password_row(tr!("Password").as_ref());
    for entry in [host.upcast_ref::<adw::EntryRow>(), &username, password.upcast_ref()] {
        entry.set_activates_default(true);
    }
    let group = rows::group(
        "",
        "",
        &[kind.upcast_ref(), host.upcast_ref(), username.upcast_ref(), password.upcast_ref()],
    );
    if login.id.is_some() {
        group.set_description(Some(tr!("Leave the password empty to keep the current one.").as_ref()));
    }

    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let check: Rc<dyn Fn()> = Rc::new({
        let (save, host, username) = (save.downgrade(), host.downgrade(), username.downgrade());
        move || {
            if let (Some(save), Some(host), Some(username)) = (save.upgrade(), host.upgrade(), username.upgrade()) {
                save.set_sensitive(!host_of(&host.text()).is_empty() && !username.text().is_empty());
            }
        }
    });
    check();
    for entry in [&host, &username] {
        let check = check.clone();
        entry.connect_changed(move |_| check());
    }
    let dialog = form_dialog(tr!("Web Login").as_ref(), &save, &rows::page(&[&group]), (460, 360));
    dialog.set_focus(login.id.is_none().then_some(&host));
    save.connect_clicked({
        let dialog = dialog.downgrade();
        move |_| {
            let mut login = login.clone();
            login.kind = KINDS[kind.selected().min(1) as usize].to_string();
            login.host = host_of(&host.text()).to_string();
            login.username = username.text().to_string();
            login.password = Some(password.text().to_string()).filter(|password| !password.is_empty());
            on_save(login);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    dialog.present(Some(parent));
}
