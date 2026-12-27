use adw::prelude::*;
use gtk4::glib;
use log::{error, info, warn};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::dialogs::AccountAddDialog;
use crate::gui::favicon;
use crate::gui::jd_icon;
use crate::gui::spawn::api_call;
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
                    if let Ok(list) = accounts.list_accounts(&query) {
                        let _ = tx.try_send(list);
                    }
                });
            }
        });
        reload();

        // By hoster, as it may take a while to get them.
        let icons: Rc<RefCell<Vec<(String, gtk4::Image)>>> = Rc::default();
        let (icon_tx, icon_rx) = async_channel::unbounded::<String>();
        glib::MainContext::default().spawn_local({
            let icons = icons.clone();
            async move {
                while let Ok(host) = icon_rx.recv().await {
                    for (_, image) in icons.borrow().iter().filter(|(of, _)| *of == host) {
                        image.set_from_gicon(&jd_icon::resolve(&host));
                    }
                }
            }
        });

        glib::MainContext::default().spawn_local({
            let (group, add_row, uuids) = (group.clone(), add_row.clone(), uuids.clone());
            let (accounts, reload) = (accounts.clone(), reload.clone());
            async move {
                let mut shown: Vec<adw::ExpanderRow> = Vec::new();
                while let Ok(list) = rx.recv().await {
                    info!("account list received {} accounts", list.len());
                    for row in shown.drain(..) {
                        group.remove(&row);
                    }
                    group.remove(&add_row);
                    uuids.replace(list.iter().map(|acc| acc.uuid).collect());
                    icons.borrow_mut().clear();
                    let mut missing = HashSet::new();
                    for acc in &list {
                        let (row, icon) = build_row(&accounts, acc, &reload);
                        icons.borrow_mut().push((acc.hostname.clone(), icon));
                        if favicon::cached(&acc.hostname).is_none() {
                            missing.insert(acc.hostname.clone());
                        }
                        group.add(&row);
                        shown.push(row);
                    }
                    group.add(&add_row);

                    for host in missing {
                        let (api, icon_tx) = (Arc::clone(accounts.api()), icon_tx.clone());
                        thread::spawn(move || match favicon::resolve(&api, &host) {
                            Ok(_) => {
                                let _ = icon_tx.try_send(host);
                            }
                            Err(e) => warn!("favicon for {}: {}", host, e),
                        });
                    }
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
    let icon = gtk4::Image::from_gicon(&jd_icon::resolve_or(&acc.hostname, "browse"));
    row.add_prefix(&icon);
    let (status, status_icon, style) = account_status(acc);
    let status_image = gtk4::Image::from_icon_name(status_icon);
    status_image.set_tooltip_text(Some(&status));
    status_image.add_css_class(style);
    row.add_suffix(&status_image);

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
