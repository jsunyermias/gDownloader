use adw::prelude::*;
use gtk4::glib;
use log::{error, info};
use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use crate::gui::dialogs::{account_login_dialog, AccountAddDialog};
use crate::gui::favicon;
use crate::gui::spawn::api_call;
use crate::jd::api::direct::remote;
use crate::jd::{AccountQuery, AccountStorable, JdAccounts};

use super::rows;

fn wait_ready(accounts: &JdAccounts) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if accounts.is_ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

/// What to say about an account, with an icon and its style.
fn account_status(acc: &AccountStorable) -> (String, &'static str, &'static str) {
    if !acc.enabled {
        return (tr!("Disabled").to_string(), "action-unavailable-symbolic", "dimmed");
    }
    if !acc.valid {
        let text = acc.error_string.clone().unwrap_or_else(|| tr!("Invalid").to_string());
        return (text, "dialog-warning-symbolic", "error");
    }
    (tr!("Account is ok").to_string(), "object-select-symbolic", "success")
}

fn human_size(bytes: i64) -> String {
    glib::format_size_full(bytes.max(0) as u64, glib::FormatSizeFlags::IEC_UNITS).to_string()
}

fn traffic_left(acc: &AccountStorable) -> String {
    if !acc.valid || !acc.enabled {
        return "—".to_string();
    }
    match (acc.traffic_left.unwrap_or(-1), acc.traffic_max.unwrap_or(0)) {
        (left, _) if left < 0 => tr!("Unlimited").to_string(),
        (left, max) if max > 0 => format!("{} / {}", human_size(left), human_size(max)),
        (left, _) => human_size(left),
    }
}

fn account_expires(ts: Option<i64>) -> String {
    ts.filter(|ts| *ts > 0)
        .and_then(|ts| glib::DateTime::from_unix_local(ts / 1000).ok())
        .and_then(|date| date.format("%x").ok())
        .map_or_else(|| "—".to_string(), |date| date.to_string())
}

/// The premium accounts: each is a row that shows its details when expanded.
pub struct AccountList;

impl AccountList {
    pub fn build(accounts: &JdAccounts) -> adw::PreferencesGroup {
        let group = rows::group(tr!("Accounts").as_ref(), "", &[]);
        let refresh_btn = rows::icon_button("view-refresh-symbolic", tr!("Refresh").as_ref());
        group.set_header_suffix(Some(&refresh_btn));
        let add_row = adw::ButtonRow::builder()
            .title(tr!("Add").to_string())
            .start_icon_name("list-add-symbolic")
            .build();
        group.add(&add_row);

        let uuids: Rc<RefCell<Vec<u64>>> = Rc::default();
        let (tx, rx) = async_channel::unbounded::<Vec<AccountStorable>>();
        let reload: Rc<dyn Fn()> = Rc::new({
            let accounts = accounts.clone();
            move || {
                let (tx, accounts) = (tx.clone(), accounts.clone());
                let choice = remote::choice();
                thread::spawn(move || {
                    if !wait_ready(&accounts) {
                        return;
                    }
                    let query = AccountQuery {
                        user_name: true,
                        enabled: true,
                        valid: true,
                        valid_until: true,
                        traffic_left: true,
                        traffic_max: true,
                        error: true,
                        start_at: 0,
                        max_results: -1,
                        uuid_list: None,
                    };
                    let list = accounts.list_accounts(&query);
                    // Not those of another JDownloader.
                    if let Some(list) = list.ok().filter(|_| choice == remote::choice()) {
                        let _ = tx.try_send(list);
                    }
                });
            }
        });
        reload();
        crate::gui::devices::on_change({
            let reload = reload.clone();
            move || reload()
        });

        // By hoster, as it may take a while to get them.
        let icons: Rc<RefCell<Vec<(String, gtk4::Image)>>> = Rc::default();
        favicon::connect_changed({
            let icons = Rc::downgrade(&icons);
            move || {
                let Some(icons) = icons.upgrade() else {
                    return;
                };
                for (host, image) in icons.borrow().iter() {
                    image.set_from_gicon(&favicon::icon(host));
                }
            }
        });

        glib::MainContext::default().spawn_local({
            let (group, add_row, uuids) = (group.clone(), add_row.clone(), uuids.clone());
            let (accounts, reload) = (accounts.clone(), reload.clone());
            async move {
                let mut shown: Vec<(u64, adw::ExpanderRow)> = Vec::new();
                while let Ok(list) = rx.recv().await {
                    info!("account list received {} accounts", list.len());
                    let mut expanded = Vec::new();
                    for (uuid, row) in shown.drain(..) {
                        if row.is_expanded() {
                            expanded.push(uuid);
                        }
                        group.remove(&row);
                    }
                    group.remove(&add_row);
                    uuids.replace(list.iter().map(|acc| acc.uuid).collect());
                    icons.borrow_mut().clear();
                    for acc in &list {
                        let (row, icon) = build_row(&accounts, acc, &reload);
                        icons.borrow_mut().push((acc.hostname.clone(), icon));
                        favicon::request(accounts.api(), &acc.hostname);
                        row.set_expanded(expanded.contains(&acc.uuid));
                        group.add(&row);
                        shown.push((acc.uuid, row));
                    }
                    group.add(&add_row);
                }
            }
        });

        add_row.connect_activated({
            let (accounts, reload) = (accounts.clone(), reload.clone());
            move |row| AccountAddDialog::show(row, &accounts, reload.clone())
        });
        refresh_btn.connect_clicked({
            let accounts = accounts.clone();
            move |_| {
                let ids = uuids.borrow().clone();
                if ids.is_empty() {
                    reload();
                    return;
                }
                let (accounts, reload) = (accounts.clone(), reload.clone());
                api_call(move || accounts.refresh_accounts(&ids, false), move |_| reload());
            }
        });
        group
    }
}

