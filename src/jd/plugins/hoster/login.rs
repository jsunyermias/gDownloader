use adw::prelude::*;

use super::HosterAccountBuilder;
use crate::gui::components::rows;

/// A user name and a password, as most hosters have.
pub struct Login {
    group: adw::PreferencesGroup,
    username: adw::EntryRow,
    password: adw::PasswordEntryRow,
}

impl Login {
    pub fn new() -> Self {
        let username = rows::entry_row(tr!("Username").as_ref());
        let password = rows::password_row(tr!("Password").as_ref());
        username.set_activates_default(true);
        password.set_activates_default(true);
        let group = rows::group("", "", &[username.upcast_ref(), password.upcast_ref()]);
        Self { group, username, password }
    }
}

impl HosterAccountBuilder for Login {
    fn group(&self) -> adw::PreferencesGroup {
        self.group.clone()
    }

    fn credentials(&self) -> (String, String) {
        (self.username.text().to_string(), self.password.text().to_string())
    }
}
