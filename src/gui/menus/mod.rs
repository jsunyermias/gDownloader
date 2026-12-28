use adw::prelude::*;
use gtk4::gio;

/// Menu items that are on or off, and the actions they do.
pub struct Toggles {
    pub menu: gio::Menu,
    pub actions: gio::SimpleActionGroup,
    prefix: &'static str,
}

impl Toggles {
    /// `prefix` is the name that `actions` have to be inserted with, in a
    /// widget that contains the menu.
    pub fn new(prefix: &'static str) -> Self {
        Self { menu: gio::Menu::new(), actions: gio::SimpleActionGroup::new(), prefix }
    }

    /// Adds an item to `menu`, which is this one's or a part of it. The button
    /// that's returned isn't shown: it holds whether the item is on, for the
    /// menu to follow it, and the other way around.
    pub fn add(&self, menu: &gio::Menu, name: &str, label: &str, icon: &str) -> gtk4::CheckButton {
        // Not all characters are valid in the name of an action.
        let name = name.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let check = gtk4::CheckButton::new();
        self.actions.add_action(&gio::PropertyAction::new(&name, &check, "active"));
        let item = gio::MenuItem::new(Some(label), Some(&format!("{}.{}", self.prefix, name)));
        crate::gui::context_menu::set_icon(&item, icon);
        menu.append_item(&item);
        check
    }
}
