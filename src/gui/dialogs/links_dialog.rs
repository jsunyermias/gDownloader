//! The addresses of the links of a package, to look at them or copy them.

use adw::prelude::*;

pub struct Link {
    pub name: String,
    pub url: String,
}

/// `package` is its name.
pub fn show_links(parent: &impl IsA<gtk4::Widget>, package: &str, links: &[Link]) {
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.set_valign(gtk4::Align::Start);
    for link in links {
        let row = adw::ActionRow::new();
        row.set_use_markup(false);
        row.set_title(&link.name);
        row.set_title_lines(1);
        row.set_subtitle(&link.url);
        row.set_subtitle_selectable(true);
        list.append(&row);
    }
    let clamp = adw::Clamp::new();
    clamp.set_child(Some(&list));
    for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
        clamp.set_property(margin, 12);
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&clamp)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .build();

    let copy = gtk4::Button::with_label(tr!("Copy All").as_ref());
    copy.connect_clicked({
        let urls: Vec<&str> = links.iter().map(|link| link.url.as_str()).filter(|url| !url.is_empty()).collect();
        copy.set_sensitive(!urls.is_empty());
        let urls = urls.join("\n");
        move |button| button.clipboard().set_text(&urls)
    });
    let header = adw::HeaderBar::new();
    header.pack_start(&copy);
    header.set_title_widget(Some(&adw::WindowTitle::new(tr!("Links").as_ref(), package)));
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&scroll));
    let dialog = adw::Dialog::new();
    dialog.set_title(tr!("Links").as_ref());
    dialog.set_content_width(560);
    dialog.set_child(Some(&content));
    dialog.present(Some(parent));
}
