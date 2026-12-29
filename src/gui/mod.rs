mod accounts_watch;
mod appearance;
pub mod archive_menu;
pub mod autostart;
pub mod captchas;
pub mod cells;
mod background;
mod capabilities;
pub mod clipboard;
pub mod components;
pub mod context_menu;
pub mod core_status;
pub mod spawn;
pub mod details_panel;
pub mod dialogs;
mod dlc;
pub mod donate;
pub mod download_limits;
pub mod favicon;
pub mod header;
pub mod downloads_panel;
pub mod list_search;
pub mod list_sort;
pub mod events;
pub mod file_hash;
pub mod jd_icon;
pub mod keep_awake;
mod language;
pub mod launcher;
pub mod icon_key;
pub mod link_grabber_panel;
pub mod link_tags;
pub mod media_format;
pub mod menus;
pub mod notifications;
pub mod package_info;
pub mod package_tree;
pub mod pending_jd_dialogs;
pub mod priority;
pub mod row_click;
pub mod row_drag;
pub mod settings_panel;
pub mod tray;
pub mod remote_icon;
pub mod window;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::app::{JdMessage, start_jd};
use crate::jd::{
    download_jar, find_jar, GeneralSettings, GraphicalUserInterfaceSettings, JdApi, JdProcess,
    ReconnectSettings, INTERNAL_JD_PORT,
};
use crate::gui::downloads_panel::DownloadsPanel;
use crate::gui::header::{HeaderBar, PAGE_COLLECTOR, PAGE_DOWNLOADS};
use crate::gui::link_grabber_panel::LinkGrabberPanel;
use crate::gui::settings_panel::SettingsPanel;

/// What takes the place of the program once it's closed.
#[derive(Clone, Copy, Debug)]
pub enum Next {
    /// The program again.
    Restart,
    /// JDownloader, with its own window.
    JDownloader,
}

/// How long the tray is waited for to start hidden.
const TRAY_TIMEOUT: Duration = Duration::from_secs(20);

pub static NEXT: Mutex<Option<Next>> = Mutex::new(None);

/// Opens the window to add links with those in `files`, once JDownloader is ready for them.
pub fn open_files(app: &adw::Application, files: &[gio::File]) {
    build_ui(app);
    let files: Vec<String> = files.iter().map(|file| file.uri().to_string()).collect();
    if let Some(window) = app.windows().iter().find_map(|window| window.downcast_ref::<adw::ApplicationWindow>()) {
        gio::prelude::ActionGroupExt::activate_action(window, "open-files", Some(&files.to_variant()));
    }
}

