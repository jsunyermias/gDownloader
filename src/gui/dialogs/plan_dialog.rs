use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk4::glib;
use serde_json::{json, Value};

use super::form_dialog;
use crate::gui::components::rows;
use crate::gui::components::speed_row::SpeedRow;
use crate::gui::spawn::api_call;
use crate::jd::{AccountQuery, AccountStorable, JdAccounts, JdApi, Plan, PlanTime, INTERNAL_JD_PORT};

/// What JDownloader calls them.
pub const DAYS: [&str; 7] = ["MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY", "SUNDAY"];
const TIMES: [PlanTime; 4] = [PlanTime::Days, PlanTime::Once, PlanTime::Hourly, PlanTime::Interval];
const ACTIONS: [&str; 16] = [
    "START_DOWNLOAD",
    "STOP_DOWNLOAD",
    "PAUSE_DOWNLOADS",
    "UNPAUSE_DOWNLOAD",
    "ADD_ALL_DOWNLOADS",
    "SET_DOWNLOADSPEED",
    "DISABLE_SPEEDLIMIT",
    "SET_CONNECTIONS",
    "SET_CHUNKS",
    "SET_STOPMARK",
    "RECONNECT",
    "ENABLE_RECONNECT",
    "DISABLE_RECONNECT",
    "ENABLE_ACCOUNT",
    "DISABLE_ACCOUNT",
    "RESTART",
];

pub fn action_name(action: &str) -> String {
    match action {
        "START_DOWNLOAD" => tr!("Start downloads"),
        "STOP_DOWNLOAD" => tr!("Stop downloads"),
        "PAUSE_DOWNLOADS" => tr!("Turn the slow mode on"),
        "UNPAUSE_DOWNLOAD" => tr!("Turn the slow mode off"),
        "ADD_ALL_DOWNLOADS" => tr!("Add all the links to the downloads"),
        "SET_DOWNLOADSPEED" => tr!("Limit the speed"),
        "DISABLE_SPEEDLIMIT" => tr!("Remove the speed limit"),
        "SET_CONNECTIONS" => tr!("Change the simultaneous downloads"),
        "SET_CHUNKS" => tr!("Change the chunks per download"),
        "SET_STOPMARK" => tr!("Stop after the current downloads"),
        "RECONNECT" => tr!("Reconnect"),
        "ENABLE_RECONNECT" => tr!("Turn the automatic reconnection on"),
        "DISABLE_RECONNECT" => tr!("Turn the automatic reconnection off"),
        "ENABLE_ACCOUNT" => tr!("Enable an account"),
        "DISABLE_ACCOUNT" => tr!("Disable an account"),
        "RESTART" => tr!("Restart JDownloader"),
        // One that can only be made in JDownloader.
        other => return other.to_string(),
    }
    .to_string()
}

/// The short name of a day, from 0 for Monday.
pub fn day_name(day: usize) -> String {
    // The first one was a Monday.
    let date = glib::DateTime::from_utc(2024, 1, 1 + day as i32, 12, 0, 0.0);
    date.and_then(|date| date.format("%a")).map(Into::into).unwrap_or_default()
}

/// Two digits, as those of a clock.
fn clock_spin(max: f64, name: &str) -> gtk4::SpinButton {
    let spin = gtk4::SpinButton::with_range(0.0, max, 1.0);
    spin.set_wrap(true);
    spin.set_numeric(true);
    spin.set_width_chars(2);
    spin.set_valign(gtk4::Align::Center);
    spin.set_tooltip_text(Some(name));
    spin.connect_output(|spin| {
        spin.set_text(&format!("{:02}", spin.value_as_int()));
        glib::Propagation::Stop
    });
    spin
}

