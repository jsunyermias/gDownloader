// SPDX-License-Identifier: GPL-3.0-or-later
// What JDownloader tells of its lists, and what it's asked to do with them.

import Gio from "gi://Gio";
import GLib from "gi://GLib";
const APP = "io.github.jsunyermias.gjdownloader";
const PATH = "/io/github/jsunyermias/gjdownloader/Shell";

const PACKAGES = {
    startAt: 0, maxResults: -1, packageUUIDs: [], enabled: true, bytesTotal: true, bytesLoaded: true, eta: true, saveTo: true,
    finished: true, running: true, speed: true,
};
const LINKS = {
    startAt: 0, maxResults: -1, packageUUIDs: [], linkUUIDs: [], jobUUIDs: [], enabled: true,
};
const FILES = {
    advancedStatus: true, status: true, bytesTotal: true, bytesLoaded: true, eta: true, finished: true, running: true, speed: true,
};
/** Whether what is collected goes to the downloads by itself. */
const AUTO_CONFIRM = "org.jdownloader.gui.views.linkgrabber.addlinksdialog.LinkgrabberSettings&null&LinkgrabberAutoConfirmEnabled";
const COLLECTED = {startAt: 0, maxResults: -1, packageUUIDs: [], bytesTotal: true};

export class JDownloader {
    /** `onDeviceChanged` is called when the application controls another JDownloader. */
    constructor(onDeviceChanged) {
        this._cancellable = new Gio.Cancellable();
        this._changed = Gio.DBus.session.signal_subscribe(APP, `${APP}.Shell`, "DeviceChanged", PATH, null,
            Gio.DBusSignalFlags.NONE, onDeviceChanged);
    }

    destroy() {
        Gio.DBus.session.signal_unsubscribe(this._changed);
        this._cancellable.cancel();
    }

    _get(method, query) {
        return this._request(method, Object.values(query));
    }

    _ask(method, text) {
        return this._request(method, text.split("&"));
    }

    _request(method, args) {
        return new Promise((resolve, reject) => {
            Gio.DBus.session.call(APP, PATH,
                APP + ".Shell", "Call", new GLib.Variant("(sas)", [method, args]),
                new GLib.VariantType("(s)"), Gio.DBusCallFlags.NO_AUTO_START, 16000,
                this._cancellable, (bus, result) => {
                    try {
                        resolve(JSON.parse(bus.call_finish(result).deepUnpack()[0]));
                    } catch (error) {
                        reject(error);
                    }
                });
        });
    }

    _call(method, ...values) {
        return this._get(method, Object.fromEntries(values.map((value, n) => [`p${n}`, JSON.stringify(value)])));
    }

    _query(method, what) {
        return this._get(method, {queryParams: JSON.stringify(what)});
    }

    async read() {
        const [status, downloads, downloadLinks, collected, collectedLinks, confirmed, isRemote] = await Promise.all([
            this._call("toolbar/getStatus"),
            this._query("downloadsV2/queryPackages", PACKAGES),
            this._query("downloadsV2/queryLinks", {...LINKS, advancedStatus: true}),
            this._query("linkgrabberv2/queryPackages", COLLECTED),
            this._query("linkgrabberv2/queryLinks", {...LINKS, availability: true}),
            this._ask("config/get", AUTO_CONFIRM),
            this.isRemote(),
        ]);
        const describeAll = (packages, links, describe) => {
            const linksOf = Map.groupBy(links ?? [], link => link.packageUUID);
            return (packages ?? []).map(each => describe(each, linksOf.get(each.uuid) ?? []));
        };
        return {
            running: status?.running ?? false,
            paused: status?.pause ?? false,
            monitored: status?.clipboard ?? false,
            confirmed: confirmed === true,
            // Its files aren't in this computer
            isRemote: isRemote === true,
            downloads: describeAll(downloads, downloadLinks, describeDownload),
            links: describeAll(collected, collectedLinks, describeCollected),
        };
    }

    /** Whether JDownloader is in another computer. An application from before doesn't tell. */
    isRemote() {
        return this._call("gjdownloader/isRemote").catch(() => false);
    }

