use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::downloads_panel::DownloadsPanel;
use crate::gui::icon_key;
use crate::gui::jd_icon;
use crate::gui::link_grabber_panel::LinkGrabberPanel;
use crate::gui::spawn;
use crate::jd::{
    GeneralSettings, GraphicalUserInterfaceSettings, JdApi, ReconnectSettings, SilentModeSettings,
};

/// Names of the two pages of the main `adw::ViewStack`.
pub const PAGE_DOWNLOADS: &str = "downloads";
pub const PAGE_COLLECTOR: &str = "collector";

/// The window's single header bar: add links and download controls on the
/// left, the view switcher in the middle, the tools menu and the main menu on
/// the right.
///
/// JDownloader's remaining toolbar buttons live here as `win.*` actions
/// instead: the on/off ones, reconnect and update check are in the tools
/// menu, and the "move
/// package" ones are in both lists' context menus (and on Alt+Up/Down/
/// Home/End).
pub struct HeaderBar {
    pub widget: adw::HeaderBar,

    start_btn: gtk4::Button,
    stop_btn: gtk4::Button,
    pause_btn: gtk4::ToggleButton,
    update_btn: gtk4::Button,

    pub clipboard: gio::SimpleAction,
    premium: gio::SimpleAction,
    silent_mode: gio::SimpleAction,
    auto_reconnect: gio::SimpleAction,
    reconnect: gio::SimpleAction,
    check_updates: gio::SimpleAction,
    move_actions: [(gio::SimpleAction, MoveDir); 4],
}

/// Which package list a move action should act on: whichever view is
/// currently showing, mirroring JDownloader's own `MoveUpAction`/etc.
/// (`AbstractMoveAction#onGuiMainTabSwitch`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ActivePanel {
    Downloads,
    Collector,
}

#[derive(Clone, Copy)]
enum MoveDir {
    Top,
    Up,
    Down,
    Bottom,
}

/// An on/off action. Its state changes through `change-state` when the user
/// activates it, and through a plain `set_state` when a status poll reports
/// JDownloader's current value, so handlers connected to `change-state` only
/// ever see user input.
fn toggle_action(name: &str) -> gio::SimpleAction {
    gio::SimpleAction::new_stateful(name, None, &false.to_variant())
}

/// Current value of an on/off action.
pub fn is_on(action: &gio::SimpleAction) -> bool {
    action.state().and_then(|s| s.get::<bool>()).unwrap_or(false)
}

fn icon_button(icon: &str, tooltip: &str) -> gtk4::Button {
    let btn = gtk4::Button::new();
    btn.set_child(Some(&gtk4::Image::from_gicon(&jd_icon::resolve(icon))));
    btn.set_tooltip_text(Some(tooltip));
    btn.add_css_class("flat");
    btn
}

/// Keeps the button of the main menu above one of those at the end of the heading of
/// the downloads, whatever buttons the window has: the last one if there's just the
/// one to close it, the one before that if there's also another, and so on.
fn keep_above_list_buttons(header: &adw::HeaderBar, menu_btn: &gtk4::MenuButton) {
    /// From the end of the window to the middle of the last one of them.
    const LAST: i32 = 78;
    /// Between two of them.
    const STEP: i32 = 41;
    /// From the buttons of the window to the middle of that of the menu, and from the
    /// end of the window to its buttons.
    const AROUND: i32 = 6 + 17 + 6;

    fn window_controls(widget: &gtk4::Widget) -> Option<gtk4::WindowControls> {
        if let Some(controls) = widget.downcast_ref::<gtk4::WindowControls>() {
            return (controls.side() == gtk4::PackType::End).then(|| controls.clone());
        }
        std::iter::successors(widget.first_child(), |child| child.next_sibling())
            .find_map(|child| window_controls(&child))
    }

    let update = {
        let (header, menu_btn) = (header.downgrade(), menu_btn.downgrade());
        move || {
            let Some((header, menu_btn)) = header.upgrade().zip(menu_btn.upgrade()) else {
                return;
            };
            let controls = window_controls(header.upcast_ref());
            let controls = controls.map_or(0, |controls| controls.measure(gtk4::Orientation::Horizontal, -1).1);
            let middle = AROUND + controls;
            let above = (LAST..).step_by(STEP as usize).find(|above| *above >= middle);
            menu_btn.set_margin_end(above.map_or(0, |above| above - middle));
        }
    };
    menu_btn.connect_map({
        let update = update.clone();
        move |_| update()
    });
    menu_btn.settings().connect_gtk_decoration_layout_notify(move |_| {
        // Once the buttons have changed.
        glib::idle_add_local_once(update.clone());
    });
}

