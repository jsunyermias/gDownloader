use adw::prelude::*;
use sourceview5::prelude::*;
use std::rc::Rc;

use crate::gui::components::rows;
use crate::gui::dialogs::form_dialog;
use crate::jd::{EventTrigger, ScriptEntry};

pub struct ScriptEditDialog;

impl ScriptEditDialog {
    pub fn show(parent: &impl IsA<gtk4::Widget>, entry: ScriptEntry, on_save: Rc<dyn Fn(ScriptEntry)>) {
        let name_entry = rows::entry_row(tr!("Name").as_ref());
        let triggers: Vec<String> = EventTrigger::ALL.iter().map(|trigger| trigger.label()).collect();
        let trigger_row = rows::combo_row(tr!("Event trigger").as_ref(), &triggers);
        // JDownloader only shows these two for the triggers that support them.
        let sync_row = rows::switch_row(tr!("Run synchronously").as_ref());
        let interval_row = rows::spin_row(tr!("Interval (ms)").as_ref(), 100.0, 3_600_000.0, 100.0);
        let trigger_group = rows::group(
            "",
            "",
            &[
                name_entry.upcast_ref(),
                trigger_row.upcast_ref(),
                sync_row.upcast_ref(),
                interval_row.upcast_ref(),
            ],
        );

        let buffer = sourceview5::Buffer::new(None);
        if let Some(lang) = sourceview5::LanguageManager::default().language("js") {
            buffer.set_language(Some(&lang));
        }
        buffer.set_highlight_syntax(true);
        let scheme_id = if adw::StyleManager::default().is_dark() {
            "Adwaita-dark"
        } else {
            "Adwaita"
        };
        if let Some(scheme) = sourceview5::StyleSchemeManager::default().scheme(scheme_id) {
            buffer.set_style_scheme(Some(&scheme));
        }

        let text_view = sourceview5::View::with_buffer(&buffer);
        text_view.set_monospace(true);
        text_view.set_show_line_numbers(true);
        text_view.set_top_margin(6);
        text_view.set_bottom_margin(6);
        text_view.set_left_margin(6);
        text_view.set_right_margin(6);

        let script_scroll = gtk4::ScrolledWindow::builder()
            .child(&text_view)
            .vexpand(true)
            .hexpand(true)
            .min_content_height(300)
            .css_classes(["card"])
            .overflow(gtk4::Overflow::Hidden)
            .build();
        let script_group = rows::group(tr!("Script (JavaScript)").as_ref(), "", &[script_scroll.upcast_ref()]);

        let save_btn = gtk4::Button::with_label(tr!("Save").as_ref());
        let content = rows::page(&[&trigger_group, &script_group]);
        let dialog = form_dialog(tr!("Edit Script").as_ref(), &save_btn, &content, (720, 680));

        // Populate from the current entry.
        name_entry.set_text(entry.name.as_deref().unwrap_or(""));
        buffer.set_text(entry.script.as_deref().unwrap_or(""));
        if let Some(idx) = EventTrigger::ALL.iter().position(|t| *t == entry.event_trigger) {
            trigger_row.set_selected(idx as u32);
        }
        sync_row.set_active(entry.is_synchronous());
        interval_row.set_value(entry.interval_ms() as f64);

        let show_supported = {
            let (sync_row, interval_row) = (sync_row.clone(), interval_row.clone());
            move |row: &adw::ComboRow| {
                if let Some(trigger) = EventTrigger::ALL.get(row.selected() as usize) {
                    sync_row.set_visible(trigger.supports_synchronous());
                    interval_row.set_visible(trigger.is_interval());
                }
            }
        };
        show_supported(&trigger_row);
        trigger_row.connect_selected_notify(show_supported);

        let dialog_c = dialog.clone();
        save_btn.connect_clicked(move |_| {
            let mut e = entry.clone();
            e.name = Some(name_entry.text().to_string());
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            e.script = Some(text.to_string());
            let idx = trigger_row.selected() as usize;
            e.event_trigger = EventTrigger::ALL.get(idx).copied().unwrap_or_default();
            e.set_synchronous(sync_row.is_active());
            if e.event_trigger.is_interval() {
                e.set_interval_ms(interval_row.value() as i64);
            }

            on_save(e);
            dialog_c.close();
        });

        dialog.present(Some(parent));
    }
}
