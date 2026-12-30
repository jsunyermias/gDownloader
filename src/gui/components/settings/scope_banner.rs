use adw::prelude::*;
use gtk4::glib;

use crate::gui::dialogs::{jdownloader_place, newcomers_dialog, newcomers_title};

/// The sections where not everything can be done as well as in JDownloader.
#[derive(Clone, Copy)]
pub enum Scope {
    Accounts,
    Reconnection,
    Plugins,
    Advanced,
    Extensions,
}

impl Scope {
    /// What to expect of the section.
    fn why(self) -> String {
        match self {
            Self::Accounts => tr!("Each website has its own way to log in. Some need the cookies of your browser or a code, and here you may only be asked for a password. If an account doesn't work, add it in JDownloader."),
            Self::Reconnection => tr!("Each router is different. Here you can only use UPnP or a script: JDownloader has more methods and helps you to find the one for your router."),
            Self::Plugins => tr!("Each plugin has its own options, and here they are shown as JDownloader gives them. Some may be wrong, be missing or have no effect."),
            Self::Advanced => tr!("These are the internal settings of JDownloader, with the names that it gives them. Some only change its own window, so you won't notice them here. If in doubt, leave them as they are."),
            Self::Extensions => tr!("Here you can install extensions and turn them on or off. Some only add things to JDownloader's window, so you won't see them here."),
        }
        .to_string()
    }
}

/// Tells why what a section offers may be better set in JDownloader itself, and where. It can be
/// hidden, but only until `section` is left.
pub fn scope_banner(scope: Scope, section: &impl IsA<gtk4::Widget>) -> gtk4::Revealer {
    let icon = gtk4::Image::from_icon_name("dialog-information-symbolic");
    let aim = tr!("gJDownloader aims to be a pleasant interface for everyday use. For advanced settings, we encourage you to use JDownloader, from {}.", jdownloader_place());
    let [why, aim, title] = [scope.why(), aim.to_string(), newcomers_title()].map(|text| glib::markup_escape_text(&text));
    let text = gtk4::Label::builder()
        .label(format!("{why}\n{aim}\n<a href=\"newcomers\">{title}</a>"))
        .use_markup(true)
        .wrap(true)
        .xalign(0.0)
        .hexpand(true)
        .css_classes(["caption"])
        .build();
    text.connect_activate_link(|text, _| {
        newcomers_dialog(text);
        glib::Propagation::Stop
    });
    let hide = gtk4::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(tr!("Hide"))
        .valign(gtk4::Align::Center)
        .css_classes(["flat", "circular"])
        .build();
    let content = gtk4::Box::builder()
        .spacing(12)
        .margin_start(12)
        .margin_end(12)
        .margin_top(6)
        .margin_bottom(6)
        .css_classes(["scope-banner"])
        .build();
    content.append(&icon);
    content.append(&text);
    content.append(&hide);
    // As wide as the rows of the page.
    let clamp = adw::Clamp::builder().maximum_size(600).child(&content).build();
    let banner = gtk4::Revealer::builder().child(&clamp).reveal_child(true).build();
    hide.connect_clicked({
        let banner = banner.downgrade();
        move |_| {
            if let Some(banner) = banner.upgrade() {
                banner.set_reveal_child(false);
            }
        }
    });
    // When it's left, for it to be already there on coming back, without moving the rest.
    section.connect_unmap({
        let banner = banner.downgrade();
        move |_| {
            if let Some(banner) = banner.upgrade() {
                banner.set_reveal_child(true);
            }
        }
    });
    banner
}
