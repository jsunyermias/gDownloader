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

//! JDownloader's priorities, and how they are shown.

/// `Priority` enum names, in JDownloader's own declaration order.
pub(crate) const PRIORITIES: [&str; 7] = [
    "HIGHEST", "HIGHER", "HIGH", "DEFAULT", "LOW", "LOWER", "LOWEST",
];

/// Icon shown for each [`PRIORITIES`] entry, matching JDownloader's own
/// `Priority#getIcon()`.
pub(crate) fn priority_icons() -> Vec<&'static str> {
    PRIORITIES
        .iter()
        .map(|key| match *key {
            "HIGHEST" => crate::gui::icon_key::ICON_PRIO_3,
            "HIGHER" => crate::gui::icon_key::ICON_PRIO_2,
            "HIGH" => crate::gui::icon_key::ICON_PRIO_1,
            "LOW" => crate::gui::icon_key::ICON_PRIO_MINUS_1,
            "LOWER" => crate::gui::icon_key::ICON_PRIO_MINUS_2,
            "LOWEST" => crate::gui::icon_key::ICON_PRIO_MINUS_3,
            _ => crate::gui::icon_key::ICON_PRIO_0,
        })
        .collect()
}

/// The name of a priority. What it is, its label has to tell.
pub(crate) fn priority_name(key: &str) -> String {
    match key {
        "HIGHEST" => tr!("Highest").to_string(),
        "HIGHER" => tr!("Higher").to_string(),
        "HIGH" => tr!("High").to_string(),
        "LOW" => tr!("Low").to_string(),
        "LOWER" => tr!("Lower").to_string(),
        "LOWEST" => tr!("Lowest").to_string(),
        _ => tr!("Default").to_string(),
    }
}