pub fn build_ui(app: &adw::Application) {
    // Opening it again shows the window that there is already.
    if let Some(window) = app.windows().first() {
        window.present();
        return;
    }

    // ── Window + theming ────────────────────────────────────────────────────
    window::setup_icon_theme();
    window::setup_css();

    let is_dev = !env!("CARGO_PKG_VERSION_PRE").is_empty() || cfg!(debug_assertions);

    let window = window::create_main_window(app, is_dev);

    // ── JDownloader API + process ────────────────────────────────────────────
    let jar_path = find_jar();
    let api = Arc::new(JdApi::new(format!("http://localhost:{}", INTERNAL_JD_PORT)));
    let process = Arc::new(Mutex::new(JdProcess::new()));
    end_with_session(app, &api, &process);

    // ── System tray ─────────────────────────────────────────────────────────
    let (tray_tx, tray_rx) = async_channel::unbounded::<tray::TrayMessage>();
    let tray_handle: Arc<Mutex<Option<ksni::blocking::Handle<tray::GDownloaderTray>>>> =
        Arc::new(Mutex::new(None));
    {
        let tray_handle = Arc::clone(&tray_handle);
        std::thread::spawn(move || {
            let start = || {
                ksni::blocking::TrayMethods::spawn_without_dbus_name(tray::GDownloaderTray::new(tray_tx.clone()))
            };
            let mut service = start();
            if autostart::starts_hidden() {
                // When logging in, the tray may come later than this.
                let since = std::time::Instant::now();
                let mut has_indicator = autostart::has_indicator();
                while service.is_err() && !has_indicator && since.elapsed() < TRAY_TIMEOUT {
                    std::thread::sleep(Duration::from_secs(1));
                    service = start();
                    has_indicator = autostart::has_indicator();
                }
                if service.is_err() && !has_indicator {
                    // There would be no way to know that it's open.
                    let _ = tray_tx.try_send(tray::TrayMessage::ShowWindow);
                }
            }
            match service {
                Ok(handle) => {
                    *tray_handle.lock().unwrap() = Some(handle);
                    loop {
                        std::thread::sleep(Duration::from_secs(3600));
                    }
                }
                Err(e) => log::warn!("Failed to start tray icon: {}", e),
            }
        });
    }
    {
        let window = window.clone();
        let api = Arc::clone(&api);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(msg) = tray_rx.recv().await {
                match msg {
                    tray::TrayMessage::ShowWindow => window.present(),
                    tray::TrayMessage::StartDownloads => {
                        let api = api.clone();
                        std::thread::spawn(move || { let _ = api.start_all_downloads(); });
                    }
                    tray::TrayMessage::StopDownloads => {
                        let api = api.clone();
                        std::thread::spawn(move || { let _ = api.stop_all_downloads(); });
                    }
                    tray::TrayMessage::TogglePause => {
                        let api = api.clone();
                        std::thread::spawn(move || { let _ = api.toggle_pause_downloads(); });
                    }
                    tray::TrayMessage::OpenDownloadFolder => {
                        let api = api.clone();
                        spawn::api_call(
                            move || {
                                let folder = GeneralSettings::new(api).get_default_download_folder().unwrap_or_default();
                                // Mirrors JDownloader's own behavior (`OpenDefaultDownloadFolderAction`):
                                // open the folder itself, walking up to the nearest
                                // existing ancestor if it (or a dynamic-tag subpath) doesn't exist yet.
                                let mut path = std::path::PathBuf::from(folder);
                                while !path.as_os_str().is_empty() && !path.exists() {
                                    if !path.pop() {
                                        break;
                                    }
                                }
                                path
                            },
                            |path| {
                                if path.as_os_str().is_empty() {
                                    log::warn!("No download folder configured, can't open it");
                                    return;
                                }
                                let uri = gio::File::for_path(&path).uri();
                                if let Err(e) = gio::AppInfo::launch_default_for_uri(
                                    &uri,
                                    gio::AppLaunchContext::NONE,
                                ) {
                                    log::warn!("Failed to open download folder {:?}: {}", path, e);
                                }
                            },
                        );
                    }
                    tray::TrayMessage::ToggleClipboardMonitoring => {
                        let api = api.clone();
                        std::thread::spawn(move || {
                            let settings = GraphicalUserInterfaceSettings::new(api);
                            if let Ok(current) = settings.get_clipboard_monitored() {
                                let _ = settings.set_clipboard_monitored(!current);
                            }
                        });
                    }
                    tray::TrayMessage::ToggleAutoReconnect => {
                        let api = api.clone();
                        std::thread::spawn(move || {
                            let Ok(status) = api.get_toolbar_status() else { return };
                            let settings = ReconnectSettings::new(api);
                            let _ = settings.set_auto_reconnect_enabled(!status.auto_reconnect);
                        });
                    }
                    tray::TrayMessage::TogglePremium => {
                        let api = api.clone();
                        std::thread::spawn(move || {
                            let Ok(status) = api.get_toolbar_status() else { return };
                            let settings = GeneralSettings::new(api);
                            let _ = settings.set_use_available_accounts(!status.use_premium_accounts);
                        });
                    }
                    tray::TrayMessage::Exit => background::exit(&window),
                }
            }
        });
    }

    // ── Panels ───────────────────────────────────────────────────────────────
    let gui_settings = GraphicalUserInterfaceSettings::new(Arc::clone(&api));
    let download_limits = download_limits::DownloadLimitsCache::new(Arc::clone(&api));
    let downloads = Rc::new(DownloadsPanel::build(
        Arc::clone(&api),
    ));
    let collector = Rc::new(LinkGrabberPanel::build(Arc::clone(&api)));
    let core_dot = core_status::CoreDot::new();
    let settings =
        Rc::new(SettingsPanel::build(Arc::clone(&process), jar_path.clone(), download_limits.clone(), &core_dot.settings_group()));

    // ── Views + header bar ───────────────────────────────────────────────────
    let stack = adw::ViewStack::builder().enable_transitions(true).build();
    stack.set_vexpand(true);
    stack.set_hexpand(true);
    let add_page = |widget: &gtk4::Box, name: &str, title: &str, icon: &str| {
        let page = stack.add_titled(widget, Some(name), title);
        page.set_icon_name(jd_icon::symbolic_name(icon));
    };
    add_page(
        &downloads.widget,
        PAGE_DOWNLOADS,
        tr!("Download").as_ref(),
        icon_key::ICON_DOWNLOAD,
    );
    add_page(
        &collector.widget,
        PAGE_COLLECTOR,
        tr!("Links").as_ref(),
        icon_key::ICON_LINKGRABBER,
    );
    let header = HeaderBar::build(
        &window,
        &stack,
        &downloads.search.bar,
        &collector,
        &download_limits,
    );

    // ── Window actions ───────────────────────────────────────────────────────
    let add_action = |name: &str, activate: Box<dyn Fn()>| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| activate());
        window.add_action(&action);
    };
    add_action("add-links", {
        let window = window.clone();
        let api = Arc::clone(&api);
        Box::new(move || {
            dialogs::AddLinksDialog::show(window.upcast_ref::<gtk4::Window>(), &api, &[]);
        })
    });
    add_action("search", {
        let stack = stack.clone();
        let (in_downloads, in_collector) = (downloads.search.clone(), collector.search.clone());
        Box::new(move || match stack.visible_child_name().as_deref() {
            Some(PAGE_COLLECTOR) => in_collector.open(),
            _ => in_downloads.open(),
        })
    });
    app.set_accels_for_action("win.search", &["<Primary>F"]);
    add_action("settings", {
        let (window, settings) = (window.clone(), settings.clone());
        Box::new(move || settings.present(&window))
    });
    add_action("donate", {
        let window = window.clone();
        Box::new(move || donate::show(&window))
    });
    add_action("about", {
        let window = window.clone();
        Box::new(move || window::show_about(&window))
    });
    add_action("shortcuts", {
        let window = window.clone();
        Box::new(move || header::shortcuts_dialog().present(Some(&window)))
    });
    add_action("exit", {
        let window = window.clone();
        Box::new(move || background::exit(&window))
    });
    app.set_accels_for_action("win.exit", &["<Primary>Q"]);

    // Link grabber context menu.
    let linkgrabber_actions = gio::SimpleActionGroup::new();
    let remove_selected_action = gio::SimpleAction::new("remove", None);
    remove_selected_action.connect_activate({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let store = collector.store.clone();
        let child_stores = collector.child_stores.clone();
        let search = collector.search.clone();
        let view = collector.view.clone();
        move |_, _| {
            let list = downloads_panel::ListKind::Collector;
            downloads_panel::remove_selected(list, &api, &selection, &store, &child_stores, &view, &search);
        }
    });
    linkgrabber_actions.add_action(&remove_selected_action);

    collector.view.insert_action_group("linkgrabber", Some(&linkgrabber_actions));

    let context_menu = context_menu::build(
        downloads_panel::ListKind::Collector,
        &api,
        &collector.shown,
        &collector.rows,
        &collector.details,
        &collector.refresh,
        None,
        "linkgrabber.remove",
    );

    let context_popover = gtk4::PopoverMenu::from_model_full(&context_menu.menu, gtk4::PopoverMenuFlags::NESTED);
    context_popover.set_has_arrow(false);
    context_popover.set_halign(gtk4::Align::Start);
    context_popover.set_parent(&collector.view);

    open_on_rows(&context_popover, &collector.shown, &collector.rows, context_menu.update);

    let collector_key_controller = gtk4::EventControllerKey::new();
    collector_key_controller.connect_key_pressed({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let store = collector.store.clone();
        let child_stores = collector.child_stores.clone();
        let search = collector.search.clone();
        let view = collector.view.clone();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Delete {
                let list = downloads_panel::ListKind::Collector;
                downloads_panel::remove_selected(list, &api, &selection, &store, &child_stores, &view, &search);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    collector.view.add_controller(collector_key_controller);

    // Created here (rather than down by its actual `set_content` use) so
    // the downloads context menu's "Archive(s)" submenu can show toast
    // feedback (e.g. "Validate Archive(s)") — everything below still shares
    // this same outer scope, `toast_overlay` included.
    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_hexpand(true);
    toast_overlay.set_vexpand(true);

    // Downloads context menu.
    let downloads_actions = gio::SimpleActionGroup::new();
    let remove_downloads_action = gio::SimpleAction::new("remove", None);
    remove_downloads_action.connect_activate({
        let api = Arc::clone(&api);
        let selection = downloads.selection.clone();
        let store = downloads.store.clone();
        let child_stores = downloads.child_stores.clone();
        let search = downloads.search.clone();
        let view = downloads.view.clone();
        move |_, _| {
            downloads_panel::remove_selected(downloads_panel::ListKind::Downloads, &api, &selection, &store, &child_stores, &view, &search);
        }
    });
    downloads_actions.add_action(&remove_downloads_action);

    downloads.view.insert_action_group("downloads", Some(&downloads_actions));

    let downloads_archive_menu = archive_menu::ArchiveMenu::build(
        Arc::clone(&api),
        window.clone().upcast::<gtk4::Window>(),
        toast_overlay.clone(),
    );
    downloads.view.insert_action_group("archive", Some(&downloads_archive_menu.actions));
    let downloads_context_menu = context_menu::build(
        downloads_panel::ListKind::Downloads,
        &api,
        &downloads.shown,
        &downloads.rows,
        &downloads.details,
        &downloads.refresh,
        Some(downloads_archive_menu.menu.clone()),
        "downloads.remove",
    );

    let downloads_context_popover = gtk4::PopoverMenu::from_model_full(
        &downloads_context_menu.menu,
        gtk4::PopoverMenuFlags::NESTED,
    );
    downloads_context_popover.set_has_arrow(false);
    downloads_context_popover.set_halign(gtk4::Align::Start);
    downloads_context_popover.set_parent(&downloads.view);
    open_on_rows(&downloads_context_popover, &downloads.shown, &downloads.rows, {
        let (api, selection) = (Arc::clone(&api), downloads.selection.clone());
        move || {
            (downloads_context_menu.update)();
            let (link_ids, package_ids) = downloads_panel::selected_archive_ids(&selection);
            downloads_archive_menu.refresh(&api, link_ids, package_ids);
        }
    });

    let downloads_key_controller = gtk4::EventControllerKey::new();
    downloads_key_controller.connect_key_pressed({
        let api = Arc::clone(&api);
        let selection = downloads.selection.clone();
        let store = downloads.store.clone();
        let child_stores = downloads.child_stores.clone();
        let search = downloads.search.clone();
        let view = downloads.view.clone();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Delete {
                downloads_panel::remove_selected(downloads_panel::ListKind::Downloads, &api, &selection, &store, &child_stores, &view, &search);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    downloads.view.add_controller(downloads_key_controller);

    // Clipboard setup. (`toast_overlay` itself is created earlier, next
    // to the downloads context menu, see its own comment.)
    clipboard::setup(
        &api,
        &header.clipboard,
        &window,
        app,
        &toast_overlay,
        &tray_handle,
    );

    header.wire(
        Arc::clone(&api),
        Rc::clone(&downloads),
        Rc::clone(&collector),
        &stack,
        Arc::clone(&tray_handle),
        &toast_overlay,
    );

    // Refresh loops.
    let notifier = notifications::Notifier::new(&window, app, &toast_overlay);
    downloads.start_refresh(
        Arc::clone(&api),
        app,
        notifier.clone(),
    );
    collector.start_refresh(Arc::clone(&api), notifier.clone());
    pending_jd_dialogs::start(Arc::clone(&api), window.clone(), notifier.clone());
    captchas::start(Arc::clone(&api), window.clone(), notifier.clone());
    accounts_watch::start(Arc::clone(&api), notifier);
    core_dot.count_selected(
        &stack,
        vec![
            (PAGE_DOWNLOADS, downloads.select.clone(), downloads.selection.clone()),
            (PAGE_COLLECTOR, collector.select.clone(), collector.selection.clone()),
        ],
    );

    // Force disabling JDownloader's own delayed (buffered) config
    // writes: running headless auto-enables them, but the only thing
    // that reschedules their flush timer is download/link-collector
    // activity — a plain settings change (e.g. "Max. simultaneous
    // downloads") can sit unflushed until JDownloader exits, and often
    // loses the race against that exit entirely. See
    // `GeneralSettings::set_delay_write_mode`.
    {
        let general_settings = GeneralSettings::new(Arc::clone(&api));
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                if general_settings.is_ready() {
                    let _ = general_settings.set_delay_write_mode("OFF");
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }

    // Restore clipboard monitoring state from JD config on startup.
    {
        let (tx_clip, rx_clip) = async_channel::bounded::<bool>(1);
        let gui_settings_c = gui_settings.clone();
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                if gui_settings_c.is_ready() { break; }
                std::thread::sleep(Duration::from_millis(500));
            }
            if !gui_settings_c.is_ready() { return; }
            let active = gui_settings_c.get_clipboard_monitored().unwrap_or(true);
            let _ = tx_clip.send_blocking(active);
        });
        let clipboard = header.clipboard.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Ok(active) = rx_clip.recv().await {
                clipboard.set_state(&active.to_variant());
            }
        });
    }

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header.widget);
    // Over the margin of the list.
    let content = gtk4::Overlay::builder().child(&stack).build();
    content.add_overlay(&core_dot.widget);
    content.add_overlay(&core_dot.count);
    toolbar_view.set_content(Some(&content));
    let split = with_details(&toolbar_view, &stack, &header.details_btn, &downloads, &collector);

    // The details go over the list when there's no space for both and, in the narrowest
    // windows, take all of it.
    let collapse = |width: f64| {
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            width,
            adw::LengthUnit::Sp,
        ));
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        breakpoint
    };
    window.add_breakpoint(collapse(860.0));
    let view_menu = view_menu(&stack).to_value();
    let narrow = |width: f64| {
        let narrow = collapse(width);
        narrow.add_setter(&split, "min-sidebar-width", Some(&360.0.to_value()));
        narrow.add_setter(&split, "max-sidebar-width", Some(&640.0.to_value()));
        narrow.add_setter(&split, "sidebar-width-fraction", Some(&1.0.to_value()));
        narrow.add_setter(&header.widget, "title-widget", Some(&view_menu));
        // There's no space for it, and a click on a row does the same.
        narrow.add_setter(&header.details_btn, "visible", Some(&false.to_value()));
        narrow
    };
    window.add_breakpoint(narrow(640.0));
    // Then there's no space for the search in the headings of the lists either.
    let narrowest = narrow(520.0);
    let place_searches = |is_own: bool| {
        let searches = [downloads.search.clone(), collector.search.clone()];
        move |_: &adw::Breakpoint| searches.iter().for_each(|search| search.set_own_line(is_own))
    };
    narrowest.connect_apply(place_searches(true));
    narrowest.connect_unapply(place_searches(false));
    window.add_breakpoint(narrowest);

    toast_overlay.set_child(Some(&split));

    // Until JDownloader is ready, the window only tells how the start goes.
    let (tx, rx) = async_channel::bounded::<JdMessage>(32);
    let launch = {
        let (process, tx) = (Arc::clone(&process), tx.clone());
        move || launch_jd(Arc::clone(&process), tx.clone())
    };
    let start_page = Rc::new(window::StartPage::build({
        let launch = launch.clone();
        move || launch()
    }));
    let content = gtk4::Stack::new();
    content.set_transition_type(gtk4::StackTransitionType::Crossfade);
    content.add_named(&start_page.widget, Some("start"));
    content.add_named(&toast_overlay, Some("main"));
    window.set_content(Some(&content));

    // What there is on the window while JDownloader restarts, for nothing to be done meanwhile.
    let blocked: Rc<RefCell<Option<dialogs::WaitDialog>>> = Rc::default();
    let block = {
        let (app, window, blocked) = (app.clone(), window.clone(), blocked.clone());
        move |message: &str| {
            set_accels(&app, false);
            let mut blocked = blocked.borrow_mut();
            if blocked.is_none() {
                *blocked = Some(dialogs::WaitDialog::show(&window, message));
            }
        }
    };
    let restart_jd = {
        let (api, process, block) = (Arc::clone(&api), Arc::clone(&process), block.clone());
        let blocked = blocked.clone();
        move |message: &str| {
            // It may be asked for from a notification, and would interrupt an update.
            if blocked.borrow().is_some() {
                return;
            }
            block(message);
            let (api, process, tx) = (Arc::clone(&api), Arc::clone(&process), tx.clone());
            std::thread::spawn(move || {
                spawn::wait_for_pending(Duration::from_secs(3));
                let exiting = api.system_exit().is_ok();
                if let Ok(mut process) = process.lock() {
                    let _ = process.stop(exiting);
                }
                launch_jd(process, tx);
            });
        }
    };
    add_action("restart-jdownloader", {
        let restart_jd = restart_jd.clone();
        Box::new(move || restart_jd(tr!("Restarting JDownloader…").as_ref()))
    });
    // It installs what it has downloaded when it starts.
    add_action("update-jdownloader", Box::new(move || restart_jd(tr!("Updating JDownloader…").as_ref())));
    add_action("restart", {
        let window = window.clone();
        Box::new(move || {
            *NEXT.lock().unwrap() = Some(Next::Restart);
            background::exit(&window);
        })
    });
    add_action("open-jdownloader", {
        let window = window.clone();
        Box::new(move || {
            let on_confirm = {
                let window = window.clone();
                move || {
                    *NEXT.lock().unwrap() = Some(Next::JDownloader);
                    background::exit(&window);
                }
            };
            dialogs::confirm_open_jdownloader(&window, on_confirm);
        })
    });

    // Those that came before JDownloader was ready.
    let waiting: Rc<RefCell<Vec<gio::File>>> = Rc::default();
    let open_waiting = {
        let (window, content, waiting) = (window.downgrade(), content.downgrade(), waiting.clone());
        let api = Arc::clone(&api);
        move || {
            let Some((window, content)) = window.upgrade().zip(content.upgrade()) else {
                return;
            };
            let is_ready = content.visible_child_name().as_deref() == Some("main");
            if is_ready && !waiting.borrow().is_empty() {
                dialogs::AddLinksDialog::show(window.upcast_ref::<gtk4::Window>(), &api, &waiting.take());
            }
        }
    };
    let open_files = gio::SimpleAction::new("open-files", Some(&Vec::<String>::static_variant_type()));
    open_files.connect_activate({
        let open_waiting = open_waiting.clone();
        move |_, files| {
            let files = files.and_then(|files| files.get::<Vec<String>>()).unwrap_or_default();
            waiting.borrow_mut().extend(files.iter().map(|file| gio::File::for_uri(file)));
            open_waiting();
        }
    });
    window.add_action(&open_files);

    core_dot.watch(Arc::clone(&api), Arc::clone(&process), {
        let (app, content, blocked) = (app.clone(), content.clone(), blocked.clone());
        move |is_replacing| {
            // Otherwise it's already told there.
            if content.visible_child_name().as_deref() != Some("main") {
                return;
            }
            if is_replacing {
                block(tr!("Restarting JDownloader…").as_ref());
            } else if let Some(wait) = blocked.take() {
                wait.close();
                set_accels(&app, true);
            }
        }
    }, {
        let (app, request) = (app.clone(), Cell::new(0));
        move |is_installing| {
            // For the desktop to warn before the session is closed, as it would be left halfway.
            if is_installing {
                request.set(app.inhibit(
                    None::<&gtk4::Window>,
                    gtk4::ApplicationInhibitFlags::LOGOUT,
                    Some(tr!("JDownloader is installing an update").as_ref()),
                ));
            } else if request.get() != 0 {
                app.uninhibit(request.take());
            }
        }
    });
    glib::MainContext::default().spawn_local({
        let (app, window) = (app.clone(), window.clone());
        async move {
            while let Ok(msg) = rx.recv().await {
                match msg {
                    JdMessage::Started => {
                        if let Some(wait) = blocked.take() {
                            wait.close();
                        }
                        start_page.finish();
                        content.set_visible_child_name("main");
                        set_accels(&app, true);
                        crate::jd::my_jdownloader::forget_account();
                        open_waiting();
                    }
                    JdMessage::Error(text) => {
                        if let Some(wait) = blocked.take() {
                            wait.close();
                        }
                        start_page.show_error(&text);
                        content.set_visible_child_name("start");
                        if !window.is_visible() {
                            window.present();
                        }
                    }
                    JdMessage::Status(text, fraction) => {
                        log::info!("{text}");
                        match &*blocked.borrow() {
                            Some(wait) => wait.set_detail(&text),
                            None => start_page.show_progress(&text, fraction),
                        }
                    }
                }
            }
        }
    });

    notifications::setup(app, &window, &stack, &api, {
        let window = window.clone();
        move || settings.present_accounts(&window)
    });

    // For the extension of GNOME Shell.
    let show = gio::SimpleAction::new("show", None);
    show.connect_activate({
        let window = window.clone();
        move |_, _| window.present()
    });
    app.add_action(&show);

    // Close handler.
    background::setup(app, &window);
    window::setup_close_handler(&window, Arc::clone(&api), Arc::clone(&process), move || {
        tray_handle.lock().unwrap().is_some()
    });

    launch();
    if autostart::starts_hidden() {
        // Or it couldn't be closed from the tray before it's shown.
        gtk4::prelude::WidgetExt::realize(&window);
    } else {
        window.present();
    }
}

