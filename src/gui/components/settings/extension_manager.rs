use adw::prelude::*;
use gtk4::glib;
use log::warn;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::gui::components::rows;
use crate::gui::dialogs::WaitDialog;
use crate::gui::jd_icon;
use crate::gui::spawn::{api_call, api_save};
use crate::jd::api::direct::remote;
use crate::jd::connection;
use crate::jd::{
    ExtensionQuery, ExtensionStorable, JdApi, JdExtensions, JdProcess,
};

fn wait_ready(extensions: &JdExtensions) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if extensions.is_ready() {
            return true;
        }
        thread::sleep(Duration::from_millis(500));
    }
    false
}

/// Fetches the extension list, retrying for `retry_for` since JDownloader
/// populates `ExtensionController` asynchronously (its own GUI waits on
/// `SecondLevelLaunch.EXTENSIONS_LOADED`) well after the engine API
/// starts responding — an immediate single call can race a still-empty list.
fn load_list(extensions: &JdExtensions, retry_for: Duration) -> Vec<ExtensionStorable> {
    if !wait_ready(extensions) {
        return Vec::new();
    }
    let deadline = Instant::now() + retry_for;
    loop {
        match extensions.list(&ExtensionQuery::all()) {
            Ok(list) if !list.is_empty() => return list,
            Ok(_) => {}
            Err(e) => warn!("extensions/list failed: {}", e),
        }
        if Instant::now() >= deadline {
            return Vec::new();
        }
        thread::sleep(Duration::from_millis(800));
    }
}

/// Shared handles for installing/removing extensions and restarting the
/// local JDownloader process, needed since (unlike enabling/disabling) the
/// RemoteAPI has no way to finish those operations without a restart.
#[derive(Clone)]
struct ExtCtx {
    api: Arc<JdApi>,
    extensions: JdExtensions,
    process: Arc<Mutex<JdProcess>>,
    /// `<JD home>/extensions`, the directory JDownloader loads extension
    /// jars from. `None` if the bundled jar could not be located.
    extensions_dir: Option<PathBuf>,
    jar_path: Option<PathBuf>,
}

