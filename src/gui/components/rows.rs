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

/// The icon for the name of an option.
type OptionIcon = fn(&str) -> Option<&'static str>;

/// How the options of a row or a drop-down show.
#[derive(Clone, Copy, PartialEq)]
enum OptionLook {
    /// In the list, with a mark in the chosen one.
    Listed,
    Chosen,
    /// The chosen one, where there's little space.
    ChosenIcon,
}

/// Shows the options of `row` with their whole names, which are cut otherwise, after the icon that
/// `icon` gives for each name.
pub fn show_whole_options(row: &adw::ComboRow, icon: OptionIcon) {
    row.set_factory(Some(&option_factory(row.upcast_ref(), icon, OptionLook::Chosen)));
    row.set_list_factory(Some(&option_factory(row.upcast_ref(), icon, OptionLook::Listed)));
}

/// The same for a drop-down, which only shows the icon of the chosen one if `is_small`.
pub fn show_options(drop_down: &gtk4::DropDown, icon: OptionIcon, is_small: bool) {
    let look = if is_small { OptionLook::ChosenIcon } else { OptionLook::Chosen };
    drop_down.set_factory(Some(&option_factory(drop_down.upcast_ref(), icon, look)));
    drop_down.set_list_factory(Some(&option_factory(drop_down.upcast_ref(), icon, OptionLook::Listed)));
}

/// `chooser` tells which one is `selected`.
fn option_factory(chooser: &gtk4::Widget, icon: OptionIcon, look: OptionLook) -> gtk4::SignalListItemFactory {
    let factory = gtk4::SignalListItemFactory::new();
    let chooser = chooser.downgrade();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else { return };
        let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let label = gtk4::Label::builder().xalign(0.0).visible(look != OptionLook::ChosenIcon).build();
        content.append(&gtk4::Image::new());
        content.append(&label);
        item.set_child(Some(&content));
        let Some(chooser) = chooser.upgrade().filter(|_| look == OptionLook::Listed) else {
            label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            return;
        };
        let mark = gtk4::Image::from_icon_name("object-select-symbolic");
        content.append(&mark);
        let update = {
            let (item, mark, chooser) = (item.downgrade(), mark.downgrade(), chooser.downgrade());
            move || {
                if let (Some(item), Some(mark), Some(chooser)) = (item.upgrade(), mark.upgrade(), chooser.upgrade()) {
                    let is_chosen = item.position() == chooser.property::<u32>("selected");
                    mark.set_opacity(if is_chosen { 1.0 } else { 0.0 });
                }
            }
        };
        chooser.connect_notify_local(Some("selected"), {
            let update = update.clone();
            move |_, _| update()
        });
        item.connect_position_notify(move |_| update());
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else { return };
        // Its position is of no use: that of the chosen one is always the first.
        let Some(name) = item.item().and_downcast::<gtk4::StringObject>() else { return };
        let image = item.child().and_then(|content| content.first_child()).and_downcast::<gtk4::Image>();
        let label = image.as_ref().and_then(|image| image.next_sibling()).and_downcast::<gtk4::Label>();
        if let (Some(image), Some(label)) = (image, label) {
            let icon = icon(&name.string());
            image.set_visible(icon.is_some());
            image.set_icon_name(icon);
            label.set_label(&name.string());
            // Enough to tell which one is chosen, next to a long subtitle.
            if label.ellipsize() != gtk4::pango::EllipsizeMode::None {
                label.set_width_chars(name.string().chars().count().min(20) as i32);
            }
        }
    });
    factory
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
    button.connect_map(|button| button.set_sensitive(!crate::jd::connection::is_remote()));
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
                            row.set_text(&crate::sandbox::chosen(path).to_string_lossy());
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

/// Keep a stable accessible name when a tooltip later gains dynamic details.
pub fn label_icon(button: &impl IsA<gtk4::Widget>, label: &str) {
    button.set_tooltip_text(Some(label));
    button.as_ref().update_property(&[gtk4::accessible::Property::Label(label)]);
}

/// A flat button for the end of a row, or of the title of a group.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk4::Button {
    let button = gtk4::Button::builder()
        .icon_name(icon)
        .valign(gtk4::Align::Center)
        .css_classes(["flat"])
        .build();
    label_icon(&button, tooltip);
    button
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
