use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::context_menu::{set_icon, show_icons};
use crate::gui::download_limits::{DownloadLimits, DownloadLimitsCache};
use crate::gui::downloads_panel::{format_size_jd, DownloadsPanel};
use crate::gui::icon_key;
use crate::gui::jd_icon;
use crate::gui::link_grabber_panel::LinkGrabberPanel;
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
    btn.set_tooltip_text(Some(tooltip));
    btn.add_css_class("flat");
    btn
}

/// The main menu, the same in both views.
fn main_menu() -> gio::Menu {
    let updates = gio::Menu::new();
    updates.append(Some(tr!("Check for updates").as_ref()), Some("win.check-updates"));
    updates.append(Some(tr!("Donate").as_ref()), Some("win.donate"));

    let app = gio::Menu::new();
    app.append(Some(tr!("Settings").as_ref()), Some("win.settings"));
    app.append(Some(tr!("Keyboard Shortcuts").as_ref()), Some("win.show-help-overlay"));
    app.append(Some(tr!("About gJDownloader").as_ref()), Some("win.about"));

    let menu = gio::Menu::new();
    menu.append_section(None, &updates);
    menu.append_section(None, &app);
    menu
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
    let section = gio::Menu::new();
    let submenus = limit_submenus(window, limits);
    let labels = [tr!("Speed limit"), tr!("Max. simultaneous downloads")];
    for ((submenu, label), icon) in submenus.iter().zip(labels).zip(["gdl-speed-symbolic", "gdl-parallel-symbolic"]) {
        let item = gio::MenuItem::new_submenu(Some(label.as_ref()), submenu);
        set_icon(&item, icon);
        section.append_item(&item);
    }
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

/// The speeds to choose from, in bytes per second. Others are set in the settings.
const SPEEDS: [i32; 7] = [512 << 10, 1 << 20, 2 << 20, 5 << 20, 10 << 20, 20 << 20, 50 << 20];
const SIMULTANEOUS: [i32; 7] = [1, 2, 3, 4, 5, 10, 20];

/// Those of `values`, in order, also with the current one.
fn with_current(values: &[i32], current: i32) -> Vec<i32> {
    let mut values = values.to_vec();
    if current > 0 && !values.contains(&current) {
        values.push(current);
        values.sort_unstable();
    }
    values
}

/// The submenus to limit the speed and the simultaneous downloads.
fn limit_submenus(window: &adw::ApplicationWindow, limits: &DownloadLimitsCache) -> [gio::Menu; 2] {
    let actions = gio::SimpleActionGroup::new();
    let choice = |name: &str, change: fn(&mut DownloadLimits, i32)| {
        let action = gio::SimpleAction::new_stateful(name, Some(glib::VariantTy::INT32), &(-1i32).to_variant());
        let limits = limits.clone();
        action.connect_activate(move |_, value| {
            if let Some(value) = value.and_then(|value| value.get::<i32>()) {
                limits.update(|limits| change(limits, value));
            }
        });
        actions.add_action(&action);
        action
    };
    // Without a limit it's 0.
    let speed = choice("speed", |limits, value| {
        limits.speed_limit_enabled = value > 0;
        if value > 0 {
            limits.speed_limit = value;
        }
    });
    let simultaneous = choice("simultaneous", |limits, value| limits.max_simultaneous = value);
    // Its own action, for the menu not to show the shortcut of the settings.
    let other = gio::SimpleAction::new("other", None);
    other.connect_activate({
        let window = window.downgrade();
        move |_, _| {
            if let Some(window) = window.upgrade() {
                gio::prelude::ActionGroupExt::activate_action(&window, "settings", None);
            }
        }
    });
    actions.add_action(&other);
    window.insert_action_group("limits", Some(&actions));

    let build = |action: &'static str| {
        let (menu, values, others) = (gio::Menu::new(), gio::Menu::new(), gio::Menu::new());
        others.append(Some(tr!("Other…").as_ref()), Some("limits.other"));
        menu.append_section(None, &values);
        menu.append_section(None, &others);
        let fill = move |choices: Vec<(String, i32)>| {
            values.remove_all();
            for (label, value) in choices {
                let item = gio::MenuItem::new(Some(&label), None);
                item.set_action_and_target_value(Some(action), Some(&value.to_variant()));
                values.append_item(&item);
            }
        };
        (menu, fill)
    };
    let (speed_menu, fill_speeds) = build("limits.speed");
    let (simultaneous_menu, fill_simultaneous) = build("limits.simultaneous");
    limits.subscribe(move |limits| {
        let current = if limits.speed_limit_enabled { limits.speed_limit } else { 0 };
        let speeds = with_current(&SPEEDS, current).into_iter();
        let speeds = speeds.map(|speed| (format!("{}/s", format_size_jd(speed.into())), speed));
        fill_speeds(std::iter::once((tr!("Unlimited").to_string(), 0)).chain(speeds).collect());
        speed.set_state(&current.to_variant());
        let numbers = with_current(&SIMULTANEOUS, limits.max_simultaneous).into_iter();
        fill_simultaneous(numbers.map(|number| (number.to_string(), number)).collect());
        simultaneous.set_state(&limits.max_simultaneous.to_variant());
    });
    [speed_menu, simultaneous_menu]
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

/// Puts the marks of the items of a menu that are on after their text, as GTK has them
/// before it, for the icons to be the only column there.
fn marks_at_end(menu: &impl IsA<gtk4::Widget>) {
    let children = || std::iter::successors(menu.as_ref().first_child(), |child| child.next_sibling());
    if menu.as_ref().css_name() == "modelbutton" {
        let text = children().find(|child| child.is::<gtk4::Label>());
        let mark = children().filter_map(|child| child.first_child()).find(|mark| mark.css_name() == "check");
        if let Some((mark, text)) = mark.zip(text) {
            mark.unparent();
            mark.insert_after(menu.as_ref(), Some(&text));
            mark.add_css_class("at-end");
        }
        return;
    }
    // Not to change the list of children while going through it.
    for child in children().collect::<Vec<_>>() {
        marks_at_end(&child);
    }
}

/// The button with the options of a view.
fn options_button(menu: &gio::Menu) -> gtk4::MenuButton {
    let popover = gtk4::PopoverMenu::from_model_full(menu, gtk4::PopoverMenuFlags::NESTED);
    popover.connect_map(|popover| {
        show_icons(popover);
        marks_at_end(popover);
    });
    // Not to go past the edge of the window.
    popover.set_halign(gtk4::Align::Start);
    let button = gtk4::MenuButton::new();
    button.set_icon_name("view-more-symbolic");
    button.set_tooltip_text(Some(tr!("Options").as_ref()));
    button.set_popover(Some(&popover));
    button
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
        limits: &DownloadLimitsCache,
    ) -> Self {
        let widget = adw::HeaderBar::new();

        let switcher = adw::ViewSwitcher::new();
        switcher.set_stack(Some(stack));
        switcher.set_policy(adw::ViewSwitcherPolicy::Wide);
        widget.set_title_widget(Some(&switcher));

        // Where that of the downloads is in their view, with the icon of the view that it
        // takes the links to.
        let confirm_btn = icon_button(icon_key::ICON_DOWNLOAD, tr!("Start all Downloads").as_ref());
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
        pause_btn.set_tooltip_text(Some(tr!("Pause downloads").as_ref()));
        pause_btn.add_css_class("flat");
        pause_btn.add_css_class("pause-button");
        pause_btn.set_visible(false);
        playback.append(&pause_btn);

        // One for each list.
        let [downloads_search_btn, collector_search_btn] =
            [downloads_search, &collector.search.bar].map(|bar| {
                let button = gtk4::ToggleButton::new();
                button.set_icon_name("system-search-symbolic");
                button.set_tooltip_text(Some(tr!("Search").as_ref()));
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
        menu_btn.set_menu_model(Some(&main_menu()));
        if let Some(popover) = menu_btn.popover() {
            popover.set_halign(gtk4::Align::End);
        }
        widget.pack_end(&menu_btn);
        keep_above_list_buttons(&widget, &menu_btn);
        let details_btn = gtk4::ToggleButton::new();
        details_btn.set_icon_name("sidebar-show-right-symbolic");
        details_btn.set_tooltip_text(Some(tr!("Properties").as_ref()));
        widget.pack_end(&details_btn);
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
            let auto_reconnect = self.auto_reconnect.clone();
            let reconnect = self.reconnect.clone();

            glib::source::timeout_add_local(Duration::from_secs(2), move || {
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
                let tray_handle = tray_handle.clone();

                spawn::api_call(
                    move || {
                        let status = api.get_toolbar_status().unwrap_or_default();
                        let update_available = api.is_update_available().unwrap_or(false);
                        let reconnect_configured = reconnect_settings
                            .get_active_plugin_id()
                            .map(|id| id != crate::jd::settings::reconnect_settings::DUMMY_ROUTER_PLUGIN_ID)
                            .unwrap_or(false);
                        (status, update_available, reconnect_configured)
                    },
                    move |(status, update_available, reconnect_configured)| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_limit_can_be_chosen() {
        assert_eq!(with_current(&[1, 5], 3), [1, 3, 5]);
        assert_eq!(with_current(&[1, 5], 5), [1, 5]);
        assert_eq!(with_current(&[1, 5], 0), [1, 5]);
    }
}