/// Chooses the view as the switcher of the header bar does, but in much less space: a box
/// with the icon and the name of the current one, which grows to have the other one below.
fn view_menu(stack: &adw::ViewStack) -> gtk4::MenuButton {
    // Of `stack`'s current view or, if `other`, of the one that isn't.
    let name_of_view = |other: bool| {
        let names = gtk4::Stack::new();
        for (page, icon, name) in [
            (PAGE_DOWNLOADS, icon_key::ICON_DOWNLOAD, tr!("Download")),
            (PAGE_COLLECTOR, icon_key::ICON_LINKGRABBER, tr!("Links")),
        ] {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let image = gtk4::Image::new();
            image.set_icon_name(jd_icon::symbolic_name(icon));
            row.append(&image);
            let label = gtk4::Label::builder().label(name.to_string()).xalign(0.0).hexpand(true).build();
            label.add_css_class("heading");
            row.append(&label);
            let arrow = gtk4::Image::from_icon_name("pan-down-symbolic");
            // Only its space, for both to be as wide.
            arrow.set_opacity(if other { 0.0 } else { 1.0 });
            row.append(&arrow);
            names.add_named(&row, Some(page));
        }
        stack
            .bind_property("visible-child-name", &names, "visible-child-name")
            .transform_to(move |_, page: Option<String>| {
                let is_collector = page? == PAGE_COLLECTOR;
                Some(if is_collector != other { PAGE_COLLECTOR } else { PAGE_DOWNLOADS })
            })
            .sync_create()
            .build();
        names
    };
    let button = |names: &gtk4::Stack| gtk4::Button::builder().child(names).css_classes(["flat"]).build();
    let (current, other) = (button(&name_of_view(false)), button(&name_of_view(true)));
    let growing = gtk4::Revealer::builder().child(&other).transition_duration(150).build();
    let both = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    both.append(&current);
    both.append(&growing);

    // Exactly over the button.
    let popover = gtk4::Popover::builder().child(&both).has_arrow(false).build();
    popover.add_css_class("view-menu");
    let menu = gtk4::MenuButton::builder()
        .child(&name_of_view(false))
        .popover(&popover)
        .valign(gtk4::Align::Center)
        .css_classes(["flat", "view-menu-button"])
        .build();
    menu.set_create_popup_func({
        let (popover, both) = (popover.downgrade(), both.downgrade());
        move |menu| {
            if let Some((popover, both)) = popover.upgrade().zip(both.upgrade()) {
                // GTK leaves a pixel between them.
                popover.set_offset(0, -menu.height() - 1);
                both.set_size_request(menu.width(), -1);
            }
        }
    });
    popover.connect_map({
        let growing = growing.downgrade();
        move |_| {
            if let Some(growing) = growing.upgrade() {
                growing.set_reveal_child(true);
            }
        }
    });
    popover.connect_closed(move |_| growing.set_reveal_child(false));
    current.connect_clicked({
        let popover = popover.downgrade();
        move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        }
    });
    other.connect_clicked({
        let (popover, stack) = (popover.downgrade(), stack.downgrade());
        move |_| {
            let Some((popover, stack)) = popover.upgrade().zip(stack.upgrade()) else {
                return;
            };
            popover.popdown();
            let is_collector = stack.visible_child_name().as_deref() == Some(PAGE_COLLECTOR);
            stack.set_visible_child_name(if is_collector { PAGE_DOWNLOADS } else { PAGE_COLLECTOR });
        }
    });
    menu
}

