// SPDX-License-Identifier: GPL-3.0-or-later
// What JDownloader tells of its lists, and what it's asked to do with them.

import Gio from "gi://Gio";
import GLib from "gi://GLib";
import Soup from "gi://Soup?version=3.0";

Gio._promisify(Soup.Session.prototype, "send_and_read_async", "send_and_read_finish");

// That of the JDownloader that gJDownloader starts
const ADDRESS = "http://localhost:5128";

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
    constructor() {
        this._session = new Soup.Session({timeout: 8});
        this._cancellable = new Gio.Cancellable();
    }

    destroy() {
        this._cancellable.cancel();
        this._session.abort();
    }

    _get(method, query) {
        return this._ask(method,
            Object.entries(query).map(([key, value]) => `${key}=${encodeURIComponent(value)}`).join("&"));
    }

    async _ask(method, text) {
        const message = Soup.Message.new("GET", `${ADDRESS}/${method}?${text}`);
        const bytes = await this._session.send_and_read_async(message, GLib.PRIORITY_DEFAULT, this._cancellable);
        if (message.get_status() !== Soup.Status.OK)
            throw new Error(`${method}: ${message.get_status()} ${message.get_reason_phrase()}`);
        const answer = JSON.parse(new TextDecoder().decode(bytes.toArray()) || "null");
        return answer?.data !== undefined ? answer.data : answer;
    }

    _call(method, ...values) {
        return this._get(method, Object.fromEntries(values.map((value, n) => [`p${n}`, JSON.stringify(value)])));
    }

    _query(method, what) {
        return this._get(method, {queryParams: JSON.stringify(what)});
    }

    async read() {
        const [status, downloads, downloadLinks, collected, collectedLinks, confirmed] = await Promise.all([
            this._call("toolbar/getStatus"),
            this._query("downloadsV2/queryPackages", PACKAGES),
            this._query("downloadsV2/queryLinks", {...LINKS, advancedStatus: true}),
            this._query("linkgrabberv2/queryPackages", COLLECTED),
            this._query("linkgrabberv2/queryLinks", {...LINKS, availability: true}),
            this._ask("config/get", AUTO_CONFIRM),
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
            downloads: describeAll(downloads, downloadLinks, describeDownload),
            links: describeAll(collected, collectedLinks, describeCollected),
        };
    }

    /** In bytes per second, or null if it isn't downloading. */
    async readSpeed() {
        const status = await this._call("toolbar/getStatus");
        return status?.running ? status.speed ?? 0 : null;
    }

    /** The files of a package, collected or among the downloads. */
    async readPackage(uuid, isCollected) {
        const [status, links] = await Promise.all([
            this._call("toolbar/getStatus"),
            isCollected
                ? this._query("linkgrabberv2/queryLinks", {...LINKS, packageUUIDs: [uuid], availability: true, bytesTotal: true, host: true})
                : this._query("downloadsV2/queryLinks", {...LINKS, ...FILES, packageUUIDs: [uuid]}),
        ]);
        return {
            paused: status?.pause ?? false,
            files: (links ?? []).filter(link => link.packageUUID === uuid).map(describeFile),
        };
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
    return Boolean(how) && !how.startsWith("FINISHED");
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
        online: {ONLINE: true, OFFLINE: false}[link.availability] ?? null,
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