/// The main menu. `view_options` is for the options of the current view.
fn main_menu(view_options: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, view_options);

    let updates = gio::Menu::new();
    updates.append(Some(tr!("Check for updates").as_ref()), Some("win.check-updates"));
    updates.append(Some(tr!("Donate").as_ref()), Some("win.donate"));
    menu.append_section(None, &updates);

    let app = gio::Menu::new();
    app.append(Some(tr!("Settings").as_ref()), Some("win.settings"));
    app.append(Some(tr!("Keyboard Shortcuts").as_ref()), Some("win.show-help-overlay"));
    app.append(Some(tr!("About gJDownloader").as_ref()), Some("win.about"));
    menu.append_section(None, &app);
    menu
}

fn tools_menu() -> gio::Menu {
    let toggles = gio::Menu::new();
    for (label, action) in [
        (tr!("Clipboard monitoring"), "win.clipboard-monitoring"),
        (tr!("Use premium accounts"), "win.use-premium"),
        (tr!("Silent mode"), "win.silent-mode"),
        (tr!("Auto reconnect"), "win.auto-reconnect"),
    ] {
        toggles.append(Some(label.as_ref()), Some(action));
    }
    let reconnect = gio::Menu::new();
    reconnect.append(Some(tr!("Reconnect").as_ref()), Some("win.reconnect"));
    let menu = gio::Menu::new();
    menu.append_section(None, &toggles);
    menu.append_section(None, &reconnect);
    menu
}

/// The window with the keyboard shortcuts.
#[allow(deprecated)] // What replaces it needs libadwaita 1.8.
pub fn shortcuts_window() -> gtk4::ShortcutsWindow {
    let section = gtk4::ShortcutsSection::builder().visible(true).build();
    for (title, shortcuts) in [
        (
            tr!("Links"),
            &[
                (tr!("Analyse Text with Links"), "<Primary>L"),
                (tr!("Paste Links"), "<Primary>V"),
                (tr!("Paste Links (Deep Analyse)"), "<Primary><Shift>V"),
            ][..],
        ),
        (
            tr!("List"),
            &[
                (tr!("Search"), "<Primary>F"),
                (tr!("Open"), "Return"),
                (tr!("Delete"), "Delete"),
                (tr!("Move to top"), "<Alt>Home"),
                (tr!("Move up"), "<Alt>Up"),
                (tr!("Move down"), "<Alt>Down"),
                (tr!("Move bottom"), "<Alt>End"),
            ],
        ),
        (
            tr!("General"),
            &[
                (tr!("Settings"), "<Primary>comma"),
                (tr!("Keyboard Shortcuts"), "<Primary>question"),
                (tr!("Main Menu"), "F10"),
                (tr!("Exit"), "<Primary>Q"),
            ],
        ),
    ] {
        let group = gtk4::ShortcutsGroup::builder().title(title.to_string()).build();
        for (title, accelerator) in shortcuts {
            group.add_shortcut(
                &gtk4::ShortcutsShortcut::builder()
                    .title(title.to_string())
                    .accelerator(*accelerator)
                    .build(),
            );
        }
        section.add_group(&group);
    }
    let window = gtk4::ShortcutsWindow::builder().modal(true).build();
    window.add_section(&section);
    window
}

/// The four "move package" actions as a row of icon buttons, for the top of
/// a package list's context menu.
pub fn move_section() -> gio::Menu {
    let section = gio::Menu::new();
    for (label, action, icon) in [
        (tr!("Move to top"), "win.move-top", icon_key::ICON_GO_TOP),
        (tr!("Move up"), "win.move-up", icon_key::ICON_GO_UP),
        (tr!("Move down"), "win.move-down", icon_key::ICON_GO_DOWN),
        (tr!("Move bottom"), "win.move-bottom", icon_key::ICON_GO_BOTTOM),
    ] {
        let item = gio::MenuItem::new(Some(label.as_ref()), Some(action));
        if let Some(name) = jd_icon::symbolic_name(icon) {
            item.set_attribute_value("verb-icon", Some(&name.to_variant()));
        }
        section.append_item(&item);
    }
    section
}

