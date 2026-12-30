//! Opens the program when the user logs in, with a desktop entry of its own in the
//! directory that desktops look in for that.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use gtk4::{gio, glib};
use gtk4::prelude::*;

use crate::{config, sandbox};

/// What it's opened with then.
pub const HIDDEN_OPTION: &str = "hidden";

/// Whether to start without showing the window, which it does if it's opened again.
pub static START_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn starts_hidden() -> bool {
    START_HIDDEN.load(Ordering::Relaxed)
}

/// Whether the extension of GNOME Shell is on, by the name that it has then. Blocking.
pub fn has_extension() -> bool {
    const NAME: &str = "io.github.jsunyermias.gjdownloader.Extension";
    let answer = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(NAME,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )
    });
    answer.is_ok_and(|answer| answer.get::<(bool,)>() == Some((true,)))
}

/// In Flatpak it's asked to the desktop, which only tells it then.
const SECTION: &str = "autostart";
const KEY: &str = "enabled";

/// How long the user has to answer the desktop.
const PATIENCE: Duration = Duration::from_secs(120);

/// Asks the desktop to do it, which may ask the user, and waits for the answer.
fn request(enabled: bool) -> Result<()> {
    // For the answer to come to this thread.
    let context = glib::MainContext::new();
    let allowed = context.with_thread_default(|| -> Result<bool> {
        const PORTAL: &str = "org.freedesktop.portal.Desktop";
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let name = bus.unique_name().context("no name in the bus")?;
        let token = format!("gjdownloader{}", glib::uuid_string_random().replace('-', ""));
        let sender = name.trim_start_matches(':').replace('.', "_");
        let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let answer = Rc::new(Cell::new(None));
        // Before asking, as it may be answered at once.
        let _subscription = bus.subscribe_to_signal(
            Some(PORTAL),
            Some("org.freedesktop.portal.Request"),
            Some("Response"),
            Some(&path),
            None,
            gio::DBusSignalFlags::NONE,
            {
                let answer = answer.clone();
                move |signal| answer.set(Some(is_allowed(signal.parameters)))
            },
        );
        let options = glib::VariantDict::new(None);
        options.insert("handle_token", token);
        options.insert("autostart", enabled);
        options.insert("commandline", vec!["gjdownloader".to_string(), format!("--{HIDDEN_OPTION}")]);
        bus.call_sync(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Background",
            "RequestBackground",
            Some(&glib::Variant::tuple_from_iter(["".to_variant(), options.end()])),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        )?;
        let since = Instant::now();
        while answer.get().is_none() && since.elapsed() < PATIENCE {
            if !context.iteration(false) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        answer.get().context("the desktop hasn't answered")?.context("it wasn't allowed")
    })??;
    config::set_bool_entry(SECTION, KEY, allowed);
    Ok(())
}

/// Whether it will be started, by the answer of the desktop. `None` if it was refused or cancelled.
fn is_allowed(answer: &glib::Variant) -> Option<bool> {
    let (code, results) = answer.get::<(u32, glib::VariantDict)>()?;
    (code == 0).then(|| results.lookup::<bool>("autostart").ok().flatten().unwrap_or_default())
}

fn entry_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart/io.github.jsunyermias.gjdownloader.desktop"))
}

pub fn is_enabled() -> bool {
    if sandbox::is_flatpak() {
        return config::get_bool_map(SECTION).get(KEY).copied().unwrap_or_default();
    }
    entry_path().and_then(|path| std::fs::read_to_string(path).ok()).is_some_and(|entry| is_active(&entry))
}

/// Desktops turn them off with these instead of removing them.
fn is_active(entry: &str) -> bool {
    !entry.lines().any(|line| {
        matches!(line.replace(' ', "").as_str(), "Hidden=true" | "X-GNOME-Autostart-enabled=false")
    })
}

/// Blocking, and in Flatpak until the user answers.
pub fn set_enabled(enabled: bool) -> Result<()> {
    if sandbox::is_flatpak() {
        return request(enabled);
    }
    let path = entry_path().context("there's no directory for the configuration")?;
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let (program, directory) = program()?;
    std::fs::create_dir_all(path.parent().context("no parent")?)?;
    std::fs::write(&path, entry(&program, directory.as_deref()))?;
    Ok(())
}

/// This program, and the directory that it has to be opened from, if any.
pub fn program() -> Result<(String, Option<PathBuf>)> {
    let program = std::env::current_exe()?;
    let program = program.to_str().context("the path of the program isn't text")?;
    // If it's built anew while it's open, that's what the system says of the old one.
    let program = program.strip_suffix(" (deleted)").unwrap_or(program);
    // Where it's built, it finds its icons from the directory of the project.
    let directory = std::env::current_dir().ok().filter(|directory| directory.join("data/resources").is_dir());
    Ok((program.to_string(), directory))
}

fn entry(program: &str, directory: Option<&Path>) -> String {
    let directory = directory.map(|path| format!("Path={}\n", path.display())).unwrap_or_default();
    format!(
        "[Desktop Entry]\nType=Application\nName=gJDownloader\nIcon=io.github.jsunyermias.gjdownloader\n\
         Exec={} --{HIDDEN_OPTION}\n{directory}Terminal=false\n",
        quote(program)
    )
}

/// As an argument of the `Exec` of a desktop entry, where backslashes are escaped twice.
pub fn quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for letter in text.chars() {
        match letter {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(letter);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_valid() {
        let text = entry("/opt/my apps/100% $x/gjdownloader", None);
        assert!(text.contains("\nExec=\"/opt/my apps/100%% \\\\$x/gjdownloader\" --hidden\nTerminal"));
        assert!(entry("/a", Some(Path::new("/b"))).contains("\nPath=/b\n"));
        assert!(is_active(&text));
        assert!(!is_active(&(text + "Hidden=true\n")));
    }
}
