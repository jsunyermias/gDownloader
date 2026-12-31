//! Tells when an account stops working: it's expired, has no traffic left...

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk4::glib;

use crate::gui::events::NewsWatch;
use crate::gui::notifications::{list_names, Button, Kind, Notifier};
use crate::gui::spawn::{api_call, Unchanged};
use crate::jd::{AccountQuery, AccountStorable, JdAccounts, JdApi};

/// JDownloader itself doesn't check them often.
const INTERVAL: Duration = Duration::from_secs(120);

pub fn start(api: Arc<JdApi>, notifier: Notifier) {
    let accounts = JdAccounts::new(api);
    let watch = Rc::new(RefCell::new(NewsWatch::default()));
    // What is wrong in another JDownloader isn't news.
    super::devices::on_change({
        let watch = watch.clone();
        move || drop(watch.take())
    });
    glib::timeout_add_local(INTERVAL, move || {
        if !Kind::Account.is_enabled() {
            return glib::ControlFlow::Continue;
        }
        let (accounts, watch, notifier) = (accounts.clone(), watch.clone(), notifier.clone());
        let asked = Unchanged::since_now();
        api_call(
            move || {
                accounts.list_accounts(&AccountQuery {
                    user_name: false,
                    enabled: true,
                    valid: true,
                    valid_until: false,
                    traffic_left: false,
                    traffic_max: false,
                    error: true,
                    start_at: 0,
                    max_results: -1,
                    uuid_list: None,
                })
            },
            move |found| {
                let Some(found) = found.ok().filter(|_| asked.is_current()) else {
                    return;
                };
                let wrong: Vec<(String, &AccountStorable)> =
                    found.iter().filter(|account| is_wrong(account)).map(|account| (account.uuid.to_string(), account)).collect();
                let news = watch.borrow_mut().update(wrong.iter().map(|(uuid, _)| uuid.as_str()));
                // Without the user, as it may show in the lock screen.
                let texts: Vec<String> = wrong
                    .iter()
                    .filter(|(uuid, _)| news.contains(uuid))
                    .map(|(_, account)| match account.error_string.as_deref().filter(|error| !error.is_empty()) {
                        Some(error) => format!("{}: {error}", account.hostname),
                        None => account.hostname.clone(),
                    })
                    .collect();
                if !texts.is_empty() {
                    notifier.send(Kind::Account, &Kind::Account.title(), &list_names(&texts), &[Button::Accounts]);
                }
            },
        );
        glib::ControlFlow::Continue
    });
}

fn is_wrong(account: &AccountStorable) -> bool {
    account.enabled && (!account.valid || account.error_type.as_deref().is_some_and(|error| !error.is_empty()))
}
