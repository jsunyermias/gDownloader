// gJDownloader
// Copyright (c) 2026. jsunyermias
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! What is shown the first time, before there's any JDownloader: what each one does, where to save
//! the downloads, what works in this desktop and how to connect. It ends getting JDownloader.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk4::{gio, glib};

use super::components::rows;
use super::dialogs::{newcomers_dialog, newcomers_title};
use super::spawn::api_call;
use super::save_to;
use super::shell_extension::{self, State};
use crate::jd::connection::{self, Connection};
use crate::{config, jd, sandbox};

const SECTION: &str = "welcome";
const KEY: &str = "done";
const PORTAL: &str = "org.freedesktop.portal.Desktop";

thread_local! {
    static IS_SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// Whether there's nothing under way yet, as it hasn't ended.
pub fn is_shown() -> bool {
    IS_SHOWN.get()
}

/// When JDownloader starts.
pub fn end() {
    IS_SHOWN.set(false);
}

/// Whether it's the first time. To be asked before looking for JDownloader, which may put it there.
pub fn is_needed() -> bool {
    !config::get_bool_map(SECTION).contains_key(KEY) && !jd::is_installed()
}

/// `on_done` is called once, when JDownloader has to be started.
pub fn build(on_done: impl Fn() + 'static) -> adw::ToolbarView {
    IS_SHOWN.set(true);
    let folder = Rc::new(RefCell::new(
        glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(|| glib::home_dir().join("Downloads")),
    ));
    let connection = Rc::new(Cell::new(Connection::Local));
    let carousel = adw::Carousel::builder().vexpand(true).allow_scroll_wheel(false).build();
    let desktop = desktop_name();
    let (choices, remote) = connections(&connection);
    for page in [
        page(
            "io.github.jsunyermias.gjdownloader",
            &tr!("Welcome to gJDownloader"),
            &tr!("JDownloader does the downloads, and gJDownloader is the window to handle it from your desktop."),
            &[how_it_works(), newcomers()],
        ),
        page(
            "computer-symbolic",
            &desktop.as_ref().map_or(tr!("Your Desktop"), |name| tr!("gJDownloader in {}", name)),
            &tr!("What works in this desktop."),
            &[features()],
        ),
        page("network-wired-symbolic", &connection_title(), &tr!("How gJDownloader talks to JDownloader."), &[choices]),
        page("folder-download-symbolic", &tr!("Where to Save"), &tr!("You can choose another folder for each package later."), &folders(&folder)),
        page(
            "system-software-install-symbolic",
            "JDownloader",
            &tr!("It's another program, made by AppWork. It's downloaded from its official website, and then it updates itself."),
            &[],
        ),
    ] {
        carousel.append(&page);
    }

    let back = gtk4::Button::builder().label(tr!("Back").to_string()).css_classes(["pill"]).build();
    let next = gtk4::Button::builder().css_classes(["pill", "suggested-action"]).build();
    let buttons = gtk4::Box::builder().spacing(12).halign(gtk4::Align::Center).homogeneous(true).build();
    buttons.append(&back);
    buttons.append(&next);
    let dots = adw::CarouselIndicatorDots::builder().carousel(&carousel).build();
    let bottom = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    bottom.set_margin_top(12);
    bottom.set_margin_bottom(18);
    bottom.append(&buttons);
    bottom.append(&dots);

    let is_last = |carousel: &adw::Carousel| carousel.position().round() as u32 + 1 >= carousel.n_pages();
    let show_buttons = {
        let connection = connection.clone();
        let (back, next) = (back.downgrade(), next.downgrade());
        move |carousel: &adw::Carousel| {
            let Some((back, next)) = back.upgrade().zip(next.upgrade()) else { return };
            back.set_sensitive(carousel.position() > 0.5);
            let text = if !is_last(carousel) {
                tr!("Next")
            } else if connection.get() == Connection::Remote {
                tr!("Log In")
            } else {
                tr!("Download and Start")
            };
            next.set_label(&text);
        }
    };
    show_buttons(&carousel);
    carousel.connect_position_notify(show_buttons.clone());
    // The destination and installer pages only apply to a local engine.
    remote.connect_toggled({
        let local_pages = [carousel.nth_page(3), carousel.nth_page(4)];
        let carousel = carousel.downgrade();
        move |remote| {
            let Some(carousel) = carousel.upgrade() else { return };
            for page in &local_pages {
                if remote.is_active() {
                    carousel.remove(page);
                } else {
                    carousel.append(page);
                }
            }
            show_buttons(&carousel);
        }
    });
    let turn = |carousel: &adw::Carousel, by: i32| {
        let page = (carousel.position().round() as i32 + by).clamp(0, carousel.n_pages() as i32 - 1);
        carousel.scroll_to(&carousel.nth_page(page as u32), true);
    };
    back.connect_clicked({
        let carousel = carousel.downgrade();
        move |_| {
            if let Some(carousel) = carousel.upgrade() {
                turn(&carousel, -1);
            }
        }
    });
    next.connect_clicked({
        let carousel = carousel.downgrade();
        move |next| {
            let Some(carousel) = carousel.upgrade() else { return };
            if !is_last(&carousel) {
                turn(&carousel, 1);
                return;
            }
            next.set_sensitive(false);
            if connection.get() != Connection::Remote {
                if let Err(e) = jd::set_first_folder(&folder.borrow()) {
                    log::warn!("the folder for the downloads couldn't be saved: {e:#}");
                }
            }
            connection::choose(connection.get());
            config::set_bool_entry(SECTION, KEY, true);
            IS_SHOWN.set(false);
            on_done();
        }
    });

    let header = adw::HeaderBar::builder().show_title(false).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&carousel));
    view.add_bottom_bar(&bottom);
    view
}

