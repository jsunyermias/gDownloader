// SPDX-License-Identifier: GPL-3.0-or-later
// The downloads of gJDownloader in the top bar. The look follows Wisp
// (https://github.com/epogonii/wisp), as that of Checkpoints does.

import Clutter from "gi://Clutter";
import Gio from "gi://Gio";
import Graphene from "gi://Graphene";
import GLib from "gi://GLib";
import GObject from "gi://GObject";
import Meta from "gi://Meta";
import Pango from "gi://Pango";
import Shell from "gi://Shell";
import St from "gi://St";

import {Extension, gettext as tr} from "resource:///org/gnome/shell/extensions/extension.js";
import {Spinner} from "resource:///org/gnome/shell/ui/animation.js";
import {ensureActorVisibleInScrollView} from "resource:///org/gnome/shell/misc/animationUtils.js";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import * as ModalDialog from "resource:///org/gnome/shell/ui/modalDialog.js";
import * as PanelMenu from "resource:///org/gnome/shell/ui/panelMenu.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";
import * as QuickSettings from "resource:///org/gnome/shell/ui/quickSettings.js";

import {JDownloader} from "./jd.js";

const NAME = "gJDownloader";
const APP = "io.github.jsunyermias.gjdownloader";
const APP_PATH = `/${APP.replaceAll(".", "/")}`;
// The application looks for it, to know that it's told what is copied, even without the icon
const BUS_NAME = `${APP}.Extension`;
const INTERVAL = 2;
/** Of the menu, from border to border, unless it's changed: also in prefs.js. The names take what the rest leaves. */
const WIDTH = 290;
// Packages that fit without scrolling, those there are at first and how many more each time
const VISIBLE = 8;
/** The same in the quick settings, which take a part of the screen. */
const VISIBLE_QUICK = 5;
/** The same of the files of a package, which take more: half of one tells that there are others. */
const VISIBLE_FILES = 5.5;
/** How long something is pointed at before its tooltip appears, in ms, and how wide this can be. */
const TOOLTIP_DELAY = 500;
const TOOLTIP_WIDTH = 360;
const SHOWN = 50;
const MORE = 50;
const PORTAL = "org.freedesktop.portal.Desktop";
/** Those that JDownloader opens by itself, given their address: the same as in the application. */
const CONTAINERS = ["dlc", "ccf", "rsdf", "metalink", "meta4", "nzb", "sfdl", "sft", "crawljob"];
/** What the clipboard must have to be taken as links. */
const LINK = /\b(https?|ftp|magnet):/i;

/** Fills in the {} of the messages, which are shared with the application. */
function fill(text, ...values) {
    return text.replace(/\{\}/g, () => values.shift());
}

/** With a single decimal at most, as in the application. */
function size(bytes) {
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let unit = 0;
    for (; bytes >= 1024 && unit < units.length - 1; unit++)
        bytes /= 1024;
    const digits = unit > 0 && (bytes < 10 || bytes < 100 && unit > 2) ? 1 : 0;
    return `${bytes.toLocaleString(undefined, {maximumFractionDigits: digits})} ${units[unit]}`;
}

/** In its two largest units at most, and as short as possible: 45s, 20m, 1h2m, 3d4h. */
function timeLeft(seconds) {
    const [minutes, hours, days] = [60, 3600, 86400].map(unit => Math.floor(seconds / unit));
    const [first, second] =
        days > 0 ? [`${days}d`, [hours % 24, "h"]]
            : hours > 0 ? [`${hours}h`, [minutes % 60, "m"]]
                : minutes > 0 ? [`${minutes}m`, [0]] : [`${Math.floor(seconds)}s`, [0]];
    return second[0] > 0 ? first + second.join("") : first;
}

function pace(speed, eta = 0) {
    return [`${size(speed)}/s`, eta > 0 ? timeLeft(eta) : ""].filter(Boolean).join(" · ");
}

