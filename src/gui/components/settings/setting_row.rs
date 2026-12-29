//! A row for any of the settings of JDownloader, whatever its type.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::glib;
use serde_json::{json, Value};

use crate::gui::components::{code_view, rows};
use crate::gui::dialogs::form_dialog;
use crate::jd::{Setting, SettingType};

/// Saves a value, or the default one if there's none. Then it calls the function with the value
/// that the setting has.
pub type Save = Rc<dyn Fn(&Rc<Known>, Option<Value>, Box<dyn FnOnce(&Value)>)>;

/// A setting with the value that it's known to have.
pub struct Known {
    pub setting: Setting,
    pub value: RefCell<Value>,
}

/// "MaxSimultaneDownloads" as "Max simultane downloads". The names are only in English.
pub fn readable(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| chars[i]);
        let after = chars.get(i + 1);
        let starts = match before {
            None => true,
            Some(before) if c.is_uppercase() => {
                before.is_lowercase() || !before.is_uppercase() && after.is_some_and(|c| c.is_lowercase())
                    || before.is_uppercase() && after.is_some_and(|c| c.is_lowercase())
            }
            Some(before) => c.is_ascii_digit() && before.is_lowercase(),
        };
        if starts {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c != '_') {
            word.push(c);
        }
    }
    for (i, word) in words.iter_mut().enumerate() {
        let is_acronym = word.chars().count() > 1 && !word.chars().any(char::is_lowercase);
        if i > 0 && !is_acronym {
            *word = word.to_lowercase();
        }
    }
    let mut text = words.join(" ");
    // They aren't several words.
    for (split, name) in [
        ("My j downloader", "MyJDownloader"),
        ("my j downloader", "MyJDownloader"),
        ("F fmpeg", "FFmpeg"),
        ("mp 3", "MP3"),
        ("mp 4", "MP4"),
    ] {
        text = text.replace(split, name);
    }
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What `setting` is about, unless its title already tells it.
fn explanation(setting: &Setting, title: &str) -> String {
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let docs = setting.docs.as_deref().unwrap_or_default().trim();
    if letters(docs) == letters(title) { String::new() } else { docs.to_string() }
}

fn is_secret(key: &str) -> bool {
    let key = key.to_lowercase();
    ["password", "apikey", "secret", "token", "cookie"].iter().any(|word| key.contains(word))
}

/// Shows a value in the row.
type Show = Rc<dyn Fn(&Value)>;

/// What all the rows share: they save what the user changes, and can go back to the default value.
struct Binding {
    known: Rc<Known>,
    save: Save,
    show: RefCell<Option<Show>>,
    reset: gtk4::Button,
    /// What's in the row isn't the user's doing while it's being filled.
    loading: Cell<bool>,
    waiting: RefCell<Option<glib::SourceId>>,
}

impl Binding {
    fn update(&self) {
        let value = self.known.value.borrow().clone();
        self.loading.set(true);
        if let Some(show) = self.show.borrow().clone() {
            show(&value);
        }
        self.loading.set(false);
        let default = &self.known.setting.default_value;
        self.reset.set_visible(!default.is_null() && value != *default);
    }

    fn change(self: &Rc<Self>, value: Option<Value>) {
        if self.loading.get() || value.as_ref() == Some(&*self.known.value.borrow()) {
            return;
        }
        let this = Rc::downgrade(self);
        // Also when it's refused, to show the one that it still has.
        let on_saved = move |_: &Value| {
            if let Some(this) = this.upgrade() {
                this.update();
            }
        };
        (self.save)(&self.known, value, Box::new(on_saved));
    }

    /// Once it stops changing.
    fn change_later(self: &Rc<Self>, value: impl Fn() -> Value + 'static) {
        if self.loading.get() {
            return;
        }
        let this = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(Duration::from_millis(500), move || {
            if let Some(this) = this.upgrade() {
                this.waiting.take();
                this.change(Some(value()));
            }
        });
        if let Some(source) = self.waiting.replace(Some(source)) {
            source.remove();
        }
    }
}

