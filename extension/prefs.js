// SPDX-License-Identifier: GPL-3.0-or-later
// The settings of the extension, which the manager of extensions opens.

import Adw from "gi://Adw";
import Gio from "gi://Gio";
import Gtk from "gi://Gtk";

import {ExtensionPreferences, gettext as tr} from "resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js";

export default class GjdownloaderPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        // It lasts as long as the window
        window.gjdownloaderSettings = settings;

        const addRow = (key, params, names, values) => {
            const row = new Adw.ComboRow({...params, model: Gtk.StringList.new(names)});
            const show = () => {
                row.selected = values.indexOf(settings.get_string(key));
            };
            show();
            settings.connect(`changed::${key}`, show);
            row.connect("notify::selected", () => settings.set_string(key, values[row.selected]));
            group.add(row);
            return row;
        };
        const group = new Adw.PreferencesGroup({title: tr("Panels")});
        addRow("place", {title: tr("Location"), subtitle: tr("What is copied is captured even if they're hidden")},
            [tr("Top bar"), tr("Quick Settings"), tr("Hidden")], ["top-bar", "quick-settings", "hidden"]);
        const speed = new Adw.SwitchRow({title: tr("Download speed"), subtitle: tr("Beside the icon of the top bar, while downloading")});
        settings.bind("show-speed", speed, "active", Gio.SettingsBindFlags.DEFAULT);
        group.add(speed);
        const appearance = addRow("appearance", {title: tr("Appearance")},
            [tr("Follow system"), tr("Light"), tr("Dark")], ["system", "light", "dark"]);
        // There's nothing to see without them
        const allow = () => {
            const place = settings.get_string("place");
            appearance.sensitive = place !== "hidden";
            speed.sensitive = place === "top-bar";
        };
        allow();
        settings.connect("changed::place", allow);

        const page = new Adw.PreferencesPage();
        page.add(group);
        window.set_default_size(560, 420);
        window.add(page);
    }
}