/// To choose only how to connect, for those who had JDownloader before it could be chosen or have
/// logged out. `on_done` is called each time that it's chosen.
pub fn build_connection(on_done: impl Fn() + 'static) -> adw::ToolbarView {
    IS_SHOWN.set(true);
    let connection = Rc::new(Cell::new(Connection::Local));
    let (group, remote) = connections(&connection);
    if connection::is_remote() {
        remote.set_active(true);
    }
    let next = gtk4::Button::builder()
        .label(tr!("Continue").to_string())
        .css_classes(["pill", "suggested-action"])
        .halign(gtk4::Align::Center)
        .margin_top(12)
        .margin_bottom(18)
        .build();
    next.connect_clicked(move |_| {
        connection::choose(connection.get());
        IS_SHOWN.set(false);
        on_done();
    });
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    let about = tr!("How gJDownloader talks to JDownloader.");
    view.set_content(Some(&page("network-wired-symbolic", &connection_title(), &about, &[group])));
    view.add_bottom_bar(&next);
    view
}

fn connection_title() -> String {
    tr!("Connection with JDownloader").to_string()
}

/// All the ways to connect, each with its row and its mark, of which only one can be active.
pub fn connection_options() -> [(Connection, adw::ActionRow, gtk4::CheckButton); 4] {
    let option = |connection: Connection, note: &str| {
        let mark = gtk4::CheckButton::builder().valign(gtk4::Align::Center).build();
        let title = connection_name(connection);
        let row = adw::ActionRow::builder().title(title).subtitle(note).use_markup(false).build();
        row.add_prefix(&mark);
        row.set_activatable_widget(Some(&mark));
        (connection, row, mark)
    };
    let options = [
        option(
            Connection::Local,
            &tr!("If you only use it in this computer. There's nothing to sign up for, and captchas with an image can be answered here."),
        ),
        option(
            Connection::MyJDownloader,
            &tr!("With a free account. It also lets you control JDownloader and answer any captcha from my.jdownloader.org."),
        ),
        option(
            Connection::DeprecatedApi,
            &tr!("Without an account. JDownloader may remove it at any time, and gJDownloader would stop working."),
        ),
        option(
            Connection::Remote,
            &tr!("Control a JDownloader running on another computer through MyJDownloader, without Direct Connection."),
        ),
    ];
    let [(_, local, first), others @ ..] = &options;
    let recommended = gtk4::Label::builder()
        .label(tr!("Recommended").to_string())
        .css_classes(["caption-heading", "accent"])
        .valign(gtk4::Align::Center)
        .build();
    local.add_suffix(&recommended);
    let warning = gtk4::Image::from_icon_name("dialog-warning-symbolic");
    warning.add_css_class("warning");
    for (connection, row, mark) in others {
        mark.set_group(Some(first));
        if *connection == Connection::DeprecatedApi {
            row.add_suffix(&warning);
        }
    }
    options
}

