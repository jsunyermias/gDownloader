//! The Shell extension delegates a limited set of operations to the authenticated app.
use gtk4::{gio, prelude::*};
use std::{cell::RefCell, rc::Rc};

const PATH: &str = "/io/github/jsunyermias/gjdownloader/Shell";
const INTERFACE: &str = "io.github.jsunyermias.gjdownloader.Shell";
/// Not of JDownloader: whether it's in another computer, where its files can't be opened from here.
const IS_REMOTE: &str = "gjdownloader/isRemote";
const XML: &str = r#"<node><interface name="io.github.jsunyermias.gjdownloader.Shell">
<method name="Call"><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="s" direction="out"/></method>
<signal name="DeviceChanged"/>
</interface></node>"#;

fn allowed(method: &str, params: &[String]) -> bool {
    match method {
        IS_REMOTE
        | "toolbar/getStatus"
        | "toolbar/startDownloads"
        | "toolbar/stopDownloads"
        | "toolbar/togglePauseDownloads" => params.is_empty(),
        "linkgrabberv2/addLinks"
        | "downloadsV2/queryPackages"
        | "downloadsV2/queryLinks"
        | "linkgrabberv2/queryPackages"
        | "linkgrabberv2/queryLinks" => params.len() == 1,
        "linkcollector/startDownloads" => params.len() == 2,
        "downloadsV2/cleanup" => is_clean_up(params),
        "linkgrabberv2/removeLinks" => matches!(params, [links, packages] if are_links(links) && packages == "[]"),
        "config/get" | "config/set" => {
            let confirm =
                "org.jdownloader.gui.views.linkgrabber.addlinksdialog.LinkgrabberSettings";
            let clipboard = "org.jdownloader.settings.GraphicalUserInterfaceSettings";
            matches!(params, [a,b,c,..] if b=="null" && ((a==confirm && c=="LinkgrabberAutoConfirmEnabled") || (a==clipboard && c=="ClipboardMonitored")))
                && if method == "config/get" {
                    params.len() == 3
                } else {
                    params.len() == 4 && matches!(params[3].as_str(), "true" | "false")
                }
        }
        _ => false,
    }
}

fn are_links(links: &str) -> bool {
    serde_json::from_str::<Vec<i64>>(links).is_ok_and(|links| !links.is_empty())
}

/// Only of the links it tells, and their files only go to the trash.
fn is_clean_up(params: &[String]) -> bool {
    let [links, packages, action, mode, selection] = params else {
        return false;
    };
    are_links(links)
        && packages == "[]"
        && action == "\"DELETE_ALL\""
        && matches!(mode.as_str(), "\"REMOVE_LINKS_ONLY\"" | "\"REMOVE_LINKS_AND_RECYCLE_FILES\"")
        && selection == "\"SELECTED\""
}

// Shell runs on this computer. Never offer the remote device's paths to its file manager.
fn shell_result(method: &str, mut data: serde_json::Value, remote: bool) -> serde_json::Value {
    if remote && method == "downloadsV2/queryPackages" {
        if let Some(packages) = data.as_array_mut() {
            for package in packages.iter_mut().filter_map(serde_json::Value::as_object_mut) {
                package.remove("saveTo");
            }
        }
    }
    data
}

pub fn register(app: &adw::Application) -> anyhow::Result<()> {
    let Some(bus) = app.dbus_connection() else {
        return Ok(());
    };
    let owner = Rc::new(RefCell::new(None::<String>));
    let (appeared, vanished) = (owner.clone(), owner.clone());
    gio::bus_watch_name_on_connection(
        &bus,
        "org.gnome.Shell",
        gio::BusNameWatcherFlags::NONE,
        move |_, _, unique| *appeared.borrow_mut() = Some(unique.to_owned()),
        move |_, _| *vanished.borrow_mut() = None,
    );
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    bus.register_object(
        PATH,
        &node.interfaces()[0],
    )
    .method_call(move |_, sender, _, _, _, args, invocation| {
        let (method, params) = args.get::<(String, Vec<String>)>().unwrap();
        if sender.is_none() || sender != owner.borrow().as_deref() || !allowed(&method, &params) {
            invocation.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Denied");
            return;
        }
        if method == IS_REMOTE {
            let is_remote = crate::jd::connection::is_remote();
            invocation.return_value(Some(&(is_remote.to_string(),).to_variant()));
            return;
        }
        super::spawn::api_call(
            move || {
                let args: Vec<_> = params.iter().map(String::as_str).collect();
                crate::jd::JdApi::new().call(&method, &args)
                    .map(|data| shell_result(&method, data, crate::jd::connection::is_remote()))
            },
            move |result| match result {
                Ok(data) => invocation.return_value(Some(&(data.to_string(),).to_variant())),
                Err(_) => invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.Failed",
                    "JDownloader unavailable",
                ),
            },
        );
    })
    .build()?;
    Ok(())
}

/// Tells the extension that the lists that it has are those of another JDownloader.
pub fn tell_device_changed(app: &adw::Application) {
    if let Some(bus) = app.dbus_connection() {
        if let Err(e) = bus.emit_signal(None, PATH, INTERFACE, "DeviceChanged", None) {
            log::debug!("the extension wasn't told: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_local_packages_expose_a_folder_to_shell() {
        use serde_json::json;
        let method = "downloadsV2/queryPackages";
        let data = json!([{"uuid": 1, "saveTo": "/home/user"}, {"uuid": 2, "saveTo": "D:/Downloads"}]);
        assert_eq!(super::shell_result(method, data.clone(), false), data);
        assert_eq!(super::shell_result(method, data, true), json!([{"uuid": 1}, {"uuid": 2}]));
    }

    #[test]
    fn only_cleans_up_what_it_tells() {
        let can = |links: &str, mode: &str, selection: &str| {
            let params = [links, "[]", "\"DELETE_ALL\"", mode, selection].map(String::from);
            super::allowed("downloadsV2/cleanup", &params)
        };
        assert!(can("[1,2]", "\"REMOVE_LINKS_ONLY\"", "\"SELECTED\""));
        assert!(can("[1]", "\"REMOVE_LINKS_AND_RECYCLE_FILES\"", "\"SELECTED\""));
        assert!(!can("[1]", "\"REMOVE_LINKS_AND_DELETE_FILES\"", "\"SELECTED\""));
        assert!(!can("[1]", "\"REMOVE_LINKS_ONLY\"", "\"ALL\""));
        let removes = |links: &str, packages: &str| {
            super::allowed("linkgrabberv2/removeLinks", &[links, packages].map(String::from))
        };
        assert!(removes("[1]", "[]") && !removes("[]", "[]") && !removes("[1]", "[2]"));
        assert!(!can("[]", "\"REMOVE_LINKS_ONLY\"", "\"SELECTED\""));
    }

    #[test]
    fn restrict_shell_operations() {
        assert!(super::allowed("toolbar/getStatus", &[]));
        assert!(super::allowed("gjdownloader/isRemote", &[]));
        assert!(!super::allowed("system/exitJD", &[]));
        assert!(!super::allowed(
            "config/get",
            &["private".into(), "null".into(), "password".into()]
        ));
    }
}
