//! Rows for the boxed lists of the settings and dialogs.

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

/// A row to choose one of `options`.
pub fn combo_row(title: &str, options: &[String]) -> adw::ComboRow {
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    adw::ComboRow::builder()
        .title(title)
        .use_markup(false)
        .model(&gtk4::StringList::new(&options))
        .build()
}

/// Selects the option of `row` that stands for `current`, if any does.
pub fn select_value(row: &adw::ComboRow, values: &[&str], current: &str) {
    if let Some(index) = values.iter().position(|value| *value == current) {
        row.set_selected(index as u32);
    }
}

pub fn switch_row(title: &str) -> adw::SwitchRow {
    adw::SwitchRow::builder().title(title).use_markup(false).build()
}

pub fn spin_row(title: &str, min: f64, max: f64, step: f64) -> adw::SpinRow {
    let adjustment = gtk4::Adjustment::new(min, min, max, step, step * 10.0, 0.0);
    adw::SpinRow::builder().title(title).use_markup(false).adjustment(&adjustment).build()
}

pub fn entry_row(title: &str) -> adw::EntryRow {
    adw::EntryRow::builder().title(title).use_markup(false).build()
}

/// A row three times as high as an [`entry_row`], for a text of several lines.
pub fn text_row(title: &str) -> (adw::PreferencesRow, gtk4::TextBuffer) {
    /// That of an [`entry_row`].
    const HEIGHT: i32 = 55;

    let caption = gtk4::Label::new(Some(title));
    caption.set_xalign(0.0);
    caption.add_css_class("dimmed");
    caption.add_css_class("caption");
    let text = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .accepts_tab(false)
        .css_classes(["row-text"])
        .build();
    text.update_property(&[gtk4::accessible::Property::Label(title)]);
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vexpand(true)
        .child(&text)
        .build();
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 3);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_top(9);
    content.set_margin_bottom(9);
    content.append(&caption);
    content.append(&scroll);
    let row = adw::PreferencesRow::builder()
        .title(title)
        .use_markup(false)
        .activatable(false)
        .focusable(false)
        .height_request(3 * HEIGHT)
        .child(&content)
        .build();
    (row, text.buffer())
}

/// The whole text of `buffer`.
pub fn text_of(buffer: &gtk4::TextBuffer) -> String {
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), true).to_string()
}

pub fn password_row(title: &str) -> adw::PasswordEntryRow {
    adw::PasswordEntryRow::builder().title(title).use_markup(false).build()
}

/// A row that shows `children` while its switch is on.
pub fn optional_row(title: &str, children: &[&gtk4::Widget]) -> adw::ExpanderRow {
    let row = adw::ExpanderRow::builder()
        .title(title)
        .use_markup(false)
        .show_enable_switch(true)
        .enable_expansion(false)
        .build();
    for child in children {
        row.add_row(*child);
    }
    row
}

/// An [`entry_row`] for a folder, with a button to choose it. `on_chosen` is
/// called once the text is the chosen one.
pub fn folder_row(title: &str, on_chosen: impl Fn(&adw::EntryRow) + 'static) -> adw::EntryRow {
    let row = entry_row(title);
    let button = icon_button("folder-open-symbolic", tr!("Select Folder").as_ref());
    let on_chosen = std::rc::Rc::new(on_chosen);
    button.connect_clicked({
        let row = row.downgrade();
        move |button| {
            let Some(row) = row.upgrade() else { return };
            let dialog = gtk4::FileDialog::new();
            dialog.set_title(tr!("Select Folder").as_ref());
            let current = row.text();
            if std::path::Path::new(current.as_str()).is_dir() {
                dialog.set_initial_folder(Some(&gio::File::for_path(current.as_str())));
            }
            let window = button.root().and_downcast::<gtk4::Window>();
            let on_chosen = on_chosen.clone();
            glib::MainContext::default().spawn_local(async move {
                match dialog.select_folder_future(window.as_ref()).await {
                    Ok(folder) => {
                        if let Some(path) = folder.path() {
                            row.set_text(&path.to_string_lossy());
                            on_chosen(&row);
                        }
                    }
                    // Also when the user cancels.
                    Err(e) => log::debug!("no folder selected: {}", e),
                }
            });
        }
    });
    row.add_suffix(&button);
    row
}

/// A flat button for the end of a row, or of the title of a group.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk4::Button {
    gtk4::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .build()
}

/// Groups rows, with a title and a description that may be empty.
pub fn group(title: &str, description: &str, rows: &[&gtk4::Widget]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(glib::markup_escape_text(title))
        .description(glib::markup_escape_text(description))
        .build();
    for row in rows {
        group.add(*row);
    }
    group
}

pub fn page(groups: &[&adw::PreferencesGroup]) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    for group in groups {
        page.add(*group);
    }
    page
}
