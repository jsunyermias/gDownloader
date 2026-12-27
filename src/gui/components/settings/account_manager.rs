use adw::prelude::*;
use gtk4::glib;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::components::{rows, AccountList};
use crate::gui::spawn::api_fire;
use crate::jd::{GeneralSettings, JdAccounts, JdApi, INTERNAL_JD_PORT};

pub struct AccountManagerPage;

impl AccountManagerPage {
    pub fn build() -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
        let general = GeneralSettings::new(Arc::clone(&api));
        let accounts = JdAccounts::new(Arc::clone(&api));

        let use_accounts = rows::switch_row(tr!("Use Account(s) to download").as_ref());
        let use_group = rows::group(
            "",
            tr!("Enter and manage all your Premium/Gold/Platinum accounts.").as_ref(),
            &[use_accounts.upcast_ref()],
        );
        let list = AccountList::build(&accounts);
        let page = rows::page(&[&use_group, &list]);

        let (tx, rx) = async_channel::bounded::<bool>(1);
        let general_for_load = general.clone();
        thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(60) {
                if general_for_load.is_ready() {
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
            if !general_for_load.is_ready() {
                return;
            }
            if let Ok(value) = general_for_load.get_use_available_accounts() {
                let _ = tx.try_send(value);
            }
        });

        glib::MainContext::default().spawn_local(async move {
            if let Ok(value) = rx.recv().await {
                use_accounts.set_active(value);
            }
            use_accounts.connect_active_notify(move |row| {
                let (general, active) = (general.clone(), row.is_active());
                api_fire(move || {
                    let _ = general.set_use_available_accounts(active);
                });
            });
        });

        page
    }
}
