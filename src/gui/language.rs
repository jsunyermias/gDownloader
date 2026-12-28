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

//! The language of the program: that of the system, or another one.

use adw::prelude::*;
use gtk4::{gio, glib};

use crate::config;
use crate::gui::dialogs;
use crate::i18n::{KEY, LANGUAGES};

const SYSTEM: &str = "system";

/// The options, for the main menu.
pub fn menu() -> gio::Menu {
    let section = |languages: &[(&str, &str)]| {
        let section = gio::Menu::new();
        for (code, name) in languages {
            let item = gio::MenuItem::new(Some(name), None);
            item.set_action_and_target_value(Some("win.language"), Some(&code.to_variant()));
            section.append_item(&item);
        }
        section
    };
    let menu = gio::Menu::new();
    menu.append_section(None, &section(&[(SYSTEM, tr!("Follow system").as_ref())]));
    menu.append_section(None, &section(&LANGUAGES));
    menu
}

/// Adds the action to choose one, which is for the next time that the program starts.
pub fn set_up(window: &adw::ApplicationWindow) {
    let saved = config::get_string(KEY).unwrap_or_else(|| SYSTEM.to_string());
    let action = gio::SimpleAction::new_stateful(KEY, Some(glib::VariantTy::STRING), &saved.to_variant());
    action.connect_activate({
        let window = window.downgrade();
        move |action, code| {
            let Some(code) = code.filter(|code| action.state().as_ref() != Some(*code)) else {
                return;
            };
            action.set_state(code);
            config::set_string(KEY, code.str().unwrap_or(SYSTEM));
            if let Some(window) = window.upgrade() {
                dialogs::offer_restart(&window);
            }
        }
    });
    window.add_action(&action);
}
