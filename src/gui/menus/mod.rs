use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

use crate::gui::jd_icon;

pub fn custom_item(label: &str, detailed_action: Option<&str>, id: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), detailed_action);
    item.set_attribute_value("custom", Some(&glib::Variant::from(id)));
    item
}

pub fn icon_label(icon: &str, label: &str) -> gtk4::Box {
    let bx = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    bx.set_halign(gtk4::Align::Fill);
    bx.append(&gtk4::Image::from_gicon(&jd_icon::resolve(icon)));
    let label_widget = gtk4::Label::new(Some(label));
    label_widget.set_xalign(0.0);
    bx.append(&label_widget);
    bx
}

/// Closes the nearest ancestor popover of `widget`, if any. Custom children
/// added to a `PopoverMenu`/`PopoverMenuBar` via `add_child` are plain
/// buttons and don't auto-close their popover on activation like native
/// menu-model items do, so callers close it by hand after the action runs.
pub(crate) fn popdown_ancestor(widget: &impl IsA<gtk4::Widget>) {
    if let Some(popover) = widget
        .as_ref()
        .ancestor(gtk4::Popover::static_type())
        .and_then(|w| w.downcast::<gtk4::Popover>().ok())
    {
        popover.popdown();
    }
}

/// A toggleable popover row matching GNOME/GTK's own convention for a
/// boolean menu item: a trailing checkmark that appears only when active
/// (not a persistent checkbox square, which GTK reserves for radio-style
/// choices) on a flat, full-width, hoverable row. The `gtk4::CheckButton`
/// returned is never shown — it's just the state holder, so callers can
/// keep using `is_active`/`set_active`/`connect_toggled` exactly as if a
/// real checkbox were on screen.
pub fn check_row(label: &str) -> (gtk4::Button, gtk4::CheckButton) {
    let check = gtk4::CheckButton::new();

    let checkmark = gtk4::Image::from_icon_name("object-select-symbolic");
    checkmark.set_visible(false);

    let label_widget = gtk4::Label::new(Some(label));
    label_widget.set_xalign(0.0);
    label_widget.set_hexpand(true);

    let content = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    content.append(&label_widget);
    content.append(&checkmark);

    let row = gtk4::Button::builder()
        .child(&content)
        .has_frame(false)
        .halign(gtk4::Align::Fill)
        .build();

    check.connect_toggled({
        let checkmark = checkmark.clone();
        move |c| checkmark.set_visible(c.is_active())
    });
    row.connect_clicked({
        let check = check.clone();
        move |_| check.set_active(!check.is_active())
    });
    (row, check)
}

pub fn submenu_button(icon: &str, label: &str, popover: &gtk4::PopoverMenu) -> gtk4::MenuButton {
    gtk4::MenuButton::builder()
        .child(&icon_label(icon, label))
        .has_frame(false)
        .direction(gtk4::ArrowType::Right)
        .always_show_arrow(true)
        .popover(popover)
        .build()
}
