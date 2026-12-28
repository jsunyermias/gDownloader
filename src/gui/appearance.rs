// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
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

//! gDownloader's own local settings, for preferences JDownloader's config API
//! Whether the program is light or dark, or as the system is.

use adw::prelude::*;
use gtk4::gio;

use crate::config;

const KEY: &str = "appearance";
const SYSTEM: &str = "system";

fn scheme(name: &str) -> adw::ColorScheme {
    match name {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    }
}

/// The options, for the main menu.
pub fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for (label, name) in [(tr!("Follow system"), SYSTEM), (tr!("Light"), "light"), (tr!("Dark"), "dark")] {
        let item = gio::MenuItem::new(Some(label.as_ref()), None);
        item.set_action_and_target_value(Some("win.appearance"), Some(&name.to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// Applies the one chosen the last time, and adds the action to choose another.
pub fn set_up(window: &adw::ApplicationWindow) {
    let saved = config::get_string(KEY).unwrap_or_else(|| SYSTEM.to_string());
    adw::StyleManager::default().set_color_scheme(scheme(&saved));
    let action = gio::SimpleAction::new_stateful(KEY, Some(gtk4::glib::VariantTy::STRING), &saved.to_variant());
    action.connect_activate(|action, name| {
        let Some(name) = name.and_then(|name| name.str()) else { return };
        action.set_state(&name.to_variant());
        adw::StyleManager::default().set_color_scheme(scheme(name));
        config::set_string(KEY, name);
    });
    window.add_action(&action);
}
