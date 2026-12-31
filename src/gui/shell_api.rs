//! The Shell extension delegates a limited set of operations to the authenticated app.
use gtk4::{gio, prelude::*};
use std::{cell::RefCell, rc::Rc};

const XML: &str = r#"<node><interface name="io.github.jsunyermias.gjdownloader.Shell">
<method name="Call"><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="s" direction="out"/></method>
</interface></node>"#;

fn allowed(method: &str, params: &[String]) -> bool {
    match method {
        "toolbar/getStatus"
        | "toolbar/startDownloads"
        | "toolbar/stopDownloads"
        | "toolbar/togglePauseDownloads" => params.is_empty(),
        "linkgrabberv2/addLinks"
        | "downloadsV2/queryPackages"
        | "downloadsV2/queryLinks"
        | "linkgrabberv2/queryPackages"
        | "linkgrabberv2/queryLinks" => params.len() == 1,
        "linkcollector/startDownloads" => params.len() == 2,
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
        "/io/github/jsunyermias/gjdownloader/Shell",
        &node.interfaces()[0],
    )
    .method_call(move |_, sender, _, _, _, args, invocation| {
        let (method, params) = args.get::<(String, Vec<String>)>().unwrap();
        if crate::jd::connection::is_remote() || sender.is_none() || sender != owner.borrow().as_deref() || !allowed(&method, &params) {
            invocation.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Denied");
            return;
        }
        super::spawn::api_call(
            move || {
                let args: Vec<_> = params.iter().map(String::as_str).collect();
                crate::jd::JdApi::new().call(&method, &args)
            },
            move |result| match result {
                Ok(data) => invocation.return_value(Some(&(data.to_string(),).to_variant())),
                Err(_) => invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.Failed",
                    "Direct Connection unavailable",
                ),
            },
        );
    })
    .build()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn restrict_shell_operations() {
        assert!(super::allowed("toolbar/getStatus", &[]));
        assert!(!super::allowed("system/exitJD", &[]));
        assert!(!super::allowed(
            "config/get",
            &["private".into(), "null".into(), "password".into()]
        ));
    }
}