/// The buttons to move the package or link whose details show in the current list, up and
/// down in it.
fn move_buttons(
    stack: &adw::ViewStack,
    downloads: &Rc<DownloadsPanel>,
    collector: &Rc<LinkGrabberPanel>,
) -> [gtk4::Button; 2] {
    let lists = [
        (PAGE_DOWNLOADS, downloads.details.clone(), downloads.shown.clone()),
        (PAGE_COLLECTOR, collector.details.clone(), collector.shown.clone()),
    ];
    let place = {
        let (stack, lists) = (stack.downgrade(), lists.clone());
        move |up| {
            let name = stack.upgrade()?.visible_child_name()?;
            let (_, details, rows) = lists.iter().find(|(page, ..)| *page == name)?;
            Some((rows.next_place(details.shown()?, up)?, rows.mover.clone()))
        }
    };
    let buttons = [(tr!("Move up"), "go-up-symbolic"), (tr!("Move down"), "go-down-symbolic")].map(|(text, icon)| {
        let button = gtk4::Button::from_icon_name(icon);
        button.set_tooltip_text(Some(text.as_ref()));
        button.set_sensitive(false);
        button
    });
    // Once at a time, after all that changes at once has changed.
    let update: Rc<dyn Fn()> = Rc::new({
        let (place, pending) = (place.clone(), Rc::new(Cell::new(false)));
        let buttons = buttons.clone().map(|button| button.downgrade());
        move || {
            if pending.replace(true) {
                return;
            }
            let (place, pending, buttons) = (place.clone(), pending.clone(), buttons.clone());
            glib::idle_add_local_once(move || {
                pending.set(false);
                let [Some(up), Some(down)] = buttons.map(|button| button.upgrade()) else {
                    return;
                };
                let had_focus = up.has_focus() || down.has_focus();
                up.set_sensitive(place(true).is_some());
                down.set_sensitive(place(false).is_some());
                // At the end of the list, for the keyboard not to lose its place.
                if had_focus && !(up.has_focus() && up.is_sensitive() || down.has_focus() && down.is_sensitive()) {
                    let other = if up.is_sensitive() { up } else { down };
                    other.grab_focus();
                }
            });
        }
    });
    for (button, up) in buttons.iter().zip([true, false]) {
        let (place, update) = (place.clone(), update.clone());
        button.connect_clicked(move |_| {
            if let Some((place, mover)) = place(up) {
                mover(place, false);
                update();
            }
        });
    }
    for (_, details, rows) in &lists {
        details.connect_shown({
            let update = update.clone();
            move || update()
        });
        rows.sort.connect_changed({
            let update = update.clone();
            move || update()
        });
        let update = update.clone();
        rows.selection.connect_items_changed(move |_, _, _, _| update());
    }
    stack.connect_visible_child_name_notify(move |_| update());
    buttons
}

