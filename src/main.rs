#[macro_use]
extern crate tr;

mod app;
mod config;
mod gui;
mod i18n;
mod jd;

use adw::prelude::*;
use gtk4::glib;
use std::os::unix::process::CommandExt;
use std::process::Command;

const APP_ID: &str = "io.github.jsunyermias.gjdownloader";

fn main() -> glib::ExitCode {
    env_logger::init();
    // Before it may be replaced by another version.
    let program = std::env::current_exe();
    i18n::init();

    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_activate(|app| {
        gui::build_ui(app);
    });

    let code = app.run();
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
