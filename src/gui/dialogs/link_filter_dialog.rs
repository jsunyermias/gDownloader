use std::rc::Rc;

use adw::prelude::*;

use crate::gui::components::{rows, RuleConditionRows};
use crate::gui::dialogs::form_dialog;
use crate::jd::LinkFilterRule;

/// Edits which links aren't added.
pub fn link_filter_dialog(parent: &gtk4::Widget, rule: LinkFilterRule, on_save: Rc<dyn Fn(LinkFilterRule)>) {
    let name = rows::entry_row(tr!("Rule name").as_ref());
    name.set_text(rule.name.as_deref().unwrap_or_default());
    let conditions = RuleConditionRows::build(tr!("The links that meet all of these conditions aren't added.").as_ref());
    // It would leave out all the links.
    conditions.always_switch.set_visible(rule.conditions.match_always_filter.enabled);
    conditions.set(&rule.conditions);

    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let page = rows::page(&[&rows::group("", "", &[name.upcast_ref()]), &conditions.group]);
    let dialog = form_dialog(tr!("Link filter").as_ref(), &save, &page, (640, 760));
    save.connect_clicked({
        let dialog = dialog.downgrade();
        move |_| {
            let mut rule = rule.clone();
            rule.name = Some(name.text().to_string());
            rule.conditions = conditions.get(rule.conditions);
            on_save(rule);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    dialog.present(Some(parent));
}