/// Appends [`move_section`] to `menu`, laid out as a horizontal button row.
pub fn append_move_section(menu: &gio::Menu) {
    let item = gio::MenuItem::new_section(None, &move_section());
    item.set_attribute_value("display-hint", Some(&"horizontal-buttons".to_variant()));
    menu.append_item(&item);
}

impl HeaderBar {
    pub fn build(
        window: &adw::ApplicationWindow,
        stack: &adw::ViewStack,
        downloads_search: &gtk4::SearchBar,
        collector: &LinkGrabberPanel,
    ) -> Self {
        let widget = adw::HeaderBar::new();

        let switcher = adw::ViewSwitcher::new();
        switcher.set_stack(Some(stack));
        switcher.set_policy(adw::ViewSwitcherPolicy::Wide);
        widget.set_title_widget(Some(&switcher));

        // Where that of the downloads is in their view. It points to it, as it takes the
        // links there.
        let confirm_btn = icon_button(icon_key::ICON_MEDIA_PLAYBACK_START, tr!("Start all Downloads").as_ref());
        confirm_btn.add_css_class("mirrored");
        window.insert_action_group("confirm", Some(&collector.confirm_actions));
        confirm_btn.set_action_name(Some("confirm.start-all"));
        let add_btn = icon_button(icon_key::ICON_ADD, tr!("Add Links").as_ref());
        add_btn.set_action_name(Some("win.add-links"));
        for button in [&confirm_btn, &add_btn] {
            widget.pack_start(button);
        }

        let playback = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        widget.pack_start(&playback);
        // Start and Stop share one spot: which of them shows, and whether
        // Pause does, follows the status poll in `wire()`.
        let start_btn = icon_button(
            icon_key::ICON_MEDIA_PLAYBACK_START,
            tr!("Start downloads").as_ref(),
        );
        playback.append(&start_btn);
        let stop_btn = icon_button(
            icon_key::ICON_MEDIA_PLAYBACK_STOP,
            tr!("Stop downloads").as_ref(),
        );
        stop_btn.set_visible(false);
        playback.append(&stop_btn);
        let pause_btn = gtk4::ToggleButton::new();
        pause_btn.set_child(Some(&gtk4::Image::from_gicon(&jd_icon::resolve(
            icon_key::ICON_MEDIA_PLAYBACK_PAUSE,
        ))));
        pause_btn.set_tooltip_text(Some(tr!("Pause downloads").as_ref()));
        pause_btn.add_css_class("flat");
        pause_btn.add_css_class("pause-button");
        pause_btn.set_visible(false);
        playback.append(&pause_btn);

        let tools_btn = gtk4::MenuButton::new();
        tools_btn.set_icon_name("view-more-symbolic");
        tools_btn.set_tooltip_text(Some(tr!("Tools").as_ref()));
        widget.pack_start(&tools_btn);

        tools_btn.set_menu_model(Some(&tools_menu()));

        // One for each list.
        let [downloads_search_btn, collector_search_btn] =
            [downloads_search, &collector.search.bar].map(|bar| {
                let button = gtk4::ToggleButton::new();
                button.set_icon_name("system-search-symbolic");
                button.set_tooltip_text(Some(tr!("Search").as_ref()));
                bar.bind_property("search-mode-enabled", &button, "active").bidirectional().sync_create().build();
                button
            });

        // The options of the Link Collector only show in the main menu while it is
        // the current view, and only the buttons of this one in the header.
        window.insert_action_group("collector-view", Some(&collector.view_options.actions));
        let view_options = gio::Menu::new();
        let show_current = {
            let view_options = view_options.clone();
            let collector_options = collector.view_options.menu.clone();
            let search_btns = [downloads_search_btn.clone(), collector_search_btn.clone()];
            move |stack: &adw::ViewStack| {
                let collector = stack.visible_child_name().as_deref() == Some(PAGE_COLLECTOR);
                view_options.remove_all();
                if collector {
                    view_options.append_section(None, &collector_options);
                }
                playback.set_visible(!collector);
                add_btn.set_visible(collector);
                confirm_btn.set_visible(collector);
                let [downloads_search_btn, collector_search_btn] = &search_btns;
                downloads_search_btn.set_visible(!collector);
                collector_search_btn.set_visible(collector);
            }
        };
        show_current(stack);
        stack.connect_visible_child_name_notify(show_current);

        let menu_btn = gtk4::MenuButton::new();
        menu_btn.set_icon_name("open-menu-symbolic");
        menu_btn.set_tooltip_text(Some(tr!("Main Menu").as_ref()));
        menu_btn.set_primary(true);
        menu_btn.set_menu_model(Some(&main_menu(&view_options)));
        widget.pack_end(&menu_btn);
        keep_above_list_buttons(&widget, &menu_btn);
        widget.pack_end(&downloads_search_btn);
        widget.pack_end(&collector_search_btn);

        let update_btn = icon_button(icon_key::ICON_UPDATE_B, tr!("Check for updates").as_ref());
        update_btn.set_action_name(Some("win.check-updates"));
        update_btn.set_visible(false);
        widget.pack_end(&update_btn);

        let header = Self {
            widget,
            start_btn,
            stop_btn,
            pause_btn,
            update_btn,
            clipboard: toggle_action("clipboard-monitoring"),
            premium: toggle_action("use-premium"),
            silent_mode: toggle_action("silent-mode"),
            auto_reconnect: toggle_action("auto-reconnect"),
            reconnect: gio::SimpleAction::new("reconnect", None),
            check_updates: gio::SimpleAction::new("check-updates", None),
            move_actions: [
                (gio::SimpleAction::new("move-top", None), MoveDir::Top),
                (gio::SimpleAction::new("move-up", None), MoveDir::Up),
                (gio::SimpleAction::new("move-down", None), MoveDir::Down),
                (gio::SimpleAction::new("move-bottom", None), MoveDir::Bottom),
            ],
        };
        // Enabled by the first status poll, once it knows whether a
        // reconnect plugin is actually configured.
        header.auto_reconnect.set_enabled(false);
        header.reconnect.set_enabled(false);

        for action in [
            &header.clipboard,
            &header.premium,
            &header.silent_mode,
            &header.auto_reconnect,
            &header.reconnect,
            &header.check_updates,
        ] {
            window.add_action(action);
        }
        for (action, _) in &header.move_actions {
            window.add_action(action);
        }

        header
    }

