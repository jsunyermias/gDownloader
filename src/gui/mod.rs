mod about;
mod accounts_watch;
mod appearance;
pub mod archive_menu;
pub mod autostart;
pub mod captchas;
pub mod cells;
mod background;
mod busy;
mod capabilities;
pub mod clipboard;
pub mod components;
pub mod context_menu;
pub mod core_status;
pub mod spawn;
pub mod details_panel;
mod details_place;
mod editable_title;
pub mod dialogs;
mod devices;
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
mod palette;
pub mod pending_jd_dialogs;
pub mod priority;
pub mod row_click;
mod save_to;
pub mod row_drag;
pub mod settings_panel;
mod shell_extension;
mod unfold;
pub mod remote_icon;
mod shell_api;
pub mod welcome;
mod window;
mod window_scale;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::app::{JdMessage, start_jd};
use crate::jd::{
    self, download_jar, find_jar, GeneralSettings, GraphicalUserInterfaceSettings, JdApi, JdProcess,
};
use crate::gui::details_place::DetailsPlace;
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


pub static NEXT: Mutex<Option<Next>> = Mutex::new(None);

/// Opens the window to add links with those in `files`, once JDownloader is ready for them.
pub fn open_files(app: &adw::Application, files: &[gio::File]) {
    build_ui(app);
    let files: Vec<String> = files.iter().map(|file| file.uri().to_string()).collect();
    if let Some(window) = app.windows().iter().find_map(|window| window.downcast_ref::<adw::ApplicationWindow>()) {
        gio::prelude::ActionGroupExt::activate_action(window, "open-files", Some(&files.to_variant()));
    }
}