function failed(error) {
    if (!error.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
        Main.notifyError(NAME, error.message);
}

/** For what is opened to take the focus. */
function activationToken(app) {
    const info = app?.app_info ?? Gio.AppInfo.create_from_commandline(
        "gjdownloader", NAME, Gio.AppInfoCreateFlags.SUPPORTS_STARTUP_NOTIFICATION);
    return global.create_app_launch_context(0, -1).get_startup_notify_id(info, []);
}

/** One of the actions of the application, which has to be running. */
function whenMonitored(then) {
    Gio.DBus.session.call(APP, APP_PATH, "org.gtk.Actions", "Describe",
        new GLib.Variant("(s)", ["monitor-clipboard"]),
        new GLib.VariantType("((bgav))"), Gio.DBusCallFlags.NO_AUTO_START, -1, null, (bus, result) => {
            try {
                const [[, , [isMonitored]]] = bus.call_finish(result).recursiveUnpack();
                if (isMonitored)
                    then();
            } catch (error) {
                failed(error);
            }
        });
}

function activate(action, ...values) {
    const token = activationToken(Shell.AppSystem.get_default().lookup_app(`${APP}.desktop`));
    const platform = token ? {"activation-token": new GLib.Variant("s", token)} : {};
    Gio.DBus.session.call(APP, APP_PATH, "org.gtk.Actions", "Activate",
        new GLib.Variant("(sava{sv})", [action, values, platform]),
        null, Gio.DBusCallFlags.NO_AUTO_START, -1, null, (bus, result) => {
            try {
                bus.call_finish(result);
            } catch (error) {
                failed(error);
            }
        });
}

/** Calls `take` with what was copied, if it has links. */
function copiedLinks(take) {
    St.Clipboard.get_default().get_text(St.ClipboardType.CLIPBOARD, (_, text) => {
        if (LINK.test(text ?? ""))
            take(text);
    });
}

/** Asks for containers of links with the dialog of the system. */
class ContainerPicker {
    /** `take` receives the addresses of the files: none if it was cancelled. */
    open(take) {
        this.destroy();
        const bus = Gio.DBus.session;
        const token = `gjdownloader${GLib.random_int()}`;
        const sender = bus.get_unique_name().slice(1).replaceAll(".", "_");
        this._request = `/org/freedesktop/portal/desktop/request/${sender}/${token}`;
        this._response = bus.signal_subscribe(PORTAL, "org.freedesktop.portal.Request", "Response", this._request, null,
            Gio.DBusSignalFlags.NONE, (_bus, _sender, _path, _interface, _signal, parameters) => {
                const [, {uris}] = parameters.recursiveUnpack();
                this._forget();
                take(uris ?? []);
            });
        // Whatever the case of the extension
        const patterns = CONTAINERS.map(extension =>
            [0, `*.${extension.replace(/[a-z]/g, letter => `[${letter}${letter.toUpperCase()}]`)}`]);
        const filter = [CONTAINERS.map(extension => extension.toUpperCase()).join(", "), patterns];
        const request = this._request;
        bus.call(PORTAL, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", "OpenFile",
            new GLib.Variant("(ssa{sv})", ["", tr("Add from File…"), {
                handle_token: new GLib.Variant("s", token),
                multiple: new GLib.Variant("b", true),
                filters: new GLib.Variant("a(sa(us))", [filter]),
            }]), null, Gio.DBusCallFlags.NONE, -1, null, (_, result) => {
                try {
                    bus.call_finish(result);
                } catch (error) {
                    if (this._request !== request)
                        return;
                    this._forget();
                    failed(error);
                }
            });
    }

    _forget() {
        if (this._response)
            Gio.DBus.session.signal_unsubscribe(this._response);
        this._response = 0;
        this._request = null;
    }

    /** Closes the dialog, if there's one. */
    destroy() {
        if (this._request) {
            Gio.DBus.session.call(PORTAL, this._request, "org.freedesktop.portal.Request", "Close",
                null, null, Gio.DBusCallFlags.NONE, -1, null, null);
        }
        this._forget();
    }
}

/** Tells what something is while it's pointed at, with the look of those of the dash. Only one is seen. */
class Tooltip {
    constructor() {
        this._label = new St.Label({style_class: "dash-label gjdownloader-tooltip", visible: false});
        this._label.clutter_text.set({
            line_wrap: true, line_wrap_mode: Pango.WrapMode.WORD_CHAR, ellipsize: Pango.EllipsizeMode.NONE,
        });
        Main.uiGroup.add_child(this._label);
        this._timer = 0;
        this._actor = null;
    }

    schedule(actor, text, isBeside) {
        this.hide();
        this._actor = actor;
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, TOOLTIP_DELAY, () => {
            this._timer = 0;
            const shown = actor.mapped ? text() : "";
            if (shown)
                this._show(actor, shown, isBeside);
            return GLib.SOURCE_REMOVE;
        });
    }

    _show(actor, text, isBeside) {
        const tip = this._label;
        const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
        tip.remove_all_transitions();
        tip.set({text, width: -1});
        // Its size isn't right until it has its style
        tip.show();
        Main.uiGroup.set_child_above_sibling(tip, null);
        tip.width = Math.min(tip.get_preferred_width(-1)[1], TOOLTIP_WIDTH * scaleFactor);
        const [, height] = tip.get_preferred_height(tip.width);
        const [left, top] = actor.get_transformed_position();
        const [width, actorHeight] = actor.get_transformed_size();
        const area = Main.layoutManager.findMonitorForActor(actor) ?? Main.layoutManager.primaryMonitor;
        const gap = 6 * scaleFactor;
        let x = left + (width - tip.width) / 2;
        let y = top + actorHeight + gap;
        if (isBeside) {
            x = left - tip.width - 2 * gap;
            y = top + (actorHeight - height) / 2;
            if (x < area.x + gap)
                x = left + width + 2 * gap;
        } else if (y + height > area.y + area.height - gap) {
            y = top - height - gap;
        }
        x = Math.max(area.x + gap, Math.min(x, area.x + area.width - tip.width - gap));
        tip.set_position(Math.round(x), Math.round(y));
        tip.opacity = 0;
        tip.ease({opacity: 255, duration: 150, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
    }

    /** That of `actor`, or whichever there is. */
    hide(actor = this._actor) {
        if (!actor || actor !== this._actor)
            return;
        this._actor = null;
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._label.remove_all_transitions();
        this._label.ease({
            opacity: 0, duration: 100, mode: Clutter.AnimationMode.EASE_OUT_QUAD, onComplete: () => this._label.hide(),
        });
    }

    destroy() {
        this.hide();
        this._label.remove_all_transitions();
        this._label.destroy();
    }
}

/** Gives the panels the light or the dark style, whatever that of the desktop. Its colors are in schemes.css. */
class Appearance {
    constructor(settings) {
        this._settings = settings;
        this._panels = new Set();
        this._changed = settings.connect("changed::appearance", () => this._panels.forEach(panel => this._apply(panel)));
        // It has its own colors
        this._contrast = St.Settings.get().connect("notify::high-contrast", () => this._panels.forEach(panel => this._apply(panel)));
    }

    add(panel) {
        this._panels.add(panel);
        panel.connect("destroy", () => this._panels.delete(panel));
        this._apply(panel);
    }

    _apply(panel) {
        const chosen = St.Settings.get().high_contrast ? "system" : this._settings.get_string("appearance");
        for (const each of ["light", "dark"])
            panel[each === chosen ? "add_style_class_name" : "remove_style_class_name"](`gjdownloader-${each}`);
    }

    destroy() {
        this._settings.disconnect(this._changed);
        St.Settings.get().disconnect(this._contrast);
        this._panels.clear();
    }
}

/** The [Appearance], while the extension is enabled. */
let appearance = null;

/** The [Tooltip], while the extension is enabled. */
let tooltip = null;

/** Shows what `text` returns, if there's something, when `actor` is pointed at: below it or, in a column, beside it. */
function explain(actor, text = () => actor.accessible_name, isBeside = false) {
    actor.connect("notify::hover", () => {
        if (actor.hover)
            tooltip?.schedule(actor, text, isBeside);
        else
            tooltip?.hide(actor);
    });
    actor.connect("notify::mapped", () => tooltip?.hide(actor));
    actor.connect("destroy", () => tooltip?.hide(actor));
    // What it does is seen by then
    if (actor instanceof St.Button)
        actor.connect("notify::pressed", () => tooltip?.hide(actor));
}

/** The text of `name`, only if it isn't seen whole. */
function cutText(name) {
    return name.clutter_text.get_layout().is_ellipsized() ? name.text : "";
}

/** With an icon and its name, for those that share a line. */
const TextButton = GObject.registerClass(
class GjdownloaderTextButton extends St.Button {
    _init(options, action) {
        super._init({style_class: "button gjdownloader-text-button", can_focus: true, x_expand: true, ...options});
        const content = new St.BoxLayout({style_class: "gjdownloader-text-button-content", x_align: Clutter.ActorAlign.CENTER});
        this._icon = new St.Icon({y_align: Clutter.ActorAlign.CENTER});
        this._text = label();
        content.add_child(this._icon);
        content.add_child(this._text);
        this.set_child(content);
        this.connect("clicked", action);
        explain(this, () => this.accessible_name === this._text.text ? "" : this.accessible_name);
    }

    /** `name` tells more than `text`, for which there's little space. */
    set(icon, text, name) {
        this._icon.gicon = typeof icon === "string" ? new Gio.ThemedIcon({name: icon}) : icon;
        this._text.text = text;
        this.accessible_name = name;
    }

    setUsable(isUsable) {
        this.opacity = isUsable ? 255 : 130;
        this.reactive = this.can_focus = isUsable;
    }
});

/** With only its icon, and also its name if there's space for it. */
const GrowingButton = GObject.registerClass(
class GjdownloaderGrowingButton extends St.Button {
    /** `text` is what is shown, and `name` tells more. */
    _init(icon, text, name, options = {}) {
        super._init({style_class: "button gjdownloader-round", can_focus: true, accessible_name: name, ...options});
        const content = new St.BoxLayout({style_class: "gjdownloader-text-button-content", x_align: Clutter.ActorAlign.CENTER});
        this._icon = new St.Icon({y_align: Clutter.ActorAlign.CENTER});
        if (icon)
            this._icon.icon_name = icon;
        this._text = label("", {text, visible: false});
        content.add_child(this._icon);
        content.add_child(this._text);
        this.set_child(content);
        explain(this, () => this._text.visible && this.accessible_name === text ? "" : this.accessible_name);
    }

    setIcon(gicon) {
        this._icon.gicon = gicon;
    }

    grow(isGrown) {
        this._text.visible = isGrown;
        this[isGrown ? "remove_style_class_name" : "add_style_class_name"]("gjdownloader-round");
        for (const each of ["gjdownloader-text-button", "gjdownloader-grown"])
            this[isGrown ? "add_style_class_name" : "remove_style_class_name"](each);
    }
});

/** The one to see the other list: as wide as that to open, in any language, unless it tells its name or it's round. */
const SwitchButton = GObject.registerClass(
class GjdownloaderSwitchButton extends St.Button {
    _init(gicon) {
        super._init({
            style_class: "button gjdownloader-title-button gjdownloader-switch", can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._space = label("", {text: tr("Open"), opacity: 0});
        this._text = label("", {visible: false});
        const seen = new St.BoxLayout({style: "spacing: 6px;", x_expand: true, x_align: Clutter.ActorAlign.CENTER});
        seen.add_child(new St.Icon({gicon, y_align: Clutter.ActorAlign.CENTER}));
        seen.add_child(this._text);
        const layers = new St.Widget({layout_manager: new Clutter.BinLayout()});
        layers.add_child(this._space);
        layers.add_child(seen);
        this.set_child(layers);
        explain(this, () => this._text.visible ? "" : this.accessible_name);
    }

    /** Which list it changes to. */
    lead(isToLinks) {
        this._text.text = this.accessible_name = isToLinks ? tr("Switch to Links") : tr("Switch to Downloads");
    }

    grow(isGrown) {
        this._text.visible = isGrown;
        this._space.visible = !isGrown;
        this.remove_style_class_name("gjdownloader-circle");
    }

    /** With only its icon, for a line without space for more. */
    shrink() {
        this.grow(false);
        this._space.hide();
        this.add_style_class_name("gjdownloader-circle");
    }
});

/** How wide `actor` wants to be. */
function naturalWidth(actor) {
    return actor.get_preferred_width(-1)[1];
}

/** Buttons that fill a line: if `areEqual`, their widths don't change with their texts. */
function buttonRow(areEqual, ...buttons) {
    const row = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false, style_class: "gjdownloader-button-row"});
    const box = new St.BoxLayout({style_class: "gjdownloader-buttons", x_expand: true});
    box.layout_manager.homogeneous = areEqual;
    for (const button of buttons)
        box.add_child(button);
    row.add_child(box);
    return row;
}

function label(style = "", options = {}) {
    return new St.Label({style_class: style, y_align: Clutter.ActorAlign.CENTER, ...options});
}

/** The name of the list, with a figure of all of it at the end of the line. */
const Header = GObject.registerClass(
class GjdownloaderHeader extends PopupMenu.PopupSeparatorMenuItem {
    _init() {
        super._init("");
        this.add_style_class_name("gjdownloader-header");
        this.status = label("gjdownloader-figures");
        this.add_child(this.status);
    }
});

/** The box of a bar that fills a `fraction` of `content`, within `actor`. */
function filledPart(actor, content, fraction) {
    // Not scaled, to keep its corners: so it's never narrower than high
    const all = content.x2 - content.x1;
    const width = Math.max(Math.round(all * fraction), Math.min(content.y2 - content.y1, all));
    const bar = content.copy();
    if (actor.get_text_direction() === Clutter.TextDirection.RTL)
        bar.x1 = bar.x2 - width;
    else
        bar.x2 = bar.x1 + width;
    return bar;
}

/** How far something is, with its figures inside: others, but for the percentage, when it's pointed at or touched. */
const Progress = GObject.registerClass(
class GjdownloaderProgress extends St.Widget {
    _init() {
        super._init({
            style_class: "gjdownloader-progress", layout_manager: new Clutter.BinLayout(), x_expand: true,
            reactive: true, track_hover: true, can_focus: true,
        });
        this._fraction = 0;
        this._bar = new St.Widget();
        this._figures = label("gjdownloader-figures", {x_expand: true});
        this._figures.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        this._percent = label("gjdownloader-percent");
        this._texts = new St.BoxLayout({style_class: "gjdownloader-texts", x_expand: true, y_expand: true});
        this._texts.add_child(this._figures);
        this._texts.add_child(this._percent);
        this.add_child(this._bar);
        this.add_child(this._texts);
        this._touched = false;
        this.connect("touch-event", (_, event) => {
            if (event.type() !== Clutter.EventType.TOUCH_BEGIN)
                return Clutter.EVENT_PROPAGATE;
            this._touched = !this._touched;
            this._update();
            return Clutter.EVENT_STOP;
        });
        this.connect("notify::hover", () => this._update());
        this.connect("key-focus-in", () => this._update());
        this.connect("key-focus-out", () => this._update());
        this.connect("notify::mapped", () => {
            this._touched = false;
            this._update();
        });
    }

    _update() {
        const others = this.hover || this._touched || this.has_key_focus();
        this._figures.text = (others ? this._sizes : this._pace) ?? "";
    }

    show({fraction, state, figures, sizes, dimmed}) {
        this.opacity = dimmed ? 150 : 255;
        this._pace = figures;
        this._sizes = sizes;
        this._update();
        this.accessible_name = `${figures}, ${sizes}`;
        // Rounded down, as 100% means finished
        this._percent.text = fill(tr("{}%"), Math.floor(fraction * 100 + 1e-9));
        this._bar.style_class = `gjdownloader-bar ${state}`;
        this._bar.visible = fraction > 0;
        this._fraction = Math.min(fraction, 1);
        this.queue_relayout();
    }

    vfunc_allocate(box) {
        this.set_allocation(box);
        const content = this.get_theme_node().get_content_box(box);
        this._texts.allocate(content);
        this._bar.allocate(filledPart(this, content, this._fraction));
    }
});

/** The state of a package, which turns into a button with another icon when it's pointed at. */
const StateButton = GObject.registerClass(
class GjdownloaderStateButton extends St.Button {
    /** `style` is what it has in any state. */
    _init(icon, name, action, style = "gjdownloader-state") {
        super._init({
            style_class: style,
            child: new St.Icon(),
            accessible_name: name,
            can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._style = style;
        this._action = icon;
        this.connect("clicked", action);
        explain(this, () => name, true);
        for (const property of ["hover", "pressed"])
            this.connect(`notify::${property}`, () => this._update());
        this.connect("key-focus-in", () => this._update());
        this.connect("key-focus-out", () => this._update());
    }

    /** `icon` is its name or itself. */
    show(icon, state) {
        this._state = [icon, state];
        this._update();
    }

    _update() {
        const isButton = this.hover || this.pressed || this.has_key_focus();
        const [icon, state] = isButton ? [this._action, ""] : this._state;
        this.child.gicon = typeof icon === "string" ? new Gio.ThemedIcon({name: icon}) : icon;
        this.style_class = `${this._style} ${state}`;
    }
});

/** What a row shows of a package or a file that is downloaded. */
function describeDownload({name, enabled, failed: isFailed, running, finished, speed, eta, total, loaded, reason}, paused) {
    const fraction = finished ? 1 : total > 0 ? loaded / total : 0;
    const figures = isFailed && reason ? reason : running && speed > 0 ? pace(speed, eta) : size(total);
    const sizes = `${size(loaded)} / ${size(total)}`;
    const [icon, state] =
        !enabled ? ["content-loading-symbolic", "off"]
            : isFailed ? ["dialog-warning-symbolic", "failed"]
                : running ? ["folder-download-symbolic", paused ? "paused" : "active"]
                    : finished ? ["object-select-symbolic", "finished"]
                        : ["content-loading-symbolic", "off"];
    return {name, icon, state, figures, sizes, fraction, dimmed: !enabled};
}

/** The same with all its figures in sight, as there's room for them. */
function describeFile(file, paused) {
    const {figures, sizes, ...rest} = describeDownload(file, paused);
    const {failed: isFailed, running, finished, speed, eta, total, reason} = file;
    return {
        ...rest,
        figures: finished ? size(total) : isFailed && reason ? reason
            : running && speed > 0 ? `${sizes} · ${pace(speed, eta)}` : sizes,
        side: fill(tr("{}%"), Math.floor(rest.fraction * 100 + 1e-9)),
    };
}

/** Whether all of something is online: `null` if it isn't known. */
function describeAvailability(isOnline) {
    return isOnline === null ? {icon: "content-loading-symbolic", state: "off"}
        : isOnline ? {icon: "object-select-symbolic", state: "finished"} : {icon: "dialog-warning-symbolic", state: "failed"};
}

function describeCollected({name, total, count, online, offline}) {
    return {
        name,
        ...describeAvailability(offline ? false : online === count ? true : null),
        figures: `${fill(tr("{}/{} online"), online, count)} · ${size(total)}`,
    };
}

function describeLink({name, enabled, total, host, online}) {
    const problem = online === null ? tr("Not checked") : online ? "" : tr("Offline");
    return {
        name, ...describeAvailability(online), dimmed: !enabled,
        figures: [problem, host].filter(Boolean).join(" · "),
        side: total > 0 ? size(total) : "",
    };
}

/** How all the files of a package are. */
function summarize(files, isLinks) {
    const total = sum(files, "total");
    if (isLinks)
        return `${fill(tr("{}/{} online"), files.filter(each => each.online).length, files.length)} · ${size(total)}`;
    const speed = sum(files, "speed");
    return [`${size(sum(files, "loaded"))} / ${size(total)}`, speed > 0 ? pace(speed) : ""].filter(Boolean).join(" · ");
}

function sum(all, what) {
    return all.reduce((total, each) => total + each[what], 0);
}

/** The rest of the `rows` is reached by scrolling. */
function limitHeight(scroll, rows, visible = VISIBLE) {
    const [row] = rows.values();
    const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
    const spacing = row?.get_parent()?.get_theme_node().get_length("spacing") ?? 0;
    const height = row ? (row.get_preferred_height(-1)[1] + spacing) * visible : 0;
    scroll.style = rows.size > visible ? `max-height: ${Math.ceil(height / scaleFactor)}px;` : null;
}

/** For a row to be seen when it's reached with the keyboard. */
function followFocus(scroll, item) {
    for (const focusable of item.focusables ?? [item]) {
        focusable.connect("key-focus-in", () => {
            if (!focusable.hover)
                ensureActorVisibleInScrollView(scroll, item);
        });
    }
}

/** What there's to tell of what doesn't progress, in the place of [Progress]. */
const Figures = GObject.registerClass(
class GjdownloaderFigures extends St.Label {
    _init() {
        super._init({style_class: "gjdownloader-figures", opacity: 150});
    }

    show({figures}) {
        this.text = figures;
    }
});

/** A thin bar of how far something is. */
const Track = GObject.registerClass(
class GjdownloaderTrack extends St.Widget {
    _init() {
        super._init({style_class: "gjdownloader-track", x_expand: true});
        this._bar = new St.Widget();
        this.add_child(this._bar);
        this._fraction = 0;
    }

    show(fraction, state) {
        this._bar.style_class = `gjdownloader-bar ${state}`;
        this._bar.visible = fraction > 0;
        this._fraction = Math.min(fraction, 1);
        this.queue_relayout();
    }

    vfunc_allocate(box) {
        this.set_allocation(box);
        this._bar.allocate(filledPart(this, this.get_theme_node().get_content_box(box), this._fraction));
    }
});

/** How far a file is, with its figures above. */
const FileProgress = GObject.registerClass(
class GjdownloaderFileProgress extends St.BoxLayout {
    _init() {
        super._init({style_class: "gjdownloader-file", orientation: Clutter.Orientation.VERTICAL, x_expand: true});
        this._figures = label("gjdownloader-figures", {opacity: 150});
        this._figures.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        this._track = new Track();
        this.add_child(this._figures);
        this.add_child(this._track);
    }

    show({figures, fraction, state, dimmed}) {
        this._figures.text = figures;
        this._track.opacity = dimmed ? 150 : 255;
        this._track.show(fraction, state);
    }
});

/** The state of what can't do anything from here, in the place of [StateButton]. */
const StateIcon = GObject.registerClass(
class GjdownloaderStateIcon extends St.Bin {
    _init() {
        super._init({child: new St.Icon(), y_align: Clutter.ActorAlign.CENTER});
    }

    show(icon, state) {
        this.child.icon_name = icon;
        this.style_class = `gjdownloader-state ${state}`;
    }
});

/** A package, or one of its files: its name and, below, `details` of how it is. All of it can `open` it. */
const PackageItem = GObject.registerClass(
class GjdownloaderPackageItem extends PopupMenu.PopupBaseMenuItem {
    _init(stateActor, details, open = null) {
        super._init({reactive: open !== null, hover: false, can_focus: false, style_class: "gjdownloader-package"});
        const rows = new St.BoxLayout({
            style_class: "gjdownloader-rows", orientation: Clutter.Orientation.VERTICAL, x_expand: true,
        });
        // Next to both lines, which start at the same place
        this._state = stateActor;
        this._name = label("", {x_expand: true});
        // The start and the end tell apart the parts of the same thing
        this._name.clutter_text.ellipsize = open ? Pango.EllipsizeMode.END : Pango.EllipsizeMode.MIDDLE;
        this.focusables = [stateActor, details].filter(actor => actor.can_focus);
        if (open) {
            const button = new St.Button({
                style_class: "gjdownloader-name-button", child: this._name, can_focus: true, x_expand: true, label_actor: this._name,
            });
            // For the keyboard: with the mouse, all the row does the same
            button.connect("clicked", open);
            this.connect("activate", open);
            explain(button, () => cutText(this._name));
            const update = () => {
                // The state has its own action, and shows it
                const isFramed = this.hover && !stateActor.hover || button.has_key_focus();
                this[isFramed ? "add_style_class_name" : "remove_style_class_name"]("framed");
            };
            this.connect("notify::hover", update);
            stateActor.connect("notify::hover", update);
            button.connect("key-focus-in", update);
            button.connect("key-focus-out", update);
            rows.add_child(button);
            this.focusables.push(button);
        } else {
            this._name.set({reactive: true, track_hover: true});
            explain(this._name, () => cutText(this._name));
            rows.add_child(this._name);
        }
        this._details = details;
        rows.add_child(details);
        this.add_child(stateActor);
        this.add_child(rows);
        this._side = label("gjdownloader-figures gjdownloader-side", {opacity: 150, visible: false});
        this.add_child(this._side);
        this.label_actor = this._name;
    }

    /** `state` is the style of its colors. */
    show({name, icon, state, dimmed, side = "", ...details}) {
        this._name.text = name;
        this._side.text = side;
        this._side.visible = side !== "";
        // With the opacity, it goes with the light and the dark style
        this._name.opacity = dimmed ? 150 : 255;
        this._state.show(icon, state);
        this._details.show({state, dimmed, ...details});
    }
});

/** Those of JDownloader, with their names and their icons in the application: those with a number are here. */
const PRIORITIES = [
    ["HIGHEST", "Highest", "go-top"], ["HIGHER", "Higher", "priority-2"], ["HIGH", "High", "go-up"],
    ["DEFAULT", "Default", "priority-0"],
    ["LOW", "Low", "go-down"], ["LOWER", "Lower", "priority--2"], ["LOWEST", "Lowest", "go-bottom"],
];

/** How long the changes of size take, in ms. */
const DURATION = 200;

/**
 * Changes what is in `actor`, which grows or shrinks to what it measures then. What takes that up is `scroll`,
 * so what goes under it moves along with the edge.
 */
function resize(actor, scroll, change) {
    const from = actor.height;
    change();
    settle(actor, scroll);
    if (!actor.mapped)
        return;
    // It's placed now, as what it asks for may be more than there is for it
    const to = actor.get_allocation_box().get_height();
    if (Math.abs(from - to) < 1)
        return;
    // It isn't to show a bar just because it isn't whole yet
    if (!scroll.style)
        scroll.vscrollbar_policy = St.PolicyType.EXTERNAL;
    actor.set({height: from, clip_to_allocation: true});
    actor.ease({
        height: to, duration: DURATION, mode: Clutter.AnimationMode.EASE_OUT_CUBIC,
        onComplete: () => settle(actor, scroll),
    });
}

/** As high as what it has, right now. */
function settle(actor, scroll) {
    actor.remove_transition("height");
    actor.set({height: -1, clip_to_allocation: false});
    scroll.vscrollbar_policy = St.PolicyType.AUTOMATIC;
}

/** For what has just taken the place of something else. */
function fadeIn(...actors) {
    for (const actor of actors.filter(each => each.mapped)) {
        actor.opacity = 0;
        actor.ease({opacity: 255, duration: DURATION, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
    }
}

/** The priorities in a column over the button that opens it, with the default one, in the middle, on it. */
class PriorityPanel {
    constructor(path, button, choose) {
        this._button = button;
        this._items = new Map();
        this.actor = new St.BoxLayout({
            style_class: "popup-menu-content gjdownloader-priorities", orientation: Clutter.Orientation.VERTICAL,
            reactive: true, visible: false,
        });
        appearance.add(this.actor);
        this.actor.set_pivot_point(.5, .5);
        for (const [key, name, icon] of PRIORITIES) {
            const isHere = icon.startsWith("priority");
            const gicon = Gio.icon_new_for_string(isHere ? `${path}/icons/${icon}-symbolic.svg` : `${icon}-symbolic`);
            const item = new St.Button({
                style_class: "button gjdownloader-round gjdownloader-priority", child: new St.Icon({gicon}),
                can_focus: true, accessible_name: tr(name),
            });
            item.connect("clicked", () => {
                this.close();
                choose(key);
            });
            explain(item, () => item.accessible_name, true);
            this.actor.add_child(item);
            this._items.set(key, item);
        }
        this.actor.connect("captured-event", (_actor, event) => this._onEvent(event));
        // Out of the menu, which may be too small for it
        Main.layoutManager.addTopChrome(this.actor);
    }

    iconOf(priority) {
        return this._items.get(priority).child.gicon;
    }

    open(priority) {
        if (this._grab)
            return;
        for (const [key, item] of this._items)
            item[key === priority ? "add_style_pseudo_class" : "remove_style_pseudo_class"]("checked");
        this.actor.remove_all_transitions();
        // Its size isn't right until it has its style
        this.actor.show();
        const [x, y] = this._button.get_transformed_position();
        const [, , width, height] = this.actor.get_preferred_size();
        const area = Main.layoutManager.getWorkAreaForMonitor(Main.layoutManager.findIndexForActor(this._button));
        const top = Math.min(y + (this._button.height - height) / 2, area.y + area.height - height);
        this.actor.set_position(Math.round(x + (this._button.width - width) / 2), Math.round(Math.max(top, area.y)));
        this.actor.get_parent().set_child_above_sibling(this.actor, null);
        this._grab = Main.pushModal(this.actor);
        this._items.get(priority).grab_key_focus();
        this.actor.set({opacity: 0, scale_y: .3});
        this.actor.ease({opacity: 255, scale_y: 1, duration: 150, mode: Clutter.AnimationMode.EASE_OUT_QUAD});
    }

    close() {
        if (!this._grab)
            return;
        Main.popModal(this._grab);
        this._grab = null;
        this.actor.ease({
            opacity: 0, scale_y: .3, duration: 100, mode: Clutter.AnimationMode.EASE_OUT_QUAD,
            onComplete: () => this.actor.hide(),
        });
        if (this._button.mapped)
            this._button.grab_key_focus();
    }

    destroy() {
        this.close();
        this.actor.remove_all_transitions();
        this.actor.destroy();
    }

    /** Closes with a click out of it or with Escape, and the arrows go through it. */
    _onEvent(event) {
        const type = event.type();
        if (type === Clutter.EventType.KEY_PRESS) {
            const direction = {
                [Clutter.KEY_Up]: St.DirectionType.UP, [Clutter.KEY_Down]: St.DirectionType.DOWN,
                [Clutter.KEY_Tab]: St.DirectionType.TAB_FORWARD, [Clutter.KEY_ISO_Left_Tab]: St.DirectionType.TAB_BACKWARD,
            }[event.get_key_symbol()];
            if (direction !== undefined)
                this.actor.navigate_focus(global.stage.key_focus, direction, true);
            else if (event.get_key_symbol() === Clutter.KEY_Escape)
                this.close();
            else
                return Clutter.EVENT_PROPAGATE;
            return Clutter.EVENT_STOP;
        }
        const isPress = type === Clutter.EventType.BUTTON_PRESS || type === Clutter.EventType.TOUCH_BEGIN;
        if (!isPress || this.actor.contains(global.stage.get_event_actor(event)))
            return Clutter.EVENT_PROPAGATE;
        this.close();
        return Clutter.EVENT_STOP;
    }
}

/** What takes the place of the lists to add links. What was written stays if the menu closes. */
class AddForm extends PopupMenu.PopupMenuSection {
    /**
     * `add` receives the links, the name and the priority, and tells if they were added. `pick` asks for files to
     * add. `path` is that of the extension.
     */
    constructor(path, add, pick, leave) {
        super();
        const addRow = (...actors) => {
            const row = new PopupMenu.PopupBaseMenuItem({
                reactive: false, can_focus: false, style_class: "gjdownloader-form-row",
            });
            for (const actor of actors)
                row.add_child(actor);
            this.addMenuItem(row);
        };
        const back = this.backButton = new GrowingButton("go-previous-symbolic", tr("Back"), tr("Back"));
        back.connect("clicked", () => {
            this._clear();
            leave();
        });
        const containers = new TextButton({style_class: "button gjdownloader-containers", x_expand: false}, pick);
        containers.set("text-x-generic-symbolic", tr("From File"), tr("Add from File…"));
        addRow(label("gjdownloader-form-title", {text: tr("Add Links"), x_expand: true}), containers);

        this._links = new St.Entry({
            style_class: "gjdownloader-links", can_focus: true, x_expand: true, y_expand: true,
            y_align: Clutter.ActorAlign.START, accessible_name: tr("Links"),
        });
        // Not that of the entry, which would only have one line
        this._hint = label("gjdownloader-links", {
            text: tr("Enter Links, URLs, Websites, or any other text here..."), opacity: 150, x_expand: true, y_expand: true,
            y_align: Clutter.ActorAlign.START,
        });
        this._hint.clutter_text.set({line_wrap: true, ellipsize: Pango.EllipsizeMode.NONE});
        const text = this._links.clutter_text;
        text.set({
            single_line_mode: false, activatable: false, line_wrap: true, line_wrap_mode: Pango.WrapMode.WORD_CHAR,
        });
        const layers = new St.Widget({layout_manager: new Clutter.BinLayout(), x_expand: true});
        layers.add_child(this._hint);
        layers.add_child(this._links);
        const box = new St.BoxLayout({orientation: Clutter.Orientation.VERTICAL, x_expand: true});
        box.add_child(layers);
        const scroll = new St.ScrollView({
            style_class: "gjdownloader-field gjdownloader-links-view", x_expand: true,
            hscrollbar_policy: St.PolicyType.NEVER, overlay_scrollbars: true, child: box,
            reactive: true,
        });
        // The entry is only as high as its text
        scroll.connect("button-press-event", () => {
            this._links.grab_key_focus();
            return Clutter.EVENT_PROPAGATE;
        });
        const showCursor = () => {
            const {origin, size: {height}} = text.get_cursor_rect();
            scroll.vadjustment.clamp_page(origin.y, origin.y + height);
        };
        text.connect("cursor-changed", showCursor);
        scroll.vadjustment.connect("changed", showCursor);
        text.connect("key-focus-in", () => scroll.add_style_pseudo_class("focus"));
        text.connect("key-focus-out", () => scroll.remove_style_pseudo_class("focus"));
        text.connect("text-changed", () => this._update());
        addRow(scroll);

        this._name = new St.Entry({
            style_class: "gjdownloader-field gjdownloader-name", can_focus: true, x_expand: true,
            hint_text: tr("Package Name"),
        });
        this._name.clutter_text.connect("activate", () => this._send());
        addRow(this._name);

        this._button = this.sendButton = new St.Button({
            style_class: "button default gjdownloader-send", can_focus: true, x_expand: true,
        });
        this._button.connect("clicked", () => this._send());
        this._priorityButton = this.priorityButton = new GrowingButton(null, tr("Priority"), "");
        this._priorities = new PriorityPanel(path, this._priorityButton, priority => this._setPriority(priority));
        this._priorityButton.connect("clicked", () => this._priorities.open(this._priority));
        addRow(back, this._priorityButton, this._button);
        this._setPriority("DEFAULT");
        this._run = add;
        this._update();
    }

    /** Ready to write, with the links that were copied, if they're wanted, when there's nothing yet. */
    begin(withCopied) {
        this._links.grab_key_focus();
        if (!withCopied || this._links.text !== "")
            return;
        copiedLinks(text => {
            if (!this._destroyed && this._links.text === "")
                this._links.text = text;
        });
    }

    get name() {
        return this._name.text.trim();
    }

    get priority() {
        return this._priority;
    }

    _setPriority(priority) {
        this._priority = priority;
        this._priorityButton.setIcon(this._priorities.iconOf(priority));
        const [, name] = PRIORITIES.find(([key]) => key === priority);
        this._priorityButton.accessible_name = `${tr("Priority")}: ${tr(name)}`;
    }

    /** What is open over it, to call when the menu closes. */
    closePanels() {
        this._priorities.close();
    }

    /** Once they've been used for some files. The links that were written stay. */
    clearOptions() {
        if (this._destroyed)
            return;
        this._name.text = "";
        this._setPriority("DEFAULT");
    }

    destroy() {
        this._destroyed = true;
        this._priorities.destroy();
        super.destroy();
    }

    _update() {
        this._hint.visible = this._links.text === "";
        const canSend = !this._sending && this._links.text.trim() !== "";
        this._button.label = this._sending ? tr("Adding links...") : tr("Add");
        this._button.reactive = this._button.can_focus = canSend;
        this._button.opacity = canSend ? 255 : 130;
    }

    _clear() {
        this._links.text = "";
        this.clearOptions();
    }

    async _send() {
        if (!this._button.reactive)
            return;
        this._sending = true;
        this._update();
        const added = await this._run({links: this._links.text, name: this.name, priority: this.priority});
        if (this._destroyed)
            return;
        this._sending = false;
        if (added)
            this._clear();
        this._update();
    }
}

/** A row that changes the list, so the menu stays open. */
const MoreItem = GObject.registerClass(
class GjdownloaderMoreItem extends PopupMenu.PopupMenuItem {
    _init(text, action) {
        super._init(text, {style_class: "gjdownloader-more"});
        this.label.opacity = 150;
        this._action = action;
        this.connect("destroy", () => {
            if (this._idle)
                GLib.source_remove(this._idle);
            this._idle = 0;
        });
    }

    activate() {
        // The list is made again without this row: once the click has finished with it
        this._idle ||= GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._idle = 0;
            this._action();
            return GLib.SOURCE_REMOVE;
        });
    }
});

/** Those of a package or a list that are cleaned up at once, as in the application: which are, and whether also among the links. */
const CLEANUPS = [
    ["Delete finished", file => file.enabled && file.finished && !file.failed, false],
    ["Delete failed", file => file.enabled && file.failed, false],
    ["Delete disabled", file => !file.enabled, true],
    ["Delete offline", file => file.online === false, true],
    ["Delete All", () => true, true],
];

/**
 * What `content` is in, for nothing to be done in it while a JDownloader in another computer makes a change: what is
 * done meanwhile would be about what isn't there anymore.
 */
const Coverable = GObject.registerClass(
class GjdownloaderCoverable extends St.Widget {
    _init(content) {
        super._init({layout_manager: new Clutter.BinLayout(), x_expand: true});
        this._count = 0;
        this._spinner = new Spinner(32);
        this._cover = new St.Bin({
            child: this._spinner, x_expand: true, y_expand: true, visible: false, reactive: true,
        });
        this._content = content;
        this.add_child(content);
        this.add_child(this._cover);
        // What has it may go away during a change
        this.connect("destroy", () => {
            this._isGone = true;
        });
        this.connect("captured-event", (_, event) => {
            const isEscape = event.type() === Clutter.EventType.KEY_PRESS && event.get_key_symbol() === Clutter.KEY_Escape;
            return this._count > 0 && !isEscape && [
                Clutter.EventType.BUTTON_PRESS, Clutter.EventType.BUTTON_RELEASE, Clutter.EventType.KEY_PRESS,
                Clutter.EventType.TOUCH_BEGIN, Clutter.EventType.TOUCH_END, Clutter.EventType.SCROLL,
            ].includes(event.type()) ? Clutter.EVENT_STOP : Clutter.EVENT_PROPAGATE;
        });
    }

    /** Covers it, if it `isNeeded`, until `work` is over. */
    async during(isNeeded, work, onCovered = null) {
        if (!isNeeded)
            return work();
        this._count++;
        this._show();
        onCovered?.();
        try {
            return await work();
        } finally {
            this._count--;
            this._show();
        }
    }

    get isCovered() {
        return this._count > 0;
    }

    _show() {
        if (this._isGone)
            return;
        const {isCovered} = this;
        this._cover.visible = isCovered;
        // Otherwise it isn't told of the events of what it has
        this.reactive = isCovered;
        this._content.opacity = isCovered ? 90 : 255;
        if (isCovered)
            this._spinner.play();
        else
            this._spinner.stop();
    }
});

/** What cleans up a package or a list: `button` opens the menu to choose what, and here it asks before doing it. */
const CleanUp = GObject.registerClass({Signals: {"asked": {}}},
class GjdownloaderCleanUp extends St.BoxLayout {
    /**
     * `name` is that of the package, or null for the whole list. `change` does what changes its height, and `clean`
     * removes the files it's given.
     */
    _init(name, isLinks, change, clean, style = "gjdownloader-close") {
        super._init({
            style_class: "gjdownloader-clean-up", orientation: Clutter.Orientation.VERTICAL, x_expand: true, visible: false,
        });
        this._name = name;
        this._isLinks = isLinks;
        this._change = change;
        this._clean = clean;
        this._files = [];
        this.button = new St.Button({
            style_class: `button ${style}`, child: new St.Icon({icon_name: "user-trash-full-symbolic"}),
            accessible_name: tr("Clean Up"), can_focus: true, y_align: Clutter.ActorAlign.CENTER,
        });
        explain(this.button);
        this._menu = new PopupMenu.PopupMenu(this.button, .5, St.Side.TOP);
        this._menu.actor.hide();
        appearance.add(this._menu.actor);
        Main.uiGroup.add_child(this._menu.actor);
        this._menus = new PopupMenu.PopupMenuManager(this.button);
        this._menus.addMenu(this._menu);
        this.button.connect("clicked", () => this.emit("asked"));
        this.connect("destroy", () => this._menu.destroy());
    }

    /** Opens the menu, or closes it. */
    toggle() {
        this._fill();
        this._menu.toggle();
    }

    closeMenu() {
        this._menu.close();
    }

    update(files) {
        this._files = files;
    }

    /** With how many there are of each kind now. */
    _fill() {
        this._menu.removeAll();
        for (const [title, isIncluded, isAlsoOfLinks] of CLEANUPS) {
            if (this._isLinks && !isAlsoOfLinks)
                continue;
            if (title === "Delete All")
                this._menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
            const files = this._files.filter(isIncluded);
            const item = new PopupMenu.PopupMenuItem(`${tr(title)} (${files.length})`);
            item.setSensitive(files.length > 0);
            item.connect("activate", () => this._begin(tr(title), files));
            this._menu.addMenuItem(item);
        }
    }

    _begin(title, files) {
        const loaded = this._isLinks ? 0 : sum(files, "loaded");
        const details = [`${title}: ${files.length}`, loaded > 0 ? size(loaded) : ""].filter(Boolean).join(" · ");
        const finish = isTrashed => {
            this.cancel();
            this._clean(files.map(each => each.uuid), isTrashed);
        };
        const askFiles = () => this._ask(tr("What to do with the downloaded files?"), details,
            [tr("Move to Trash"), "destructive", () => finish(true)], [tr("Keep Files"), "", () => finish(false)]);
        const next = loaded > 0 ? askFiles : () => finish(false);
        // Without files, the package goes away too
        if (this._name !== null && files.length === this._files.length)
            this._ask(fill(tr("Delete the Package “{}”?"), this._name), details, [tr("Delete"), "destructive", next]);
        else if (loaded > 0)
            askFiles();
        else
            this._ask(this._isLinks ? tr("Are you sure?") : tr("Clean Up Downloads?"), details, [tr("Delete"), "destructive", next]);
    }

    _ask(question, details, ...answers) {
        this._change(() => {
            this.destroy_all_children();
            for (const [text, style, opacity] of [[question, "gjdownloader-question", 255], [details, "gjdownloader-figures", 150]]) {
                const line = label(style, {text, opacity});
                line.clutter_text.set({line_wrap: true, ellipsize: Pango.EllipsizeMode.NONE});
                this.add_child(line);
            }
            const buttons = new St.BoxLayout({style_class: "gjdownloader-answers", x_expand: true});
            // Three with the same width may not have space for their texts
            buttons.layout_manager.homogeneous = answers.length === 1;
            // Nor in one line of the panel
            if (this._name === null && answers.length > 1)
                buttons.orientation = Clutter.Orientation.VERTICAL;
            for (const [text, style, action] of [[tr("Cancel"), "", () => this.cancel()], ...answers]) {
                const button = new St.Button({
                    style_class: `button gjdownloader-text-button gjdownloader-answer ${style}`, label: text,
                    can_focus: true, x_expand: true,
                });
                button.connect("clicked", action);
                buttons.add_child(button);
            }
            this.add_child(buttons);
            this.show();
            buttons.get_first_child().grab_key_focus();
        });
        fadeIn(this.get_first_child(), this.get_last_child());
    }

    cancel() {
        this._change(() => {
            this.hide();
            this.destroy_all_children();
        });
        // What had the focus is gone
        this.button.grab_key_focus();
    }
});

/** The files of a package and how they go, while it's open. */
const ContentsDialog = GObject.registerClass(
class GjdownloaderContentsDialog extends ModalDialog.ModalDialog {
    /**
     * `contents` is what `read` gave: both have the files and whether the downloads are paused. `clean` removes
     * files. `action` is what the icon does, if it can do anything: its own icon, its name and what it runs.
     * `isRemote` is whether JDownloader is in another computer.
     */
    _init(name, icon, isLinks, contents, read, clean, action, isRemote) {
        super._init({styleClass: "gjdownloader-contents", destroyOnClose: true});
        appearance.add(this);
        this.buttonLayout.hide();
        this._isLinks = isLinks;
        this._isRemote = isRemote;
        this._read = read;
        this._shown = SHOWN;
        this._rows = new Map();
        // What is left goes first, but nothing changes its place while it's seen
        this._order = [false, true].flatMap(finished => contents.files.filter(each => each.finished === finished))
            .map(each => each.uuid);

        const title = label("gjdownloader-contents-name", {text: name, x_expand: true});
        title.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        title.set({reactive: true, track_hover: true});
        explain(title, () => cutText(title));
        this._summary = label("gjdownloader-figures", {opacity: 150, x_expand: true});
        const titles = new St.BoxLayout({
            orientation: Clutter.Orientation.VERTICAL, x_expand: true, y_align: Clutter.ActorAlign.CENTER,
            style_class: "gjdownloader-contents-titles",
        });
        titles.add_child(title);
        titles.add_child(this._summary);
        // It tells which list it's in
        const listIcon = action
            ? new StateButton(action.icon, action.name, () => action.run(this), "gjdownloader-contents-icon")
            : new St.Bin({
                style_class: "gjdownloader-contents-icon", child: new St.Icon({gicon: icon}), y_align: Clutter.ActorAlign.CENTER,
            });
        if (action)
            listIcon.show(icon, "");
        const close = new St.Button({
            style_class: "button gjdownloader-close", child: new St.Icon({icon_name: "window-close-symbolic"}),
            accessible_name: tr("Close"), can_focus: true, y_align: Clutter.ActorAlign.CENTER,
        });
        close.connect("clicked", () => this.close());
        explain(close);
        const top = new St.BoxLayout({style_class: "gjdownloader-contents-top", x_expand: true});
        top.add_child(listIcon);
        top.add_child(titles);
        this._cleanUp = new CleanUp(name, isLinks, change => resize(this._box, this._scroll, change), (files, isTrashed) => this.change(() => clean(files, isTrashed)));
        this._cleanUp.connect("asked", () => this._cleanUp.toggle());
        top.add_child(this._cleanUp.button);
        top.add_child(close);
        this._list = new St.BoxLayout({
            style_class: "gjdownloader-contents-list", orientation: Clutter.Orientation.VERTICAL, x_expand: true,
        });
        this._scroll = new St.ScrollView({
            style_class: "gjdownloader-list", hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC, child: this._list,
        });
        const box = this._box = new St.BoxLayout({
            style_class: "gjdownloader-contents-box", orientation: Clutter.Orientation.VERTICAL, x_expand: true,
        });
        box.add_child(top);
        box.add_child(this._scroll);
        box.add_child(this._cleanUp);
        this._coverable = new Coverable(box);
        this.contentLayout.add_child(this._coverable);
        this.dialogLayout.accessible_name = `${name}, ${isLinks ? tr("Links") : tr("Download")}`;

        this.connect("key-press-event", (_, event) => {
            if (event.get_key_symbol() !== Clutter.KEY_Escape)
                return Clutter.EVENT_PROPAGATE;
            if (this._cleanUp.visible)
                this._cleanUp.cancel();
            else
                this.close();
            return Clutter.EVENT_STOP;
        });
        // With a click that is all of it outside, not with what is dragged from inside
        let isPressedOutside = false;
        this.connect("captured-event", (_, event) => {
            const type = event.type();
            const isPress = type === Clutter.EventType.BUTTON_PRESS || type === Clutter.EventType.TOUCH_BEGIN;
            if (!isPress && type !== Clutter.EventType.BUTTON_RELEASE && type !== Clutter.EventType.TOUCH_END)
                return Clutter.EVENT_PROPAGATE;
            // By its place, as the margins inside aren't reactive
            const isOutside = !this.contentLayout.get_parent().get_transformed_extents()
                .contains_point(new Graphene.Point({x: event.get_coords()[0], y: event.get_coords()[1]}));
            if (isPress)
                isPressedOutside = isOutside;
            else if (isOutside && isPressedOutside)
                this.close();
            return isOutside && isPressedOutside ? Clutter.EVENT_STOP : Clutter.EVENT_PROPAGATE;
        });
        // What a row measures isn't known until it's going to be seen
        this.connect("notify::mapped", () => limitHeight(this._scroll, this._rows, VISIBLE_FILES));
        this.connect("closed", () => this._stop());
        this.connect("destroy", () => this._stop());
        this._draw(contents);
        this._timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, INTERVAL, () => {
            this._load();
            return GLib.SOURCE_CONTINUE;
        });
    }

    _stop() {
        this._stopped = true;
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }

    get files() {
        return this._contents.files;
    }

    /** Runs what changes the files, and shows how they are then. */
    async change(work) {
        await this._coverable.during(this._isRemote, async () => {
            try {
                await work();
            } catch (error) {
                failed(error);
            }
            // What was being read may be from before
            await this._loading;
            if (!this._stopped)
                await this._load();
        });
    }

    _load() {
        this._loading ??= this._readAgain().finally(() => {
            this._loading = null;
        });
        return this._loading;
    }

    async _readAgain() {
        try {
            const contents = await this._read();
            if (this._stopped)
                return;
            // It was removed, or went to the other list
            if (contents.files.length === 0)
                this.close();
            else
                this._draw(contents);
        } catch (error) {
            console.debug(`${NAME}: ${error.message}`);
        }
    }

    _draw(contents) {
        this._contents = contents;
        this._summary.text = summarize(contents.files, this._isLinks);
        this._cleanUp.update(contents.files);
        const files = new Map(contents.files.map(each => [each.uuid, each]));
        const known = new Set(this._order);
        this._order = [...this._order.filter(uuid => files.has(uuid)), ...[...files.keys()].filter(uuid => !known.has(uuid))];
        const layout = JSON.stringify([this._order.length, this._order.slice(0, this._shown)]);
        const show = () => {
            for (const [uuid, row] of this._rows)
                row.show(this._isLinks ? describeLink(files.get(uuid)) : describeFile(files.get(uuid), contents.paused));
        };
        if (layout === this._layout) {
            show();
            return;
        }
        this._layout = layout;
        resize(this._box, this._scroll, () => {
            this._build();
            show();
        });
    }

    _build() {
        this._list.destroy_all_children();
        this._rows.clear();
        for (const uuid of this._order.slice(0, this._shown)) {
            const row = new PackageItem(new StateIcon(), this._isLinks ? new Figures() : new FileProgress());
            this._rows.set(uuid, row);
            this._list.add_child(row);
        }
        const rest = this._order.length - this._shown;
        if (rest > 0) {
            this._list.add_child(new MoreItem(fill(tr("Show {} more"), Math.min(rest, MORE)), () => {
                this._shown += MORE;
                this._draw(this._contents);
            }));
        }
        for (const item of this._list.get_children())
            followFocus(this._scroll, item);
        limitHeight(this._scroll, this._rows, VISIBLE_FILES);
    }
});

/** Where the panels open from, in the top bar: an icon. */
const BarButton = GObject.registerClass(
class GjdownloaderBarButton extends PanelMenu.Button {
    _init(gicon, settings) {
        super._init(0.5, NAME);
        this._settings = settings;
        this.add_style_class_name("gjdownloader-indicator");
        this._speed = new St.Label({
            style_class: "gjdownloader-speed", y_align: Clutter.ActorAlign.CENTER, visible: false,
        });
        const box = new St.BoxLayout();
        box.add_child(this._speed);
        box.add_child(new St.Icon({
            gicon, style_class: "system-status-icon", x_expand: true, x_align: Clutter.ActorAlign.CENTER,
        }));
        this.add_child(box);
    }

    get visibleRows() {
        return this._settings.get_int("visible-rows");
    }

    /** At the left of the icon: none if it's null. */
    showSpeed(speed) {
        this._speed.visible = speed !== null;
        if (speed !== null)
            this._speed.text = pace(speed);
    }

    place(uuid) {
        Main.panel.addToStatusArea(uuid, this);
    }

    /** Its panel hasn't got its size from anything else. Returns how wide it is. */
    fit() {
        // Up to two thirds of the screen, unless more is wanted: the list scrolls. The panel has just set its own limit
        const part = this.visibleRows > VISIBLE ? .92 : 2 / 3;
        const {width, height} = Main.layoutManager.findMonitorForActor(this) ?? Main.layoutManager.primaryMonitor;
        const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
        this.menu.actor.style = `max-height: ${Math.floor(height * part / scaleFactor)}px;`;
        const wanted = WIDTH * scaleFactor * this._settings.get_int("panel-width") / 100;
        return this.menu.box.width = Math.round(Math.min(wanted, width - 24 * scaleFactor));
    }

    open() {
        this.menu.open();
    }

    close() {
        this.menu.close();
    }

    /** As wide as the bar is high: a circle, after the speed if it's shown. */
    vfunc_get_preferred_width(forHeight) {
        // That of the theme: asking for the actual one would ask for this width again
        const height = forHeight > 0 ? forHeight : Main.panel.get_theme_node().get_height();
        if (height <= 0)
            return super.vfunc_get_preferred_width(forHeight);
        const width = height + (this._speed.visible ? this._speed.get_preferred_width(-1)[1] : 0);
        return [width, width];
    }
});

/** The same in the quick settings, where the panels take the place of its menu. */
const QuickButton = GObject.registerClass(
class GjdownloaderQuickButton extends QuickSettings.QuickMenuToggle {
    _init(gicon) {
        // Without its arrow, which would leave no room for the name: all of it opens the menu
        super._init({title: NAME, gicon, menu_enabled: false});
        this.visibleRows = VISIBLE_QUICK;
        this.menu.box.add_style_class_name("gjdownloader-quick");
        this.connect("clicked", () => this.menu.open());
    }

    place() {
        // It has no icon of its own in the bar
        this._indicator = new QuickSettings.SystemIndicator();
        this._indicator.quickSettingsItems.push(this);
        Main.panel.statusArea.quickSettings.addExternalIndicator(this._indicator);
    }

    /** They set the size, which leaves no space for more texts. */
    fit() {
        return 0;
    }

    open() {
        Main.panel.statusArea.quickSettings.menu.open();
        this.menu.open();
    }

    close() {
        if (this.menu.isOpen)
            Main.panel.closeQuickSettings();
    }

    destroy() {
        this.menu.destroy();
        this._indicator?.destroy();
        super.destroy();
    }
});

/** The panels, in the menu of `button`, and what they need. They also tell the application what is copied. */
class Panels {
    constructor(path, button, isShown, showsSpeed) {
        this._button = button;
        this._showsSpeed = showsSpeed;
        this._isShown = isShown;
        this.menu = button.menu;
        appearance.add(this.menu.actor);
        this._jd = new JDownloader(() => this._changeDevice());
        this._picker = new ContainerPicker();
        this._shown = SHOWN;
        this._data = null; // not read yet
        this._isRemote = false; // JDownloader is in another computer
        this._changes = 0; // what is being read when there's one is old
        this._isOpen = false; // the application
        this._view = "downloads";

        this._list = new PopupMenu.PopupMenuSection();
        this._scroll = new St.ScrollView({
            style_class: "gjdownloader-list",
            hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC,
            child: this._list.box,
        });
        // The section is the scrolled view for the menu that contains it
        this._list.actor = this._scroll;
        this._scroll._delegate = this._list;

        const icon = name => Gio.icon_new_for_string(`${path}/icons/${name}-symbolic.svg`);
        this._listIcons = {downloads: new Gio.ThemedIcon({name: "folder-download-symbolic"}), links: icon("link")};
        this._switch = new SwitchButton(icon("switch"));
        this._switch.connect("clicked", () => this._showView(this._view === "links" ? "downloads" : "links"));
        const name = new St.BoxLayout({
            style_class: "gjdownloader-name-and-icon", x_expand: true, x_align: Clutter.ActorAlign.CENTER,
        });
        name.add_child(new St.Icon({gicon: icon("gjdownloader"), y_align: Clutter.ActorAlign.CENTER}));
        name.add_child(label("", {text: NAME}));
        const open = new St.Button({
            style_class: "button default gjdownloader-title-button", label: tr("Open"), accessible_name: tr("Open gJDownloader"),
            can_focus: true, x_expand: true, x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER,
        });
        open.connect("clicked", () => this._openApp());
        explain(open, () => open.label === open.accessible_name ? "" : open.accessible_name);
        open.grow = isGrown => {
            open.label = isGrown ? tr("Open gJDownloader") : tr("Open");
        };
        /** What cleans up each list. */
        this._cleanUps = {};
        const start = new St.BoxLayout({style_class: "gjdownloader-title-buttons", x_expand: true, x_align: Clutter.ActorAlign.START});
        start.add_child(this._switch);
        for (const view of ["downloads", "links"]) {
            this._cleanUps[view] = this._newCleanUp(view === "links");
            start.add_child(this._cleanUps[view].button);
        }
        // One over the other, for the name to be in the middle whatever the buttons measure
        const title = new St.Widget({layout_manager: new Clutter.BinLayout(), x_expand: true});
        for (const actor of [name, start, open])
            title.add_child(actor);
        this._title = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false, style_class: "gjdownloader-title"});
        this._title.add_child(title);
        this._header = new Header();

        this._pauseButton = new TextButton({}, () => this._do(this._jd.togglePause()));
        // JDownloader calls it a pause, but it goes on downloading, at the speed set for it
        this._pauseButton.set("media-playback-pause-symbolic", tr("Slow Mode"), tr("Slow Mode"));
        this._startButton = new TextButton({}, () => this._do(this._data?.running ? this._jd.stop() : this._jd.start()));
        const add = new GrowingButton("list-add-symbolic", tr("Add"), tr("Add Links"));
        add.connect("clicked", () => this._showForm(true));
        this._monitor = new TextButton({toggle_mode: true}, () => this._monitorClipboard(this._monitor.checked));
        this._monitor.set(icon("clipboard"), tr("Clipboard"), tr("Clipboard monitoring"));
        this._confirm = new GrowingButton("object-select-symbolic", tr("Confirmation"), tr("Auto confirm"), {toggle_mode: true});
        this._confirm.connect("clicked", () => this._do(this._jd.confirmLinks(this._confirm.checked)));
        /** Those of each list. */
        this._buttons = {
            downloads: buttonRow(true, this._pauseButton, this._startButton),
            links: buttonRow(false, add, this._monitor, this._confirm),
        };

        // It's what changes its size: the menu has a shadow, which would be cut
        this._content = new PopupMenu.PopupMenuSection();
        this._coverable = new Coverable(this._content.box);
        this._content.actor = this._coverable;
        this._coverable._delegate = this._content;
        this.menu.addMenuItem(this._content);
        for (const item of [this._title, this._header, this._list, ...Object.values(this._buttons)])
            this._content.addMenuItem(item);
        for (const cleanUp of Object.values(this._cleanUps))
            this._content.box.insert_child_above(cleanUp, this._scroll);
        this._form = new AddForm(path, what => this._addLinks(what), () => this._pickContainers(), () => this._showForm(false));
        this._content.addMenuItem(this._form);
        this._form.actor.hide();

        /** The buttons that get their names, and from which width. */
        const {backButton, priorityButton} = this._form;
        this._growing = [
            [add, 330], [backButton, 360], [this._confirm, 420], [priorityButton, 450], [this._switch, 480], [open, 540],
        ];
        /** Whether what is in each line fits in a width. */
        const line = (buttons, fits) => Object.assign(fits, {buttons});
        const inARow = (...buttons) => line(buttons, (width, scale) =>
            buttons.reduce((all, button) => all + naturalWidth(button) + 10 * scale, 0) <= width);
        this._lines = [
            inARow(add, this._monitor, this._confirm),
            inARow(backButton, priorityButton, this._form.sendButton),
            // The name is in the middle
            line([this._switch, open], (width, scale) => {
                const cleanUp = naturalWidth(this._cleanUps[this._view].button) + start.get_theme_node().get_length("spacing");
                const sides = [true, false].map(isToLinks => {
                    this._switch.lead(isToLinks);
                    return naturalWidth(this._switch) + cleanUp;
                });
                return 2 * (Math.max(...sides, naturalWidth(open)) + 10 * scale) + naturalWidth(name) <= width;
            }),
        ];

        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, APP, Gio.BusNameWatcherFlags.NONE,
            () => this._setOpen(true), () => this._setOpen(false));
        this._name = Gio.DBus.session.own_name(BUS_NAME, Gio.BusNameOwnerFlags.NONE, null, null);
        this._setOpen(false);
        this._selection = global.display.get_selection();
        this._copied = this._selection.connect("owner-changed", (_, type) => {
            // Not what is cut or copied while writing in the panel
            if (type === Meta.SelectionType.SELECTION_CLIPBOARD && this._isOpen && !this.menu.isOpen)
                this._sendCopied();
        });

        // It takes the focus when it opens
        this.menu.actor.connect("key-focus-in", () => {
            if (this._form.actor.visible)
                this._beginForm();
        });
        // Nothing is asked to JDownloader until the menu opens, but for the speed in the bar
        this.menu.connect("open-state-changed", (_, isOpen) => {
            this._stopTimer();
            if (!isOpen) {
                this._form.closePanels();
                this._cancelCleanUps();
                settle(this._content.actor, this._scroll);
                return;
            }
            this._fit();
            this._shown = SHOWN;
            this._scroll.vadjustment.value = 0;
            this._redraw(); // what it had, until the answer arrives
            this._loadFirst();
            this._timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, INTERVAL, () => {
                this._load();
                return GLib.SOURCE_CONTINUE;
            });
        });
    }

    /** To the size that is wanted now. */
    fit() {
        if (!this.menu.isOpen)
            return;
        this._fit();
        this._layout = null; // how many rows are seen
        this._redraw();
    }

    /** The wider it is, the more buttons have their names. */
    _fit() {
        const width = this._button.fit();
        const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
        for (const [button, from] of this._growing)
            button.grow(width >= from * scaleFactor);
        // In some languages they need more
        for (const fits of this._lines) {
            for (const [button] of [...this._growing].reverse()) {
                if (fits(width - 40 * scaleFactor, scaleFactor))
                    break;
                if (fits.buttons.includes(button))
                    button.grow(false);
            }
            if (fits.buttons.includes(this._switch) && !fits(width - 40 * scaleFactor, scaleFactor))
                this._switch.shrink();
        }
        this._switch.lead(this._view !== "links");
    }

    destroy() {
        this._destroyed = true;
        this._stopTimer();
        this._followSpeed(false);
        this._selection.disconnect(this._copied);
        Gio.bus_unwatch_name(this._watch);
        Gio.DBus.session.unown_name(this._name);
        this._contents?.destroy();
        this._jd.destroy();
        this._form.closePanels();
        this._cancelCleanUps();
        this._picker.destroy();
        this._button.destroy();
    }

    _stopTimer() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }

    /** Shows it in the bar from now on, if it's wanted, or stops doing it. */
    _followSpeed(isFollowed) {
        if (this._speedTimer)
            GLib.source_remove(this._speedTimer);
        this._speedTimer = 0;
        if (!this._showsSpeed)
            return;
        if (!isFollowed) {
            this._button.showSpeed(null);
            return;
        }
        this._readSpeed();
        this._speedTimer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, INTERVAL, () => {
            this._readSpeed();
            return GLib.SOURCE_CONTINUE;
        });
    }

    async _readSpeed() {
        if (this._readingSpeed)
            return;
        this._readingSpeed = true;
        let speed = null;
        try {
            speed = await this._jd.readSpeed();
        } catch (error) {
            console.debug(`${NAME}: ${error.message}`);
        }
        this._readingSpeed = false;
        // It may have been closed meanwhile
        if (this._speedTimer)
            this._button.showSpeed(speed);
    }

    _setOpen(isOpen) {
        this._isOpen = isOpen;
        this._followSpeed(isOpen);
        this._button.visible = isOpen && this._isShown;
        if (!isOpen) {
            this._button.close();
            this._contents?.close();
            this._data = null;
            this._view = "downloads";
            this._showForm(false);
        }
        if (this.menu.isOpen)
            this._draw();
    }

    /** What cleans up a list, whose questions take the place of the buttons. */
    _newCleanUp(isLinks) {
        const change = then => resize(this._content.actor, this._scroll, () => {
            then();
            this._showParts();
        });
        const cleanUp = new CleanUp(null, isLinks, change, (files, isTrashed) => this._do(this._jd.clean(files, isLinks, isTrashed)),
            "gjdownloader-title-button gjdownloader-switch gjdownloader-circle");
        cleanUp.add_style_class_name("gjdownloader-list-clean-up");
        cleanUp.connect("asked", async () => {
            if (cleanUp.visible)
                cleanUp.cancel();
            try {
                // What the panel has of them isn't enough to tell which are
                const read = () => this._jd.readFiles(null, isLinks);
                cleanUp.update((await this._coverable.during(this._isRemote, read)).files);
                if (!this._destroyed && this.menu.isOpen && cleanUp.button.mapped)
                    cleanUp.toggle();
            } catch (error) {
                failed(error);
            }
        });
        return cleanUp;
    }

    _cancelCleanUps() {
        for (const cleanUp of Object.values(this._cleanUps)) {
            cleanUp.closeMenu();
            if (cleanUp.visible)
                cleanUp.cancel();
        }
    }

    /** What is known is of another JDownloader. */
    _changeDevice() {
        this._changes++;
        this._contents?.close();
        this._cancelCleanUps();
        this._data = null;
        if (this.menu.isOpen)
            this._draw();
        this._loadFirst();
    }

    _showView(view) {
        this._cancelCleanUps();
        this._view = view;
        this._shown = SHOWN;
        this._scroll.vadjustment.value = 0;
        this._draw();
        fadeIn(this._header, this._scroll, this._buttons[view]);
    }

    _showForm(isShown) {
        const isChange = this._form.actor.visible !== isShown;
        resize(this._content.actor, this._scroll, () => {
            this._form.actor.visible = isShown;
            this._title.visible = !isShown;
            this._scroll.visible = !isShown;
            this._showParts();
        });
        if (isChange)
            fadeIn(this._content.actor);
        if (isShown)
            this._beginForm();
        else if (this.menu.isOpen)
            this.menu.actor.grab_key_focus();
    }

    /** Those that depend on what is known of JDownloader. */
    _showParts() {
        const isListed = this._data !== null && !this._form.actor.visible;
        this._header.visible = isListed;
        for (const [view, buttons] of Object.entries(this._buttons))
            buttons.visible = isListed && view === this._view && !this._cleanUps[view].visible;
        for (const [view, {button}] of Object.entries(this._cleanUps)) {
            button.visible = view === this._view;
            const isUsable = isListed && this._data[view].length > 0;
            button.set({opacity: isUsable ? 255 : 130, reactive: isUsable, can_focus: isUsable});
        }
    }

    /** What was copied has already been added if the clipboard is monitored. */
    _beginForm() {
        this._form.begin(!this._data?.monitored);
    }

    _monitorClipboard(active) {
        return this._change(() => this._setMonitored(active));
    }

    async _setMonitored(active) {
        try {
            await this._jd.monitorClipboard(active);
            // It would take a while to notice, and would miss what is copied now
            activate("monitor-clipboard", new GLib.Variant("b", active));
            if (active)
                this._sendCopied();
        } catch (error) {
            failed(error);
        }
    }

    /** The application adds the links, if it has to: in Wayland it only sees what is copied when it has the focus. */
    _sendCopied() {
        // What is copied is nobody's business otherwise
        whenMonitored(() => copiedLinks(text => {
            if (!this._destroyed && this._isOpen)
                activate("text-copied", new GLib.Variant("s", text));
        }));
    }

    async _addLinks(what) {
        let isAdded = false;
        await this._change(async () => {
            try {
                await this._jd.add(what);
                isAdded = true;
            } catch (error) {
                failed(error);
            }
        });
        if (isAdded && !this._destroyed)
            this._showForm(false);
        return isAdded;
    }

    _pickContainers() {
        // The dialog couldn't be used with the menu open
        this._button.close();
        this._picker.open(async addresses => {
            // To the links if they're added, and back to the form if not
            if (addresses.length > 0 && await this._addLinks({links: addresses.join("\n"), name: this._form.name, priority: this._form.priority}))
                this._form.clearOptions();
            if (!this._destroyed && this._isOpen)
                this._button.open();
        });
    }

    _openApp() {
        this._button.close();
        activate("show");
    }

    /** From another computer it takes a while. */
    async _loadFirst() {
        if (!this._data) {
            const isRemote = await this._jd.isRemote();
            if (this._destroyed)
                return;
            this._isRemote = isRemote === true;
        }
        await this._coverable.during(this._isRemote && !this._data, () => this._load(), () => this._redraw());
        if (!this._destroyed && this.menu.isOpen && !this._data)
            this._draw();
    }

    /** Only once at a time. */
    _load() {
        if (!this._isOpen)
            return Promise.resolve();
        this._loading ??= this._read().finally(() => {
            this._loading = null;
        });
        return this._loading;
    }

    async _read() {
        let data = null, changes;
        do {
            changes = this._changes;
            data = null;
            try {
                data = await this._jd.read();
            } catch (error) {
                // It takes a while to start
                console.debug(`${NAME}: ${error.message}`);
            }
            if (this._destroyed)
                return;
        } while (changes !== this._changes && this._isOpen);
        this._data = this._isOpen ? data : null;
        this._isRemote = data?.isRemote ?? this._isRemote;
        this._draw();
    }

    /** Asks JDownloader for something, and shows how the downloads are then. */
    _do(request) {
        return this._change(async () => {
            try {
                await request;
            } catch (error) {
                failed(error);
            }
        });
    }

    /** Runs what changes something, and shows how all is then. In another computer it takes long: meanwhile nothing can be done. */
    async _change(work) {
        await this._coverable.during(this._isRemote, async () => {
            await work();
            this._changes++;
            if (!this._destroyed)
                await this._load();
        });
    }

    _draw() {
        resize(this._content.actor, this._scroll, () => this._redraw());
    }

    _redraw() {
        const data = this._data;
        const isLinks = this._view === "links";
        const packages = isLinks ? data?.links ?? []
            // What is left goes first
            : [false, true].flatMap(finished => (data?.downloads ?? []).filter(each => each.finished === finished));
        // The rows are only made again if they aren't the same, not to lose the one in use
        const layout = JSON.stringify([
            this._isOpen, !data, this._isRemote, !data && this._coverable.isCovered, this._view, packages.length,
            packages.slice(0, this._shown).map(each => [each.uuid, Boolean(each.saveTo)]),
        ]);
        if (layout !== this._layout) {
            this._layout = layout;
            this._build(packages);
        }
        this._showParts();
        if (!data)
            return;
        for (const each of packages)
            this._rows.get(each.uuid)?.show(isLinks ? describeCollected(each) : describeDownload(each, data.paused));
        this._showStatus(data);
    }

    _build(packages) {
        // The menu remembers the active row, and would use it once destroyed
        for (const item of this._list._getMenuItems())
            item.active = false;
        this._list.removeAll();
        this._rows = new Map();
        this._scroll.style = null;
        if (!this._data) {
            // The wheel tells it's loading
            this._note(!this._isRemote ? tr("Starting JDownloader…")
                : this._coverable.isCovered ? "" : tr("JDownloader is not responding"));
            return;
        }
        const isLinks = this._view === "links";
        if (packages.length === 0)
            this._note(isLinks ? tr("No Links") : tr("No Downloads"));
        for (const each of packages.slice(0, this._shown)) {
            const {uuid} = each;
            const row = isLinks ? this._linksRow(uuid) : this._downloadRow(uuid, each.saveTo);
            this._rows.set(uuid, row);
            this._list.addMenuItem(row);
        }
        const rest = packages.length - this._shown;
        if (rest > 0) {
            this._list.addMenuItem(new MoreItem(fill(tr("Show {} more"), Math.min(rest, MORE)), () => {
                this._shown += MORE;
                this._draw();
            }));
        }
        for (const item of this._list.box.get_children())
            followFocus(this._scroll, item);
        limitHeight(this._scroll, this._rows, this._button.visibleRows);
    }

    _downloadRow(uuid, path) {
        const explore = () => this._explore(this._data?.downloads.find(each => each.uuid === uuid)?.saveTo);
        const state = this._isRemote || !path ? new StateIcon() : new StateButton("folder-symbolic", tr("Browse in Files"), explore);
        return new PackageItem(state, new Progress(), () => this._showContents(uuid));
    }

    _linksRow(uuid) {
        const download = () => {
            const links = this._data?.links.find(each => each.uuid === uuid)?.links ?? [];
            if (links.length > 0)
                this._do(this._jd.download(links));
        };
        return new PackageItem(
            new StateButton("folder-download-symbolic", tr("Add to Downloads and Start"), download), new Figures(),
            () => this._showContents(uuid));
    }

    _note(text) {
        const item = new PopupMenu.PopupMenuItem(text, {reactive: false, can_focus: false, style_class: "gjdownloader-note"});
        item.label.x_expand = true;
        item.label.clutter_text.set({line_wrap: true, ellipsize: Pango.EllipsizeMode.NONE});
        this._list.addMenuItem(item);
    }

    _showStatus({running, paused, monitored, confirmed, downloads, links}) {
        const isLinks = this._view === "links";
        const speed = sum(downloads, "speed");
        this._header.label.text = isLinks ? tr("Links") : tr("Download");
        this._header.status.text = isLinks ? (links.length > 0 ? fill(tr("{}/{} online"), sum(links, "online"), sum(links, "count")) : "")
            : running && speed > 0 ? pace(speed) : "";
        this._switch.lead(!isLinks);
        if (running)
            this._startButton.set("media-playback-stop-symbolic", tr("Stop"), tr("Stop downloads"));
        else
            this._startButton.set("media-playback-start-symbolic", tr("Start"), tr("Start downloads"));
        this._pauseButton.setUsable(running);
        this._pauseButton[paused ? "add_style_pseudo_class" : "remove_style_pseudo_class"]("checked");
        this._monitor.checked = monitored;
        this._confirm.checked = confirmed;
    }

    /** The files of a package, in the middle of the screen. */
    async _showContents(uuid) {
        const isLinks = this._view === "links";
        const {name, saveTo} = this._data?.[this._view].find(each => each.uuid === uuid) ?? {};
        const read = () => this._jd.readFiles(uuid, isLinks);
        const action = isLinks ? {
            icon: "folder-download-symbolic", name: tr("Add to Downloads and Start"),
            run: async dialog => {
                const links = dialog.files.filter(each => each.enabled).map(each => each.uuid);
                // It closes once there are none left
                if (links.length > 0)
                    await dialog.change(() => this._jd.download(links));
            },
        } : this._isRemote || !saveTo ? null : {
            icon: "folder-symbolic", name: tr("Browse in Files"),
            run: dialog => {
                dialog.close();
                this._explore(saveTo);
            },
        };
        // It takes longer from another computer, and nothing would tell that it's coming
        if (!this._isRemote)
            this._button.close();
        try {
            // Not empty at first, or it would change its size
            const contents = await this._coverable.during(this._isRemote, read);
            this._button.close();
            if (this._destroyed || !this._isOpen || contents.files.length === 0)
                return;
            this._contents?.close();
            const dialog = new ContentsDialog(name, this._listIcons[isLinks ? "links" : "downloads"], isLinks, contents, read,
                (files, isTrashed) => this._jd.clean(files, isLinks, isTrashed), action, this._isRemote);
            this._contents = dialog;
            dialog.connect("destroy", () => {
                if (this._contents === dialog)
                    this._contents = null;
            });
            dialog.open();
        } catch (error) {
            failed(error);
        }
    }

    /** The folder of a package or, if it isn't there yet, the one that it will be in. */
    _explore(path) {
        if (this._isRemote || !path)
            return;
        this._button.close();
        let folder = Gio.File.new_for_path(path);
        while (!folder.query_exists(null) && folder.get_parent())
            folder = folder.get_parent();
        try {
            // Whatever opens folders, not what is chosen for this path
            Gio.AppInfo.launch_default_for_uri(folder.get_uri(), global.create_app_launch_context(0, -1));
        } catch (error) {
            failed(error);
        }
    }
}

