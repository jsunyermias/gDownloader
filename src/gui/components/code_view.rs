//! An editor for scripts and the like, with colors.

use adw::prelude::*;
use sourceview5::prelude::*;

/// `language` is the id that GtkSourceView gives it. The editor goes in a row of its own.
pub fn code_view(language: &str) -> (gtk4::ScrolledWindow, sourceview5::Buffer) {
    let buffer = sourceview5::Buffer::new(None);
    if let Some(language) = sourceview5::LanguageManager::default().language(language) {
        buffer.set_language(Some(&language));
    }
    buffer.set_highlight_syntax(true);
    let scheme = if adw::StyleManager::default().is_dark() { "Adwaita-dark" } else { "Adwaita" };
    if let Some(scheme) = sourceview5::StyleSchemeManager::default().scheme(scheme) {
        buffer.set_style_scheme(Some(&scheme));
    }

    let view = sourceview5::View::with_buffer(&buffer);
    view.set_monospace(true);
    view.set_show_line_numbers(true);
    view.set_top_margin(6);
    view.set_bottom_margin(6);
    view.set_left_margin(6);
    view.set_right_margin(6);
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .hexpand(true)
        .min_content_height(300)
        .css_classes(["card"])
        .overflow(gtk4::Overflow::Hidden)
        .build();
    (scroll, buffer)
}