    /// Attaches every action, enabled/disabled rule, and toggle state to the
    /// header built by [`Self::build`]. Called once the panels exist.
    pub fn wire(
        &self,
        api: Arc<JdApi>,
        downloads: Rc<DownloadsPanel>,
        collector: Rc<LinkGrabberPanel>,
        stack: &adw::ViewStack,
        tray_handle: Arc<Mutex<Option<ksni::blocking::Handle<crate::gui::tray::GDownloaderTray>>>>,
    ) {
        let general_settings = GeneralSettings::new(Arc::clone(&api));
        let reconnect_settings = ReconnectSettings::new(Arc::clone(&api));
        let silent_mode_settings = SilentModeSettings::new(Arc::clone(&api));

        // ── Start / Stop / Pause ────────────────────────────────────────────
        self.start_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_fire(move || {
                    let _ = api.start_all_downloads();
                });
            }
        });
        self.stop_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_fire(move || {
                    let _ = api.stop_all_downloads();
                });
            }
        });
        // `connect_clicked` (not `connect_toggled`) fires only on real user
        // activation, never from the status poll's own `set_active` calls
        // below, so no reentrancy guard is needed here.
        self.pause_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_fire(move || {
                    let _ = api.toggle_pause_downloads();
                });
            }
        });

        // ── Settings toggles ─────────────────────────────────────────────────
        let connect_toggle = |action: &gio::SimpleAction, store: Rc<dyn Fn(bool)>| {
            action.connect_change_state(move |action, value| {
                let Some(value) = value else { return };
                action.set_state(value);
                store(value.get::<bool>().unwrap_or(false));
            });
        };
        connect_toggle(&self.clipboard, {
            let gui_settings = GraphicalUserInterfaceSettings::new(Arc::clone(&api));
            Rc::new(move |active| {
                let gui_settings = gui_settings.clone();
                spawn::api_fire(move || {
                    let _ = gui_settings.set_clipboard_monitored(active);
                });
            })
        });
        connect_toggle(&self.premium, {
            Rc::new(move |active| {
                let general_settings = general_settings.clone();
                spawn::api_fire(move || {
                    let _ = general_settings.set_use_available_accounts(active);
                });
            })
        });
        connect_toggle(&self.silent_mode, {
            let silent_mode_settings = silent_mode_settings.clone();
            Rc::new(move |active| {
                let silent_mode_settings = silent_mode_settings.clone();
                spawn::api_fire(move || {
                    let _ = silent_mode_settings.set_manual_enabled(active);
                });
            })
        });
        connect_toggle(&self.auto_reconnect, {
            let reconnect_settings = reconnect_settings.clone();
            Rc::new(move |active| {
                let reconnect_settings = reconnect_settings.clone();
                spawn::api_fire(move || {
                    let _ = reconnect_settings.set_auto_reconnect_enabled(active);
                });
            })
        });

        // ── Reconnect / Update ───────────────────────────────────────────────
        self.reconnect.connect_activate({
            let api = api.clone();
            move |_, _| {
                let api = api.clone();
                spawn::api_fire(move || {
                    let _ = api.do_reconnect();
                });
            }
        });
        self.check_updates.connect_activate({
            let api = api.clone();
            move |_, _| {
                let api = api.clone();
                spawn::api_fire(move || {
                    let _ = api.run_update_check();
                });
            }
        });

        // ── Move actions ─────────────────────────────────────────────────────
        let active_panel: Rc<dyn Fn() -> ActivePanel> = {
            let stack = stack.clone();
            Rc::new(move || match stack.visible_child_name().as_deref() {
                Some(PAGE_COLLECTOR) => ActivePanel::Collector,
                _ => ActivePanel::Downloads,
            })
        };

        let update_move_actions: Rc<dyn Fn()> = {
            let actions: Vec<gio::SimpleAction> =
                self.move_actions.iter().map(|(a, _)| a.clone()).collect();
            let downloads = downloads.clone();
            let collector = collector.clone();
            let active_panel = active_panel.clone();
            Rc::new(move || {
                let rows = match active_panel() {
                    ActivePanel::Downloads => &downloads.shown,
                    ActivePanel::Collector => &collector.shown,
                };
                // Where they go wouldn't show if the list is sorted.
                let has_selection = !rows.sort.is_sorted() && !rows.selected_package_uuids().is_empty();
                for action in &actions {
                    action.set_enabled(has_selection);
                }
            })
        };
        update_move_actions();
        downloads.selection.connect_selection_changed({
            let f = update_move_actions.clone();
            move |_, _, _| f()
        });
        for rows in [&downloads.shown, &collector.shown] {
            let f = update_move_actions.clone();
            rows.sort.connect_changed(move || f());
        }
        collector.selection.connect_selection_changed({
            let f = update_move_actions.clone();
            move |_, _, _| f()
        });
        stack.connect_visible_child_name_notify(move |_| update_move_actions());

        for (action, dir) in &self.move_actions {
            let dir = *dir;
            action.connect_activate({
                let api = api.clone();
                let downloads = downloads.clone();
                let collector = collector.clone();
                let active_panel = active_panel.clone();
                move |_, _| {
                    let target = active_panel();
                    let rows = match target {
                        ActivePanel::Downloads => &downloads.shown,
                        ActivePanel::Collector => &collector.shown,
                    };
                    let (all, selected) = (rows.all_package_uuids(), rows.selected_package_uuids());
                    let Some(after) = move_after_id(&all, &selected, dir) else {
                        return;
                    };
                    let api = api.clone();
                    spawn::api_fire(move || {
                        let result = match target {
                            ActivePanel::Collector => {
                                api.move_linkgrabber_packages(&selected, after)
                            }
                            ActivePanel::Downloads => api.move_download_packages(&selected, after),
                        };
                        if let Err(e) = result {
                            log::warn!("move packages failed: {}", e);
                        }
                    });
                }
            });
        }

        // ── Status poll (2s, mirrors the panels' own refresh loops) ─────────
        // Drives which download controls show, the toggles' on/off state, the
        // reconnect-availability gate, and the "update pending" button.
        {
            let start_btn = self.start_btn.clone();
            let stop_btn = self.stop_btn.clone();
            let pause_btn = self.pause_btn.clone();
            let update_btn = self.update_btn.clone();
            let clipboard = self.clipboard.clone();
            let premium = self.premium.clone();
            let silent_mode_action = self.silent_mode.clone();
            let auto_reconnect = self.auto_reconnect.clone();
            let reconnect = self.reconnect.clone();

            glib::source::timeout_add_local(Duration::from_secs(2), move || {
                let api = api.clone();
                let reconnect_settings = reconnect_settings.clone();
                let silent_mode_settings = silent_mode_settings.clone();
                let start_btn = start_btn.clone();
                let stop_btn = stop_btn.clone();
                let pause_btn = pause_btn.clone();
                let update_btn = update_btn.clone();
                let clipboard = clipboard.clone();
                let premium = premium.clone();
                let silent_mode_action = silent_mode_action.clone();
                let auto_reconnect = auto_reconnect.clone();
                let reconnect = reconnect.clone();
                let tray_handle = tray_handle.clone();

                spawn::api_call(
                    move || {
                        let status = api.get_toolbar_status().unwrap_or_default();
                        let update_available = api.is_update_available().unwrap_or(false);
                        let reconnect_configured = reconnect_settings
                            .get_active_plugin_id()
                            .map(|id| id != crate::jd::settings::reconnect_settings::DUMMY_ROUTER_PLUGIN_ID)
                            .unwrap_or(false);
                        let silent_mode = silent_mode_settings.get_manual_enabled().unwrap_or(false);
                        (status, update_available, reconnect_configured, silent_mode)
                    },
                    move |(status, update_available, reconnect_configured, silent_mode)| {
                        start_btn.set_visible(!status.running);
                        stop_btn.set_visible(status.running);
                        pause_btn.set_visible(status.running || status.pause);
                        pause_btn.set_active(status.pause);

                        if let Some(handle) = tray_handle.lock().unwrap().clone() {
                            let _ = handle.update(|tray| {
                                tray.set_status(
                                    status.running,
                                    status.pause,
                                    status.clipboard_monitored,
                                    status.auto_reconnect,
                                    reconnect_configured,
                                    status.use_premium_accounts,
                                )
                            });
                        }

                        clipboard.set_state(&status.clipboard_monitored.to_variant());
                        premium.set_state(&status.use_premium_accounts.to_variant());
                        silent_mode_action.set_state(&silent_mode.to_variant());
                        auto_reconnect.set_state(&status.auto_reconnect.to_variant());
                        auto_reconnect.set_enabled(reconnect_configured);
                        reconnect.set_enabled(reconnect_configured);
                        update_btn.set_visible(update_available);
                    },
                );
                glib::ControlFlow::Continue
            });
        }
    }
}

/// Computes `movePackages`'s `afterDestPackageId` for moving `selected`
/// packages within the full ordered `all` package list, mirroring
/// JDownloader's own `PackageControllerTable` move actions: `Top` moves
/// before everything (id `0`); `Up`/`Down` move just past the package
/// immediately above/below the selected block; `Bottom` moves past the
/// current last package. Returns `None` when there's nothing selected.
fn move_after_id(all: &[i64], selected: &[i64], dir: MoveDir) -> Option<i64> {
    if selected.is_empty() || all.is_empty() {
        return None;
    }
    match dir {
        MoveDir::Top => Some(0),
        MoveDir::Up => {
            let first = *selected.first()?;
            let index = all.iter().position(|&u| u == first)?;
            if index >= 2 {
                Some(all[index - 2])
            } else {
                Some(0)
            }
        }
        MoveDir::Down => {
            let last = *selected.last()?;
            let index = all.iter().position(|&u| u == last)?;
            let target = (index + 1).min(all.len() - 1);
            Some(all[target])
        }
        MoveDir::Bottom => all.last().copied(),
    }
}
