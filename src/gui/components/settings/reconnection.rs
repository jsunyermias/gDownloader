use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use serde_json::{json, Value};

use super::config_rows::{ConfigRows, Store};
use crate::gui::components::{code_view, rows};
use crate::gui::dialogs::form_dialog;
use crate::gui::spawn::{api_call, api_fire};
use crate::jd::settings::reconnect_settings::DUMMY_ROUTER_PLUGIN_ID;
use crate::jd::{upnp, JdApi};

const STORE: Store = Store("jd.controlling.reconnect.ReconnectConfig", "null");
const UPNP: Store = Store("jd.controlling.reconnect.pluginsinc.upnp.UPUPReconnectSettings", "null");
const SCRIPT: Store = Store("jd.controlling.reconnect.pluginsinc.liveheader.LiveHeaderReconnectSettings", "null");
/// In the order of the row. The other ones of JDownloader can only be set up in its window.
const METHODS: [&str; 3] = [DUMMY_ROUTER_PLUGIN_ID, "SIMPLEUPNP", "httpliveheader"];

/// How JDownloader gets another IP address.
pub fn reconnection_page() -> adw::PreferencesPage {
    let api = Arc::new(JdApi::new());
    let config = ConfigRows::new(&api);

    let method = config.choice(
        tr!("Method").as_ref(),
        STORE,
        "ActivePluginID",
        &METHODS,
        &[tr!("None").to_string(), "UPnP".to_string(), tr!("Router script").to_string()],
    );
    let auto = config.switch(tr!("Auto reconnect").as_ref(), STORE, "AutoReconnectEnabled");
    let now = adw::ButtonRow::builder()
        .title(tr!("Reconnect").to_string())
        .start_icon_name("gdl-reconnect-symbolic")
        .action_name("win.reconnect")
        .build();
    let general = rows::group(
        "",
        tr!("Some hosters limit what each IP address downloads. Many routers get another one when they reconnect.").as_ref(),
        &[method.upcast_ref(), auto.upcast_ref(), now.upcast_ref()],
    );

    let upnp = upnp_group(&api, &config);
    let script = script_group(&api, &config);
    let show = {
        let (upnp, script) = (upnp.downgrade(), script.downgrade());
        move |method: &adw::ComboRow| {
            for (group, index) in [(&upnp, 1), (&script, 2)] {
                if let Some(group) = group.upgrade() {
                    group.set_visible(method.selected() == index);
                }
            }
        }
    };
    show(&method);
    method.connect_selected_notify(show);
    // One that was set up in the window of JDownloader.
    config.show(STORE, "ActivePluginID", {
        let method = method.downgrade();
        move |value| {
            let Some((method, id)) = method.upgrade().zip(value.as_str()) else { return };
            let names = method.model().and_downcast::<gtk4::StringList>();
            let Some(names) = names.filter(|_| !METHODS.contains(&id)) else { return };
            let known = METHODS.len() as u32;
            names.splice(known, names.n_items() - known, &[id]);
            method.set_selected(known);
        }
    });

    let wait = config.switch(
        tr!("Don't start more downloads while some wait for it").as_ref(),
        STORE,
        "DownloadControllerPrefersReconnectEnabled",
    );
    let interrupt = config.switch(
        tr!("Interrupt the downloads that can be resumed").as_ref(),
        STORE,
        "ReconnectAllowedToInterruptResumableDownloads",
    );
    let downloads = rows::group(tr!("Download").as_ref(), "", &[wait.upcast_ref(), interrupt.upcast_ref()]);

    let page = rows::page(&[&general, &upnp, &script, &downloads]);
    config.keep_updated(&page);
    page
}

