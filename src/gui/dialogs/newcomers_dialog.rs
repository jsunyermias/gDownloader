use adw::prelude::*;

/// What opens [`newcomers_dialog`].
pub fn newcomers_title() -> String {
    tr!("New to download managers?").to_string()
}

/// Where JDownloader's own window is opened from.
pub fn jdownloader_place() -> String {
    format!("{} › {} › JDownloader › {}", tr!("Settings"), tr!("General"), tr!("Open"))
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
    let what = tr!(
        "It's one of the best-known download managers. Its team has spent many years teaching it how to download from a great many websites, and keeps it up to date when they change. A project like this one can't redo that work or replace it."
    );
    // Without it there would be nothing.
    let what_for = tr!(
        "That's why gJDownloader uses it for everything: JDownloader looks for the links, downloads them and extracts the files, and gJDownloader shows how it goes and passes on your orders. Without JDownloader, it can't download anything."
    );
    let why = tr!(
        "JDownloader has a great many settings. Some are made for its own window, and others change with each website, router or extension: gJDownloader can't follow them all. Both windows are of the same program, so what you change in one also applies to the other."
    );
    for (question, answer) in [
        (
            tr!("What is a download manager?"),
            tr!(
                "It's a program that downloads files instead of your browser. You give it the links and it does the rest: it downloads several at once, tries again if something fails and extracts the compressed files. They are very common, and most people only paste links and wait."
            ).to_string(),
        ),
        (
            tr!("What is JDownloader, and why and what for does gJDownloader use it?"),
            format!("{what}\n\n{what_for}"),
        ),
        (
            tr!("And gJDownloader?"),
            tr!(
                "JDownloader has hundreds of options, and its window shows a lot of them at once, which can be overwhelming at first. As making another JDownloader isn't possible, gJDownloader gives it another window. It isn't a simpler program: it keeps what you use every day at hand and the rest out of the way. To start, you don't have to change any setting."
            ).to_string(),
        ),
        (tr!("Why change the advanced settings in JDownloader?"), format!("{why} {}", tr!("You can open it from {}.", jdownloader_place()))),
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
