use adw::prelude::*;
use gtk4::glib;

use crate::gui::dialogs::{jdownloader_place, newcomers_dialog, newcomers_title};

/// Tells that what a section offers is better set in JDownloader itself, as each plugin has its
/// own ways and not everything works from here. It can be hidden, but only
/// until `section` is left.
pub fn scope_banner(section: &impl IsA<gtk4::Widget>) -> gtk4::Revealer {
    let icon = gtk4::Image::from_icon_name("dialog-information-symbolic");
    let why = tr!(
        "gJDownloader aims to be a pleasant interface for everyday use. For advanced settings, we encourage you to use JDownloader: here, some options may be wrong or have no effect."
    );
    let [why, place, title] = [why.to_string(), jdownloader_place(), newcomers_title()].map(|text| glib::markup_escape_text(&text));
    let text = gtk4::Label::builder()
        .label(format!("{why}\n{place}\n<a href=\"newcomers\">{title}</a>"))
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
