use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::{appearance, busy, language};
use crate::gui::components::rows::label_icon;
use crate::gui::context_menu::{close_on_outside_clicks, go_back_from_submenus, restore_marks, set_icon, show_icons};
use crate::gui::dialogs::{simultaneous_dialog, speed_dialog};
use crate::gui::devices::Switcher;
use crate::gui::download_limits::DownloadLimitsCache;
use crate::gui::details_panel::Item;
use crate::gui::downloads_panel::{format_size_jd, DownloadsPanel, PackageRow, ShownRows};
use crate::gui::icon_key;
use crate::gui::jd_icon;
use crate::gui::link_grabber_panel::LinkGrabberPanel;
use crate::gui::row_drag::Move;
use crate::gui::spawn;
use crate::jd::{
    GeneralSettings, GraphicalUserInterfaceSettings, JdApi, ReconnectSettings,
};

/// Names of the two pages of the main `adw::ViewStack`.
pub const PAGE_DOWNLOADS: &str = "downloads";
pub const PAGE_COLLECTOR: &str = "collector";

/// The window's single header bar: add links, download controls and the menu
/// with the options of the current view on the left, the view switcher in the
/// middle and the main menu on the right.
///
/// JDownloader's remaining toolbar buttons live here as `win.*` actions
/// instead: the on/off ones and reconnect are in the menus of the views, the
/// update check in the main one, and the "move package" ones are in both lists' context menus (and on Alt+Up/Down/
/// Home/End).
pub struct HeaderBar {
    /// Shows and hides the details.
    pub details_btn: gtk4::ToggleButton,
    pub widget: adw::HeaderBar,

    start_btn: gtk4::Button,
    stop_btn: gtk4::Button,
    pause_btn: gtk4::ToggleButton,
    update_btn: gtk4::Button,

    pub clipboard: gio::SimpleAction,
    premium: gio::SimpleAction,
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
    label_icon(&btn, tooltip);
    btn.add_css_class("flat");
    btn
}

/// The main menu, the same in both views. `jdownloader` is its part about it.
fn main_menu(button: &gtk4::MenuButton, jdownloader: &gio::Menu) -> gio::Menu {
    let settings = gio::Menu::new();
    // Whether closing the window does it or not.
    settings.append(Some(tr!("Close gJDownloader").as_ref()), Some("win.exit"));
    settings.append(Some(tr!("Settings").as_ref()), Some("win.settings"));

    // The header is built before the connection chooser runs.
    button.connect_map({
        let section = jdownloader.clone();
        move |_| fill_engine_menu(&section, crate::jd::connection::is_remote())
    });

    let app = gio::Menu::new();
    app.append_submenu(Some(tr!("Appearance").as_ref()), &appearance::menu());
    app.append_submenu(Some(tr!("Language").as_ref()), &language::menu());
    app.append(Some(tr!("Keyboard Shortcuts").as_ref()), Some("win.shortcuts"));
    app.append(Some(tr!("About gJDownloader").as_ref()), Some("win.about"));

    let menu = gio::Menu::new();
    menu.append_section(None, &settings);
    menu.append_section(Some("JDownloader"), jdownloader);
    menu.append_section(None, &app);
    menu
}

fn fill_engine_menu(menu: &gio::Menu, remote: bool) {
    // Switcher owns the optional first submenu. Keep it when the window is mapped again.
    let keep = i32::from(remote && menu.n_items() > 0 && menu.item_link(0, "submenu").is_some());
    while menu.n_items() > keep {
        menu.remove(menu.n_items() - 1);
    }
    let label = if remote { tr!("Open MyJDownloader") } else { tr!("Open") };
    menu.append(Some(&label), Some("win.open-jdownloader"));
    if !remote {
        menu.append(Some(&tr!("Check for updates")), Some("win.check-updates"));
    }
    menu.append(Some(&tr!("Donate to JDownloader")), Some("win.donate"));
}

