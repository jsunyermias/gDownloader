use std::path::PathBuf;

use gtk4::gio;
use gtk4::glib::prelude::*;
use gtk4::IconTheme;

pub fn resolve_path(name: &str) -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("data/resources/jd/images")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("data/resources/jd/images"));
            candidates.push(exe_dir.join("../share/gjdownloader/data/resources/jd/images"));
        }
    }
    if let Some(jar) = crate::jd::find_jar() {
        if let Some(jar_dir) = jar.parent() {
            candidates.push(jar_dir.join("themes").join("standard").join("org").join("jdownloader").join("images"));
            candidates.push(jar_dir.join("themes").join("standard").join("org").join("jdownloader").join("images").join("fav"));
        }
    }
    for base in candidates {
        for sub in ["", "logo", "hoster"] {
            let p = if sub.is_empty() {
                base.join(format!("{name}.png"))
            } else {
                base.join(sub).join(format!("{name}.png"))
            };
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

/// Maps a JDownloader icon key to its GNOME equivalent: a standard Adwaita
/// symbolic icon where one fits, otherwise one of the `gdl-*` icons bundled
/// under `data/resources/icons` (see the README there). Returns `None` for
/// keys that aren't generic UI icons (hoster favicons, brand logos, opaque
/// server-side keys), which keep their original artwork.
pub fn symbolic_name(key: &str) -> Option<&'static str> {
    Some(match key {
        // Actions
        "add" => "list-add-symbolic",
        "remove" => "list-remove-symbolic",
        "delete" | "trash" | "remove_ok" | "remove_failed" | "remove_disabled"
        | "remove_offline" | "remove_dupes" | "botty/robot_del" => "user-trash-symbolic",
        "clear" | "reset" => "edit-clear-all-symbolic",
        "edit" => "document-edit-symbolic",
        "copy" => "edit-copy-symbolic",
        "cut" => "edit-cut-symbolic",
        "paste" | "clipboard" => "edit-paste-symbolic",
        "undo" => "edit-undo-symbolic",
        "find" | "search" | "exttable/find" | "exttable/findmenu" | "dialog/find" => {
            "edit-find-symbolic"
        }
        "select" | "confirmAll" => "edit-select-all-symbolic",
        "confirmSelectedLinks" => "selection-mode-symbolic",
        "refresh" | "renew" => "view-refresh-symbolic",
        "restart" => "system-reboot-symbolic",
        "exit" => "application-exit-symbolic",
        "login" => "avatar-default-symbolic",
        "logout" => "system-log-out-symbolic",
        "close" => "window-close-symbolic",
        "minimize" => "window-minimize-symbolic",
        "cancel" | "dialog/cancel" => "process-stop-symbolic",
        "run" => "system-run-symbolic",
        "save" | "saveto" | "backup" | "export" => "document-save-symbolic",
        "load" | "addContainer" | "import" => "document-open-symbolic",
        "upload" => "gdl-upload-symbolic",
        "wizard" => "gdl-wizard-symbolic",
        "test" => "gdl-test-symbolic",
        "buy" => "gdl-cart-symbolic",

        // Playback and ordering
        "media-playback-start" | "play" | "start" | "resume" => "media-playback-start-symbolic",
        "media-playback-start_forced" | "play_breakup_forced_only" => {
            "media-seek-forward-symbolic"
        }
        "media-playback-pause" => "media-playback-pause-symbolic",
        "media-playback-stop" | "stop" => "media-playback-stop-symbolic",
        "stopsign" | "stop_conditional" => "gdl-stop-sign-symbolic",
        "record" => "media-record-symbolic",
        "skipped" => "media-skip-forward-symbolic",
        "go-top" | "prio_3" | "prio_3_clear" => "go-top-symbolic",
        "go-up" | "prio_1" => "go-up-symbolic",
        "go-down" | "prio_-1" => "go-down-symbolic",
        "go-bottom" | "prio_-3" => "go-bottom-symbolic",
        "go-next" | "right" => "go-next-symbolic",
        "prio_2" => "gdl-prio-higher-symbolic",
        "prio_0" => "gdl-prio-default-symbolic",
        "prio_-2" => "gdl-prio-lower-symbolic",
        "popDownLarge" | "popDownSmall" => "pan-down-symbolic",
        "popUpLarge" | "popUpSmall" => "pan-up-symbolic",
        "sort" | "order" | "exttable/sort" | "exttable/sortAsc" => "view-sort-ascending-symbolic",
        "exttable/sortDesc" => "view-sort-descending-symbolic",

        // State
        "ok" | "true" | "extract_ok" => "gdl-status-ok-symbolic",
        "error" | "false" | "bad" | "extract_error" | "warning_red" | "dialog/error" => {
            "gdl-status-error-symbolic"
        }
        "warning" | "dialog/warning" | "false-orange" | "true-orange" | "botty/stop" => {
            "gdl-status-warning-symbolic"
        }
        "checkbox_true" => "checkbox-checked-symbolic",
        "checkbox_false" => "checkbox-symbolic",
        "info" | "warning_blue" | "dialog/info" | "botty/robot_info" => {
            "dialog-information-symbolic"
        }
        "question" | "dialog/help" => "dialog-question-symbolic",
        "help" => "help-browser-symbolic",
        "about" => "help-about-symbolic",
        "wait" => "gdl-wait-symbolic",
        "network-error" => "network-error-symbolic",
        "network-idle" => "network-idle-symbolic",
        "update" => "software-update-available-symbolic",
        "update_b" => "software-update-urgent-symbolic",
        "bug" => "gdl-bug-symbolic",
        "thumbs-up" => "gdl-thumbs-up-symbolic",
        "thumbs-down" => "gdl-thumbs-down-symbolic",

        // Content types
        "file" | "fileIcon" | "text" | "document" => "text-x-generic-symbolic",
        "video" => "video-x-generic-symbolic",
        "audio" => "audio-x-generic-symbolic",
        "image" => "image-x-generic-symbolic",
        "rar" | "extract" | "extract_run" => "gdl-archive-symbolic",
        "package_open" | "package_closed" | "package_new" | "packagizer" | "box" | "split_packages" => {
            "gdl-package-symbolic"
        }
        "folder" => "folder-symbolic",
        "folder_open" => "folder-open-symbolic",
        "folder_add" => "folder-new-symbolic",
        "log" | "changelog" => "gdl-log-symbolic",
        "event" => "gdl-code-symbolic",
        "url" | "link" | "linkgrabber" => "gdl-link-symbolic",
        "hashsum" => "auth-fingerprint-symbolic",
        "regexStar" => "gdl-regex-symbolic",

        // Features
        "download" | "downloadpath" => "folder-download-symbolic",
        "downloadmanagment" => "gdl-sliders-symbolic",
        "chunks" => "gdl-chunks-symbolic",
        "paralell" => "gdl-parallel-symbolic",
        "batch" => "gdl-layers-symbolic",
        "speed" => "gdl-speed-symbolic",
        "filter" => "gdl-filter-symbolic",
        "funnel" => "gdl-funnel-symbolic",
        "premium" => "starred-symbolic",
        "logins" | "profile" => "system-users-symbolic",
        "password" | "downloadpassword" | "basicauth" | "dialog/login" => {
            "dialog-password-symbolic"
        }
        "lock" => "system-lock-screen-symbolic",
        "silentmode" => "notifications-disabled-symbolic",
        "reconnect" | "auto-reconnect" => "gdl-reconnect-symbolic",

        // On/off pairs of the tools menu (not JDownloader keys)
        "toggle/enabled" => "system-shutdown-symbolic",
        "toggle/clipboard" => "gdl-clipboard-symbolic",
        "toggle/clipboard-off" => "gdl-clipboard-off-symbolic",
        "toggle/premium" => "starred-symbolic",
        "toggle/premium-off" => "gdl-premium-off-symbolic",
        "toggle/silent" => "gdl-notifications-off-symbolic",
        "toggle/silent-off" => "gdl-notifications-symbolic",
        "toggle/auto-reconnect" => "gdl-auto-reconnect-symbolic",
        "toggle/auto-reconnect-off" => "gdl-auto-reconnect-off-symbolic",
        "modem" => "modem-symbolic",
        "proxy" | "proxy_rotate" | "defaultProxy" => "preferences-system-network-proxy-symbolic",
        "server" => "network-server-symbolic",
        "browse" => "web-browser-symbolic",
        "harddisk" => "drive-harddisk-symbolic",
        "desktop" | "gui" => "video-display-symbolic",
        "mobile" => "phone-symbolic",
        "extension" | "extensionmanager" | "plugin" | "puzzle" => "application-x-addon-symbolic",
        "settings" => "emblem-system-symbolic",
        "advancedConfig" => "preferences-other-symbolic",
        "wrench" => "gdl-wrench-symbolic",
        "home" => "go-home-symbolic",
        "heart" | "contributer" | "botty/heart" => "gdl-heart-symbolic",
        "money" | "bitcoin" => "gdl-money-symbolic",
        "ocr" | "dialogOCR" => "gdl-scanner-symbolic",
        "console" => "utilities-terminal-symbolic",
        "language" => "preferences-desktop-locale-symbolic",
        "bubble" | "chat" => "chat-message-new-symbolic",
        "list" => "view-list-bullet-symbolic",
        "menu" => "open-menu-symbolic",
        "more" | "exttable/columnButton" => "view-more-symbolic",
        "sidebar" => "sidebar-show-symbolic",
        "topbar" => "gdl-top-bar-symbolic",
        "bottombar" => "gdl-bottom-bar-symbolic",
        _ => return None,
    })
}

pub fn resolve(name: &str) -> gio::Icon {
    if let Some(symbolic) = symbolic_name(name) {
        gio::ThemedIcon::new(symbolic).upcast::<gio::Icon>()
    } else if let Some(path) = resolve_path(name) {
        let file = gio::File::for_path(&path);
        gio::FileIcon::new(&file).upcast::<gio::Icon>()
    } else {
        gio::ThemedIcon::new(name).upcast::<gio::Icon>()
    }
}

/// The simpler drawing of a status icon for use in an emblem, which already is
/// a filled circle and too small for details.
pub fn for_emblem(icon: &gio::Icon) -> gio::Icon {
    let name = icon
        .downcast_ref::<gio::ThemedIcon>()
        .and_then(|icon| icon.names().into_iter().next());
    let simple = match name.as_deref() {
        Some("gdl-status-ok-symbolic") => "object-select-symbolic",
        Some("gdl-status-error-symbolic" | "gdl-status-warning-symbolic") => {
            "gdl-exclamation-symbolic"
        }
        Some("folder-download-symbolic") => "go-down-symbolic",
        _ => return icon.clone(),
    };
    gio::ThemedIcon::new(simple).upcast()
}

pub fn resolve_or(name: &str, fallback: &str) -> gio::Icon {
    if symbolic_name(name).is_some() || resolve_path(name).is_some() {
        resolve(name)
    } else if let Some(display) = gtk4::gdk::Display::default() {
        if IconTheme::for_display(&display).has_icon(name) {
            resolve(name)
        } else {
            resolve(fallback)
        }
    } else {
        resolve(fallback)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Every `gdl-*` icon named in this file must be bundled, and every
    /// bundled icon must be used: a typo would only show up at runtime, as
    /// GTK's "missing image" placeholder.
    #[test]
    fn bundled_icons_match_mapping() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data/resources/icons/hicolor/symbolic/apps");
        let source = include_str!("jd_icon.rs");
        let mut named: Vec<&str> = source
            .split('"')
            .filter(|s| s.starts_with("gdl-") && s.ends_with("-symbolic"))
            .collect();
        named.sort_unstable();
        named.dedup();

        let mut bundled: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter_map(|f| f.strip_suffix(".svg").map(str::to_string))
            .collect();
        bundled.sort_unstable();
        assert_eq!(named, bundled);
    }
}
