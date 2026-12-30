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

//! Whether the program is light or dark, or as the system is, and its colors.

use adw::prelude::*;
use gtk4::gio;

use crate::config;
use crate::gui::palette;

const KEY: &str = "appearance";
const SYSTEM: &str = "system";
const PALETTE: &str = "palette";
const PAPER: &str = "paper";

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
    let palettes = gio::Menu::new();
    for palette in &palette::PALETTES {
        let name = if palette.id == "sepia" { tr!("Sepia") } else { palette.name.to_string() };
        let item = gio::MenuItem::new(Some(&name), None);
        item.set_action_and_target_value(Some("win.palette"), Some(&palette.id.to_variant()));
        palettes.append_item(&item);
    }
    let texture = gio::Menu::new();
    texture.append(Some(tr!("Paper (less blue light)").as_ref()), Some("win.paper"));
    let all = gio::Menu::new();
    all.append_section(None, &menu);
    // GTK doesn't separate the sections of a submenu that have no title.
    all.append_section(Some(tr!("Colors").as_ref()), &palettes);
    all.append_section(Some(tr!("Background").as_ref()), &texture);
    all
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

    let saved = config::get_string(PALETTE).unwrap_or_else(|| palette::GNOME.to_string());
    let is_paper = config::get_bool(PAPER).unwrap_or(false);
    palette::show(&saved, is_paper);
    let palette = gio::SimpleAction::new_stateful(PALETTE, Some(gtk4::glib::VariantTy::STRING), &saved.to_variant());
    let paper = gio::SimpleAction::new_stateful(PAPER, None, &is_paper.to_variant());
    let show = {
        let (palette, paper) = (palette.downgrade(), paper.downgrade());
        move || {
            let state = |action: Option<gio::SimpleAction>| action.and_then(|action| action.state());
            let (palette, paper) = (state(palette.upgrade()), state(paper.upgrade()));
            if let Some((palette, paper)) = palette.zip(paper) {
                palette::show(palette.str().unwrap_or_default(), paper.get().unwrap_or(false));
            }
        }
    };
    palette.connect_activate({
        let show = show.clone();
        move |action, name| {
            let Some(name) = name.and_then(|name| name.str()) else { return };
            action.set_state(&name.to_variant());
            show();
            config::set_string(PALETTE, name);
        }
    });
    paper.connect_activate(move |action, _| {
        let on = !action.state().and_then(|state| state.get()).unwrap_or(false);
        action.set_state(&on.to_variant());
        show();
        config::set_bool(PAPER, on);
    });
    window.add_action(&palette);
    window.add_action(&paper);
}