fn upnp_group(api: &Arc<JdApi>, config: &ConfigRows) -> adw::PreferencesGroup {
    let router = adw::ActionRow::builder().title(tr!("Router").to_string()).use_markup(false).build();
    let search = gtk4::Button::builder().label(tr!("Search").to_string()).valign(gtk4::Align::Center).build();
    let spinner = adw::Spinner::builder().visible(false).build();
    router.add_suffix(&spinner);
    router.add_suffix(&search);
    search.connect_map(|b| b.set_sensitive(!crate::jd::connection::is_remote()));
    config.show(UPNP, "ModelName", {
        let router = router.downgrade();
        move |name| {
            if let Some(router) = router.upgrade() {
                router.set_subtitle(name.as_str().unwrap_or_default());
            }
        }
    });
    let url = config.text(tr!("Control URL").as_ref(), UPNP, "ControlURL");
    let service = config.text(tr!("Service type").as_ref(), UPNP, "ServiceType");

    search.connect_clicked({
        let (api, router) = (api.clone(), router.clone());
        let (url, service) = (url.clone(), service.clone());
        move |search| {
            search.set_sensitive(false);
            spinner.set_visible(true);
            let (api, search, spinner) = (api.clone(), search.clone(), spinner.clone());
            let (router, url, service) = (router.clone(), url.clone(), service.clone());
            api_call(upnp::find_router, move |found| {
                search.set_sensitive(true);
                spinner.set_visible(false);
                let found = found.unwrap_or_else(|e| {
                    log::warn!("searching the router: {e:#}");
                    None
                });
                let Some(found) = found else {
                    router.set_subtitle(tr!("No router with UPnP was found").as_ref());
                    return;
                };
                router.set_subtitle(&found.name);
                url.set_text(&found.control_url);
                service.set_text(&found.service_type);
                api_fire(move || {
                    let values = [
                        ("ModelName", found.name),
                        ("ControlURL", found.control_url),
                        ("ServiceType", found.service_type),
                    ];
                    for (key, value) in values {
                        match api.set_config_with_storage(UPNP.0, UPNP.1, key, &json!(value)) {
                            Ok(true) => {}
                            result => log::warn!("{key} couldn't be changed: {result:?}"),
                        }
                    }
                });
            });
        }
    });
    rows::group(
        "UPnP",
        tr!("The router must allow it in its own settings.").as_ref(),
        &[router.upcast_ref(), url.upcast_ref(), service.upcast_ref()],
    )
}

fn script_group(api: &Arc<JdApi>, config: &ConfigRows) -> adw::PreferencesGroup {
    let address = config.text(tr!("Router address").as_ref(), SCRIPT, "RouterIP");
    let user = config.text(tr!("Username").as_ref(), SCRIPT, "UserName");
    let password = config.password(tr!("Password").as_ref(), SCRIPT, "Password");
    let script = adw::ActionRow::builder()
        .title(tr!("Script").to_string())
        .activatable(true)
        .build();
    script.add_suffix(&gtk4::Image::from_icon_name("document-edit-symbolic"));
    script.connect_activated({
        let api = api.clone();
        move |row| {
            let (api, row) = (api.clone(), row.clone());
            let read = {
                let api = api.clone();
                move || api.get_secret_config(SCRIPT.0, SCRIPT.1, "Script")
            };
            api_call(read, move |script| match script {
                Ok(script) => edit_script(&row, script.as_str().unwrap_or_default(), Rc::new(move |script| save_script(&api, script))),
                Err(e) => log::warn!("reading the script: {e:#}"),
            });
        }
    });
    rows::group(
        tr!("Router script").as_ref(),
        tr!("What JDownloader asks the web page of the router, in its LiveHeader format.").as_ref(),
        &[address.upcast_ref(), user.upcast_ref(), password.upcast_ref(), script.upcast_ref()],
    )
}

/// It may have a password, so it isn't in any log.
fn save_script(api: &Arc<JdApi>, script: String) {
    let api = api.clone();
    api_fire(move || {
        if let Err(e) = api.set_secret_config(SCRIPT.0, SCRIPT.1, "Script", &Value::String(script)) {
            log::warn!("the script couldn't be changed: {e:#}");
        }
    });
}

fn edit_script(parent: &adw::ActionRow, script: &str, on_save: Rc<dyn Fn(String)>) {
    let (scroll, buffer) = code_view("xml");
    buffer.set_text(script);
    // Between these, it's what JDownloader puts.
    let variables = "%%%routerip%%%, %%%user%%%, %%%pass%%%, %%%basicauth%%%";
    let save = gtk4::Button::with_label(tr!("Save").as_ref());
    let page = rows::page(&[&rows::group("", variables, &[scroll.upcast_ref()])]);
    let dialog = form_dialog(tr!("Edit Script").as_ref(), &save, &page, (720, 560));
    save.connect_clicked({
        let dialog = dialog.downgrade();
        move |_| {
            on_save(rows::text_of(buffer.upcast_ref()));
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    dialog.present(Some(parent));
}
