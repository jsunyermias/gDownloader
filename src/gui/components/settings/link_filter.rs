use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;

use super::config_rows::load_when_shown;
use crate::gui::components::editable_list::ListActions;
use crate::gui::components::{rows, EditableList};
use crate::gui::dialogs::link_filter_dialog;
use crate::gui::spawn::api_fire;
use crate::jd::{JdApi, LinkFilterRule, LinkFilterSettings, INTERNAL_JD_PORT};

/// The links that JDownloader doesn't add.
pub fn link_filter_page() -> adw::PreferencesPage {
    let api = Arc::new(JdApi::new(format!("http://localhost:{INTERNAL_JD_PORT}")));
    let settings = LinkFilterSettings::new(api);

    let enable = rows::switch_row(tr!("Link filter").as_ref());
    let enable_group = rows::group(
        "",
        tr!("Links that match one of the rules are left out when they are found.").as_ref(),
        &[enable.upcast_ref()],
    );
    let rules = EditableList::new(
        tr!("Rules").as_ref(),
        ListActions {
            describe: |rule: &LinkFilterRule| (rule.name.clone().unwrap_or_default(), String::new()),
            is_enabled: |rule| rule.enabled,
            set_enabled: |rule, enabled| rule.enabled = enabled,
            create: || LinkFilterRule::new(tr!("New rule").as_ref()),
            edit: link_filter_dialog,
            // Any of them is enough, so their order doesn't matter.
            duplicate: None,
            save: Box::new({
                let settings = settings.clone();
                move |rules| {
                    let (settings, rules) = (settings.clone(), rules.to_vec());
                    api_fire(move || {
                        if let Err(e) = settings.set_rules(&rules) {
                            log::warn!("the rules of the filter couldn't be changed: {e:#}");
                        }
                    });
                }
            }),
        },
    );
    let page = rows::page(&[&enable_group, &rules.group]);

    let loading = Rc::new(Cell::new(false));
    enable.connect_active_notify({
        let (settings, group, loading) = (settings.clone(), rules.group.downgrade(), loading.clone());
        move |row| {
            let active = row.is_active();
            if let Some(group) = group.upgrade() {
                group.set_sensitive(active);
            }
            if loading.get() {
                return;
            }
            let settings = settings.clone();
            api_fire(move || {
                if let Err(e) = settings.set_link_filter_enabled(active) {
                    log::warn!("the filter couldn't be changed: {e:#}");
                }
            });
        }
    });
    let load = move || Ok((settings.get_link_filter_enabled()?, settings.get_rules()?));
    load_when_shown(&page, load, move |(enabled, list)| {
        loading.set(true);
        enable.set_active(enabled);
        rules.group.set_sensitive(enabled);
        rules.load(list);
        loading.set(false);
    });
    page
}