pub fn connection_name(connection: Connection) -> String {
    match connection {
        Connection::Local => tr!("Local Connection").to_string(),
        Connection::MyJDownloader => "MyJDownloader".to_string(),
        Connection::DeprecatedApi => tr!("Deprecated API").to_string(),
        Connection::Remote => tr!("MyJDownloader Remote").to_string(),
    }
}

/// What to know before using the deprecated one.
pub fn deprecated_warning() -> String {
    tr!("It asks for no password: any program in this computer can control JDownloader with it. It may stop working with any update of JDownloader.").to_string()
}

/// The ways to connect, of which `chosen` tells the one that is marked.
fn connections(chosen: &Rc<Cell<Connection>>) -> (adw::PreferencesGroup, gtk4::CheckButton) {
    let [(local, local_mark), (account, account_mark), (deprecated, deprecated_mark), (remote, remote_mark)] =
        connection_options().map(|(_, row, mark)| (row, mark));
    local_mark.set_active(true);

    for (mark, connection) in [
        (&local_mark, Connection::Local),
        (&account_mark, Connection::MyJDownloader),
        (&remote_mark, Connection::Remote),
    ] {
        let chosen = chosen.clone();
        mark.connect_toggled(move |mark| {
            if mark.is_active() {
                chosen.set(connection);
            }
        });
    }
    deprecated_mark.connect_toggled({
        let (chosen, local_mark) = (chosen.clone(), local_mark.downgrade());
        move |mark| {
            if !mark.is_active() {
                return;
            }
            let dialog = crate::gui::dialogs::alert(
                Some(tr!("Use the Deprecated API?").as_ref()),
                Some(&deprecated_warning()),
            );
            dialog.add_response("cancel", tr!("Use the Local Connection").as_ref());
            dialog.add_response("use", tr!("Use Anyway").as_ref());
            dialog.set_response_appearance("cancel", adw::ResponseAppearance::Suggested);
            dialog.set_response_appearance("use", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let (chosen, local_mark) = (chosen.clone(), local_mark.clone());
            dialog.connect_response(None, move |_, answer| {
                if answer == "use" {
                    chosen.set(Connection::DeprecatedApi);
                } else if let Some(mark) = local_mark.upgrade() {
                    mark.set_active(true);
                }
            });
            dialog.present(Some(mark));
        }
    });
    let rows = [local.upcast_ref(), account.upcast_ref(), deprecated.upcast_ref(), remote.upcast_ref()];
    (rows::group("", "", &rows), remote_mark)
}

fn page(icon: &str, title: &str, description: &str, groups: &[adw::PreferencesGroup]) -> gtk4::Widget {
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
    for group in groups {
        content.append(group);
    }
    let status = adw::StatusPage::builder()
        .icon_name(icon)
        .title(glib::markup_escape_text(title))
        .description(glib::markup_escape_text(description))
        .child(&adw::Clamp::builder().maximum_size(560).child(&content).build())
        .hexpand(true)
        .css_classes(["compact"])
        .build();
    status.upcast()
}

fn row(icon: &str, title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).subtitle(subtitle).use_markup(false).build();
    row.add_prefix(&gtk4::Image::from_icon_name(icon));
    row
}

fn how_it_works() -> adw::PreferencesGroup {
    let rows = [
        row(
            "list-add-symbolic",
            &tr!("Add links"),
            &tr!("Copy them, or add them with the + button. They wait in Links, where JDownloader checks them."),
        ),
        row(
            "folder-download-symbolic",
            &tr!("Download them"),
            &tr!("JDownloader does it with your premium accounts, if you have any, and extracts the archives."),
        ),
        row(
            "view-list-symbolic",
            &tr!("Follow them"),
            &tr!("See how they go, pause them or limit their speed. They can go on with the window closed."),
        ),
    ];
    rows::group("", "", &rows.iter().map(|row| row.upcast_ref()).collect::<Vec<_>>())
}