/// A part of the menu of a view: the label, icon and action of each item.
fn options_section(items: &[(&str, &str, &str)]) -> gio::Menu {
    let section = gio::Menu::new();
    for (label, icon, action) in items {
        let item = gio::MenuItem::new(Some(label), Some(action));
        set_icon(&item, icon);
        section.append_item(&item);
    }
    section
}

/// The options of the downloads. The actions of the limits are added to `window`.
fn downloads_options(window: &adw::ApplicationWindow, limits: &DownloadLimitsCache) -> gio::Menu {
    let actions = gio::SimpleActionGroup::new();
    let add_action = |name: &str, open: Box<dyn Fn(&adw::ApplicationWindow)>| {
        let action = gio::SimpleAction::new(name, None);
        let window = window.downgrade();
        action.connect_activate(move |_, _| {
            if let Some(window) = window.upgrade() {
                open(&window);
            }
        });
        actions.add_action(&action);
    };
    add_action("speed", Box::new(speed_dialog(limits)));
    add_action("simultaneous", Box::new(simultaneous_dialog(limits)));
    window.insert_action_group("limits", Some(&actions));
    // With the mark of what opens a window.
    let [speed, simultaneous] =
        [tr!("Speed limit"), tr!("Max. simultaneous downloads")].map(|label| format!("{label}…"));
    let section = options_section(&[
        (&speed, "gdl-speed-symbolic", "limits.speed"),
        (&simultaneous, "gdl-parallel-symbolic", "limits.simultaneous"),
    ]);
    let menu = gio::Menu::new();
    menu.append_section(None, &section);
    menu.append_section(
        None,
        &options_section(&[
            (tr!("Use premium accounts").as_ref(), "starred-symbolic", "win.use-premium"),
            (tr!("Auto reconnect").as_ref(), "gdl-auto-reconnect-symbolic", "win.auto-reconnect"),
        ]),
    );
    menu.append_section(
        None,
        &options_section(&[(tr!("Reconnect").as_ref(), "gdl-reconnect-symbolic", "win.reconnect")]),
    );
    menu
}

/// The options of the Link Collector: `own` are those of what it does with the links.
fn collector_options(own: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(
        None,
        &options_section(&[(
            tr!("Clipboard monitoring").as_ref(),
            "edit-paste-symbolic",
            "win.clipboard-monitoring",
        )]),
    );
    menu.append_section(None, own);
    menu
}

/// Keeps the button of the main menu above one of those at the end of the heading of
/// the lists, whatever buttons the window has: the last one if there's just the
/// one to close it, the one before that if there's also another, and so on.
fn keep_above_list_buttons(header: &adw::HeaderBar, menu_btn: &gtk4::MenuButton) {
    /// From the end of the window to the middle of the last one of them.
    const LAST: i32 = 46;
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

/// The button with the options of a view.
fn options_button(menu: &gio::Menu) -> gtk4::MenuButton {
    let popover = gtk4::PopoverMenu::from_model_full(menu, gtk4::PopoverMenuFlags::NESTED);
    close_on_outside_clicks(&popover);
    popover.connect_map(|popover| {
        show_icons(popover);
        go_back_from_submenus(popover);
    });
    popover.connect_closed(restore_marks);
    // Not to go past the edge of the window.
    popover.set_halign(gtk4::Align::Start);
    let button = gtk4::MenuButton::new();
    button.set_icon_name("view-more-symbolic");
    label_icon(&button, tr!("Options").as_ref());
    button.set_popover(Some(&popover));
    button
}

/// All the keyboard shortcuts one below the other, unlike in a `GtkShortcutsWindow`, which splits
/// them in pages.
#[allow(deprecated)] // What replaces it needs libadwaita 1.8.
pub fn shortcuts_dialog() -> adw::Dialog {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
    content.set_halign(gtk4::Align::Center);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_margin_top(12);
    content.set_margin_bottom(24);
    // For the keys of all of the groups to be in line.
    let keys = gtk4::SizeGroup::new(gtk4::SizeGroupMode::Horizontal);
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
                (tr!("Expand or Collapse Package"), "<Primary>space"),
                (tr!("Copy Link" | "Copy Links" % 2), "<Primary>C"),
                (tr!("Rename"), "F2"),
                (tr!("Properties"), "<Alt>Return"),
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
        let group = gtk4::ShortcutsGroup::builder().title(title.to_string()).accel_size_group(&keys).build();
        for (title, accelerator) in shortcuts {
            group.add_shortcut(
                &gtk4::ShortcutsShortcut::builder()
                    .title(title.to_string())
                    .accelerator(*accelerator)
                    .build(),
            );
        }
        content.append(&group);
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&content)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroll));
    adw::Dialog::builder().title(tr!("Keyboard Shortcuts").to_string()).content_width(460).child(&view).build()
}

