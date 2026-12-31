use adw::prelude::*;
use gtk4::glib;

/// Asks for a name, which can't be empty, starting with `name`. If `is_file`, its extension
/// isn't selected to be replaced. `accept` is the text of the button.
pub fn ask_name(
    parent: &impl IsA<gtk4::Widget>,
    heading: &str,
    accept: &str,
    name: &str,
    is_file: bool,
    on_confirm: impl Fn(String) + 'static,
) {
    let entry = crate::gui::components::rows::entry_row(tr!("Name").as_ref());
    entry.set_text(name);
    entry.set_activates_default(true);
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.append(&entry);

    let dialog = crate::gui::dialogs::alert(Some(heading), None);
    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("accept", accept);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("accept", !name.trim().is_empty());
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&entry));
    entry.connect_changed({
        let dialog = dialog.downgrade();
        move |entry| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("accept", !entry.text().trim().is_empty());
            }
        }
    });
    let selected = if is_file { stem_length(name) } else { -1 };
    // Once it has the focus, which selects it all.
    entry.connect_map(move |entry| {
        let entry = entry.clone();
        glib::idle_add_local_once(move || entry.select_region(0, selected));
    });
    dialog.connect_response(Some("accept"), move |_, _| on_confirm(entry.text().trim().to_string()));
    dialog.present(Some(parent));
}

/// How many characters there are before the extension, or -1 if there's none.
fn stem_length(name: &str) -> i32 {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.chars().count() as i32,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_not_selected() {
        for (name, length) in [("película.mkv", 8), ("a.part1.rar", 7), ("sin", -1), (".oculto", -1)] {
            assert_eq!(stem_length(name), length, "{name}");
        }
    }
}