/// For those who come here without knowing what JDownloader is.
fn newcomers() -> adw::PreferencesGroup {
    let open = adw::ButtonRow::builder().title(newcomers_title()).start_icon_name("help-about-symbolic").build();
    open.connect_activated(newcomers_dialog);
    rows::group("", "", &[open.upcast_ref()])
}

/// Where to save, and which others the program can use, if it can't use them all.
fn folders(chosen: &Rc<RefCell<PathBuf>>) -> Vec<adw::PreferencesGroup> {
    let first = row("folder-download-symbolic", &tr!("Download Folder"), &chosen.borrow().to_string_lossy());
    let change = rows::icon_button("folder-open-symbolic", tr!("Select Folder").as_ref());
    first.add_suffix(&change);
    first.set_activatable_widget(Some(&change));
    change.connect_clicked({
        let (chosen, first) = (chosen.clone(), first.downgrade());
        move |change| {
            let (chosen, first) = (chosen.clone(), first.clone());
            let current = chosen.borrow().to_string_lossy().into_owned();
            save_to::choose(change, &current, move |folder| {
                if let Some(first) = first.upgrade() {
                    first.set_subtitle(&folder);
                }
                chosen.replace(folder.into());
            });
        }
    });
    let mut groups = vec![rows::group("", "", &[first.upcast_ref()])];
    if sandbox::is_flatpak() {
        let add = adw::ButtonRow::builder()
            .title(tr!("Add Folder…").to_string())
            .start_icon_name("list-add-symbolic")
            .build();
        let others = rows::group(
            tr!("Other Folders").as_ref(),
            tr!("gJDownloader can only save in the folders that you choose, here or whenever you want.").as_ref(),
            &[add.upcast_ref()],
        );
        add.connect_activated({
            let others = others.downgrade();
            move |add| {
                let (others, add_row) = (others.clone(), add.clone());
                save_to::choose(add, "", move |folder| {
                    let Some(others) = others.upgrade() else { return };
                    // The button stays the last.
                    others.remove(&add_row);
                    others.add(&row("folder-symbolic", &folder, ""));
                    others.add(&add_row);
                });
            }
        });
        groups.push(others);
    }
    groups
}

/// Something that the program does if the desktop lets it.
struct Feature {
    name: String,
    /// What there is to know, or why it isn't there.
    note: String,
    works: Works,
}

#[derive(Clone, Copy, PartialEq)]
enum Works {
    Yes,
    /// Once it's installed.
    WithExtension,
    No,
}

impl From<bool> for Works {
    fn from(works: bool) -> Self {
        if works { Self::Yes } else { Self::No }
    }
}

/// How the desktop calls itself.
fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()
}

fn desktop_name() -> Option<String> {
    name_of(&desktop())
}

/// It may be a list from the most to the least specific, as in `ubuntu:GNOME`.
fn name_of(desktop: &str) -> Option<String> {
    let name = desktop.split(':').next_back().filter(|name| !name.is_empty())?;
    Some(match name {
        "KDE" => "KDE Plasma".to_string(),
        name => name.trim_start_matches("X-").to_string(),
    })
}

fn is_gnome() -> bool {
    desktop().split(':').any(|name| name == "GNOME")
}

fn features() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    let is_wayland = gtk4::gdk::Display::default().is_some_and(|display| display.type_().name() == "GdkWaylandDisplay");
    let follows_style = adw::StyleManager::default().system_supports_color_schemes();
    let list = group.downgrade();
    api_call(
        move || find_features(is_wayland, follows_style),
        move |features| {
            let Some(group) = list.upgrade() else { return };
            for feature in features {
                let row = adw::ActionRow::builder()
                    .title(&feature.name)
                    .subtitle(&feature.note)
                    .use_markup(false)
                    .build();
                let (icon, class) = match feature.works {
                    Works::Yes => ("object-select-symbolic", "success"),
                    Works::WithExtension => ("list-add-symbolic", "dimmed"),
                    Works::No => ("window-close-symbolic", "dimmed"),
                };
                let mark = gtk4::Image::from_icon_name(icon);
                mark.add_css_class(class);
                if feature.works == Works::No {
                    mark.set_tooltip_text(Some(tr!("Not available").as_ref()));
                }
                row.add_prefix(&mark);
                group.add(&row);
            }
        },
    );
    group
}