/// `content` with the details of what's chosen in the current list at its side, which are
/// shown when the user clicks on a row, and with `button`.
fn with_details(
    content: &adw::ToolbarView,
    stack: &adw::ViewStack,
    button: &gtk4::ToggleButton,
    downloads: &Rc<DownloadsPanel>,
    collector: &Rc<LinkGrabberPanel>,
) -> adw::OverlaySplitView {
    let details = [(PAGE_DOWNLOADS, downloads.details.clone()), (PAGE_COLLECTOR, collector.details.clone())];
    let pages = gtk4::Stack::builder().transition_type(gtk4::StackTransitionType::Crossfade).build();
    for (name, details) in &details {
        pages.add_named(&details.widget, Some(name));
    }
    let title = adw::WindowTitle::new(tr!("Properties").as_ref(), "");
    let bar = adw::HeaderBar::builder().title_widget(&title).build();
    let back = gtk4::Button::from_icon_name("go-previous-symbolic");
    back.set_tooltip_text(Some(tr!("Close").as_ref()));
    bar.pack_start(&back);
    for button in move_buttons(stack, downloads, collector) {
        bar.pack_start(&button);
    }
    let panel = adw::ToolbarView::new();
    panel.add_top_bar(&bar);
    panel.set_content(Some(&pages));
    let split = adw::OverlaySplitView::builder()
        .content(content)
        .sidebar(&panel)
        .sidebar_position(gtk4::PackType::End)
        .min_sidebar_width(320.0)
        .max_sidebar_width(460.0)
        .sidebar_width_fraction(0.34)
        .pin_sidebar(true)
        .show_sidebar(false)
        .build();
    split.bind_property("show-sidebar", button, "active").bidirectional().sync_create().build();
    // Next to the list, there's already the other button.
    split.bind_property("collapsed", &back, "visible").sync_create().build();
    back.connect_clicked({
        let split = split.downgrade();
        move |_| {
            if let Some(split) = split.upgrade() {
                split.set_show_sidebar(false);
            }
        }
    });

    let current = {
        let (stack, details) = (stack.downgrade(), details.clone());
        move || {
            let name = stack.upgrade()?.visible_child_name()?;
            details.iter().find(|(page, _)| *page == name).map(|(_, details)| details.clone())
        }
    };
    let has_details = {
        let current = current.clone();
        move || current().is_some_and(|details| details.shown().is_some())
    };
    for (name, details) in &details {
        let name = *name;
        details.connect_shown({
            let (split, stack) = (split.downgrade(), stack.downgrade());
            let (button, details) = (button.downgrade(), Rc::downgrade(details));
            move || {
                let (Some(split), Some(stack), Some(button), Some(details)) =
                    (split.upgrade(), stack.upgrade(), button.upgrade(), details.upgrade())
                else {
                    return;
                };
                if stack.visible_child_name().as_deref() == Some(name) {
                    let has_details = details.shown().is_some();
                    button.set_sensitive(has_details);
                    split.set_show_sidebar(has_details);
                }
            }
        });
    }
    button.set_sensitive(false);
    stack.connect_visible_child_name_notify({
        let (split, pages, button) = (split.downgrade(), pages.downgrade(), button.downgrade());
        move |stack| {
            let (Some(split), Some(pages), Some(button)) = (split.upgrade(), pages.upgrade(), button.upgrade())
            else {
                return;
            };
            if let Some(name) = stack.visible_child_name() {
                pages.set_visible_child_name(&name);
            }
            button.set_sensitive(has_details());
            if !has_details() {
                split.set_show_sidebar(false);
            }
        }
    });
    split
}

