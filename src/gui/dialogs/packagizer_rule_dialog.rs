use adw::prelude::*;
use std::rc::Rc;

use crate::gui::components::{rows, RuleConditionRows};
use crate::gui::dialogs::form_dialog;
use crate::gui::priority::{priority_name, PRIORITIES};
use crate::jd::{PackagizerRule, Priority};

/// What a rule does with an on/off setting, matching JDownloader's
/// `Boolean`-typed action fields: nothing, or turn it on or off.
fn on_off_row(label: &str) -> adw::ComboRow {
    rows::combo_row(
        label,
        &[
            tr!("Don't change").to_string(),
            tr!("Enabled").to_string(),
            tr!("Disabled").to_string(),
        ],
    )
}

fn set_on_off(row: &adw::ComboRow, value: Option<bool>) {
    row.set_selected(match value {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    });
}

fn on_off(row: &adw::ComboRow) -> Option<bool> {
    match row.selected() {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// The text of a field of the rule, which isn't changed if there's none.
fn text_of(row: &adw::EntryRow) -> Option<String> {
    Some(row.text().to_string()).filter(|text| !text.is_empty())
}

pub struct PackagizerRuleDialog;

impl PackagizerRuleDialog {
    pub fn show(
        parent: &impl IsA<gtk4::Widget>,
        rule: PackagizerRule,
        on_save: Rc<dyn Fn(PackagizerRule)>,
    ) {
        let name_entry = rows::entry_row(tr!("Rule name").as_ref());
        let name_group = rows::group("", "", &[name_entry.upcast_ref()]);

        let conditions = RuleConditionRows::build(tr!("Match downloads based on these conditions.").as_ref());

        // "Then" actions
        let dest_row = rows::folder_row(tr!("Destination Folder").as_ref(), |_| {});
        let package_name_row = rows::entry_row(tr!("Package name").as_ref());
        let package_key_row = rows::entry_row(tr!("Package key").as_ref());
        let filename_action_row = rows::entry_row(tr!("Filename").as_ref());
        let comment_action_row = rows::entry_row(tr!("Comment").as_ref());
        let mut priorities = vec![tr!("Don't change").to_string()];
        priorities.extend(PRIORITIES.iter().map(|key| priority_name(key)));
        let priority_row = rows::combo_row(tr!("Priority").as_ref(), &priorities);
        let chunks_spin = rows::spin_row(tr!("Chunks").as_ref(), 1.0, 20.0, 1.0);
        chunks_spin.set_value(2.0);
        let chunks_enable =
            rows::optional_row(tr!("Max. Chunks per Download").as_ref(), &[chunks_spin.upcast_ref()]);
        let extract_row = on_off_row(tr!("Auto extract").as_ref());
        let add_row = on_off_row(tr!("Auto add").as_ref());
        let start_row = on_off_row(tr!("Autostart").as_ref());
        let force_row = on_off_row(tr!("Forced start").as_ref());
        let link_enabled_row = on_off_row(tr!("Link enabled").as_ref());
        let then_group = rows::group(
            tr!("Then").as_ref(),
            tr!("What's left empty doesn't change.").as_ref(),
            &[
                dest_row.upcast_ref(),
                package_name_row.upcast_ref(),
                package_key_row.upcast_ref(),
                filename_action_row.upcast_ref(),
                comment_action_row.upcast_ref(),
                priority_row.upcast_ref(),
                chunks_enable.upcast_ref(),
                extract_row.upcast_ref(),
                add_row.upcast_ref(),
                start_row.upcast_ref(),
                force_row.upcast_ref(),
                link_enabled_row.upcast_ref(),
            ],
        );

        // "...and do" actions
        let move_row = rows::folder_row(tr!("Move to").as_ref(), |_| {});
        let rename_row = rows::entry_row(tr!("Rename to").as_ref());
        let do_group = rows::group(
            tr!("...and do").as_ref(),
            "",
            &[move_row.upcast_ref(), rename_row.upcast_ref()],
        );

        let stop_switch =
            rows::switch_row(tr!("Stop processing further rules if this rule matches").as_ref());
        let stop_group = rows::group("", "", &[stop_switch.upcast_ref()]);

        let save_btn = gtk4::Button::with_label(tr!("Save").as_ref());
        let page = rows::page(&[&name_group, &conditions.group, &then_group, &do_group, &stop_group]);
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        if rule.static_rule {
            let banner = adw::Banner::new(tr!("This is a predefined rule and cannot be modified.").as_ref());
            banner.set_revealed(true);
            content.append(&banner);
            page.set_sensitive(false);
            save_btn.set_sensitive(false);
        }
        page.set_vexpand(true);
        content.append(&page);
        let dialog = form_dialog(tr!("Package Manager Rule").as_ref(), &save_btn, &content, (640, 760));

        // Populate from the current rule.
        name_entry.set_text(rule.name.as_deref().unwrap_or(""));
        conditions.set(&rule.conditions);

        dest_row.set_text(rule.download_destination.as_deref().unwrap_or(""));
        // After the one that doesn't change it.
        let priority = Priority::ALL.iter().position(|p| Some(*p) == rule.priority);
        priority_row.set_selected(priority.map_or(0, |index| index as u32 + 1));
        package_name_row.set_text(rule.package_name.as_deref().unwrap_or(""));
        package_key_row.set_text(rule.package_key.as_deref().unwrap_or(""));
        filename_action_row.set_text(rule.filename.as_deref().unwrap_or(""));
        comment_action_row.set_text(rule.comment.as_deref().unwrap_or(""));

        let chunks_active = rule.chunks > 0;
        chunks_enable.set_enable_expansion(chunks_active);
        if chunks_active {
            chunks_spin.set_value(rule.chunks as f64);
        }

        set_on_off(&extract_row, rule.auto_extraction_enabled);
        set_on_off(&add_row, rule.auto_add_enabled);
        set_on_off(&start_row, rule.auto_start_enabled);
        set_on_off(&force_row, rule.auto_forced_start_enabled);
        set_on_off(&link_enabled_row, rule.link_enabled);

        move_row.set_text(rule.moveto.as_deref().unwrap_or(""));
        rename_row.set_text(rule.rename.as_deref().unwrap_or(""));

        stop_switch.set_active(rule.stop_after_this_rule);

        let dialog_c = dialog.clone();
        save_btn.connect_clicked(move |_| {
            let mut r = rule.clone();
            r.name = Some(name_entry.text().to_string());
            r.conditions = conditions.get(r.conditions);

            r.download_destination = text_of(&dest_row);
            r.priority = (priority_row.selected() as usize)
                .checked_sub(1)
                .and_then(|index| Priority::ALL.get(index).copied());
            r.package_name = text_of(&package_name_row);
            r.package_key = text_of(&package_key_row);
            r.filename = text_of(&filename_action_row);
            r.comment = text_of(&comment_action_row);
            r.chunks = if chunks_enable.enables_expansion() { chunks_spin.value() as i32 } else { -1 };
            r.auto_extraction_enabled = on_off(&extract_row);
            r.auto_add_enabled = on_off(&add_row);
            r.auto_start_enabled = on_off(&start_row);
            r.auto_forced_start_enabled = on_off(&force_row);
            r.link_enabled = on_off(&link_enabled_row);
            r.moveto = text_of(&move_row);
            r.rename = text_of(&rename_row);
            r.stop_after_this_rule = stop_switch.is_active();

            on_save(r);
            dialog_c.close();
        });

        dialog.present(Some(parent));
    }
}
