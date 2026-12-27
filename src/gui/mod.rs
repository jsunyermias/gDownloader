pub mod archive_menu;
pub mod cells;
pub mod clipboard;
pub mod components;
pub mod spawn;
pub mod dialogs;
pub mod donate;
pub mod download_limits;
pub mod favicon;
pub mod header;
pub mod downloads_panel;
pub mod downloads_search;
pub mod downloads_sort;
pub mod fields;
pub mod file_hash;
pub mod jd_icon;
pub mod icon_key;
pub mod link_grabber_panel;
pub mod link_tags;
pub mod menus;
pub mod notifications;
pub mod overview_panel;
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

use std::cell::RefCell;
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

    // ── System tray ─────────────────────────────────────────────────────────
    let (tray_tx, tray_rx) = async_channel::unbounded::<tray::TrayMessage>();
    let tray_handle: Arc<Mutex<Option<ksni::blocking::Handle<tray::GDownloaderTray>>>> =
        Arc::new(Mutex::new(None));
    {
        let tray_handle = Arc::clone(&tray_handle);
        std::thread::spawn(move || {
            let service = ksni::blocking::TrayMethods::spawn_without_dbus_name(
                tray::GDownloaderTray::new(tray_tx),
            );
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
                    tray::TrayMessage::Exit => window.close(),
                }
            }
        });
    }

    // ── Panels ───────────────────────────────────────────────────────────────
    let gui_settings = GraphicalUserInterfaceSettings::new(Arc::clone(&api));
    let download_limits = download_limits::DownloadLimitsCache::new(Arc::clone(&api));
    let downloads = Rc::new(DownloadsPanel::build(
        Arc::clone(&api),
        gui_settings.clone(),
    ));
    let collector = Rc::new(LinkGrabberPanel::build(Arc::clone(&api), gui_settings.clone()));
    let settings =
        SettingsPanel::build(Arc::clone(&process), jar_path.clone(), download_limits);

    // ── Views + header bar ───────────────────────────────────────────────────
    let stack = adw::ViewStack::new();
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
        tr!("Link Collector").as_ref(),
        icon_key::ICON_LINKGRABBER,
    );
    let header = HeaderBar::build(
        &window,
        &stack,
        &downloads.search.bar,
        &downloads.view_options,
        &collector.view_options,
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
            dialogs::AddLinksDialog::show(window.upcast_ref::<gtk4::Window>(), &api);
        })
    });
    for (name, deep) in [("paste-links", false), ("paste-links-deep", true)] {
        let api = Arc::clone(&api);
        add_action(name, Box::new(move || link_grabber_panel::paste_links(api.clone(), deep)));
    }
    add_action("search", {
        let (stack, search) = (stack.clone(), downloads.search.clone());
        Box::new(move || {
            if stack.visible_child_name().as_deref() == Some(PAGE_DOWNLOADS) {
                search.open();
            }
        })
    });
    app.set_accels_for_action("win.search", &["<Primary>F"]);
    add_action("settings", {
        let window = window.clone();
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
    #[allow(deprecated)]
    window.set_help_overlay(Some(&header::shortcuts_window()));
    add_action("exit", {
        let window = window.clone();
        Box::new(move || window.close())
    });
    app.set_accels_for_action("win.exit", &["<Primary>Q"]);

    // Link grabber context menu.
    let linkgrabber_actions = gio::SimpleActionGroup::new();
    let start_selected_action = gio::SimpleAction::new("start", None);
    start_selected_action.connect_activate({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let child_stores = collector.child_stores.clone();
        move |_, _| {
            // Mirrors `remove_selected`: a selected package row expands to
            // every link it contains, not just individually selected links.
            let uuids = link_grabber_panel::selected_uuids(&selection, &child_stores);
            let ids: Vec<u64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
            if !ids.is_empty() {
                let api = api.clone();
                std::thread::spawn(move || { let _ = api.start_linkgrabber_downloads(&ids); });
            }
        }
    });
    linkgrabber_actions.add_action(&start_selected_action);

    let start_all_action = gio::SimpleAction::new("start-all", None);
    start_all_action.connect_activate({
        let api = Arc::clone(&api);
        let child_stores = collector.child_stores.clone();
        move |_, _| {
            // `api.start_all_downloads()` resumes the *existing* download
            // list (`/toolbar/startDownloads`); it has no effect on links
            // still sitting in the link grabber. Push every link grabber
            // link through `linkcollector/startDownloads` instead.
            let uuids = link_grabber_panel::all_uuids(&child_stores);
            let ids: Vec<u64> = uuids.iter().filter_map(|u| u.parse().ok()).collect();
            if !ids.is_empty() {
                let api = api.clone();
                std::thread::spawn(move || { let _ = api.start_linkgrabber_downloads(&ids); });
            }
        }
    });
    linkgrabber_actions.add_action(&start_all_action);

    let remove_selected_action = gio::SimpleAction::new("remove", None);
    remove_selected_action.connect_activate({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let store = collector.store.clone();
        let child_stores = collector.child_stores.clone();
        let view = collector.view.clone();
        move |_, _| {
            link_grabber_panel::remove_selected(&api, &selection, &store, &child_stores, &view);
        }
    });
    linkgrabber_actions.add_action(&remove_selected_action);

    collector.view.insert_action_group("linkgrabber", Some(&linkgrabber_actions));

    let context_menu = gio::Menu::new();
    header::append_move_section(&context_menu);
    let linkgrabber_add_section = gio::Menu::new();
    linkgrabber_add_section.append(Some(tr!("Add New Links").as_ref()), Some("win.add-links"));
    linkgrabber_add_section
        .append(Some(tr!("Start Downloads").as_ref()), Some("linkgrabber.start"));
    linkgrabber_add_section
        .append(Some(tr!("Start All Downloads").as_ref()), Some("linkgrabber.start-all"));
    context_menu.append_section(None, &linkgrabber_add_section);
    let linkgrabber_delete_section = gio::Menu::new();
    linkgrabber_delete_section
        .append(Some(tr!("Delete").as_ref()), Some("linkgrabber.remove"));
    context_menu.append_section(None, &linkgrabber_delete_section);

    let context_popover = gtk4::PopoverMenu::from_model(Some(&context_menu));
    context_popover.set_has_arrow(false);
    context_popover.set_halign(gtk4::Align::Start);
    context_popover.set_parent(&collector.view);

    let gesture = gtk4::GestureClick::new();
    gesture.set_button(gtk4::gdk::BUTTON_SECONDARY);
    gesture.connect_pressed({
        let popover = context_popover.clone();
        move |_, _, x, y| {
            popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        }
    });
    collector.view.add_controller(gesture);

    let collector_key_controller = gtk4::EventControllerKey::new();
    collector_key_controller.connect_key_pressed({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let store = collector.store.clone();
        let child_stores = collector.child_stores.clone();
        let view = collector.view.clone();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Delete {
                link_grabber_panel::remove_selected(&api, &selection, &store, &child_stores, &view);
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
            downloads_panel::remove_selected(&api, &selection, &store, &child_stores, &view, &search);
        }
    });
    downloads_actions.add_action(&remove_downloads_action);

    downloads.view.insert_action_group("downloads", Some(&downloads_actions));

    let downloads_context_menu = gio::Menu::new();
    header::append_move_section(&downloads_context_menu);
    let downloads_archive_menu = archive_menu::ArchiveMenu::build(
        Arc::clone(&api),
        window.clone().upcast::<gtk4::Window>(),
        toast_overlay.clone(),
    );
    downloads.view.insert_action_group("archive", Some(&downloads_archive_menu.actions));
    let downloads_link_section = gio::Menu::new();
    downloads_link_section
        .append_submenu(Some(tr!("Archive(s)").as_ref()), &downloads_archive_menu.menu);
    downloads_context_menu.append_section(None, &downloads_link_section);
    let downloads_delete_section = gio::Menu::new();
    downloads_delete_section.append(Some(tr!("Delete").as_ref()), Some("downloads.remove"));
    downloads_context_menu.append_section(None, &downloads_delete_section);

    let downloads_context_popover = gtk4::PopoverMenu::from_model_full(
        &downloads_context_menu,
        gtk4::PopoverMenuFlags::NESTED,
    );
    downloads_context_popover.set_has_arrow(false);
    downloads_context_popover.set_halign(gtk4::Align::Start);
    downloads_context_popover.set_parent(&downloads.view);
    // What was selected before the menu was opened on another row.
    let restore_selection: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::default();
    downloads_context_popover.connect_closed({
        let restore_selection = restore_selection.clone();
        move |popover| {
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
    let downloads_gesture = gtk4::GestureClick::new();
    downloads_gesture.set_button(gtk4::gdk::BUTTON_SECONDARY);
    downloads_gesture.connect_pressed({
        let popover = downloads_context_popover.clone();
        let api = Arc::clone(&api);
        let downloads = downloads.clone();
        let selection = downloads.selection.clone();
        move |_, _, x, y| {
            if let Some(restore) = restore_selection.take() {
                restore();
            }
            let restore = downloads_panel::select_for_menu(&downloads, x, y);
            restore_selection.replace(restore.map(|restore| Box::new(restore) as Box<dyn Fn()>));
            let (link_ids, package_ids) = downloads_panel::selected_archive_ids(&selection);
            downloads_archive_menu.refresh(&api, link_ids, package_ids);
            popover.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        }
    });
    downloads.view.add_controller(downloads_gesture);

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
                downloads_panel::remove_selected(&api, &selection, &store, &child_stores, &view, &search);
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
        &stack,
        &tray_handle,
    );

    header.wire(
        Arc::clone(&api),
        Rc::clone(&downloads),
        Rc::clone(&collector),
        &stack,
        Arc::clone(&tray_handle),
    );

    // Refresh loops.
    downloads.start_refresh(
        Arc::clone(&api),
        window.clone(),
        app.clone(),
        toast_overlay.clone(),
    );
    collector.start_refresh(Arc::clone(&api));
    pending_jd_dialogs::start(Arc::clone(&api), window.clone());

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

    // When the window is narrow for the size of the text, which takes large
    // text, the view switcher moves from the header to a bar at the bottom.
    let switcher_bar = adw::ViewSwitcherBar::new();
    switcher_bar.set_stack(Some(&stack));

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header.widget);
    toolbar_view.set_content(Some(&stack));
    toolbar_view.add_bottom_bar(&switcher_bar);

    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        700.0,
        adw::LengthUnit::Sp,
    ));
    narrow.add_setter(&switcher_bar, "reveal", Some(&true.to_value()));
    narrow.add_setter(
        &header.widget,
        "title-widget",
        Some(&adw::WindowTitle::new("gJDownloader", "").to_value()),
    );
    window.add_breakpoint(narrow);

    toast_overlay.set_child(Some(&toolbar_view));

    // Until JDownloader is ready, the window only tells how the start goes.
    let (tx, rx) = async_channel::bounded::<JdMessage>(32);
    let launch = {
        let process = Arc::clone(&process);
        move || launch_jd(Arc::clone(&process), tx.clone())
    };
    let start_page = window::StartPage::build({
        let launch = launch.clone();
        move || launch()
    });
    let content = gtk4::Stack::new();
    content.set_transition_type(gtk4::StackTransitionType::Crossfade);
    content.add_named(&start_page.widget, Some("start"));
    content.add_named(&toast_overlay, Some("main"));
    window.set_content(Some(&content));

    glib::MainContext::default().spawn_local({
        let app = app.clone();
        async move {
            while let Ok(msg) = rx.recv().await {
                match msg {
                    JdMessage::Started => {
                        start_page.finish();
                        content.set_visible_child_name("main");
                        set_accels(&app);
                    }
                    JdMessage::Error(text) => start_page.show_error(&text),
                    JdMessage::Status(text, fraction) => {
                        log::info!("{text}");
                        start_page.show_progress(&text, fraction);
                    }
                }
            }
        }
    });

    // Close handler.
    window::setup_close_handler(&window, Arc::clone(&api), Arc::clone(&process));

    launch();
    window.present();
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

/// The shortcuts for what needs JDownloader.
fn set_accels(app: &adw::Application) {
    for (action, accel) in [
        // Matches JDownloader's own `AddLinksAction` accelerator.
        ("win.add-links", "<Primary>L"),
        ("win.settings", "<Primary>comma"),
        ("win.show-help-overlay", "<Primary>question"),
        ("win.move-top", "<Alt>Home"),
        ("win.move-up", "<Alt>Up"),
        ("win.move-down", "<Alt>Down"),
        ("win.move-bottom", "<Alt>End"),
    ] {
        app.set_accels_for_action(action, &[accel]);
    }
}