/// The version as it's shown: 0.6.1.1 is 0.6.1+1 for Cargo.
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").replace('+', ".")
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

    let is_first_time = welcome::is_needed();
    let is_to_connect = jd::connection::chosen().is_none();

    // ── JDownloader API + process ────────────────────────────────────────────
    let jar_path = find_jar();
    let api = Arc::new(JdApi::new());
    let process = Arc::new(Mutex::new(JdProcess::new()));
    end_with_session(app, &api, &process);
    if let Err(e) = shell_api::register(app) {
        log::warn!("Shell integration unavailable: {e}");
    }

    // ── Panels ───────────────────────────────────────────────────────────────
    let gui_settings = GraphicalUserInterfaceSettings::new(Arc::clone(&api));
    let download_limits = download_limits::DownloadLimitsCache::new(Arc::clone(&api));
    let downloads = Rc::new(DownloadsPanel::build(
        Arc::clone(&api),
    ));
    let collector = Rc::new(LinkGrabberPanel::build(Arc::clone(&api)));
    let core_dot = core_status::CoreDot::new();
    let switcher = devices::Switcher::new(&window);
    let settings =
        Rc::new(SettingsPanel::build(Arc::clone(&process), jar_path.clone(), download_limits.clone(), &core_dot.settings_group(switcher.row())));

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
        &switcher,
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
        Box::new(move || about::show(&window))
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
        let finder = collector.rows.clone();
        move |_, _| {
            let list = downloads_panel::ListKind::Collector;
            downloads_panel::remove_selected(list, &api, &selection, &store, &child_stores, &view, &search, &finder);
        }
    });
    linkgrabber_actions.add_action(&remove_selected_action);

    collector.view.insert_action_group("linkgrabber", Some(&linkgrabber_actions));

    // Here for the submenus about the archives to show what they find.
    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_hexpand(true);
    toast_overlay.set_vexpand(true);
    spawn::on_failed({
        let (window, toasts, limits) = (window.downgrade(), toast_overlay.downgrade(), download_limits.clone());
        let shown = Rc::new(std::cell::Cell::new(false));
        move || {
            limits.reload();
            // Over the dialog where it was changed, if any.
            let dialog = window.upgrade().and_then(|window| window.visible_dialog()).and_then(|dialog| dialog.child());
            let over = dialog.and_downcast::<adw::ToastOverlay>().or_else(|| toasts.upgrade());
            if let Some(over) = over.filter(|_| !shown.replace(true)) {
                let toast = adw::Toast::new(tr!("JDownloader hasn't made the last change").as_ref());
                let shown = shown.clone();
                toast.connect_dismissed(move |_| shown.set(false));
                over.add_toast(toast);
            }
        }
    });

    let collector_archive_menu = archive_menu::ArchiveMenu::build(
        downloads_panel::ListKind::Collector,
        Arc::clone(&api),
        window.clone().upcast::<gtk4::Window>(),
        toast_overlay.clone(),
    );
    collector.view.insert_action_group("archive", Some(&collector_archive_menu.actions));
    let context_menu = context_menu::build(
        downloads_panel::ListKind::Collector,
        &api,
        &collector.shown,
        &collector.rows,
        &collector.details,
        &collector.refresh,
        Some(collector_archive_menu.menu.clone()),
        "linkgrabber.remove",
    );

    let context_popover = gtk4::PopoverMenu::from_model_full(&context_menu.menu, gtk4::PopoverMenuFlags::NESTED);
    context_popover.set_has_arrow(false);
    context_popover.set_halign(gtk4::Align::Start);
    context_popover.set_parent(&collector.view);

    open_on_rows(&context_popover, &collector.shown, &collector.rows, {
        let (api, selection) = (Arc::clone(&api), collector.selection.clone());
        move || {
            (context_menu.update)();
            let (link_ids, package_ids) = downloads_panel::selected_archive_ids(&selection);
            collector_archive_menu.refresh(&api, link_ids, package_ids);
        }
    });

    let collector_key_controller = gtk4::EventControllerKey::new();
    collector_key_controller.connect_key_pressed({
        let api = Arc::clone(&api);
        let selection = collector.selection.clone();
        let store = collector.store.clone();
        let child_stores = collector.child_stores.clone();
        let search = collector.search.clone();
        let view = collector.view.clone();
        let finder = collector.rows.clone();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Delete {
                let list = downloads_panel::ListKind::Collector;
                downloads_panel::remove_selected(list, &api, &selection, &store, &child_stores, &view, &search, &finder);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    collector.view.add_controller(collector_key_controller);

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
        let finder = downloads.rows.clone();
        move |_, _| {
            downloads_panel::remove_selected(downloads_panel::ListKind::Downloads, &api, &selection, &store, &child_stores, &view, &search, &finder);
        }
    });
    downloads_actions.add_action(&remove_downloads_action);

    downloads.view.insert_action_group("downloads", Some(&downloads_actions));

    let downloads_archive_menu = archive_menu::ArchiveMenu::build(
        downloads_panel::ListKind::Downloads,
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
        let finder = downloads.rows.clone();
        move |_, key, _, _| {
            if key == gtk4::gdk::Key::Delete {
                downloads_panel::remove_selected(downloads_panel::ListKind::Downloads, &api, &selection, &store, &child_stores, &view, &search, &finder);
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
    );

    header.wire(
        Arc::clone(&api),
        Rc::clone(&downloads),
        Rc::clone(&collector),
        &stack,
        &toast_overlay,
    );

    // Refresh loops.
    let notifier = notifications::Notifier::new(&window, app, &toast_overlay);
    downloads.start_refresh(
        Arc::clone(&api),
        app,
        notifier.clone(),
        {
            let core_dot = core_dot.clone();
            move |speed| core_dot.show_speed(speed)
        },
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
        let load = move || {
            let general_settings = general_settings.clone();
            std::thread::spawn(move || {
                // However long it takes to start.
                while !general_settings.is_ready() || general_settings.set_delay_write_mode("OFF").is_err() {
                    std::thread::sleep(Duration::from_millis(500));
                }
            });
        };
        load();
        devices::on_change(load);
    }

    // Restore clipboard monitoring state from JD config on startup.
    {
        let (tx_clip, rx_clip) = async_channel::bounded::<bool>(1);
        let gui_settings_c = gui_settings.clone();
        std::thread::spawn(move || {
            let active = loop {
                if gui_settings_c.is_ready() {
                    if let Ok(active) = gui_settings_c.get_clipboard_monitored() {
                        break active;
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            };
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
    content.add_overlay(&core_dot.notes);
    let place = with_details(&toolbar_view, &content, &stack, &header.details_btn, &downloads, &collector);

    let split = place.split.clone();

    // First, for the others to count more.
    window.add_breakpoint(adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        details_place::WIDE,
        adw::LengthUnit::Sp,
    )));
    // When they're beside the list, the details go over it when there's no space for both and, in the narrowest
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
    let narrower = narrow(640.0);
    window.add_breakpoint(narrower.clone());
    // Then there's no space for the search in the headings of the lists either.
    let narrowest = narrow(520.0);
    let place_searches = |is_own: bool| {
        let searches = [downloads.search.clone(), collector.search.clone()];
        move |_: &adw::Breakpoint| searches.iter().for_each(|search| search.set_own_line(is_own))
    };
    narrowest.connect_apply(place_searches(true));
    narrowest.connect_unapply(place_searches(false));
    window.add_breakpoint(narrowest.clone());
    details_place::follow_space(&place, &window, vec![narrower, narrowest]);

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
    busy::set_up(&window, {
        let app = app.clone();
        move |is_blocked| set_accels(&app, !is_blocked)
    });
    let restart_jd = {
        let (api, process, block) = (Arc::clone(&api), Arc::clone(&process), block.clone());
        let blocked = blocked.clone();
        move |message: &str| {
            // It may be asked for from a notification, and would interrupt an update.
            if jd::connection::is_remote() || blocked.borrow().is_some() {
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
            if jd::connection::is_remote() {
                // Use the desktop URI handler, independent of the private captcha browser.
                gtk4::UriLauncher::new(dialogs::my_jdownloader_dialog::SITE).launch(
                    Some(&window), gio::Cancellable::NONE, |result| {
                        if let Err(e) = result {
                            spawn::failed("opening MyJDownloader", e.to_string());
                        }
                    },
                );
                return;
            }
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
    switcher.connect_switched({
        let (app, api, limits) = (app.clone(), Arc::clone(&api), download_limits.clone());
        let lists = [
            downloads.shown.clone(),
            collector.shown.clone(),
        ];
        move || {
            for shown in &lists {
                shown.set(Vec::new(), Vec::new());
            }
            crate::jd::my_jdownloader::forget_account();
            limits.reload();
            let api = Arc::clone(&api);
            std::thread::spawn(move || capabilities::refresh(&api));
            shell_api::tell_device_changed(&app);
        }
    });
    let choose_connection = {
        let (content, launch) = (content.downgrade(), launch.clone());
        move || {
            let Some(content) = content.upgrade() else { return };
            if let Some(old) = content.child_by_name("connection") {
                content.remove(&old);
            }
            let (weak, launch) = (content.downgrade(), launch.clone());
            let page = welcome::build_connection(move || {
                if let Some(content) = weak.upgrade() {
                    content.set_visible_child_name("start");
                }
                launch();
            });
            content.add_named(&page, Some("connection"));
            content.set_visible_child_name("connection");
        }
    };
    // Keep the saved choice until the user confirms a new one in the same window.
    start_page.change_connection.connect_clicked({
        let choose_connection = choose_connection.clone();
        move |_| choose_connection()
    });
    glib::MainContext::default().spawn_local({
        let (app, window, content) = (app.clone(), window.clone(), content.clone());
        let choose_connection = choose_connection.clone();
        let limits = download_limits.clone();
        let log_in = {
            let (content, launch) = (content.downgrade(), launch.clone());
            move || {
                welcome::end();
                if let Some(content) = content.upgrade() {
                    content.set_visible_child_name("start");
                }
                launch();
            }
        };
        async move {
            while let Ok(msg) = rx.recv().await {
                match msg {
                    JdMessage::Login(path) => {
                        if let Some(wait) = blocked.take() {
                            wait.close();
                        }
                        choose_connection();
                        window.present();
                        dialogs::log_in_dialog(&window, path, log_in.clone());
                    }
                    JdMessage::Started => {
                        if let Some(wait) = blocked.take() {
                            wait.close();
                        }
                        for name in ["restart-jdownloader", "update-jdownloader", "check-updates"] {
                            if let Some(action) = window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                                action.set_enabled(!jd::connection::is_remote());
                            }
                        }
                        start_page.finish();
                        content.set_visible_child_name("main");
                        set_accels(&app, true);
                        crate::jd::my_jdownloader::forget_account();
                        limits.reload();
                        open_waiting();
                        if jd::connection::is_remote() {
                            // Logging in may take longer than what is waited for at the start.
                            devices::changed();
                            switcher.refresh();
                            busy::until_updated(|| ());
                        }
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
    window::setup_close_handler(&window, Arc::clone(&api), Arc::clone(&process));

    if is_first_time {
        let page = welcome::build({
            let content = content.downgrade();
            move || {
                if let Some(content) = content.upgrade() {
                    content.set_visible_child_name("start");
                }
                launch();
            }
        });
        content.add_named(&page, Some("welcome"));
        content.set_visible_child_name("welcome");
    } else if is_to_connect {
        choose_connection();
    } else {
        launch();
    }
    std::thread::spawn(|| {
        if let Err(e) = shell_extension::keep_up() {
            log::warn!("The extension for GNOME Shell couldn't be updated: {e:#}");
        }
    });
    if autostart::starts_hidden() && !is_first_time && !is_to_connect {
        // Or it couldn't be closed before it's shown.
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

/// `content` with the details of what's chosen in the current list beside or below it, which are
/// shown when the user clicks on a row, and with `button`.
fn with_details(
    window: &adw::ToolbarView,
    content: &gtk4::Overlay,
    stack: &adw::ViewStack,
    button: &gtk4::ToggleButton,
    downloads: &Rc<DownloadsPanel>,
    collector: &Rc<LinkGrabberPanel>,
) -> Rc<DetailsPlace> {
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
    let place = DetailsPlace::new(
        window,
        content,
        (panel, bar, back),
        button,
        (&pages, details.iter().map(|(_, details)| details.clone()).collect()),
    );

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
            let stack = stack.downgrade();
            let (button, details) = (button.downgrade(), Rc::downgrade(details));
            move || {
                let (Some(stack), Some(button), Some(details)) =
                    (stack.upgrade(), button.upgrade(), details.upgrade())
                else {
                    return;
                };
                if stack.visible_child_name().as_deref() == Some(name) {
                    let has_details = details.shown().is_some();
                    button.set_sensitive(has_details);
                    button.set_active(has_details);
                }
            }
        });
    }
    button.set_sensitive(false);
    stack.connect_visible_child_name_notify({
        let (pages, button) = (pages.downgrade(), button.downgrade());
        move |stack| {
            let (Some(pages), Some(button)) = (pages.upgrade(), button.upgrade()) else {
                return;
            };
            if let Some(name) = stack.visible_child_name() {
                pages.set_visible_child_name(&name);
            }
            button.set_sensitive(has_details());
            if !has_details() {
                button.set_active(false);
            }
        }
    });
    follow_keyboard(
        &place.split,
        button,
        stack,
        [
            (PAGE_DOWNLOADS, downloads.rows.clone(), downloads.details.clone()),
            (PAGE_COLLECTOR, collector.rows.clone(), collector.details.clone()),
        ],
    );
    place
}

/// While the details are in sight, they're those of the row that the keyboard goes to.
fn follow_keyboard(
    window: &adw::OverlaySplitView,
    button: &gtk4::ToggleButton,
    stack: &adw::ViewStack,
    lists: [(&'static str, row_click::RowFinder, Rc<details_panel::Details>); 2],
) {
    // Not at once, or going through the list by holding a key would read all of them.
    const DELAY: Duration = Duration::from_millis(120);
    let key = gtk4::EventControllerKey::new();
    // Before the list, to know where the focus was.
    key.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::default();
    let left: Rc<RefCell<Option<gtk4::TreeListRow>>> = Rc::default();
    let (weak_button, stack) = (button.downgrade(), stack.downgrade());
    key.connect_key_pressed(move |_, _, _, _| {
        let (Some(button), Some(stack)) = (weak_button.upgrade(), stack.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        let page = stack.visible_child_name();
        let Some((_, rows, details)) = lists.iter().find(|(name, ..)| page.as_deref() == Some(*name)) else {
            return glib::Propagation::Proceed;
        };
        if !button.is_active() {
            return glib::Propagation::Proceed;
        }
        match pending.take() {
            // The one before the first of several keys.
            Some(pending) => pending.remove(),
            None => {
                left.replace(rows.focused());
            }
        }
        let source = glib::timeout_add_local_once(DELAY, {
            let (rows, details, button) = (rows.clone(), Rc::downgrade(details), button.downgrade());
            let (pending, left) = (pending.clone(), left.clone());
            move || {
                pending.take();
                let left = left.take();
                let (Some(details), Some(button)) = (details.upgrade(), button.upgrade()) else { return };
                if let Some(row) = rows.focused().filter(|row| button.is_active() && left.as_ref() != Some(row)) {
                    details.open(&row);
                }
            }
        });
        pending.set(Some(source));
        glib::Propagation::Proceed
    });
    window.add_controller(key);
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
                context_menu::go_back_from_submenus(&menu);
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
        if jd::connection::is_remote() {
            jd::api::direct::remote::clear();
            return;
        }
        let Ok(mut process) = process.lock() else { return };
        if !process.is_closed() {
            let exiting = api.system_exit().is_ok();
            let _ = process.close(exiting);
        }
    });
}

/// Starts JDownloader, downloading it first if it's not there.
fn launch_jd(process: Arc<Mutex<JdProcess>>, tx: async_channel::Sender<JdMessage>) {
    if jd::connection::is_remote() {
        let message = if jd::api::direct::remote::device_name().is_some() {
            JdMessage::Started
        } else {
            JdMessage::Login(None)
        };
        let _ = tx.try_send(message);
        return;
    }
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