/// The row of an account, and its icon.
fn build_row(
    accounts: &JdAccounts,
    acc: &AccountStorable,
    reload: &Rc<dyn Fn()>,
) -> (adw::ExpanderRow, gtk4::Image) {
    let row = adw::ExpanderRow::builder()
        .use_markup(false)
        .title(&acc.hostname)
        .subtitle(acc.username.as_deref().unwrap_or_default())
        .build();
    let icon = gtk4::Image::from_gicon(&favicon::icon(&acc.hostname));
    row.add_prefix(&icon);
    let (status, status_icon, style) = account_status(acc);
    let status_image = gtk4::Image::from_icon_name(status_icon);
    status_image.set_tooltip_text(Some(&status));
    status_image.add_css_class(style);
    row.add_suffix(&status_image);

    let enabled = rows::switch_row(tr!("Use This Account").as_ref());
    enabled.set_active(acc.enabled);
    enabled.connect_active_notify({
        let (accounts, uuid, reload) = (accounts.clone(), acc.uuid, reload.clone());
        move |row| {
            let (accounts, reload, active) = (accounts.clone(), reload.clone(), row.is_active());
            api_call(
                move || if active { accounts.enable_accounts(&[uuid]) } else { accounts.disable_accounts(&[uuid]) },
                move |result| {
                    if let Err(e) = result {
                        error!("the account couldn't be changed: {e:#}");
                    }
                    reload();
                },
            );
        }
    });
    row.add_row(&enabled);
    for (title, value) in [
        (tr!("Status"), status),
        (tr!("Expire Date"), account_expires(acc.valid_until)),
        (tr!("Download Traffic left"), traffic_left(acc)),
    ] {
        row.add_row(
            &adw::ActionRow::builder()
                .use_markup(false)
                .title(title.to_string())
                .subtitle(value)
                .subtitle_selectable(true)
                .css_classes(["property"])
                .build(),
        );
    }
    let change = adw::ButtonRow::builder().title(tr!("Change Login…").to_string()).build();
    change.connect_activated({
        let (accounts, acc, reload) = (accounts.clone(), acc.clone(), reload.clone());
        move |row| account_login_dialog(row, &accounts, &acc, reload.clone())
    });
    row.add_row(&change);
    let remove = adw::ButtonRow::builder().title(tr!("Remove").to_string()).build();
    remove.add_css_class("destructive-action");
    remove.connect_activated({
        let (accounts, uuid, reload) = (accounts.clone(), acc.uuid, reload.clone());
        let name = format!("{} ({})", acc.hostname, acc.username.as_deref().unwrap_or("—"));
        move |row| {
            let (accounts, reload) = (accounts.clone(), reload.clone());
            crate::gui::dialogs::confirm(
                row,
                "skip_confirm_account_remove",
                tr!("Are you sure?").as_ref(),
                &name,
                &[],
                move |_| {
                    api_call(
                        move || accounts.remove_accounts(&[uuid]),
                        move |result| match result {
                            Ok(_) => reload(),
                            Err(e) => error!("remove_accounts failed: {}", e),
                        },
                    );
                },
            );
        }
    });
    row.add_row(&remove);
    (row, icon)
}
