use std::sync::Arc;

use gtk4::glib;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, EditableList};
use crate::gui::dialogs::{action_name, plan_dialog};
use crate::gui::spawn::api_fire;
use crate::jd::{JdApi, Plan, PlanTime, SchedulerSettings};

/// What JDownloader does by itself at some times.
pub fn scheduler_page(api: &Arc<JdApi>) -> adw::PreferencesPage {
    let scheduler = SchedulerSettings::new(Arc::clone(api));
    let plans = EditableList::new(
        tr!("Plans").as_ref(),
        ListActions {
            describe: |plan: &Plan| {
                let (action, time) = (action_name(&plan.action), describe_time(plan));
                let about = if plan.name == action { time } else { format!("{action} · {time}") };
                (plan.name.clone(), about)
            },
            is_enabled: |plan| plan.enabled,
            set_enabled: |plan, enabled| plan.enabled = enabled,
            create: || {
                let now = glib::real_time() / 1_000_000;
                Plan {
                    // Any that isn't of another one.
                    id: glib::real_time() / 1000,
                    enabled: true,
                    action: "START_DOWNLOAD".to_string(),
                    time_type: PlanTime::Days,
                    timestamp: now + 3600,
                    interval_hour: 1,
                    days: crate::gui::dialogs::plan_dialog::DAYS.map(str::to_string).to_vec(),
                    ..Default::default()
                }
            },
            edit: |parent, plan, on_save| plan_dialog(parent, plan, on_save),
            duplicate: None,
            save: Box::new({
                let scheduler = scheduler.clone();
                move |plans| {
                    let (scheduler, plans) = (scheduler.clone(), plans.to_vec());
                    api_fire(move || match scheduler.set_plans(&plans) {
                        Ok(true) => {}
                        result => log::warn!("the plans couldn't be changed: {result:?}"),
                    });
                }
            }),
        },
    );
    let page = rows::page(&[&plans.group]);
    load_when_shown(&page, move || scheduler.plans(), move |list| plans.load(list));
    page
}

fn describe_time(plan: &Plan) -> String {
    let time = glib::DateTime::from_unix_local(plan.timestamp).ok();
    let format = |format: &str| time.as_ref().and_then(|time| time.format(format).ok()).unwrap_or_default();
    match plan.time_type {
        PlanTime::Once => format("%x, %H:%M").to_string(),
        PlanTime::Days if plan.days.len() == 7 => tr!("Every day, {}", format("%H:%M")).to_string(),
        PlanTime::Days => {
            let days = crate::gui::dialogs::plan_dialog::DAYS;
            let names: Vec<String> = (0..7)
                .filter(|&day| plan.days.iter().any(|chosen| chosen == days[day]))
                .map(crate::gui::dialogs::plan_dialog::day_name)
                .collect();
            format!("{}, {}", names.join(" "), format("%H:%M"))
        }
        PlanTime::Hourly => tr!("Every hour, at minute {}", format("%-M")).to_string(),
        PlanTime::Interval => tr!("Every {} h {} min", plan.interval_hour, plan.interval_minute).to_string(),
    }
}
