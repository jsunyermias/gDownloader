use adw::prelude::*;

/// What opens [`newcomers_dialog`].
pub fn newcomers_title() -> String {
    tr!("New to download managers?").to_string()
}

/// Where JDownloader's own window is opened from.
pub fn jdownloader_place() -> String {
    let place = format!("{} › {} › JDownloader › {}", tr!("Settings"), tr!("General"), tr!("Open"));
    tr!("You can open it from {}.", place).to_string()
}

/// Explains what all this is to those who have never used a download manager, and why some
/// settings are better changed in JDownloader.
pub fn newcomers_dialog(parent: &impl IsA<gtk4::Widget>) {
    let content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(18)
        .margin_top(6)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    let why = tr!(
        "Each website works in its own way: one asks for a password, another for the cookies of your browser. JDownloader's window knows each case, and gJDownloader can't follow them all. Both windows are of the same program, so what you change in one also applies to the other."
    );
    for (question, answer) in [
        (
            tr!("What is a download manager?"),
            tr!(
                "It's a program that downloads files instead of your browser. You give it the links and it does the rest: it downloads several at once, tries again if something fails and extracts the compressed files. They are very common, and most people only paste links and wait."
            ).to_string(),
        ),
        (
            tr!("What is JDownloader?"),
            tr!(
                "One of the best-known download managers, and the one that does the work here. It supports a great many websites, so it has hundreds of options. Its window shows a lot of them at once, which can be overwhelming at first."
            ).to_string(),
        ),
        (
            tr!("And gJDownloader?"),
            tr!(
                "It's another window for JDownloader. It isn't a simpler program: it keeps what you use every day at hand and the rest out of the way. To start, you don't have to change any setting."
            ).to_string(),
        ),
        (tr!("Why change the advanced settings in JDownloader?"), format!("{why} {}", jdownloader_place())),
    ] {
        let part = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        for (text, class) in [(question.to_string(), "heading"), (answer, "body")] {
            part.append(&gtk4::Label::builder().label(text).wrap(true).xalign(0.0).css_classes([class]).build());
        }
        content.append(&part);
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&content)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scroll));
    adw::Dialog::builder().title(newcomers_title()).content_width(500).child(&view).build().present(Some(parent));
}