/// Opens `menu` with a secondary click on a row of a list, by holding the primary one, or
/// with the menu key, with that row selected until it closes, unless it already was.
/// `on_open` is called before.
fn open_on_rows(
    menu: &gtk4::PopoverMenu,
    list: &Rc<downloads_panel::ShownRows>,
    rows: &row_click::RowFinder,
    on_open: impl Fn() + 'static,
) {
    // What was selected before the menu was opened on another row.
    let restore_selection: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::default();
    menu.connect_closed({
        let restore_selection = restore_selection.clone();
        move |popover| {
            context_menu::restore_marks(popover);
            let (popover, restore_selection) = (popover.clone(), restore_selection.clone());
            // Later, since what's chosen in the menu is done after it closes.
            glib::idle_add_local_once(move || {
                // It may have been opened again, on another row.
                if popover.is_visible() {
                    return;
                }
                if let Some(restore) = restore_selection.take() {
                    restore();
                }
            });
        }
    });
    context_menu::close_on_outside_clicks(menu);
    let open_at: Rc<dyn Fn(f64, f64)> = Rc::new({
        let (menu, rows, selection) = (menu.clone(), rows.clone(), list.selection.clone());
        move |x, y| {
            if let Some(restore) = restore_selection.take() {
                restore();
            }
            let restore = downloads_panel::select_for_menu(&rows, &selection, x, y);
            restore_selection.replace(restore.map(|restore| Box::new(restore) as Box<dyn Fn()>));
            on_open();
            menu.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            // Once GTK has put the separators of what has changed, or it would be too short.
            let menu = menu.clone();
            glib::idle_add_local_once(move || {
                context_menu::show_icons(&menu);
                menu.popup();
            });
        }
    });
    let click = gtk4::GestureClick::new();
    click.set_button(gtk4::gdk::BUTTON_SECONDARY);
    click.connect_pressed({
        let open_at = open_at.clone();
        move |_, _, x, y| open_at(x, y)
    });
    list.view.add_controller(click);
    let key = gtk4::EventControllerKey::new();
    key.connect_key_pressed({
        let (open_at, view) = (open_at.clone(), list.view.clone());
        move |_, key, _, modifiers| {
            use gtk4::gdk::{Key, ModifierType};
            let is_menu = key == Key::Menu || key == Key::F10 && modifiers.contains(ModifierType::SHIFT_MASK);
            let Some((x, y)) = context_menu::focused_point(&view).filter(|_| is_menu) else {
                return glib::Propagation::Proceed;
            };
            open_at(x, y);
            glib::Propagation::Stop
        }
    });
    list.view.add_controller(key);
    let hold = gtk4::GestureLongPress::new();
    // Before the row, which would select itself when it's released.
    hold.set_propagation_phase(gtk4::PropagationPhase::Capture);
    hold.connect_pressed({
        let rows = rows.clone();
        move |hold, x, y| {
            if rows.clickable(x, y).is_some() {
                hold.set_state(gtk4::EventSequenceState::Claimed);
                open_at(x, y);
            }
        }
    });
    list.view.add_controller(hold);
}

