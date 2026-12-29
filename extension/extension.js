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
import {ensureActorVisibleInScrollView} from "resource:///org/gnome/shell/misc/animationUtils.js";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import * as ModalDialog from "resource:///org/gnome/shell/ui/modalDialog.js";
import * as PanelMenu from "resource:///org/gnome/shell/ui/panelMenu.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";

import {JDownloader} from "./jd.js";

const NAME = "gJDownloader";
const APP = "io.github.jsunyermias.gjdownloader";
const APP_PATH = `/${APP.replaceAll(".", "/")}`;
// The application looks for it: it only starts hidden if it can be shown from somewhere
const INDICATOR = `${APP}.Indicator`;
const INTERVAL = 2;
/** Of the menu, from border to border. The names take what the rest leaves. */
const WIDTH = 290;
// Packages that fit without scrolling, those there are at first and how many more each time
const VISIBLE = 8;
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

/** Starts the application, installed with its launcher or not. */
function launch() {
    const app = Shell.AppSystem.get_default().lookup_app(`${APP}.desktop`);
    if (app) {
        app.activate();
        return;
    }
    const program = GLib.find_program_in_path("gjdownloader");
    if (!program) {
        Main.notifyError(NAME, tr("gJDownloader isn't installed"));
        return;
    }
    try {
        Gio.Subprocess.new([program], Gio.SubprocessFlags.NONE);
    } catch (error) {
        failed(error);
    }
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

/** How far something is, with its figures inside: others when it's pointed at or touched. */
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
        this._percent.visible = !others;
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
        // Not scaled, to keep its corners: so it's never narrower than high
        const all = content.x2 - content.x1;
        const width = Math.max(Math.round(all * this._fraction), Math.min(content.y2 - content.y1, all));
        const bar = content.copy();
        if (this.get_text_direction() === Clutter.TextDirection.RTL)
            bar.x1 = bar.x2 - width;
        else
            bar.x2 = bar.x1 + width;
        this._bar.allocate(bar);
    }
});

/** The state of a package, which turns into a button with another icon when it's pointed at. */
const StateButton = GObject.registerClass(
class GjdownloaderStateButton extends St.Button {
    _init(icon, name, action) {
        super._init({
            style_class: "gjdownloader-state",
            child: new St.Icon(),
            accessible_name: name,
            can_focus: true,
            y_align: Clutter.ActorAlign.CENTER,
        });
        this._action = icon;
        this.connect("clicked", action);
        for (const property of ["hover", "pressed"])
            this.connect(`notify::${property}`, () => this._update());
        this.connect("key-focus-in", () => this._update());
        this.connect("key-focus-out", () => this._update());
    }

    show(icon, state) {
        this._state = [icon, state];
        this._update();
    }

    _update() {
        const isButton = this.hover || this.pressed || this.has_key_focus();
        const [icon, state] = isButton ? [this._action, ""] : this._state;
        this.child.icon_name = icon;
        this.style_class = `gjdownloader-state ${state}`;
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
        figures: [problem, total > 0 ? size(total) : "", host].filter(Boolean).join(" · "),
    };
}

function sum(all, what) {
    return all.reduce((total, each) => total + each[what], 0);
}

/** The rest of the `rows` is reached by scrolling. */
function limitHeight(scroll, rows) {
    const [row] = rows.values();
    const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
    scroll.style = row && rows.size > VISIBLE
        ? `max-height: ${Math.ceil(row.get_preferred_height(-1)[1] * VISIBLE / scaleFactor)}px;` : null;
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
            rows.add_child(this._name);
        }
        this._details = details;
        rows.add_child(details);
        this.add_child(stateActor);
        this.add_child(rows);
        this.label_actor = this._name;
    }

    /** `state` is the style of its colors. */
    show({name, icon, state, dimmed, ...details}) {
        this._name.text = name;
        // With the opacity, it goes with the light and the dark style
        this._name.opacity = dimmed ? 150 : 255;
        this._state.show(icon, state);
        this._details.show({state, dimmed, ...details});
    }
});