impl HeaderBar {
    pub fn build(
        window: &adw::ApplicationWindow,
        stack: &adw::ViewStack,
        downloads_search: &gtk4::SearchBar,
        collector: &LinkGrabberPanel,
        limits: &DownloadLimitsCache,
        devices: &Switcher,
    ) -> Self {
        let widget = adw::HeaderBar::new();

        let switcher = adw::ViewSwitcher::new();
        switcher.set_stack(Some(stack));
        switcher.set_policy(adw::ViewSwitcherPolicy::Wide);
        widget.set_title_widget(Some(&switcher));

        // Where that of the downloads is in their view, with the icon of the view that it
        // takes the links to.
        let confirm_btn = icon_button(icon_key::ICON_DOWNLOAD, tr!("Add to Downloads and Start All").as_ref());
        window.insert_action_group("confirm", Some(&collector.confirm_actions));
        confirm_btn.set_action_name(Some("confirm.start-all"));
        let add_btn = icon_button(icon_key::ICON_ADD, tr!("Add Links").as_ref());
        add_btn.set_action_name(Some("win.add-links"));
        for button in [&add_btn, &confirm_btn] {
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
        label_icon(&pause_btn, tr!("Slow Mode").as_ref());
        // With the limit that it sets.
        limits.subscribe({
            let pause_btn = pause_btn.downgrade();
            move |limits| {
                if let Some(pause_btn) = pause_btn.upgrade() {
                    let speed = format_size_jd(limits.pause_speed.into());
                    let text = format!("{}\n{}: {speed}/s", tr!("Slow Mode"), tr!("Speed limit"));
                    pause_btn.set_tooltip_text(Some(&text));
                }
            }
        });
        pause_btn.add_css_class("flat");
        pause_btn.add_css_class("pause-button");
        pause_btn.set_visible(false);
        playback.append(&pause_btn);

        // One for each list.
        let [downloads_search_btn, collector_search_btn] =
            [downloads_search, &collector.search.bar].map(|bar| {
                let button = gtk4::ToggleButton::new();
                button.set_icon_name("system-search-symbolic");
                label_icon(&button, tr!("Search").as_ref());
                bar.bind_property("search-mode-enabled", &button, "active").bidirectional().sync_create().build();
                button
            });

        // Next to the buttons of its view.
        window.insert_action_group("collector-view", Some(&collector.view_options.actions));
        let options_btns =
            [downloads_options(window, limits), collector_options(&collector.view_options.menu)].map(|menu| {
                let button = options_button(&menu);
                widget.pack_start(&button);
                button
            });
        // Only the buttons of the current view show.
        let show_current = {
            let search_btns = [downloads_search_btn.clone(), collector_search_btn.clone()];
            move |stack: &adw::ViewStack| {
                let collector = stack.visible_child_name().as_deref() == Some(PAGE_COLLECTOR);
                let [downloads_options_btn, collector_options_btn] = &options_btns;
                downloads_options_btn.set_visible(!collector);
                collector_options_btn.set_visible(collector);
                playback.set_visible(!collector);
                // From the downloads, the links would seem to go to them.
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
        label_icon(&menu_btn, tr!("Main Menu").as_ref());
        menu_btn.set_primary(true);
        menu_btn.set_menu_model(Some(&main_menu(&menu_btn, devices.section())));
        if let Some(popover) = menu_btn.popover() {
            popover.add_css_class("main-menu");
            popover.set_halign(gtk4::Align::End);
            popover.connect_map(show_icons);
            popover.connect_closed(restore_marks);
            devices.set_popover(&popover);
        }
        widget.pack_end(&menu_btn);
        keep_above_list_buttons(&widget, &menu_btn);
        let details_btn = gtk4::ToggleButton::new();
        details_btn.set_icon_name("sidebar-show-right-symbolic");
        label_icon(&details_btn, tr!("Properties").as_ref());
        widget.pack_end(&details_btn);
        widget.pack_end(&downloads_search_btn);
        widget.pack_end(&collector_search_btn);

        let update_btn = icon_button(icon_key::ICON_UPDATE_B, tr!("There's an update of JDownloader").as_ref());
        update_btn.set_action_name(Some("win.check-updates"));
        update_btn.set_visible(false);
        widget.pack_end(&update_btn);

        let header = Self {
            widget,
            start_btn,
            stop_btn,
            pause_btn,
            update_btn,
            details_btn,
            clipboard: toggle_action("clipboard-monitoring"),
            premium: toggle_action("use-premium"),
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
            &header.auto_reconnect,
            &header.reconnect,
            &header.check_updates,
        ] {
            window.add_action(action);
        }
        for (action, _) in &header.move_actions {
            window.add_action(action);
        }
        appearance::set_up(window);
        language::set_up(window);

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
        toast_overlay: &adw::ToastOverlay,
    ) {
        let general_settings = GeneralSettings::new(Arc::clone(&api));
        let reconnect_settings = ReconnectSettings::new(Arc::clone(&api));

        // ── Start / Stop / Pause ────────────────────────────────────────────
        self.start_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_save("starting the downloads", move || api.start_all_downloads().map(|_| ()));
            }
        });
        self.stop_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_save("stopping the downloads", move || api.stop_all_downloads().map(|_| ()));
            }
        });
        // `connect_clicked` (not `connect_toggled`) fires only on real user
        // activation, never from the status poll's own `set_active` calls
        // below, so no reentrancy guard is needed here.
        self.pause_btn.connect_clicked({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                spawn::api_save("slow mode", move || api.toggle_pause_downloads().map(|_| ()));
            }
        });

        // GTK aligns the lines of its own to the start.
        let lines = gtk4::Label::builder().justify(gtk4::Justification::Center).build();
        self.pause_btn.connect_query_tooltip(move |button, _, _, _, tooltip| {
            lines.set_label(&button.tooltip_text().unwrap_or_default());
            tooltip.set_custom(Some(&lines));
            true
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
                spawn::api_save("clipboard monitoring", move || gui_settings.set_clipboard_monitored(active));
            })
        });
        connect_toggle(&self.premium, {
            Rc::new(move |active| {
                let general_settings = general_settings.clone();
                spawn::api_save("premium accounts", move || general_settings.set_use_available_accounts(active));
            })
        });
        connect_toggle(&self.auto_reconnect, {
            let reconnect_settings = reconnect_settings.clone();
            Rc::new(move |active| {
                let reconnect_settings = reconnect_settings.clone();
                spawn::api_save("auto reconnection", move || reconnect_settings.set_auto_reconnect_enabled(active));
            })
        });

        // ── Reconnect / Update ───────────────────────────────────────────────
        self.reconnect.connect_activate({
            let api = api.clone();
            move |_, _| {
                let api = api.clone();
                // It may take long, and the changes can't wait for it.
                spawn::api_call(move || api.do_reconnect(), |result| {
                    if let Err(e) = result {
                        log::warn!("reconnecting: {e:#}");
                    }
                });
            }
        });
        self.check_updates.connect_activate({
            let api = api.clone();
            let toast_overlay = toast_overlay.clone();
            move |action, _| {
                // Not twice at once.
                action.set_enabled(false);
                let searching = adw::Toast::new(tr!("Looking for updates of JDownloader…").as_ref());
                searching.set_timeout(0);
                toast_overlay.add_toast(searching.clone());
                let (api, action, toast_overlay) = (api.clone(), action.clone(), toast_overlay.clone());
                spawn::api_call(
                    move || find_update(&api),
                    move |found| {
                        action.set_enabled(true);
                        searching.dismiss();
                        toast_overlay.add_toast(match found {
                            Ok(true) => adw::Toast::builder()
                                .title(tr!("There's an update of JDownloader").to_string())
                                .button_label(tr!("Update Now").to_string())
                                .action_name("win.update-jdownloader")
                                .timeout(0)
                                .build(),
                            Ok(false) => adw::Toast::new(tr!("No updates of JDownloader found").as_ref()),
                            Err(e) => {
                                log::warn!("the updates couldn't be checked: {e:#}");
                                adw::Toast::new(tr!("The updates couldn't be checked").as_ref())
                            }
                        });
                    },
                );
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
                for action in &actions {
                    action.set_enabled(!rows.sort.is_sorted());
                }
            })
        };
        update_move_actions();
        for rows in [&downloads.shown, &collector.shown] {
            let f = update_move_actions.clone();
            rows.sort.connect_changed(move || f());
        }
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
                    let (rows, finder) = match target {
                        ActivePanel::Downloads => (&downloads.shown, &downloads.rows),
                        ActivePanel::Collector => (&collector.shown, &collector.rows),
                    };
                    let (all, selected) = (rows.all_package_uuids(), rows.selected_package_uuids());
                    if rows.selection.selection().is_empty() {
                        // At once, for the focus to go with it.
                        let place = finder.focused().and_then(|row| focused_place(rows, &all, &row, dir));
                        if let Some(place) = place {
                            (rows.mover)(place, true);
                        }
                        return;
                    }
                    let Some(after) = move_after_id(&all, &selected, dir) else {
                        return;
                    };
                    let api = api.clone();
                    spawn::api_save("moving packages", move || match target {
                        ActivePanel::Collector => api.move_linkgrabber_packages(&selected, after),
                        ActivePanel::Downloads => api.move_download_packages(&selected, after),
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
            let auto_reconnect = self.auto_reconnect.clone();
            let reconnect = self.reconnect.clone();

            let refresh = Rc::new(move || {
                let api = api.clone();
                let reconnect_settings = reconnect_settings.clone();
                let start_btn = start_btn.clone();
                let stop_btn = stop_btn.clone();
                let pause_btn = pause_btn.clone();
                let update_btn = update_btn.clone();
                let clipboard = clipboard.clone();
                let premium = premium.clone();
                let auto_reconnect = auto_reconnect.clone();
                let reconnect = reconnect.clone();

                let (rest_api, rest_reconnect) = (api.clone(), auto_reconnect.clone());
                spawn::api_call(
                    move || {
                        let unchanged = spawn::Unchanged::since_now();
                        (api.get_toolbar_status(), unchanged)
                    },
                    move |(status, unchanged)| {
                        // Without an answer nothing is known, instead of being all off. And what
                        // has been changed meanwhile will be read the next time.
                        let Some(status) = status.ok().filter(|_| unchanged.is_true()) else {
                            return;
                        };
                        start_btn.set_visible(!status.running);
                        stop_btn.set_visible(status.running);
                        pause_btn.set_visible(status.running || status.pause);
                        pause_btn.set_active(status.pause);

                        clipboard.set_state(&status.clipboard_monitored.to_variant());
                        premium.set_state(&status.use_premium_accounts.to_variant());
                        auto_reconnect.set_state(&status.auto_reconnect.to_variant());
                        busy::updated(busy::Part::Status);
                    },
                );
                // Apart, as nothing waits for it.
                let (api, auto_reconnect) = (rest_api, rest_reconnect);
                spawn::api_call(
                    move || {
                        let asked = spawn::Unchanged::since_now();
                        let update_available = !crate::jd::connection::is_remote() && api.is_update_available().unwrap_or(false);
                        let reconnect_configured = reconnect_settings
                            .get_active_plugin_id()
                            .map(|id| id != crate::jd::settings::reconnect_settings::DUMMY_ROUTER_PLUGIN_ID)
                            .unwrap_or(false);
                        (asked, update_available, reconnect_configured)
                    },
                    move |(asked, update_available, reconnect_configured)| {
                        if !asked.is_current() {
                            return;
                        }
                        auto_reconnect.set_enabled(reconnect_configured);
                        reconnect.set_enabled(reconnect_configured);
                        update_btn.set_visible(update_available);
                    },
                );
            });
            busy::on_refresh(busy::Part::Status, refresh.clone());
            glib::source::timeout_add_local(Duration::from_secs(2), move || {
                if !crate::jd::connection::is_crowded() {
                    refresh();
                }
                glib::ControlFlow::Continue
            });
        }
    }
}

