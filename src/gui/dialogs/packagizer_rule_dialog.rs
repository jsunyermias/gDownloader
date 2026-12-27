use adw::prelude::*;
use std::rc::Rc;

use crate::gui::components::rows;
use crate::gui::dialogs::form_dialog;
use crate::gui::priority::{priority_name, PRIORITIES};
use crate::jd::{
    BooleanFilter, FilesizeFilter, FiletypeFilter, PackagizerRule, Priority, RegexFilter,
    RegexMatchType, SizeMatchType, TypeMatchType,
};

const REGEX_MATCH_TAGS: [RegexMatchType; 4] = [
    RegexMatchType::Contains,
    RegexMatchType::Equals,
    RegexMatchType::ContainsNot,
    RegexMatchType::EqualsNot,
];

/// A condition on a text, which matches it as it is or as a regular expression.
struct RegexFilterRow {
    row: adw::ExpanderRow,
    match_type: adw::ComboRow,
    entry: adw::EntryRow,
    use_regex: adw::SwitchRow,
}

impl RegexFilterRow {
    fn build(label: &str) -> Self {
        let match_type = rows::combo_row(
            tr!("Condition").as_ref(),
            &[
                tr!("Contains").to_string(),
                tr!("Equals").to_string(),
                tr!("Does not contain").to_string(),
                tr!("Does not equal").to_string(),
            ],
        );
        let entry = rows::entry_row(label);
        let use_regex = rows::switch_row(tr!("Regex").as_ref());
        let row = rows::optional_row(
            label,
            &[match_type.upcast_ref(), entry.upcast_ref(), use_regex.upcast_ref()],
        );
        Self { row, match_type, entry, use_regex }
    }

    fn set(&self, f: &RegexFilter) {
        self.row.set_enable_expansion(f.enabled);
        if let Some(idx) = REGEX_MATCH_TAGS.iter().position(|t| *t == f.match_type) {
            self.match_type.set_selected(idx as u32);
        }
        self.entry.set_text(f.regex.as_deref().unwrap_or(""));
        self.use_regex.set_active(f.use_regex);
    }

