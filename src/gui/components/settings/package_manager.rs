use adw::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, EditableList};
use crate::gui::dialogs::PackagizerRuleDialog;
use crate::gui::spawn::api_save;
use crate::jd::{JdApi, PackagizerRule, PackagizerSettings};

pub struct PackageManagerPage;

impl PackageManagerPage {
    pub fn build() -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new());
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
                        api_save("the rules of packages", move || packagizer.set_rule_list(&rules));
                    }
                }),
            },
        );
        let page = rows::page(&[&enable_group, &rules.group]);

        // What's in the row isn't the user's doing while it's being filled.
        let loading = Rc::new(Cell::new(false));
        enable.connect_active_notify({
            let (rules, packagizer, loading) = (rules.clone(), packagizer.clone(), loading.clone());
            move |row| {
                if loading.get() {
                    return;
                }
                let active = row.is_active();
                rules.group.set_sensitive(active);
                let packagizer = packagizer.clone();
                api_save("the package manager", move || packagizer.set_packagizer_enabled(active));
            }
        });
        let load = move || Ok((packagizer.get_packagizer_enabled()?, packagizer.get_rule_list()?));
        load_when_shown(&page, load, move |(enabled, list)| {
            loading.set(true);
            enable.set_active(enabled);
            loading.set(false);
            rules.load(list);
            rules.group.set_sensitive(enabled);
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
