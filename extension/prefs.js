// SPDX-License-Identifier: GPL-3.0-or-later
// The settings of the extension, which the manager of extensions opens.

import Adw from "gi://Adw";
import Gio from "gi://Gio";
import Gtk from "gi://Gtk";

import {ExtensionPreferences, gettext as tr} from "resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js";

/** The normal width of the panels, as in extension.js. */
const WIDTH = 290;

/** Draws a rectangle with round corners, whose radii are those of the top and of the bottom. */
function round(cr, x, y, width, height, top, bottom = top) {
    cr.newSubPath();
    cr.arc(x + width - top, y + top, top, -Math.PI / 2, 0);
    cr.arc(x + width - bottom, y + height - bottom, bottom, 0, Math.PI / 2);
    cr.arc(x + bottom, y + height - bottom, bottom, Math.PI / 2, Math.PI);
    cr.arc(x + top, y + top, top, Math.PI, 3 * Math.PI / 2);
    cr.closePath();
}

/** The top of the screen with an open panel, in proportion. */
function drawPanel(area, cr, width, height, percentage) {
    const monitor = area.get_display().get_monitor_at_surface(area.get_native().get_surface());
    const scale = width / (monitor?.geometry.width ?? 1920);
    const text = area.get_color();
    const accent = Adw.StyleManager.get_default().get_accent_color_rgba();
    const paint = (color, alpha) => {
        cr.setSourceRGBA(color.red, color.green, color.blue, alpha);
        cr.fill();
    };
    round(cr, 0, 0, width, height, 9);
    cr.clip();
    cr.rectangle(0, 0, width, height);
    paint(text, .1);
    const bar = Math.max(32 * scale, 9);
    cr.rectangle(0, 0, width, bar);
    paint(text, .2);

    // Under its icon, but inside of the screen, as GNOME does
    const [gap, panel] = [Math.max(6 * scale, 4), WIDTH * percentage / 100 * scale];
    const icon = width - 130 * scale;
    const left = Math.min(icon - panel / 2, width - gap - panel);
    cr.arc(icon, bar / 2, bar / 4, 0, 2 * Math.PI);
    paint(accent, 1);
    const top = bar + gap;
    round(cr, left, top, panel, height - top + 20, 8);
    paint(text, .16);
    // Packages: the name takes what the percentage leaves
    const [margin, line] = [8, 20];
    for (let y = top + margin, i = 0; y < height; y += line, i++) {
        const [start, all] = [left + margin, panel - 2 * margin];
        round(cr, start, y, 9, 9, 3);
        paint(accent, .9);
        round(cr, start + 14, y + 1, Math.max((all - 32) * [.95, .7, .85][i % 3], 6), 3, 1.5);
        paint(text, .6);
        round(cr, start + 14, y + 6.5, Math.max(all - 32, 6), 2, 1);
        paint(text, .2);
        round(cr, start + all - 12, y + 1, 12, 3, 1.5);
        paint(text, .4);
    }
    cr.$dispose();
}

/** How wide the panels are, with a drawing of them. */
function widthRow(settings, key) {
    const adjustment = new Gtk.Adjustment({lower: 100, upper: 200, step_increment: 5, page_increment: 10});
    settings.bind(key, adjustment, "value", Gio.SettingsBindFlags.DEFAULT);
    const title = new Gtk.Label({label: tr("Width"), xalign: 0, hexpand: true});
    const size = new Gtk.Label({css_classes: ["dimmed", "numeric"]});
    const texts = new Gtk.Box();
    texts.append(title);
    texts.append(size);
    const scale = new Gtk.Scale({adjustment, draw_value: false, hexpand: true});
    scale.update_property([Gtk.AccessibleProperty.LABEL], [tr("Width")]);
    for (const mark of [100, 150, 200])
        scale.add_mark(mark, Gtk.PositionType.BOTTOM, `${mark} %`);
    const drawing = new Gtk.DrawingArea({content_height: 130, accessible_role: Gtk.AccessibleRole.PRESENTATION});
    drawing.set_draw_func((area, cr, width, height) => drawPanel(area, cr, width, height, adjustment.value));
    const show = () => {
        size.label = `${Math.round(WIDTH * adjustment.value / 100)} px`;
        drawing.queue_draw();
    };
    show();
    adjustment.connect("value-changed", show);
    const box = new Gtk.Box({
        orientation: Gtk.Orientation.VERTICAL, spacing: 6, margin_top: 12, margin_bottom: 12, margin_start: 12, margin_end: 12,
    });
    box.append(texts);
    box.append(scale);
    box.append(drawing);
    return new Adw.PreferencesRow({title: tr("Width"), activatable: false, focusable: false, child: box});
}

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
        const width = widthRow(settings, "panel-width");
        const appearance = addRow("appearance", {title: tr("Appearance")},
            [tr("Follow system"), tr("Light"), tr("Dark")], ["system", "light", "dark"]);
        group.add(width);
        // There's nothing to see without them
        const allow = () => {
            const place = settings.get_string("place");
            appearance.sensitive = place !== "hidden";
            speed.sensitive = place === "top-bar";
            // The quick settings have their own
            width.sensitive = place === "top-bar";
        };
        allow();
        settings.connect("changed::place", allow);

        const page = new Adw.PreferencesPage();
        page.add(group);
        window.set_default_size(560, 580);
        window.add(page);
    }
}
