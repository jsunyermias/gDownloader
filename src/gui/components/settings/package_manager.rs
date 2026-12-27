use adw::prelude::*;
use gtk4::glib;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, EditableList};
use crate::gui::dialogs::PackagizerRuleDialog;
use crate::gui::spawn::api_fire;
use crate::jd::{JdApi, PackagizerRule, PackagizerSettings, INTERNAL_JD_PORT};

fn wait_ready(packagizer: &PackagizerSettings) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if packagizer.is_ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

pub struct PackageManagerPage;

impl PackageManagerPage {
    pub fn build() -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
        let packagizer = PackagizerSettings::new(api);

        let enable = rows::switch_row(tr!("Enable Package Manager").as_ref());
        let enable_group = rows::group(
            "",
            tr!("Rules that automatically set the download settings of files based on their properties.").as_ref(),
            &[enable.upcast_ref()],
        );
        let rules = EditableList::new(
            tr!("Rules").as_ref(),
            ListActions {
                describe: |rule: &PackagizerRule| (rule.name.clone().unwrap_or_default(), String::new()),
                is_enabled: |rule| rule.enabled,
                set_enabled: |rule, enabled| rule.enabled = enabled,
                create: || PackagizerRule::new(tr!("New rule").as_ref()),
                edit: |parent, rule, on_save| PackagizerRuleDialog::show(parent, rule, on_save),
                duplicate: Some(|rule| {
                    let mut copy = rule.clone();
                    copy.name = Some(format!("{} ({})", rule.name.as_deref().unwrap_or_default(), tr!("copy")));
                    copy.created = now_millis();
                    copy
                }),
                save: Box::new({
                    let packagizer = packagizer.clone();
                    move |rules| {
                        let mut rules = rules.to_vec();
                        for (order, rule) in rules.iter_mut().enumerate() {
                            rule.order = order as i32;
                        }
                        let packagizer = packagizer.clone();
                        api_fire(move || {
                            let _ = packagizer.set_rule_list(&rules);
                        });
                    }
                }),
            },
        );
        // Neither can be changed until it's known what they are.
        enable.set_sensitive(false);
        rules.group.set_sensitive(false);
        let page = rows::page(&[&enable_group, &rules.group]);

        let (tx, rx) = async_channel::bounded::<(bool, Vec<PackagizerRule>)>(1);
        thread::spawn({
            let packagizer = packagizer.clone();
            move || {
                if !wait_ready(&packagizer) {
                    return;
                }
                let enabled = packagizer.get_packagizer_enabled().unwrap_or(true);
                let list = packagizer.get_rule_list().unwrap_or_default();
                let _ = tx.try_send((enabled, list));
            }
        });
        glib::MainContext::default().spawn_local(async move {
            let Ok((enabled, list)) = rx.recv().await else { return };
            enable.set_active(enabled);
            enable.set_sensitive(true);
            rules.load(list);
            rules.group.set_sensitive(enabled);
            enable.connect_active_notify(move |row| {
                let active = row.is_active();
                rules.group.set_sensitive(active);
                let packagizer = packagizer.clone();
                api_fire(move || {
                    let _ = packagizer.set_packagizer_enabled(active);
                });
            });
        });
        page
    }
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