pub fn setting_row(known: &Rc<Known>, save: &Save) -> gtk4::Widget {
    let setting = &known.setting;
    let title = readable(&setting.key);
    let docs = explanation(setting, &title);
    let reset = rows::icon_button("edit-undo-symbolic", tr!("Reset to Default").as_ref());
    let binding = Rc::new(Binding {
        known: known.clone(),
        save: save.clone(),
        show: RefCell::default(),
        reset: reset.clone(),
        loading: Cell::new(false),
        waiting: RefCell::default(),
    });
    let row = match setting.kind {
        SettingType::Boolean => switch(&binding, &title),
        SettingType::Int | SettingType::Long => number(&binding, &title, 0),
        SettingType::Double => number(&binding, &title, 2),
        SettingType::Enum => choice(&binding, &title),
        SettingType::String if !is_multiline(&known.value.borrow()) => text(&binding, &title, is_secret(&setting.key)),
        SettingType::String | SettingType::StringList | SettingType::Json => editable(&binding, &title),
    };
    if let Some(row) = row.downcast_ref::<adw::ActionRow>() {
        row.set_use_markup(false);
        row.set_subtitle(&docs);
        row.add_suffix(&reset);
        // Before what it changes, which then keeps its place.
        if let Some(suffixes) = reset.parent().and_downcast::<gtk4::Box>() {
            suffixes.reorder_child_after(&reset, gtk4::Widget::NONE);
        }
    } else if let Some(row) = row.downcast_ref::<adw::EntryRow>() {
        row.set_use_markup(false);
        row.add_suffix(&reset);
        if !docs.is_empty() {
            row.add_suffix(&info_button(&docs));
        }
    }
    reset.connect_clicked({
        let binding = Rc::downgrade(&binding);
        move |_| {
            if let Some(binding) = binding.upgrade() {
                binding.change(None);
            }
        }
    });
    binding.update();
    // It's needed for as long as the row is.
    row.connect_map(move |_| binding.update());
    row
}

fn is_multiline(value: &Value) -> bool {
    value.as_str().is_some_and(|text| text.contains('\n'))
}

/// For the rows that have no place for a text.
fn info_button(text: &str) -> gtk4::MenuButton {
    let label = gtk4::Label::builder().label(text).wrap(true).max_width_chars(45).xalign(0.0).build();
    for set_margin in [gtk4::Label::set_margin_top, gtk4::Label::set_margin_bottom, gtk4::Label::set_margin_start, gtk4::Label::set_margin_end] {
        set_margin(&label, 6);
    }
    gtk4::MenuButton::builder()
        .icon_name("dialog-information-symbolic")
        .tooltip_text(tr!("Information").to_string())
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .popover(&gtk4::Popover::builder().child(&label).build())
        .build()
}

fn switch(binding: &Rc<Binding>, title: &str) -> gtk4::Widget {
    let row = rows::switch_row(title);
    let shown = row.downgrade();
    binding.show.replace(Some(Rc::new(move |value| {
        if let Some(row) = shown.upgrade() {
            row.set_active(value.as_bool().unwrap_or(false));
        }
    })));
    let binding = Rc::downgrade(binding);
    row.connect_active_notify(move |row| {
        if let Some(binding) = binding.upgrade() {
            binding.change(Some(json!(row.is_active())));
        }
    });
    row.upcast()
}

fn number(binding: &Rc<Binding>, title: &str, digits: u32) -> gtk4::Widget {
    // What fits is up to JDownloader, which refuses the rest.
    let max = if binding.known.setting.kind == SettingType::Int { i32::MAX as f64 } else { 9e15 };
    let row = rows::spin_row(title, -max, max, 1.0);
    row.set_digits(digits);
    let shown = row.downgrade();
    binding.show.replace(Some(Rc::new(move |value| {
        if let Some(row) = shown.upgrade() {
            row.set_value(value.as_f64().unwrap_or(0.0));
        }
    })));
    let binding = Rc::downgrade(binding);
    row.connect_value_notify(move |row| {
        let row = row.downgrade();
        let value = move || {
            let value = row.upgrade().map_or(0.0, |row| row.value());
            if digits == 0 { json!(value as i64) } else { json!(value) }
        };
        if let Some(binding) = binding.upgrade() {
            binding.change_later(value);
        }
    });
    row.upcast()
}

fn choice(binding: &Rc<Binding>, title: &str) -> gtk4::Widget {
    let mut options = binding.known.setting.enum_options.clone().unwrap_or_default();
    // One that isn't among them couldn't be shown.
    if let Some(value) = binding.known.value.borrow().as_str() {
        if !options.iter().any(|(option, _)| option == value) {
            options.push((value.to_string(), None));
        }
    }
    let texts: Vec<String> = options
        .iter()
        .map(|(value, text)| text.clone().filter(|text| !text.is_empty()).unwrap_or_else(|| value.clone()))
        .collect();
    let row = rows::combo_row(title, &texts);
    rows::show_whole_options(&row, |_| None);
    let options = Rc::new(options);
    let shown = row.downgrade();
    binding.show.replace(Some(Rc::new({
        let options = options.clone();
        move |value| {
            let Some(row) = shown.upgrade() else { return };
            let position = options.iter().position(|(option, _)| value.as_str() == Some(option));
            row.set_selected(position.map_or(gtk4::INVALID_LIST_POSITION, |position| position as u32));
        }
    })));
    let binding = Rc::downgrade(binding);
    row.connect_selected_notify(move |row| {
        if let Some((binding, (value, _))) = binding.upgrade().zip(options.get(row.selected() as usize)) {
            binding.change(Some(json!(value)));
        }
    });
    row.upcast()
}

