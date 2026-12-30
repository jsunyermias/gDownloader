// SPDX-License-Identifier: GPL-3.0-or-later
// The settings of the extension, which the manager of extensions opens.

import Adw from "gi://Adw";
import Gio from "gi://Gio";
import Gtk from "gi://Gtk";

import {ExtensionPreferences, gettext as tr} from "resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js";

/** The normal width of the panels, as in extension.js. */
const WIDTH = 290;
/** How high they are without any row, how much each one adds, and up to which part of the screen, about. */
const [BASE, ROW] = [120, 53];
const DEFAULT_ROWS = 8;

/** Draws a rectangle with round corners, whose radii are those of the top and of the bottom. */
function round(cr, x, y, width, height, top, bottom = top) {
    cr.newSubPath();
    cr.arc(x + width - top, y + top, top, -Math.PI / 2, 0);
    cr.arc(x + width - bottom, y + height - bottom, bottom, 0, Math.PI / 2);
    cr.arc(x + bottom, y + height - bottom, bottom, Math.PI / 2, Math.PI);
    cr.arc(x + top, y + top, top, Math.PI, 3 * Math.PI / 2);
    cr.closePath();
}

/** Those of the screen where `widget` is. */
function screenSize(widget) {
    const surface = widget.get_native()?.get_surface();
    const geometry = surface && widget.get_display().get_monitor_at_surface(surface)?.geometry;
    return geometry ? [geometry.width, geometry.height] : [1920, 1080];
}

/** The screen with an open panel, in proportion. */
function drawPanel(area, cr, allWidth, height, percentage, rows) {
    const [screenWidth, screenHeight] = screenSize(area);
    const scale = Math.min(allWidth / screenWidth, height / screenHeight);
    const width = screenWidth * scale;
    cr.translate((allWidth - width) / 2, 0);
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
    const limit = screenHeight * (rows > DEFAULT_ROWS ? .92 : 2 / 3);
    const bottom = top + Math.min(BASE + ROW * rows, limit) * scale;
    round(cr, left, top, panel, bottom - top, 6);
    paint(text, .16);
    // The title, the packages and the buttons
    const margin = 14 * scale;
    const [start, all] = [left + margin, panel - 2 * margin];
    round(cr, start + all * .35, top + 16 * scale, all * .3, 8 * scale, 4 * scale);
    paint(text, .6);
    const last = bottom - 54 * scale;
    for (let i = 0, y = top + 66 * scale; i < rows && y + 44 * scale <= last + 1; i++, y += ROW * scale) {
        round(cr, start, y + 12 * scale, 20 * scale, 20 * scale, 6 * scale);
        paint(accent, .9);
        const [x, line] = [start + 34 * scale, all - 34 * scale];
        round(cr, x, y, line * [.6, .4, .5][i % 3], 9 * scale, 4 * scale);
        paint(text, .6);
        round(cr, x, y + 18 * scale, line, 20 * scale, 9 * scale);
        paint(text, .22);
        round(cr, x, y + 18 * scale, line * [.7, .45, .25][i % 3], 20 * scale, 9 * scale);
        paint(accent, .6);
    }
    for (const x of [start, start + all / 2 + 4 * scale]) {
        round(cr, x, last + 4 * scale, all / 2 - 4 * scale, 36 * scale, 16 * scale);
        paint(text, .25);
    }
    cr.$dispose();
}

/** How wide the panels are. */
function widthRow(settings) {
    const adjustment = new Gtk.Adjustment({lower: 100, upper: 200, step_increment: 5, page_increment: 10});
    settings.bind("panel-width", adjustment, "value", Gio.SettingsBindFlags.DEFAULT);
    const size = new Gtk.Label({css_classes: ["dimmed", "numeric"]});
    const texts = new Gtk.Box();
    texts.append(new Gtk.Label({label: tr("Width"), xalign: 0, hexpand: true}));
    texts.append(size);
    const scale = new Gtk.Scale({adjustment, draw_value: false, hexpand: true});
    scale.update_property([Gtk.AccessibleProperty.LABEL], [tr("Width")]);
    for (const mark of [100, 150, 200])
        scale.add_mark(mark, Gtk.PositionType.BOTTOM, `${mark} %`);
    const show = () => {
        size.label = `${Math.round(WIDTH * adjustment.value / 100)} px`;
    };
    show();
    adjustment.connect("value-changed", show);
    const box = new Gtk.Box({
        orientation: Gtk.Orientation.VERTICAL, spacing: 6, margin_top: 12, margin_bottom: 6, margin_start: 12, margin_end: 12,
    });
    box.append(texts);
    box.append(scale);
    return new Adw.PreferencesRow({title: tr("Width"), activatable: false, focusable: false, child: box});
}

/** What the panels take of the screen. */
function drawingRow(settings) {
    const drawing = new Gtk.DrawingArea({
        margin_top: 12, margin_bottom: 12, margin_start: 12, margin_end: 12, content_height: 260,
        accessible_role: Gtk.AccessibleRole.PRESENTATION,
    });
    drawing.set_draw_func((area, cr, width, height) =>
        drawPanel(area, cr, width, height, settings.get_int("panel-width"), settings.get_int("visible-rows")));
    for (const key of ["panel-width", "visible-rows"])
        settings.connect(`changed::${key}`, () => drawing.queue_draw());
    return new Adw.PreferencesRow({activatable: false, focusable: false, child: drawing});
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
        const color = new Adw.SwitchRow({title: tr("Full-color icon")});
        const preview = new Gtk.Image({pixel_size: 20});
        const showIcon = () => {
            const file = color.active ? "gjdownloader.svg" : "gjdownloader-symbolic.svg";
            preview.gicon = Gio.icon_new_for_string(`${this.path}/icons/${file}`);
        };
        settings.bind("color-icon", color, "active", Gio.SettingsBindFlags.DEFAULT);
        color.connect("notify::active", showIcon);
        showIcon();
        color.add_prefix(preview);
        group.add(color);
        const speed = new Adw.SwitchRow({title: tr("Download speed"), subtitle: tr("Beside the icon of the top bar, while downloading")});
        settings.bind("show-speed", speed, "active", Gio.SettingsBindFlags.DEFAULT);
        group.add(speed);
        const appearance = addRow("appearance", {title: tr("Appearance")},
            [tr("Follow system"), tr("Light"), tr("Dark")], ["system", "light", "dark"]);
        const rows = new Adw.SpinRow({
            title: tr("Visible downloads"), subtitle: tr("The rest are reached by scrolling"),
            adjustment: new Gtk.Adjustment({lower: 3, upper: 13, step_increment: 1, page_increment: 1}),
        });
        settings.bind("visible-rows", rows, "value", Gio.SettingsBindFlags.DEFAULT);
        const sizes = [widthRow(settings), rows, drawingRow(settings)];
        sizes.forEach(row => group.add(row));
        // There's nothing to see without them
        const allow = () => {
            const place = settings.get_string("place");
            appearance.sensitive = place !== "hidden";
            color.visible = place === "top-bar";
            speed.sensitive = place === "top-bar";
            // The quick settings have their own
            for (const row of sizes)
                row.sensitive = place === "top-bar";
        };
        allow();
        settings.connect("changed::place", allow);

        const page = new Adw.PreferencesPage();
        page.add(group);
        window.set_default_size(560, 800);
        window.add(page);
    }
}