impl ExtCtx {
    /// Stops and restarts the local JDownloader process, blocking (on a
    /// background thread) until it responds again — mirroring how
    /// JDownloader's own Extension Manager requires a restart after an
    /// install/uninstall before the change actually takes effect.
    fn restart(&self, on_done: impl FnOnce(bool) + 'static) {
        let Some(jar_path) = self.jar_path.clone() else {
            on_done(false);
            return;
        };
        let api = self.api.clone();
        let process = self.process.clone();
        let (tx, rx) = async_channel::bounded::<bool>(1);
        thread::spawn(move || {
            crate::gui::spawn::wait_for_pending(Duration::from_secs(3));
            let _ = api.system_exit();
            if let Ok(mut p) = process.lock() {
                let _ = p.stop(true);
            }
            let started = process
                .lock()
                .map(|mut p| p.start(&jar_path, connection::current()).is_ok())
                .unwrap_or(false);
            let mut ready = false;
            if started {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(60) {
                    if api.is_ready() {
                        ready = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
            }
            let _ = tx.try_send(ready);
        });
        glib::MainContext::default().spawn_local(async move {
            let ready = rx.recv().await.unwrap_or(false);
            on_done(ready);
        });
    }
}

/// The file of an installed extension, to remove it: JDownloader's API can't. Its name isn't always
/// that of the class, as with `JDShutdown.jar`, so it's the one that has the class inside. Those that
/// are part of JDownloader have none.
fn find_extension_jar(extensions_dir: &Path, id: &str) -> Option<PathBuf> {
    // The names of what is in a jar aren't compressed.
    let class = format!("{}.class", id.replace('.', "/"));
    let has_class = |path: &PathBuf| {
        std::fs::read(path).is_ok_and(|jar| jar.windows(class.len()).any(|name| name == class.as_bytes()))
    };
    let files = std::fs::read_dir(extensions_dir).ok()?.flatten().map(|entry| entry.path());
    files.filter(|path| path.extension().is_some_and(|extension| extension == "jar")).find(has_class)
}

type OnChange = Rc<dyn Fn(&[ExtensionStorable])>;

pub struct ExtensionManagerPage;

impl ExtensionManagerPage {
    /// `on_change` gets all the extensions when they are read, and when one is enabled or disabled.
    pub fn build(
        process: Arc<Mutex<JdProcess>>,
        jar_path: Option<PathBuf>,
        on_change: impl Fn(&[ExtensionStorable]) + 'static,
    ) -> adw::PreferencesPage {
        let api = Arc::new(JdApi::new());
        let extensions = JdExtensions::new(Arc::clone(&api));
        let extensions_dir = jar_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.join("extensions"));
        let ctx = ExtCtx {
            api,
            extensions: extensions.clone(),
            process,
            extensions_dir,
            jar_path,
        };

        let refresh_btn = rows::icon_button("view-refresh-symbolic", tr!("Refresh").as_ref());
        // Until there's anything else to show.
        let message = adw::ActionRow::new();
        message.set_title(tr!("Loading extensions…").as_ref());
        let spinner = adw::Spinner::new();
        message.add_suffix(&spinner);
        let group = rows::group(
            "",
            tr!("Enable, disable or install JDownloader extensions.").as_ref(),
            &[message.upcast_ref()],
        );
        group.set_header_suffix(Some(&refresh_btn));
        let page = rows::page(&[&group]);

        let (tx, rx) = async_channel::bounded::<Vec<ExtensionStorable>>(1);

        let load = {
            let extensions = extensions.clone();
            let tx = tx.clone();
            move |retry_for: Duration| {
                let extensions = extensions.clone();
                let tx = tx.clone();
                let choice = remote::choice();
                thread::spawn(move || {
                    let list = load_list(&extensions, retry_for);
                    // Not those of another JDownloader.
                    if choice == remote::choice() {
                        let _ = tx.try_send(list);
                    }
                });
            }
        };
        load(Duration::from_secs(25));
        crate::gui::devices::on_change({
            let load = load.clone();
            move || load(Duration::from_secs(25))
        });

        let load_c = load.clone();
        refresh_btn.connect_clicked(move |_| load_c(Duration::from_secs(3)));

        glib::MainContext::default().spawn_local(async move {
            let on_change: OnChange = Rc::new(on_change);
            let mut shown: Vec<gtk4::Widget> = vec![message.clone().upcast()];
            while let Ok(list) = rx.recv().await {
                for row in shown.drain(..) {
                    group.remove(&row);
                }
                if list.is_empty() {
                    message.set_title(tr!("No extensions found.").as_ref());
                    spinner.set_visible(false);
                    shown.push(message.clone().upcast());
                }
                // Not after a failure to read them, which isn't that there are none.
                if !list.is_empty() {
                    on_change(&list);
                }
                let list = Rc::new(RefCell::new(list));
                for ext in list.borrow().iter() {
                    let load = load.clone();
                    let on_enabled = {
                        let (list, on_change, id) = (list.clone(), on_change.clone(), ext.id.clone());
                        move |enabled| {
                            if let Some(ext) = list.borrow_mut().iter_mut().find(|ext| ext.id == id) {
                                ext.enabled = enabled;
                            }
                            on_change(&list.borrow());
                        }
                    };
                    shown.push(build_row(&ctx, ext, on_enabled, move || load(Duration::from_secs(3))).upcast());
                }
                for row in &shown {
                    group.add(row);
                }
            }
        });

        page
    }
}

fn build_row(
    ctx: &ExtCtx,
    ext: &ExtensionStorable,
    on_enabled: impl Fn(bool) + 'static,
    reload: impl Fn() + Clone + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(ext.name.as_deref().unwrap_or(&ext.id))
        .subtitle(ext.description.as_deref().unwrap_or_default())
        .build();
    let icon_key = ext.icon_key.as_deref().unwrap_or(crate::gui::icon_key::ICON_EXTENSION);
    let icon = gtk4::Image::from_gicon(&jd_icon::resolve(icon_key));
    icon.set_icon_size(gtk4::IconSize::Large);
    row.add_prefix(&icon);

    if !ext.installed && connection::is_remote() {
        return row;
    }
    if !ext.installed {
        let install = gtk4::Button::with_label(tr!("Install").as_ref());
        install.set_valign(gtk4::Align::Center);
        install.connect_clicked({
            let (ctx, id) = (ctx.clone(), ext.id.clone());
            move |button| {
                let wait = WaitDialog::show(button, tr!("Installing extension…").as_ref());
                let (extensions, id) = (ctx.extensions.clone(), id.clone());
                let (ctx, reload) = (ctx.clone(), reload.clone());
                api_call(move || extensions.install(&id), move |result| {
                    if !matches!(result, Ok(true)) {
                        warn!("extensions/install failed: {:?}", result);
                        wait.close();
                        reload();
                        return;
                    }
                    ctx.restart(move |ready| {
                        if !ready {
                            warn!("JDownloader did not come back up after extension installation");
                        }
                        wait.close();
                        reload();
                    });
                });
            }
        });
        row.add_suffix(&install);
        return row;
    }

    // Those that are built into JDownloader have no file, and can't be removed.
    let jar_file = ctx.extensions_dir.as_deref()
        .filter(|_| !connection::is_remote())
        .and_then(|dir| find_extension_jar(dir, &ext.id));
    if let Some(jar_file) = jar_file {
        let remove = rows::icon_button("user-trash-symbolic", tr!("Remove").as_ref());
        remove.connect_clicked({
            let ctx = ctx.clone();
            move |button| {
                let wait = WaitDialog::show(button, tr!("Removing extension…").as_ref());
                let jar_file = jar_file.clone();
                let (ctx, reload) = (ctx.clone(), reload.clone());
                api_call(move || std::fs::remove_file(&jar_file), move |result| {
                    if let Err(e) = result {
                        warn!("failed to remove extension jar: {}", e);
                        wait.close();
                        reload();
                        return;
                    }
                    ctx.restart(move |ready| {
                        if !ready {
                            warn!("JDownloader did not come back up after extension removal");
                        }
                        wait.close();
                        reload();
                    });
                });
            }
        });
        row.add_suffix(&remove);
    }

    let switch = gtk4::Switch::builder().valign(gtk4::Align::Center).active(ext.enabled).build();
    switch.connect_active_notify({
        let (extensions, id) = (ctx.extensions.clone(), ext.id.clone());
        move |switch| {
            let (extensions, id, active) = (extensions.clone(), id.clone(), switch.is_active());
            api_save("an extension", move || extensions.set_enabled(&id, active).map(|_| ()));
            on_enabled(active);
        }
    });
    row.add_suffix(&switch);
    row.set_activatable_widget(Some(&switch));
    row
}

#[cfg(test)]
mod tests {
    use super::find_extension_jar;

    #[test]
    fn finds_the_file_by_its_class() {
        let dir = std::env::temp_dir().join(format!("gjdownloader-jars-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("JDShutdown.jar"), b"PK..org/x/shutdown/ShutdownExtension.class..").unwrap();
        std::fs::write(dir.join("Other.jar"), b"PK..org/x/other/OtherExtension.class..").unwrap();
        let find = |id: &str| find_extension_jar(&dir, id).map(|path| path.file_name().unwrap().to_owned());
        assert_eq!(find("org.x.shutdown.ShutdownExtension"), Some("JDShutdown.jar".into()));
        assert_eq!(find("org.x.extraction.ExtractionExtension"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
