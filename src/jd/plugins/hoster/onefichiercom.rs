use adw::prelude::*;

use super::HosterAccountBuilder;
use crate::gui::components::rows;

/// How many of the first account types log in with the API key.
const API_TYPES: u32 = 2;

pub struct OneFichierCom {
    group: adw::PreferencesGroup,
    account_type: adw::ComboRow,
    api_key: adw::PasswordEntryRow,
    email: adw::EntryRow,
    password: adw::PasswordEntryRow,
}

impl OneFichierCom {
    pub fn new() -> Self {
        let account_type = rows::combo_row(
            tr!("Account Type").as_ref(),
            &[
                tr!("Premium Account | API Login [Recommended]").to_string(),
                tr!("Premium GOLD Account | API Login [Recommended]").to_string(),
                tr!("Premium Account | Website Login").to_string(),
                tr!("Premium GOLD Account | Website Login").to_string(),
                tr!("Free Account with paid CDN credits").to_string(),
                tr!("Free Account").to_string(),
            ],
        );
        let api_key = rows::password_row(tr!("Premium API Key").as_ref());
        let email = rows::entry_row(tr!("E-Mail").as_ref());
        let password = rows::password_row(tr!("Password").as_ref());
        for (name, row) in [
            ("api", api_key.upcast_ref::<gtk4::Widget>()),
            ("web", email.upcast_ref()),
            ("web", password.upcast_ref()),
        ] {
            account_type
                .bind_property("selected", row, "visible")
                .transform_to(move |_, selected: u32| Some((selected < API_TYPES) == (name == "api")))
                .sync_create()
                .build();
        }
        let group = rows::group(
            "",
            "",
            &[account_type.upcast_ref(), api_key.upcast_ref(), email.upcast_ref(), password.upcast_ref()],
        );
        Self { group, account_type, api_key, email, password }
    }
}

impl HosterAccountBuilder for OneFichierCom {
    fn group(&self) -> adw::PreferencesGroup {
        self.group.clone()
    }

    fn password_rows(&self) -> Vec<adw::PasswordEntryRow> {
        vec![self.api_key.clone(), self.password.clone()]
    }

    fn credentials(&self) -> (String, String) {
        if self.account_type.selected() < API_TYPES {
            (String::new(), self.api_key.text().to_string())
        } else {
            (self.email.text().to_string(), self.password.text().to_string())
        }
    }
}