    fn get(&self) -> RegexFilter {
        let idx = self.match_type.selected() as usize;
        RegexFilter {
            enabled: self.row.enables_expansion(),
            match_type: REGEX_MATCH_TAGS.get(idx).copied().unwrap_or_default(),
            regex: Some(self.entry.text().to_string()),
            use_regex: self.use_regex.is_active(),
        }
    }
}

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

        // Conditions ("If")
        let always_switch = rows::switch_row(tr!("Always matches").as_ref());
        let filename_row = RegexFilterRow::build(tr!("Filename").as_ref());
        let packagename_row = RegexFilterRow::build(tr!("Package name").as_ref());
        let comment_row = RegexFilterRow::build(tr!("Comment").as_ref());
        let hoster_row = RegexFilterRow::build(tr!("Hoster / URL").as_ref());
        let source_row = RegexFilterRow::build(tr!("Source URL").as_ref());

        let size_match = rows::combo_row(
            tr!("Condition").as_ref(),
            &[tr!("Between").to_string(), tr!("Not between").to_string()],
        );
        let size_from = rows::spin_row(tr!("Minimum (MiB)").as_ref(), 0.0, 1_000_000.0, 1.0);
        size_from.set_digits(2);
        let size_to = rows::spin_row(tr!("Maximum (MiB)").as_ref(), 0.0, 1_000_000.0, 1.0);
        size_to.set_digits(2);
        let size_enable = rows::optional_row(
            tr!("File size").as_ref(),
            &[size_match.upcast_ref(), size_from.upcast_ref(), size_to.upcast_ref()],
        );

        let type_match = rows::combo_row(
            tr!("Condition").as_ref(),
            &[tr!("Is").to_string(), tr!("Is not").to_string()],
        );
        let type_video = rows::switch_row(tr!("Video").as_ref());
        let type_audio = rows::switch_row(tr!("Audio").as_ref());
        let type_archives = rows::switch_row(tr!("Archives").as_ref());
        let type_images = rows::switch_row(tr!("Images").as_ref());
        let type_docs = rows::switch_row(tr!("Documents").as_ref());
        let type_subs = rows::switch_row(tr!("Subtitles").as_ref());
        let type_exe = rows::switch_row(tr!("Executables").as_ref());
        let type_hash = rows::switch_row(tr!("Hash files").as_ref());
        let type_customs = rows::entry_row(tr!("Custom extensions (e.g. iso,bin)").as_ref());
        let type_enable = rows::optional_row(
            tr!("File type").as_ref(),
            &[
                type_match.upcast_ref(),
                type_video.upcast_ref(),
                type_audio.upcast_ref(),
                type_archives.upcast_ref(),
                type_images.upcast_ref(),
                type_docs.upcast_ref(),
                type_subs.upcast_ref(),
                type_exe.upcast_ref(),
                type_hash.upcast_ref(),
                type_customs.upcast_ref(),
            ],
        );
        let if_group = rows::group(
            tr!("If").as_ref(),
            tr!("Match downloads based on these conditions.").as_ref(),
            &[
                always_switch.upcast_ref(),
                filename_row.row.upcast_ref(),
                packagename_row.row.upcast_ref(),
                comment_row.row.upcast_ref(),
                hoster_row.row.upcast_ref(),
                source_row.row.upcast_ref(),
                size_enable.upcast_ref(),
                type_enable.upcast_ref(),
            ],
        );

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
        let page = rows::page(&[&name_group, &if_group, &then_group, &do_group, &stop_group]);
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
        always_switch.set_active(rule.match_always_filter.enabled);
        filename_row.set(&rule.filename_filter);
        packagename_row.set(&rule.packagename_filter);
        comment_row.set(&rule.comment_filter);
        hoster_row.set(&rule.hoster_url_filter);
        source_row.set(&rule.source_url_filter);

        size_enable.set_enable_expansion(rule.filesize_filter.enabled);
        size_match.set_selected(match rule.filesize_filter.match_type {
            SizeMatchType::Between => 0,
            SizeMatchType::NotBetween => 1,
        });
        size_from.set_value(rule.filesize_filter.from as f64 / (1024.0 * 1024.0));
        size_to.set_value(rule.filesize_filter.to as f64 / (1024.0 * 1024.0));

        type_enable.set_enable_expansion(rule.filetype_filter.enabled);
        type_match.set_selected(match rule.filetype_filter.match_type {
            TypeMatchType::Is => 0,
            TypeMatchType::IsNot => 1,
        });
        type_video.set_active(rule.filetype_filter.video_files_enabled);
        type_audio.set_active(rule.filetype_filter.audio_files_enabled);
        type_archives.set_active(rule.filetype_filter.archives_enabled);
        type_images.set_active(rule.filetype_filter.images_enabled);
        type_docs.set_active(rule.filetype_filter.doc_files_enabled);
        type_subs.set_active(rule.filetype_filter.sub_files_enabled);
        type_exe.set_active(rule.filetype_filter.exe_files_enabled);
        type_hash.set_active(rule.filetype_filter.hash_enabled);
        type_customs.set_text(rule.filetype_filter.customs.as_deref().unwrap_or(""));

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
            r.match_always_filter = BooleanFilter { enabled: always_switch.is_active() };
            r.filename_filter = filename_row.get();
            r.packagename_filter = packagename_row.get();
            r.comment_filter = comment_row.get();
            r.hoster_url_filter = hoster_row.get();
            r.source_url_filter = source_row.get();

            r.filesize_filter = FilesizeFilter {
                enabled: size_enable.enables_expansion(),
                match_type: if size_match.selected() == 0 {
                    SizeMatchType::Between
                } else {
                    SizeMatchType::NotBetween
                },
                from: (size_from.value() * 1024.0 * 1024.0) as i64,
                to: (size_to.value() * 1024.0 * 1024.0) as i64,
            };

            r.filetype_filter = FiletypeFilter {
                enabled: type_enable.enables_expansion(),
                match_type: if type_match.selected() == 0 { TypeMatchType::Is } else { TypeMatchType::IsNot },
                use_regex: false,
                hash_enabled: type_hash.is_active(),
                audio_files_enabled: type_audio.is_active(),
                video_files_enabled: type_video.is_active(),
                archives_enabled: type_archives.is_active(),
                images_enabled: type_images.is_active(),
                doc_files_enabled: type_docs.is_active(),
                sub_files_enabled: type_subs.is_active(),
                exe_files_enabled: type_exe.is_active(),
                customs: {
                    let t = type_customs.text().to_string();
                    if t.is_empty() { None } else { Some(t) }
                },
            };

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