/// Blocking.
fn find_features(is_wayland: bool, follows_style: bool) -> Vec<Feature> {
    let feature = |name: &str, works: Works, note: &str| {
        Feature { name: name.to_string(), note: note.to_string(), works }
    };
    let extension = match shell_extension::state() {
        State::Running => Works::Yes,
        _ if !is_gnome() => Works::No,
        State::Unsupported => Works::No,
        _ => Works::WithExtension,
    };
    let with_extension = tr!("With the extension for GNOME Shell, for GNOME {}", shell_extension::versions().join(", "));
    let buttons = notification_buttons();
    let suspends = has_portal("Inhibit") || !sandbox::is_flatpak() && has_name("org.gnome.SessionManager");
    vec![
        feature(
            &tr!("Notifications"),
            buttons.is_some().into(),
            if buttons == Some(false) { tr!("Without buttons") } else { "".into() }.as_ref(),
        ),
        feature(
            &tr!("Light or dark as the system is"),
            follows_style.into(),
            if follows_style { "".into() } else { tr!("It can be chosen in the main menu") }.as_ref(),
        ),
        feature(&tr!("Not suspending while downloading"), suspends.into(), ""),
        feature(&tr!("Going on with the window closed"), Works::Yes, &tr!("Open gJDownloader again to get its window back.")),
        feature(&tr!("Start when logging in"), (!sandbox::is_flatpak() || has_portal("Background")).into(), ""),
        feature(
            &tr!("Capturing copied links"),
            if is_wayland { extension } else { Works::Yes },
            match (is_wayland, extension) {
                (false, _) => "".into(),
                (true, Works::Yes | Works::WithExtension) => with_extension.clone(),
                (true, Works::No) => tr!("Only while its window is in use, as Wayland doesn't allow more"),
            }
            .as_ref(),
        ),
        feature(
            &tr!("Controls in the top bar"),
            extension,
            if extension == Works::No && !is_gnome() { "" } else { with_extension.as_ref() },
        ),
    ]
}

fn call(name: &str, path: &str, interface: &str, method: &str, arguments: Option<&glib::Variant>) -> Option<glib::Variant> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    bus.call_sync(
        Some(name),
        path,
        interface,
        method,
        arguments,
        None,
        gio::DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
    )
    .ok()
}

/// Whether the desktop offers that to the programs in Flatpak, and to the others.
fn has_portal(name: &str) -> bool {
    let arguments = (format!("org.freedesktop.portal.{name}"), "version").to_variant();
    let path = "/org/freedesktop/portal/desktop";
    call(PORTAL, path, "org.freedesktop.DBus.Properties", "Get", Some(&arguments)).is_some()
}

fn has_name(name: &str) -> bool {
    let bus = "org.freedesktop.DBus";
    call(bus, "/org/freedesktop/DBus", bus, "NameHasOwner", Some(&(name,).to_variant()))
        .is_some_and(|answer| answer.get::<(bool,)>() == Some((true,)))
}

/// Whether the notifications have them, or `None` if there are no notifications.
fn notification_buttons() -> Option<bool> {
    if sandbox::is_flatpak() {
        // It doesn't tell more.
        return has_portal("Notification").then_some(true);
    }
    let name = "org.freedesktop.Notifications";
    let answer = call(name, "/org/freedesktop/Notifications", name, "GetCapabilities", None)?;
    Some(answer.get::<(Vec<String>,)>()?.0.iter().any(|capability| capability == "actions"))
}

#[cfg(test)]
mod tests {
    use super::name_of;

    #[test]
    fn desktops_have_a_name() {
        assert_eq!(name_of("ubuntu:GNOME").as_deref(), Some("GNOME"));
        assert_eq!(name_of("KDE").as_deref(), Some("KDE Plasma"));
        assert_eq!(name_of("X-Cinnamon").as_deref(), Some("Cinnamon"));
        assert_eq!(name_of(""), None);
    }
}
