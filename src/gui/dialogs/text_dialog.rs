// gJDownloader
// Copyright (c) 2026. jsunyermias
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use adw::prelude::*;
use tr::tr;

use crate::gui::components::rows;

/// Asks for a text, which may be left empty, starting with `text`. It's `None` if it's about several things
/// that have different ones.
pub fn ask_text(
    parent: &impl IsA<gtk4::Widget>,
    title: &str,
    text: Option<&str>,
    is_password: bool,
    on_confirm: impl Fn(String) + 'static,
) {
    let entry = if is_password { rows::password_row(title).upcast() } else { rows::entry_row(title) };
    let before = text.unwrap_or_default().to_string();
    entry.set_text(&before);
    entry.set_activates_default(true);
    let dialog = dialog(title, &entry);
    dialog.set_response_enabled("save", false);
    entry.connect_changed({
        let dialog = dialog.downgrade();
        move |entry| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("save", entry.text() != before.as_str());
            }
        }
    });
    dialog.connect_response(Some("save"), move |_, _| on_confirm(entry.text().to_string()));
    dialog.present(Some(parent));
}

/// Asks for a number up to `max`, starting with `number`.
pub fn ask_number(
    parent: &impl IsA<gtk4::Widget>,
    title: &str,
    number: i64,
    max: i64,
    on_confirm: impl Fn(i64) + 'static,
) {
    let row = rows::spin_row(title, 1.0, max as f64, 1.0);
    row.set_value(number as f64);
    let dialog = dialog(title, &row);
    dialog.connect_response(Some("save"), move |_, _| on_confirm(row.value() as i64));
    dialog.present(Some(parent));
}

fn dialog(title: &str, row: &impl IsA<gtk4::Widget>) -> adw::AlertDialog {
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.append(row);
    let dialog = crate::gui::dialogs::alert(Some(title), None);
    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("save", tr!("Save").as_ref());
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(row));
    dialog
}