/// Ends the program as usual when it's told to with a signal, instead of at once.
fn quit_on_signals() {
    use glib::ffi::{gboolean, gpointer, GFALSE};
    use std::ffi::{c_int, c_uint};

    const SIGNALS: [c_int; 3] = [1, 2, 15]; // SIGHUP, SIGINT and SIGTERM.
    // The bindings have it in another library.
    unsafe extern "C" {
        fn g_unix_signal_add(
            signal: c_int,
            handler: unsafe extern "C" fn(gpointer) -> gboolean,
            data: gpointer,
        ) -> c_uint;
    }
    unsafe extern "C" fn quit(_: gpointer) -> gboolean {
        if let Some(app) = gio::Application::default() {
            app.quit();
        }
        GFALSE
    }
    for signal in SIGNALS {
        // It's called in the main loop, so it can do anything.
        unsafe { g_unix_signal_add(signal, quit, std::ptr::null_mut()) };
    }
}

/// Closes JDownloader too if the program ends without closing its window, as when the session does.
fn end_with_session(app: &adw::Application, api: &Arc<JdApi>, process: &Arc<Mutex<JdProcess>>) {
    quit_on_signals();
    let (api, process) = (Arc::clone(api), Arc::clone(process));
    app.connect_shutdown(move |_| {
        let Ok(mut process) = process.lock() else { return };
        if !process.is_closed() {
            let exiting = api.system_exit().is_ok();
            let _ = process.close(exiting);
        }
    });
}

