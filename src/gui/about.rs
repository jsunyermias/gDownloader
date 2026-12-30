//! The "About" dialog, with a page for the extension of GNOME Shell.

use std::rc::Rc;

use adw::prelude::*;

use super::shell_extension::{self, State};
use super::spawn::api_call;

/// The program that this one is a fork of.
const ORIGIN: &str = "https://github.com/xfuentes/gDownloader";
/// What the changes of this one are made with.
const MODELS: (&str, &str) = ("Claude Opus, GPT Sol", "Astra");

pub fn show(parent: &adw::ApplicationWindow) {
    let comments = [
        tr!("The power of JDownloader, the elegance of GNOME").to_string(),
        tr!("gJDownloader began as a fork of gDownloader, by Xavier Fuentes. It has changed a lot since then, in how it looks and in what it does.").to_string(),
    ];
    let about = adw::AboutDialog::builder()
        .application_name("gJDownloader")
        .application_icon("io.github.jsunyermias.gjdownloader")
        .version(env!("CARGO_PKG_VERSION"))
        .developer_name("jsunyermias")
        .comments(comments.join("\n\n"))
        .copyright("© 2026 Xavier Fuentes\n© 2026 jsunyermias")
        .website("https://github.com/jsunyermias/gJDownloader")
        .issue_url("https://github.com/jsunyermias/gJDownloader/issues")
        .license_type(gtk4::License::Gpl30)
        .build();
    about.add_link("gDownloader", ORIGIN);
    if !add_rows(&about) {
        log::warn!("The About dialog isn't as expected: it goes without the extension");
    }
    about.present(Some(parent));
}

/// The dialog has no place for rows of others: they go below its first group. False if it isn't found.
fn add_rows(about: &adw::AboutDialog) -> bool {
    // Its widgets aren't among its children until it's shown.
    let Some(child) = about.child() else { return false };
    let Some(navigation) = find::<adw::NavigationView>(&child) else { return false };
    let Some(page) = navigation.visible_page() else { return false };
    let Some(first) = find::<adw::PreferencesGroup>(page.upcast_ref()) else { return false };
    let Some(groups) = first.parent().and_downcast::<gtk4::Box>() else { return false };

    let origin = row(tr!("Based on gDownloader").as_ref(), "adw-external-link-symbolic");
    origin.set_subtitle(tr!("By Xavier Fuentes, with many changes since then").as_ref());
    origin.set_tooltip_text(Some(ORIGIN));
    origin.connect_activated(|row| {
        let window = row.root().and_downcast::<gtk4::Window>();
        gtk4::UriLauncher::new(ORIGIN).launch(window.as_ref(), gtk4::gio::Cancellable::NONE, |result| {
            if let Err(e) = result {
                log::warn!("{e}");
            }
        });
    });
    let models = adw::ActionRow::builder().title(tr!("Changes made with AI").to_string()).build();
    models.set_subtitle(tr!("{} and {}", MODELS.0, MODELS.1).as_ref());
    let extension = row(tr!("Extension for GNOME Shell").as_ref(), "go-next-symbolic");
    extension.connect_activated({
        let navigation = navigation.downgrade();
        move |_| {
            if let Some(navigation) = navigation.upgrade() {
                navigation.push(&extension_page());
            }
        }
    });
    let group = adw::PreferencesGroup::new();
    group.add(&origin);
    group.add(&models);
    group.add(&extension);
    groups.insert_child_after(&group, Some(&first));
    true
}

fn row(title: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).activatable(true).build();
    row.add_suffix(&gtk4::Image::from_icon_name(icon));
    row
}

/// The first one inside `widget`.
fn find<T: IsA<gtk4::Widget>>(widget: &gtk4::Widget) -> Option<T> {
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(found) = widget.downcast_ref::<T>() {
            return Some(found.clone());
        }
        if let Some(found) = find(&widget) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

struct ExtensionRow {
    row: adw::ActionRow,
    button: gtk4::Button,
}

impl ExtensionRow {
    fn show(&self, state: State) {
        let (title, subtitle) = match state {
            State::Unsupported => {
                (tr!("Not available"), tr!("It's for GNOME {}", shell_extension::versions().join(", ")).to_string())
            }
            State::Apart => (
                tr!("Not installed"),
                tr!("It has to be installed apart, as gJDownloader can't do it from Flatpak").to_string(),
            ),
            State::Missing => (tr!("Not installed"), String::new()),
            State::Outdated => (tr!("There's a new version"), String::new()),
            State::Disabled => (tr!("Disabled"), String::new()),
            State::Waiting => (tr!("Installed"), tr!("Log out and in again to start using it").to_string()),
            State::Running => (tr!("Installed"), String::new()),
        };
        self.row.set_title(title.as_ref());
        self.row.set_subtitle(&subtitle);
        let action = match state {
            State::Missing | State::Outdated => Some(tr!("Install")),
            State::Disabled => Some(tr!("Enable")),
            _ => None,
        };
        self.button.set_visible(action.is_some());
        self.button.set_label(action.as_deref().unwrap_or_default());
        self.button.set_sensitive(true);
    }

    fn refresh(self: &Rc<Self>) {
        let this = self.clone();
        api_call(shell_extension::state, move |state| this.show(state));
    }
}

fn extension_page() -> adw::NavigationPage {
    let what = adw::PreferencesGroup::builder()
        .description(tr!("It shows the downloads and the links in the top bar or in the quick settings, to follow and control them and to add more without opening the window.\n\nIt also captures the links that are copied in other windows, which Wayland doesn't let gJDownloader do by itself."))
        .build();
    let button = gtk4::Button::builder().valign(gtk4::Align::Center).visible(false).css_classes(["suggested-action"]).build();
    let row = adw::ActionRow::new();
    row.add_suffix(&button);
    let installation = adw::PreferencesGroup::builder()
        .title(tr!("Installation"))
        .description(tr!("It's installed only for you. GNOME loads it when you log in, and its settings are in the Extensions application."))
        .build();
    installation.add(&row);
    let content = adw::PreferencesPage::new();
    content.add(&what);
    content.add(&installation);

    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&content));
    let state = Rc::new(ExtensionRow { row, button });
    state.refresh();
    state.button.connect_clicked({
        let (state, toasts) = (Rc::downgrade(&state), toasts.downgrade());
        move |button| {
            let Some(state) = state.upgrade() else { return };
            button.set_sensitive(false);
            let toasts = toasts.clone();
            api_call(shell_extension::install, move |result| {
                if let Err(e) = result {
                    log::warn!("The extension couldn't be installed: {e:#}");
                    if let Some(toasts) = toasts.upgrade() {
                        toasts.add_toast(adw::Toast::new(tr!("The extension couldn't be installed").as_ref()));
                    }
                }
                state.refresh();
            });
        }
    });

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&toasts));
    let page = adw::NavigationPage::new(&view, tr!("Extension for GNOME Shell").as_ref());
    // It lasts as long as the page.
    let state = std::cell::RefCell::new(Some(state));
    page.connect_hidden(move |_| {
        state.take();
    });
    page
}