export default class GjdownloaderExtension extends Extension {
    enable() {
        const settings = this.getSettings();
        appearance = new Appearance(settings);
        tooltip = new Tooltip();
        this._settings = settings;
        this._placed = ["place", "show-speed", "color-icon"].map(key => settings.connect(`changed::${key}`, () => this._place()));
        for (const key of ["panel-width", "visible-rows"])
            this._placed.push(settings.connect(`changed::${key}`, () => this._panels.fit()));
        this._place();
    }

    /** Puts the panels where they're wanted. */
    _place() {
        this._panels?.destroy();
        const place = this._settings.get_string("place");
        const color = place === "top-bar" && this._settings.get_boolean("color-icon");
        const file = color ? "gjdownloader.svg" : "gjdownloader-symbolic.svg";
        const icon = Gio.icon_new_for_string(`${this.path}/icons/${file}`);
        const button = place === "quick-settings" ? new QuickButton(icon) : new BarButton(icon, this._settings);
        const showsSpeed = place === "top-bar" && this._settings.get_boolean("show-speed");
        this._panels = new Panels(this.path, button, place !== "hidden", showsSpeed);
        button.place(this.uuid);
    }

    disable() {
        this._placed?.forEach(id => this._settings.disconnect(id));
        this._placed = null;
        this._settings = null;
        this._panels?.destroy();
        this._panels = null;
        tooltip?.destroy();
        tooltip = null;
        appearance?.destroy();
        appearance = null;
    }
}
