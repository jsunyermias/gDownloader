use adw::prelude::*;
use gtk4::gio;
use gtk4::glib;

/// Shows the JDownloader donation dialog.
pub fn show(parent: &adw::ApplicationWindow) {
    let now = glib::DateTime::now_local();
    let year = now.map(|d| d.year()).unwrap_or(2025);
    let years = (year - 2007).to_string();

    let title = tr!("The JDownloader project needs your help!");
    let body = tr!(
        "If you are a satisfied user of JDownloader, please think about contributing to this project. JDownloader is the result of daily hard work since more than %s1 years. We need your help to keep it free of charge, free of advertising, free of installer bundles and to improve JDownloader even more. Moreover, donating is a good way to tell us what modules we should focus our work on."
    )
    .replace("%s1", &years);

    let dialog = crate::gui::dialogs::alert(Some(title.as_ref()), Some(&body));
    dialog.add_response("cancel", tr!("Cancel").as_ref());
    dialog.add_response("continue", tr!("Continue").as_ref());
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("continue"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("continue"), {
        let parent = parent.clone();
        move |_, _| {
            let launcher = gtk4::UriLauncher::new(
                "https://my.jdownloader.org/contribute/#/?ref=jdownloader",
            );
            launcher.launch(Some(&parent), None::<&gio::Cancellable>, |_| {});
        }
    });
    dialog.present(Some(parent));
}