/// Makes JDownloader look for updates, and tells whether there's one to install, which it does
/// when it restarts.
fn find_update(api: &JdApi) -> anyhow::Result<bool> {
    /// JDownloader doesn't tell when it's done. It usually takes a couple of seconds, and if it
    /// finds something later, the header shows it too.
    const TIME: Duration = Duration::from_secs(8);
    if api.is_update_available()? {
        return Ok(true);
    }
    api.run_update_check()?;
    let start = std::time::Instant::now();
    while start.elapsed() < TIME {
        std::thread::sleep(Duration::from_millis(500));
        if api.is_update_available()? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Where the package `row` goes. `None` if it's already there, or if it's a link.
fn focused_place(rows: &ShownRows, all: &[i64], row: &gtk4::TreeListRow, dir: MoveDir) -> Option<Move> {
    let uuid = row.item().and_downcast::<glib::BoxedAnyObject>()?.try_borrow::<PackageRow>().ok()?.uuid;
    let after = match dir {
        MoveDir::Up | MoveDir::Down => {
            return rows.next_place(Item { is_link: false, uuid }, matches!(dir, MoveDir::Up));
        }
        MoveDir::Top if all.first() != Some(&uuid) => 0,
        MoveDir::Bottom => all.last().copied().filter(|last| *last != uuid)?,
        MoveDir::Top => return None,
    };
    Some(Move { ids: vec![uuid], after, package: None })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remapping_keeps_the_device_switcher_only_in_remote_mode() {
        let menu = gio::Menu::new();
        let devices = gio::Menu::new();
        menu.append_submenu(Some("Switch to"), &devices);
        for _ in 0..2 {
            fill_engine_menu(&menu, true);
            assert_eq!(menu.n_items(), 3);
            assert_eq!(menu.item_link(0, "submenu").unwrap(), devices.clone().upcast::<gio::MenuModel>());
        }
        fill_engine_menu(&menu, false);
        assert!(menu.item_link(0, "submenu").is_none());
    }

    #[test]
    fn menu_tracks_the_selected_connection_without_duplicating_items() {
        let menu = gio::Menu::new();
        let attr = |name| menu.item_attribute_value(0, name, None).unwrap().get::<String>().unwrap();
        for remote in [false, true, true, false] {
            fill_engine_menu(&menu, remote);
            assert_eq!(attr("action"), "win.open-jdownloader");
            assert_eq!(attr("label"), if remote { tr!("Open MyJDownloader") } else { tr!("Open") });
            assert_eq!(menu.n_items(), if remote { 2 } else { 3 });
        }
    }
}
