#[macro_use]
extern crate tr;

mod app;
mod config;
mod gui;
mod i18n;
mod jd;
mod logging;
mod power;
mod sandbox;

use adw::prelude::*;
use gtk4::{gio, glib};
use std::os::unix::process::CommandExt;
use std::process::Command;

const APP_ID: &str = "io.github.jsunyermias.gjdownloader";

fn main() -> glib::ExitCode {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().as_deref() == Some(power::OPTION) {
        return power::run(&arguments.next().unwrap_or_default());
    }
    logging::init();
    // Before it may be replaced by another version.
    let program = std::env::current_exe();
    i18n::init();
    sandbox::set_up();

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        // To be told when it ends.
        .register_session(true)
        .build();

    let hidden = gui::autostart::HIDDEN_OPTION;
    app.add_main_option(
        hidden,
        glib::Char::from(b'\0'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start without showing the window",
        None,
    );
    app.connect_handle_local_options(move |_, options| {
        gui::autostart::START_HIDDEN.store(options.contains(hidden), std::sync::atomic::Ordering::Relaxed);
        std::ops::ControlFlow::Continue(())
    });
    app.connect_activate(|app| {
        gui::build_ui(app);
    });
    app.connect_open(|app, files, _| gui::open_files(app, files));

    let code = app.run();
    jd::web_captcha::close();
    let next = *gui::NEXT.lock().unwrap();
    if let Some(next) = next {
        let command = match next {
            gui::Next::Restart => program.map(Command::new).map_err(Into::into),
            gui::Next::JDownloader => jd::window_command(),
        };
        // It only returns if it fails.
        let error = command.map(|mut command| {
            i18n::with_system_language(&mut command);
            command.exec()
        });
        log::error!("{next:?}: {error:?}");
    }
    code
}