    /** In bytes per second, or null if it isn't downloading. */
    async readSpeed() {
        const status = await this._call("toolbar/getStatus");
        return status?.running ? status.speed ?? 0 : null;
    }

    /** The files of a package, or of all of them if it's null, collected or among the downloads. */
    async readFiles(uuid, isCollected) {
        const packageUUIDs = uuid === null ? [] : [uuid];
        const [status, links] = await Promise.all([
            this._call("toolbar/getStatus"),
            isCollected
                ? this._query("linkgrabberv2/queryLinks", {...LINKS, packageUUIDs, availability: true, bytesTotal: true, host: true})
                : this._query("downloadsV2/queryLinks", {...LINKS, ...FILES, packageUUIDs}),
        ]);
        return {
            paused: status?.pause ?? false,
            files: (links ?? []).filter(link => uuid === null || link.packageUUID === uuid).map(describeFile),
        };
    }

    /** Removes files of a list, and what was downloaded of them too if `isTrashed`. An empty package goes away. */
    clean(files, isCollected, isTrashed) {
        if (isCollected)
            return this._call("linkgrabberv2/removeLinks", files, []);
        return this._call("downloadsV2/cleanup", files, [], "DELETE_ALL",
            isTrashed ? "REMOVE_LINKS_AND_RECYCLE_FILES" : "REMOVE_LINKS_ONLY", "SELECTED");
    }

    /** Its folder and the rest are those of the settings. */
    add({links, name, priority}) {
        return this._get("linkgrabberv2/addLinks", {query: JSON.stringify({
            links,
            packageName: name,
            // Or the rules could give it another name
            overwritePackagizerRules: name !== "",
            autostart: false,
            assignJobID: true,
            priority,
        })});
    }

    monitorClipboard(active) {
        return this._ask("config/set",
            `org.jdownloader.settings.GraphicalUserInterfaceSettings&null&ClipboardMonitored&${active}`);
    }

    confirmLinks(active) {
        return this._ask("config/set", `${AUTO_CONFIRM}&${active}`);
    }

    start() {
        return this._call("toolbar/startDownloads");
    }

    stop() {
        return this._call("toolbar/stopDownloads");
    }

    togglePause() {
        return this._call("toolbar/togglePauseDownloads");
    }

    /** Sends links that were collected to the downloads, and starts them. */
    download(links) {
        return this._call("linkcollector/startDownloads", links, []);
    }
}

/** The same for packages and files. */
function describeProgress({uuid, name, enabled, bytesTotal, bytesLoaded, finished, running, speed, eta}) {
    return {
        uuid, name,
        enabled: enabled !== false,
        total: Math.max(bytesTotal ?? 0, 0),
        loaded: bytesLoaded ?? 0,
        running: running ?? false,
        finished: finished ?? false,
        speed: speed ?? 0,
        eta: eta ?? -1,
    };
}

function isFailed({advancedStatus}) {
    const how = advancedStatus?.FinalLinkState?.id;
    return Boolean(how) && !how.startsWith("FINISHED") || Boolean(advancedStatus?.ExtractionStatus?.id?.startsWith("ERR"));
}

function describeDownload(each, links) {
    return {...describeProgress(each), saveTo: each.saveTo, failed: links.some(link => link.enabled !== false && isFailed(link))};
}

function describeFile(link) {
    return {
        ...describeProgress(link),
        failed: isFailed(link),
        reason: link.status ?? "",
        host: link.host ?? "",
        online: {ONLINE: true, OFFLINE: false, TRUE: true, FALSE: false}[
            link.availability ?? link.advancedStatus?.AvailableStatus?.id] ?? null,
    };
}

function describeCollected({uuid, name, bytesTotal}, links) {
    return {
        uuid, name,
        total: bytesTotal ?? 0,
        count: links.length,
        online: links.filter(link => link.availability === "ONLINE").length,
        offline: links.length > 0 && links.every(link => link.availability === "OFFLINE"),
        // As the application does when it downloads them
        links: links.filter(link => link.enabled !== false).map(link => link.uuid),
    };
}