/// Lets the user edit `plan`, and calls `on_save` with it.
pub fn plan_dialog(parent: &gtk4::Widget, plan: Plan, on_save: Rc<dyn Fn(Plan)>) {
    let name = rows::entry_row(tr!("Name").as_ref());
    // Without one of its own, it's that of its action.
    if plan.name != action_name(&plan.action) {
        name.set_text(&plan.name);
    }

    // ── What ────────────────────────────────────────────────────────────────
    let mut actions: Vec<String> = ACTIONS.iter().map(|action| action.to_string()).collect();
    if !actions.contains(&plan.action) {
        actions.push(plan.action.clone());
    }
    let names: Vec<String> = actions.iter().map(|action| action_name(action)).collect();
    let action = rows::combo_row(tr!("Action").as_ref(), &names);
    rows::show_whole_options(&action, |_| None);
    action.set_selected(actions.iter().position(|action| *action == plan.action).unwrap_or(0) as u32);
    let bytes = Rc::new(std::cell::Cell::new(plan.parameter("downloadspeed").as_i64().unwrap_or(1 << 20) as i32));
    let speed = SpeedRow::new(tr!("Speed").as_ref(), {
        let bytes = bytes.clone();
        move |speed| bytes.set(speed)
    });
    speed.show(bytes.get());
    let number = |title: &str, key: &str| {
        let row = rows::spin_row(title, 1.0, 20.0, 1.0);
        row.set_value(plan.parameter(key).as_f64().unwrap_or(1.0));
        row
    };
    let connections = number(tr!("Max. simultaneous Downloads").as_ref(), "connections");
    let chunks = number(tr!("Max. Chunks per Download").as_ref(), "chunks");
    let account = rows::combo_row(tr!("Account").as_ref(), &[]);
    // The hoster and the user of each one.
    let accounts: Rc<RefCell<Vec<(String, String)>>> = Rc::default();

    // ── When ────────────────────────────────────────────────────────────────
    let now = glib::DateTime::now_local().expect("the time");
    let start = glib::DateTime::from_unix_local(plan.timestamp).unwrap_or_else(|_| now.clone());
    let repeat = rows::combo_row(
        tr!("Repeat").as_ref(),
        &[
            tr!("On some days").to_string(),
            tr!("Only once").to_string(),
            tr!("Every hour").to_string(),
            tr!("At intervals").to_string(),
        ],
    );
    repeat.set_selected(TIMES.iter().position(|time| *time == plan.time_type).unwrap_or(0) as u32);

    let days: Vec<gtk4::ToggleButton> = (0..7)
        .map(|day| {
            let button = gtk4::ToggleButton::with_label(&day_name(day));
            button.add_css_class("day");
            button.set_hexpand(true);
            button.set_active(plan.days.iter().any(|chosen| chosen == DAYS[day]));
            button
        })
        .collect();
    let day_box = gtk4::Box::builder()
        .homogeneous(true)
        .spacing(3)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    for button in &days {
        day_box.append(button);
    }
    let day_row = adw::PreferencesRow::builder().activatable(false).focusable(false).child(&day_box).build();

    let calendar = gtk4::Calendar::new();
    calendar.select_day(&start);
    let date_button = gtk4::MenuButton::builder()
        .popover(&gtk4::Popover::builder().child(&calendar).build())
        .valign(gtk4::Align::Center)
        .build();
    let show_date = {
        let button = date_button.downgrade();
        move |calendar: &gtk4::Calendar| {
            if let Some(button) = button.upgrade() {
                button.set_label(&calendar.date().format("%x").unwrap_or_default());
            }
        }
    };
    show_date(&calendar);
    calendar.connect_day_selected(show_date);
    let date = adw::ActionRow::builder().title(tr!("Date").to_string()).build();
    date.add_suffix(&date_button);

    let (hour, minute) = (clock_spin(23.0, tr!("Hours").as_ref()), clock_spin(59.0, tr!("Minutes").as_ref()));
    hour.set_value(start.hour().into());
    minute.set_value(start.minute().into());
    let clock = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    clock.append(&hour);
    clock.append(&gtk4::Label::new(Some(":")));
    clock.append(&minute);
    let time = adw::ActionRow::builder().title(tr!("Time").to_string()).build();
    time.add_suffix(&clock);

    let at_minute = rows::spin_row(tr!("Minute").as_ref(), 0.0, 59.0, 1.0);
    at_minute.set_value(start.minute().into());
    let interval_hours = rows::spin_row(tr!("Hours").as_ref(), 0.0, 999.0, 1.0);
    interval_hours.set_value(plan.interval_hour.into());
    let interval_minutes = rows::spin_row(tr!("Minutes").as_ref(), 0.0, 59.0, 1.0);
    interval_minutes.set_value(plan.interval_minute.into());

    let content = rows::page(&[
        &rows::group("", "", &[name.upcast_ref()]),
        &rows::group(
            "",
            "",
            &[
                action.upcast_ref(),
                speed.row.upcast_ref(),
                connections.upcast_ref(),
                chunks.upcast_ref(),
                account.upcast_ref(),
            ],
        ),
        &rows::group(
            "",
            "",
            &[
                repeat.upcast_ref(),
                day_row.upcast_ref(),
                date.upcast_ref(),
                time.upcast_ref(),
                at_minute.upcast_ref(),
                interval_hours.upcast_ref(),
                interval_minutes.upcast_ref(),
            ],
        ),
    ]);
    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let dialog = form_dialog(tr!("Plan").as_ref(), &save, &content, (480, 560));

    let time_type = {
        let repeat = repeat.clone();
        move || TIMES.get(repeat.selected() as usize).copied().unwrap_or_default()
    };
    // What the date and the time say, for a plan that isn't repeated.
    let chosen_time = {
        let (calendar, hour, minute) = (calendar.clone(), hour.clone(), minute.clone());
        move || {
            let day = calendar.date();
            glib::DateTime::from_local(day.year(), day.month(), day.day_of_month(), hour.value_as_int(), minute.value_as_int(), 0.0)
                .ok()
        }
    };
    let actions = Rc::new(actions);
    // Shows what the choices need, and whether it could ever run.
    let update: Rc<dyn Fn()> = Rc::new({
        let (time_type, chosen_time, actions, accounts) = (time_type.clone(), chosen_time.clone(), actions.clone(), accounts.clone());
        let (action, account, save, days) = (action.clone(), account.clone(), save.clone(), days.clone());
        let (interval_hours, interval_minutes) = (interval_hours.clone(), interval_minutes.clone());
        let (connections, chunks, at_minute) = (connections.clone(), chunks.clone(), at_minute.clone());
        move || {
            let chosen = actions[action.selected() as usize].as_str();
            speed.row.set_visible(chosen == "SET_DOWNLOADSPEED");
            connections.set_visible(chosen == "SET_CONNECTIONS");
            chunks.set_visible(chosen == "SET_CHUNKS");
            let needs_account = chosen.ends_with("_ACCOUNT");
            account.set_visible(needs_account);
            let time_type = time_type();
            day_row.set_visible(time_type == PlanTime::Days);
            date.set_visible(time_type == PlanTime::Once);
            time.set_visible(matches!(time_type, PlanTime::Days | PlanTime::Once));
            at_minute.set_visible(time_type == PlanTime::Hourly);
            interval_hours.set_visible(time_type == PlanTime::Interval);
            interval_minutes.set_visible(time_type == PlanTime::Interval);
            let may_run = match time_type {
                PlanTime::Once => {
                    let now = glib::real_time() / 1_000_000;
                    chosen_time().is_some_and(|time| time.to_unix() > now)
                }
                PlanTime::Days => days.iter().any(|day| day.is_active()),
                PlanTime::Hourly => true,
                PlanTime::Interval => interval_hours.value() + interval_minutes.value() > 0.0,
            };
            save.set_sensitive(may_run && (!needs_account || !accounts.borrow().is_empty()));
        }
    });
    update();
    for combo in [&action, &repeat] {
        let update = update.clone();
        combo.connect_selected_notify(move |_| update());
    }
    for day in &days {
        let update = update.clone();
        day.connect_toggled(move |_| update());
    }
    for spin in [&hour, &minute] {
        let update = update.clone();
        spin.connect_value_changed(move |_| update());
    }
    for spin in [&interval_hours, &interval_minutes] {
        let update = update.clone();
        spin.connect_value_notify(move |_| update());
    }
    calendar.connect_day_selected({
        let update = update.clone();
        move |_| update()
    });

    let (hoster, user) = (plan.parameter("hoster"), plan.parameter("user"));
    api_call(
        || {
            let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
            JdAccounts::new(api).list_accounts(&AccountQuery { user_name: true, max_results: -1, ..Default::default() })
        },
        {
            let (account, accounts, update) = (account.clone(), accounts.clone(), update.clone());
            move |list: anyhow::Result<Vec<AccountStorable>>| {
                let list = list.unwrap_or_else(|e| {
                    log::warn!("reading the accounts: {e}");
                    Vec::new()
                });
                let list: Vec<_> = list.into_iter().map(|each| (each.hostname, each.username.unwrap_or_default())).collect();
                let names: Vec<String> = list.iter().map(|(hoster, user)| format!("{hoster} · {user}")).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                account.set_model(Some(&gtk4::StringList::new(&names)));
                let current = list.iter().position(|each| hoster == each.0.as_str() && user == each.1.as_str());
                account.set_selected(current.unwrap_or(0) as u32);
                accounts.replace(list);
                update();
            }
        },
    );

    save.connect_clicked({
        let dialog = dialog.clone();
        move |_| {
            let mut plan = plan.clone();
            let chosen = &actions[action.selected() as usize];
            let parameters = match chosen.as_str() {
                "SET_DOWNLOADSPEED" => json!({ "downloadspeed": bytes.get() }),
                "SET_CONNECTIONS" => json!({ "connections": connections.value() as i32 }),
                "SET_CHUNKS" => json!({ "chunks": chunks.value() as i32 }),
                "ENABLE_ACCOUNT" | "DISABLE_ACCOUNT" => match accounts.borrow().get(account.selected() as usize) {
                    Some((hoster, user)) => json!({ "hoster": hoster, "user": user }),
                    None => return,
                },
                _ => json!({}),
            };
            // Those of an action that isn't known here stay.
            if ACTIONS.contains(&chosen.as_str()) {
                plan.action_config = Value::to_string(&parameters);
            }
            plan.action = chosen.clone();
            let written = name.text().trim().to_string();
            plan.name = if written.is_empty() { action_name(chosen) } else { written };
            let time_type = time_type();
            let now = glib::DateTime::now_local().expect("the time");
            let time = match time_type {
                PlanTime::Once | PlanTime::Days => chosen_time(),
                PlanTime::Hourly => glib::DateTime::from_local(
                    now.year(),
                    now.month(),
                    now.day_of_month(),
                    now.hour(),
                    at_minute.value() as i32,
                    0.0,
                )
                .ok(),
                // It counts from when it was made.
                PlanTime::Interval if plan.time_type == PlanTime::Interval => None,
                PlanTime::Interval => Some(now),
            };
            if let Some(time) = time {
                plan.timestamp = time.to_unix();
            }
            plan.time_type = time_type;
            plan.interval_hour = interval_hours.value() as i32;
            plan.interval_minute = interval_minutes.value() as i32;
            plan.days =
                days.iter().zip(DAYS).filter(|(button, _)| button.is_active()).map(|(_, day)| day.to_string()).collect();
            on_save(plan);
            dialog.close();
        }
    });
    dialog.present(Some(parent));
}