fn text(binding: &Rc<Binding>, title: &str, is_secret: bool) -> gtk4::Widget {
    let row: adw::EntryRow = if is_secret { rows::password_row(title).upcast() } else { rows::entry_row(title) };
    row.set_show_apply_button(true);
    let shown = row.downgrade();
    binding.show.replace(Some(Rc::new(move |value| {
        if let Some(row) = shown.upgrade() {
            row.set_text(value.as_str().unwrap_or_default());
        }
    })));
    let binding = Rc::downgrade(binding);
    row.connect_apply(move |row| {
        if let Some(binding) = binding.upgrade() {
            binding.change(Some(json!(row.text().as_str())));
        }
    });
    row.upcast()
}

/// What has several lines is edited in a dialog.
fn editable(binding: &Rc<Binding>, title: &str) -> gtk4::Widget {
    let row = adw::ActionRow::builder().title(title).activatable(true).build();
    row.add_suffix(&gtk4::Image::from_icon_name("document-edit-symbolic"));
    let binding = Rc::downgrade(binding);
    let title = title.to_string();
    row.connect_activated(move |row| {
        if let Some(binding) = binding.upgrade() {
            edit(row, &title, &binding);
        }
    });
    row.upcast()
}

/// How the value of a setting is written to edit it.
#[derive(Clone, Copy, PartialEq)]
enum Writing {
    Text,
    /// A list with one text in each line.
    Lines,
    Json,
}

impl Writing {
    fn of(setting: &Setting, value: &Value) -> Self {
        let fits_in_lines = |list: &Vec<Value>| list.iter().all(|item| item.as_str().is_some_and(|text| !text.is_empty() && !text.contains('\n')));
        match setting.kind {
            SettingType::String => Self::Text,
            SettingType::StringList if value.as_array().is_none_or(fits_in_lines) => Self::Lines,
            _ => Self::Json,
        }
    }

    fn write(self, value: &Value) -> String {
        match self {
            _ if value.is_null() => String::new(),
            Self::Text => value.as_str().unwrap_or_default().to_string(),
            Self::Lines => {
                let lines: Vec<&str> = value.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                lines.join("\n")
            }
            Self::Json => serde_json::to_string_pretty(value).unwrap_or_default(),
        }
    }

    /// `None` if it isn't well written.
    fn read(self, text: &str) -> Option<Value> {
        match self {
            Self::Text => Some(json!(text)),
            Self::Lines => Some(json!(text.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>())),
            Self::Json if text.trim().is_empty() => Some(Value::Null),
            Self::Json => serde_json::from_str(text).ok(),
        }
    }
}

fn edit(parent: &impl IsA<gtk4::Widget>, title: &str, binding: &Rc<Binding>) {
    let value = binding.known.value.borrow().clone();
    let writing = Writing::of(&binding.known.setting, &value);
    let (view, buffer) = code_view(if writing == Writing::Json { "json" } else { "" });
    buffer.set_text(&writing.write(&value));
    let description = if writing == Writing::Lines { tr!("One per line").to_string() } else { String::new() };
    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let content = rows::page(&[&rows::group("", &description, &[view.upcast_ref()])]);
    let dialog = form_dialog(title, &save, &content, (560, 480));
    let text = |buffer: &sourceview5::Buffer| buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
    buffer.connect_changed({
        let save = save.downgrade();
        move |buffer| {
            if let Some(save) = save.upgrade() {
                save.set_sensitive(writing.read(&text(buffer)).is_some());
            }
        }
    });
    save.connect_clicked({
        let (dialog, binding) = (dialog.downgrade(), Rc::downgrade(binding));
        move |_| {
            if let Some((binding, value)) = binding.upgrade().zip(writing.read(&text(&buffer))) {
                binding.change(Some(value));
            }
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_can_be_read() {
        for (key, text) in [
            ("MaxSimultaneDownloadsPerHost", "Max simultane downloads per host"),
            ("UseGlobalCDN", "Use global CDN"),
            ("SSLMode", "SSL mode"),
            ("SelectQuality1080", "Select quality 1080"),
            ("5GBFreeLimitEnabled", "5GB free limit enabled"),
            ("GrabBESTEnabled", "Grab BEST enabled"),
            ("CaptchaMyJDownloaderRemoteSolver", "Captcha MyJDownloader remote solver"),
            ("MuxToMp4Command", "Mux to MP4 command"),
            ("FFmpeg", "FFmpeg"),
            ("Enabled", "Enabled"),
        ] {
            assert_eq!(readable(key), text);
        }
    }

    #[test]
    fn values_are_written_and_read_back() {
        for (writing, value) in [
            (Writing::Lines, json!(["-i", "%audio"])),
            (Writing::Json, json!({"b": [1, 2], "a": null})),
            (Writing::Json, Value::Null),
            (Writing::Text, json!("one\ntwo")),
        ] {
            assert_eq!(writing.read(&writing.write(&value)), Some(value));
        }
        assert_eq!(Writing::Json.read("{\"a\": "), None);
    }
}
