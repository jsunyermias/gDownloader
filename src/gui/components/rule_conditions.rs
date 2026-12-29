//! What a link has to be like for a rule, as in those of the package manager and of the filter.

use adw::prelude::*;

use super::rows;
use crate::jd::{
    BooleanFilter, FilesizeFilter, FiletypeFilter, OnlineMatchType, OnlineStatus, OnlineStatusFilter, RegexFilter,
    RegexMatchType, RuleConditions, SizeMatchType, TypeMatchType,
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

pub struct RuleConditionRows {
    pub always_switch: adw::SwitchRow,
    filename_row: RegexFilterRow,
    packagename_row: RegexFilterRow,
    comment_row: RegexFilterRow,
    hoster_row: RegexFilterRow,
    source_row: RegexFilterRow,
    size_match: adw::ComboRow,
    size_from: adw::SpinRow,
    size_to: adw::SpinRow,
    size_enable: adw::ExpanderRow,
    type_match: adw::ComboRow,
    type_video: adw::SwitchRow,
    type_audio: adw::SwitchRow,
    type_archives: adw::SwitchRow,
    type_images: adw::SwitchRow,
    type_docs: adw::SwitchRow,
    type_subs: adw::SwitchRow,
    type_exe: adw::SwitchRow,
    type_hash: adw::SwitchRow,
    type_customs: adw::EntryRow,
    type_enable: adw::ExpanderRow,
    online_match: adw::ComboRow,
    online_status: adw::ComboRow,
    online_enable: adw::ExpanderRow,
    pub group: adw::PreferencesGroup,
}

impl RuleConditionRows {
    pub fn build(description: &str) -> Self {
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
        let online_match = rows::combo_row(
            tr!("Condition").as_ref(),
            &[tr!("Is").to_string(), tr!("Is not").to_string()],
        );
        let online_status = rows::combo_row(
            tr!("Availability").as_ref(),
            &[tr!("Online").to_string(), tr!("Offline").to_string(), tr!("Unknown").to_string()],
        );
        let online_enable = rows::optional_row(
            tr!("Availability").as_ref(),
            &[online_match.upcast_ref(), online_status.upcast_ref()],
        );
        let group = rows::group(
            tr!("If").as_ref(),
            description,
            &[
                always_switch.upcast_ref(),
                filename_row.row.upcast_ref(),
                packagename_row.row.upcast_ref(),
                comment_row.row.upcast_ref(),
                hoster_row.row.upcast_ref(),
                source_row.row.upcast_ref(),
                size_enable.upcast_ref(),
                type_enable.upcast_ref(),
                online_enable.upcast_ref(),
            ],
        );
        Self {
            always_switch,
            filename_row,
            packagename_row,
            comment_row,
            hoster_row,
            source_row,
            size_match,
            size_from,
            size_to,
            size_enable,
            type_match,
            type_video,
            type_audio,
            type_archives,
            type_images,
            type_docs,
            type_subs,
            type_exe,
            type_hash,
            type_customs,
            type_enable,
            online_match,
            online_status,
            online_enable,
            group,
        }
    }

    pub fn set(&self, conditions: &RuleConditions) {
        self.always_switch.set_active(conditions.match_always_filter.enabled);
        self.filename_row.set(&conditions.filename_filter);
        self.packagename_row.set(&conditions.packagename_filter);
        self.comment_row.set(&conditions.comment_filter);
        self.hoster_row.set(&conditions.hoster_url_filter);
        self.source_row.set(&conditions.source_url_filter);

        self.size_enable.set_enable_expansion(conditions.filesize_filter.enabled);
        self.size_match.set_selected(match conditions.filesize_filter.match_type {
            SizeMatchType::Between => 0,
            SizeMatchType::NotBetween => 1,
        });
        self.size_from.set_value(conditions.filesize_filter.from as f64 / (1024.0 * 1024.0));
        self.size_to.set_value(conditions.filesize_filter.to as f64 / (1024.0 * 1024.0));

        self.type_enable.set_enable_expansion(conditions.filetype_filter.enabled);
        self.type_match.set_selected(match conditions.filetype_filter.match_type {
            TypeMatchType::Is => 0,
            TypeMatchType::IsNot => 1,
        });
        self.type_video.set_active(conditions.filetype_filter.video_files_enabled);
        self.type_audio.set_active(conditions.filetype_filter.audio_files_enabled);
        self.type_archives.set_active(conditions.filetype_filter.archives_enabled);
        self.type_images.set_active(conditions.filetype_filter.images_enabled);
        self.type_docs.set_active(conditions.filetype_filter.doc_files_enabled);
        self.type_subs.set_active(conditions.filetype_filter.sub_files_enabled);
        self.type_exe.set_active(conditions.filetype_filter.exe_files_enabled);
        self.type_hash.set_active(conditions.filetype_filter.hash_enabled);
        self.type_customs.set_text(conditions.filetype_filter.customs.as_deref().unwrap_or(""));

        let online = &conditions.online_status_filter;
        self.online_enable.set_enable_expansion(online.enabled);
        self.online_match.set_selected(online.match_type as u32);
        self.online_status.set_selected(online.online_status as u32);
    }

    /// `conditions` are those that the rule had, as not all of them have a row.
    pub fn get(&self, mut conditions: RuleConditions) -> RuleConditions {
        conditions.match_always_filter = BooleanFilter { enabled: self.always_switch.is_active() };
        conditions.filename_filter = self.filename_row.get();
        conditions.packagename_filter = self.packagename_row.get();
        conditions.comment_filter = self.comment_row.get();
        conditions.hoster_url_filter = self.hoster_row.get();
        conditions.source_url_filter = self.source_row.get();

        conditions.filesize_filter = FilesizeFilter {
            enabled: self.size_enable.enables_expansion(),
            match_type: if self.size_match.selected() == 0 {
                SizeMatchType::Between
            } else {
                SizeMatchType::NotBetween
            },
            from: (self.size_from.value() * 1024.0 * 1024.0) as i64,
            to: (self.size_to.value() * 1024.0 * 1024.0) as i64,
        };

        conditions.filetype_filter = FiletypeFilter {
            enabled: self.type_enable.enables_expansion(),
            match_type: if self.type_match.selected() == 0 { TypeMatchType::Is } else { TypeMatchType::IsNot },
            use_regex: false,
            hash_enabled: self.type_hash.is_active(),
            audio_files_enabled: self.type_audio.is_active(),
            video_files_enabled: self.type_video.is_active(),
            archives_enabled: self.type_archives.is_active(),
            images_enabled: self.type_images.is_active(),
            doc_files_enabled: self.type_docs.is_active(),
            sub_files_enabled: self.type_subs.is_active(),
            exe_files_enabled: self.type_exe.is_active(),
            customs: {
                let t = self.type_customs.text().to_string();
                if t.is_empty() { None } else { Some(t) }
            },
        };
        conditions.online_status_filter = OnlineStatusFilter {
            enabled: self.online_enable.enables_expansion(),
            match_type: if self.online_match.selected() == 0 { OnlineMatchType::Is } else { OnlineMatchType::IsNot },
            online_status: match self.online_status.selected() {
                0 => OnlineStatus::Online,
                1 => OnlineStatus::Offline,
                _ => OnlineStatus::Uncheckable,
            },
        };
        conditions
    }
}