/** What takes the place of the lists to add links. What was written stays if the menu closes. */
class AddForm extends PopupMenu.PopupMenuSection {
    /** `add` receives the links and the name, and tells if they were added. `pick` asks for files to add. */
    constructor(icon, add, pick, leave) {
        super();
        const addRow = (...actors) => {
            const row = new PopupMenu.PopupBaseMenuItem({
                reactive: false, can_focus: false, style_class: "gjdownloader-form-row",
            });
            for (const actor of actors)
                row.add_child(actor);
            this.addMenuItem(row);
        };
        const back = new St.Button({
            style_class: "button gjdownloader-round", child: new St.Icon({icon_name: "go-previous-symbolic"}),
            accessible_name: tr("Cancel"), can_focus: true,
        });
        back.connect("clicked", () => {
            this._clear();
            leave();
        });
        const containers = new TextButton({style_class: "button gjdownloader-containers", x_expand: false}, pick);
        containers.set(icon, "DLC", `DLC, ${tr("Add from File…")}`);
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

        this._button = new St.Button({
            style_class: "button default gjdownloader-send", can_focus: true, x_expand: true,
        });
        this._button.connect("clicked", () => this._send());
        addRow(back, this._button);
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

    /** Once it's been used for some files. The links that were written stay. */
    clearName() {
        if (!this._destroyed)
            this._name.text = "";
    }

    destroy() {
        this._destroyed = true;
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
        this._links.text = this._name.text = "";
    }

    async _send() {
        if (!this._button.reactive)
            return;
        this._sending = true;
        this._update();
        const added = await this._run({links: this._links.text, name: this.name});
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

/** The files of a package and how they go, while it's open. */
const ContentsDialog = GObject.registerClass(
class GjdownloaderContentsDialog extends ModalDialog.ModalDialog {
    /** `contents` is what `read` gave: both have the files and whether the downloads are paused. */
    _init(name, icon, isLinks, contents, read) {
        super._init({styleClass: "gjdownloader-contents", destroyOnClose: true});
        this.buttonLayout.hide();
        this._isLinks = isLinks;
        this._read = read;
        this._shown = SHOWN;
        this._rows = new Map();
        // What is left goes first, but nothing changes its place while it's seen
        this._order = [false, true].flatMap(finished => contents.files.filter(each => each.finished === finished))
            .map(each => each.uuid);

        const title = label("gjdownloader-contents-name", {text: name, x_expand: true, x_align: Clutter.ActorAlign.CENTER});
        title.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        // It tells which list it's in
        const listIcon = new St.Bin({
            style_class: "gjdownloader-contents-icon", child: new St.Icon({gicon: icon}), x_expand: true,
            x_align: Clutter.ActorAlign.START, y_align: Clutter.ActorAlign.CENTER,
        });
        const close = new St.Button({
            style_class: "button gjdownloader-close", child: new St.Icon({icon_name: "window-close-symbolic"}),
            accessible_name: tr("Close"), can_focus: true, x_expand: true, x_align: Clutter.ActorAlign.END,
            y_align: Clutter.ActorAlign.CENTER,
        });
        close.connect("clicked", () => this.close());
        const top = new St.Widget({
            style_class: "gjdownloader-contents-top", layout_manager: new Clutter.BinLayout(), x_expand: true,
        });
        top.add_child(listIcon);
        top.add_child(title);
        top.add_child(close);
        this._list = new St.BoxLayout({orientation: Clutter.Orientation.VERTICAL, x_expand: true});
        this._scroll = new St.ScrollView({
            style_class: "gjdownloader-list", hscrollbar_policy: St.PolicyType.NEVER,
            vscrollbar_policy: St.PolicyType.AUTOMATIC, child: this._list,
        });
        const box = new St.BoxLayout({
            style_class: "gjdownloader-contents-box", orientation: Clutter.Orientation.VERTICAL, x_expand: true,
        });
        box.add_child(top);
        box.add_child(this._scroll);
        this.contentLayout.add_child(box);
        this.dialogLayout.accessible_name = `${name}, ${isLinks ? tr("Links") : tr("Download")}`;

        this.connect("key-press-event", (_, event) => {
            if (event.get_key_symbol() !== Clutter.KEY_Escape)
                return Clutter.EVENT_PROPAGATE;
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
        this.connect("notify::mapped", () => limitHeight(this._scroll, this._rows));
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

    async _load() {
        if (this._loading)
            return;
        this._loading = true;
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
        } finally {
            this._loading = false;
        }
    }

    _draw(contents) {
        this._contents = contents;
        const files = new Map(contents.files.map(each => [each.uuid, each]));
        const known = new Set(this._order);
        this._order = [...this._order.filter(uuid => files.has(uuid)), ...[...files.keys()].filter(uuid => !known.has(uuid))];
        const layout = JSON.stringify([this._order.length, this._order.slice(0, this._shown)]);
        if (layout !== this._layout) {
            this._layout = layout;
            this._build();
        }
        for (const [uuid, row] of this._rows)
            row.show(this._isLinks ? describeLink(files.get(uuid)) : describeDownload(files.get(uuid), contents.paused));
    }

    _build() {
        this._list.destroy_all_children();
        this._rows.clear();
        for (const uuid of this._order.slice(0, this._shown)) {
            const row = new PackageItem(new StateIcon(), this._isLinks ? new Figures() : new Progress());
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
        limitHeight(this._scroll, this._rows);
    }
});

const Indicator = GObject.registerClass(
class GjdownloaderIndicator extends PanelMenu.Button {
    _init(path) {
        super._init(0.5, NAME);
        this.add_style_class_name("gjdownloader-indicator");
        this._icon = new St.Icon({
            gicon: Gio.icon_new_for_string(`${path}/icons/gjdownloader-symbolic.svg`),
            style_class: "system-status-icon",
        });
        this.add_child(this._icon);
        this._jd = new JDownloader();
        this._picker = new ContainerPicker();
        this._shown = SHOWN;
        this._data = null; // not read yet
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
        // As wide as the button to open, in any language: it has the same text, which isn't seen
        const switchContent = new St.Widget({layout_manager: new Clutter.BinLayout()});
        switchContent.add_child(label("", {text: tr("Open"), opacity: 0}));
        switchContent.add_child(new St.Icon({
            gicon: icon("switch"), x_expand: true, x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER,
        }));
        this._listIcons = {downloads: new Gio.ThemedIcon({name: "folder-download-symbolic"}), links: icon("link")};
        this._switch = new St.Button({
            style_class: "button gjdownloader-title-button gjdownloader-switch", child: switchContent, can_focus: true,
            x_expand: true, x_align: Clutter.ActorAlign.START, y_align: Clutter.ActorAlign.CENTER,
        });
        this._switch.connect("clicked", () => this._showView(this._view === "links" ? "downloads" : "links"));
        const name = new St.BoxLayout({
            style_class: "gjdownloader-name-and-icon", x_expand: true, x_align: Clutter.ActorAlign.CENTER,
        });
        name.add_child(new St.Icon({gicon: this._icon.gicon, y_align: Clutter.ActorAlign.CENTER}));
        name.add_child(label("", {text: NAME}));
        const open = new St.Button({
            style_class: "button default gjdownloader-title-button", label: tr("Open"), accessible_name: tr("Open gJDownloader"),
            can_focus: true, x_expand: true, x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER,
        });
        open.connect("clicked", () => this._openApp());
        // One over the other, for the name to be in the middle whatever the buttons measure
        const title = new St.Widget({layout_manager: new Clutter.BinLayout(), x_expand: true});
        for (const actor of [name, this._switch, open])
            title.add_child(actor);
        this._title = new PopupMenu.PopupBaseMenuItem({reactive: false, can_focus: false, style_class: "gjdownloader-title"});
        this._title.add_child(title);
        this._header = new Header();

        this._pauseButton = new TextButton({}, () => this._do(this._jd.togglePause()));
        // JDownloader calls it a pause, but it goes on downloading, at the speed set for it
        this._pauseButton.set("media-playback-pause-symbolic", tr("Slow Mode"), tr("Slow Mode"));
        this._startButton = new TextButton({}, () => this._do(this._data?.running ? this._jd.stop() : this._jd.start()));
        const add = new St.Button({
            style_class: "button gjdownloader-round", child: new St.Icon({icon_name: "list-add-symbolic"}),
            accessible_name: tr("Add Links"), can_focus: true,
        });
        add.connect("clicked", () => this._showForm(true));
        this._monitor = new TextButton({toggle_mode: true}, () => this._monitorClipboard(this._monitor.checked));
        this._monitor.set(icon("clipboard"), tr("Clipboard"), tr("Clipboard monitoring"));
        /** Those of each list. */
        this._buttons = {
            downloads: buttonRow(true, this._pauseButton, this._startButton),
            links: buttonRow(false, add, this._monitor),
        };

        for (const item of [this._title, this._header, this._list, ...Object.values(this._buttons)])
            this.menu.addMenuItem(item);
        this._form = new AddForm(this._icon.gicon, what => this._addLinks(what), () => this._pickContainers(), () => this._showForm(false));
        this.menu.addMenuItem(this._form);
        this._form.actor.hide();

        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, APP, Gio.BusNameWatcherFlags.NONE,
            () => this._setOpen(true), () => this._setOpen(false));
        this._name = Gio.DBus.session.own_name(INDICATOR, Gio.BusNameOwnerFlags.NONE, null, null);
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
        // Nothing is asked to JDownloader until the menu opens
        this.menu.connect("open-state-changed", (_, isOpen) => {
            this._stopTimer();
            if (!isOpen)
                return;
            // Up to two thirds of the screen: the list scrolls. The panel has just set its own limit
            const {height} = Main.layoutManager.findMonitorForActor(this) ?? Main.layoutManager.primaryMonitor;
            const {scaleFactor} = St.ThemeContext.get_for_stage(global.stage);
            this.menu.actor.style = `max-height: ${Math.floor(height * 2 / 3 / scaleFactor)}px;`;
            this.menu.box.width = WIDTH * scaleFactor;
            this._shown = SHOWN;
            this._scroll.vadjustment.value = 0;
            this._draw(); // what it had, until the answer arrives
            this._load();
            this._timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, INTERVAL, () => {
                this._load();
                return GLib.SOURCE_CONTINUE;
            });
        });
    }

    /** As wide as the bar is high: a circle. */
    vfunc_get_preferred_width(forHeight) {
        // That of the theme: asking for the actual one would ask for this width again
        const height = forHeight > 0 ? forHeight : Main.panel.get_theme_node().get_height();
        return height > 0 ? [height, height] : super.vfunc_get_preferred_width(forHeight);
    }

    destroy() {
        this._destroyed = true;
        this._stopTimer();
        this._selection.disconnect(this._copied);
        Gio.bus_unwatch_name(this._watch);
        Gio.DBus.session.unown_name(this._name);
        this._contents?.destroy();
        this._jd.destroy();
        this._picker.destroy();
        super.destroy();
    }

    _stopTimer() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }

    _setOpen(isOpen) {
        this._isOpen = isOpen;
        this._icon.opacity = isOpen ? 255 : 130;
        this._switch.visible = isOpen;
        if (!isOpen) {
            this._contents?.close();
            this._data = null;
            this._view = "downloads";
            this._showForm(false);
        }
        if (this.menu.isOpen)
            this._draw();
    }

    _showView(view) {
        this._view = view;
        this._shown = SHOWN;
        this._scroll.vadjustment.value = 0;
        this._draw();
    }

    _showForm(isShown) {
        this._form.actor.visible = isShown;
        this._title.visible = !isShown;
        this._scroll.visible = !isShown;
        this._showParts();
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
            buttons.visible = isListed && view === this._view;
    }

    /** What was copied has already been added if the clipboard is monitored. */
    _beginForm() {
        this._form.begin(!this._data?.monitored);
    }

    async _monitorClipboard(active) {
        try {
            await this._jd.monitorClipboard(active);
            // It would take a while to notice, and would miss what is copied now
            activate("monitor-clipboard", new GLib.Variant("b", active));
            if (active)
                this._sendCopied();
        } catch (error) {
            failed(error);
        }
        if (!this._destroyed)
            this._load();
    }

    /** The application adds the links, if it has to: in Wayland it only sees what is copied when it has the focus. */
    _sendCopied() {
        copiedLinks(text => {
            if (!this._destroyed && this._isOpen)
                activate("text-copied", new GLib.Variant("s", text));
        });
    }

    async _addLinks(what) {
        try {
            await this._jd.add(what);
        } catch (error) {
            failed(error);
            return false;
        }
        if (!this._destroyed) {
            this._showForm(false);
            this._load();
        }
        return true;
    }

    _pickContainers() {
        // The dialog couldn't be used with the menu open
        this.menu.close();
        this._picker.open(async addresses => {
            // To the links if they're added, and back to the form if not
            if (addresses.length > 0 && await this._addLinks({links: addresses.join("\n"), name: this._form.name}))
                this._form.clearName();
            if (!this._destroyed && this._isOpen)
                this.menu.open();
        });
    }

    _openApp() {
        this.menu.close();
        if (this._isOpen)
            activate("show");
        else
            launch();
    }

    async _load() {
        if (!this._isOpen || this._loading)
            return;
        this._loading = true;
        let data = null;
        try {
            data = await this._jd.read();
        } catch (error) {
            // It takes a while to start
            console.debug(`${NAME}: ${error.message}`);
        }
        this._loading = false;
        if (this._destroyed)
            return;
        this._data = this._isOpen ? data : null;
        this._draw();
    }

    /** Asks JDownloader for something, and shows how the downloads are then. */
    async _do(request) {
        try {
            await request;
        } catch (error) {
            failed(error);
        }
        if (!this._destroyed)
            this._load();
    }

    _draw() {
        const data = this._data;
        const isLinks = this._view === "links";
        const packages = isLinks ? data?.links ?? []
            // What is left goes first
            : [false, true].flatMap(finished => (data?.downloads ?? []).filter(each => each.finished === finished));
        // The rows are only made again if they aren't the same, not to lose the one in use
        const layout = JSON.stringify([
            this._isOpen, !data, this._view, packages.length, packages.slice(0, this._shown).map(each => each.uuid),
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
        if (!this._isOpen) {
            this._note(tr("gJDownloader isn't open"));
            return;
        }
        if (!this._data) {
            this._note(tr("Starting JDownloader…"));
            return;
        }
        const isLinks = this._view === "links";
        if (packages.length === 0)
            this._note(isLinks ? tr("No Links") : tr("No Downloads"));
        for (const {uuid} of packages.slice(0, this._shown)) {
            const row = isLinks ? this._linksRow(uuid) : this._downloadRow(uuid);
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
        limitHeight(this._scroll, this._rows);
    }

    _downloadRow(uuid) {
        const explore = () => this._explore(this._data?.downloads.find(each => each.uuid === uuid)?.saveTo);
        return new PackageItem(new StateButton("folder-symbolic", tr("Browse in Files"), explore), new Progress(), () => this._showContents(uuid));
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

    _showStatus({running, paused, monitored, downloads, links}) {
        const isLinks = this._view === "links";
        const speed = sum(downloads, "speed");
        this._header.label.text = isLinks ? tr("Links") : tr("Download");
        this._header.status.text = isLinks ? (links.length > 0 ? fill(tr("{}/{} online"), sum(links, "online"), sum(links, "count")) : "")
            : running && speed > 0 ? pace(speed) : "";
        this._switch.accessible_name = isLinks ? tr("Download") : tr("Links");
        if (running)
            this._startButton.set("media-playback-stop-symbolic", tr("Stop"), tr("Stop downloads"));
        else
            this._startButton.set("media-playback-start-symbolic", tr("Start"), tr("Start downloads"));
        this._pauseButton.setUsable(running);
        this._pauseButton[paused ? "add_style_pseudo_class" : "remove_style_pseudo_class"]("checked");
        this._monitor.checked = monitored;
    }

    /** The files of a package, in the middle of the screen. */
    async _showContents(uuid) {
        const isLinks = this._view === "links";
        const name = this._data?.[this._view].find(each => each.uuid === uuid)?.name;
        const read = () => this._jd.readPackage(uuid, isLinks);
        this.menu.close();
        try {
            // Not empty at first, or it would change its size
            const contents = await read();
            if (this._destroyed || !this._isOpen || contents.files.length === 0)
                return;
            this._contents?.close();
            const dialog = new ContentsDialog(name, this._listIcons[isLinks ? "links" : "downloads"], isLinks, contents, read);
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
        this.menu.close();
        let folder = Gio.File.new_for_path(path || GLib.get_home_dir());
        while (!folder.query_exists(null) && folder.get_parent())
            folder = folder.get_parent();
        try {
            // Whatever opens folders, not what is chosen for this path
            Gio.AppInfo.launch_default_for_uri(folder.get_uri(), global.create_app_launch_context(0, -1));
        } catch (error) {
            failed(error);
        }
    }
});

export default class GjdownloaderExtension extends Extension {
    enable() {
        this._indicator = new Indicator(this.path);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
    }

    disable() {
        this._indicator?.destroy();
        this._indicator = null;
    }
}
