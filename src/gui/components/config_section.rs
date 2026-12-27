use adw::prelude::*;

use crate::gui::components::config_section_form::ConfigSectionForm;

/// Configuration section: optional heading and description above a card
/// holding the form's fields. Leave the heading out where it would only
/// repeat the page's own title.
pub struct ConfigSection {
    container: gtk4::Box,
}

impl ConfigSection {
    pub fn new(title: Option<&str>, description: Option<&str>, form: &ConfigSectionForm) -> Self {
        let container = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        container.set_hexpand(true);
        container.set_margin_bottom(12);

        if let Some(title) = title {
            let title_label = gtk4::Label::new(Some(title));
            title_label.set_xalign(0.0);
            title_label.add_css_class("heading");
            container.append(&title_label);
        }

        if let Some(desc) = description {
            let desc_label = gtk4::Label::new(Some(desc));
            desc_label.add_css_class("dim-label");
            desc_label.set_xalign(0.0);
            desc_label.set_wrap(true);
            desc_label.set_natural_wrap_mode(gtk4::NaturalWrapMode::Word);
            container.append(&desc_label);
        }

        if !form.is_empty() {
            let card = adw::Bin::new();
            card.add_css_class("card");
            card.add_css_class("form-card");
            card.set_margin_top(6);
            card.set_child(Some(form.widget()));
            container.append(&card);
        }

        Self { container }
    }

    pub fn widget(&self) -> &gtk4::Box {
        &self.container
    }
}