/// Starts JDownloader, downloading it first if it's not there.
fn launch_jd(process: Arc<Mutex<JdProcess>>, tx: async_channel::Sender<JdMessage>) {
    let _ = tx.try_send(JdMessage::Status(tr!("Starting JDownloader…").to_string(), -1.0));
    if let Some(path) = find_jar() {
        start_jd(path, process, tx);
        return;
    }
    std::thread::spawn(move || {
        let show = |fraction| {
            let _ = tx.try_send(JdMessage::Status(
                tr!("Downloading JDownloader...").to_string(),
                fraction,
            ));
        };
        show(-1.0);
        let mut last_percent = -1;
        let result = download_jar(|fraction| {
            let percent = (fraction * 100.0) as i32;
            if percent != last_percent {
                last_percent = percent;
                show(fraction);
            }
        });
        match result {
            Ok(path) => start_jd(path, process, tx),
            Err(e) => {
                let text = tr!("Unable to download JDownloader.jar: {}", e).to_string();
                let _ = tx.try_send(JdMessage::Error(text));
            }
        }
    });
}

/// Turns on or off the shortcuts for what needs JDownloader.
fn set_accels(app: &adw::Application, are_on: bool) {
    for (action, accel) in [
        // Matches JDownloader's own `AddLinksAction` accelerator.
        ("win.add-links", "<Primary>L"),
        ("win.settings", "<Primary>comma"),
        ("win.shortcuts", "<Primary>question"),
        ("win.move-top", "<Alt>Home"),
        ("win.move-up", "<Alt>Up"),
        ("win.move-down", "<Alt>Down"),
        ("win.move-bottom", "<Alt>End"),
    ] {
        app.set_accels_for_action(action, if are_on { std::slice::from_ref(&accel) } else { &[] });
    }
}
