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

use crate::gui::file_hash;

/// The kinds of hash that can be written.
pub const KINDS: &str = "CRC32, MD5, SHA-1, SHA-256, SHA-512";

/// Whether `text` is a hash, or nothing.
fn is_valid(text: &str) -> bool {
    text.trim().is_empty() || file_hash::parse(text).is_some()
}

/// Makes `entry` tell the kind of the hash that is written in it, and whether it's wrong.
pub fn tell_kind(entry: &adw::EntryRow) {
    entry.connect_changed(|entry| {
        let text = entry.text();
        let kind = file_hash::parse(&text).map(|(kind, _)| kind.name());
        entry.set_title(&kind.map_or("Hash".to_string(), |kind| format!("Hash ({kind})")));
        if is_valid(&text) {
            entry.remove_css_class("error");
        } else {
            entry.add_css_class("error");
        }
    });
}

/// Asks for the hash that a file should have, starting with `hash`. It's empty for none.
pub fn ask_hash(parent: &impl IsA<gtk4::Widget>, hash: &str, on_confirm: impl Fn(String) + 'static) {
    let entry = crate::gui::components::rows::entry_row("Hash");
    tell_kind(&entry);
    entry.set_text(hash);
    entry.set_activates_default(true);
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.append(&entry);

    let dialog = crate::gui::dialogs::alert(Some("Hash"), Some(KINDS));
    dialog.set_extra_child(Some(&list));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("save", tr!("Save").as_ref());
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("save", false);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&entry));
    entry.connect_changed({
        let (dialog, before) = (dialog.downgrade(), hash.to_string());
        move |entry| {
            if let Some(dialog) = dialog.upgrade() {
                let text = entry.text();
                dialog.set_response_enabled("save", is_valid(&text) && text.trim() != before);
            }
        }
    });
    dialog.connect_response(Some("save"), move |_, _| on_confirm(entry.text().trim().to_string()));
    dialog.present(Some(parent));
}
