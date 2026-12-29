//! Opens the program when the user logs in, with a desktop entry of its own in the
//! directory that desktops look in for that.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use gtk4::gio;
use gtk4::prelude::*;

/// What it's opened with then.
pub const HIDDEN_OPTION: &str = "hidden";

/// Whether to start without showing the window, if there's a tray to show it from.
pub static START_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn starts_hidden() -> bool {
    START_HIDDEN.load(Ordering::Relaxed)
}

/// The name that the extension of GNOME Shell has while it's there, which is another way to
/// show the window.
const INDICATOR: &str = "io.github.jsunyermias.gjdownloader.Indicator";

/// Blocking.
pub fn has_indicator() -> bool {
    let answer = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(INDICATOR,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
        )
    });
    answer.is_ok_and(|answer| answer.get::<(bool,)>() == Some((true,)))
}

fn entry_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("autostart/io.github.jsunyermias.gjdownloader.desktop"))
}

pub fn is_enabled() -> bool {
    entry_path().and_then(|path| std::fs::read_to_string(path).ok()).is_some_and(|entry| is_active(&entry))
}

/// Desktops turn them off with these instead of removing them.
fn is_active(entry: &str) -> bool {
    !entry.lines().any(|line| {
        matches!(line.replace(' ', "").as_str(), "Hidden=true" | "X-GNOME-Autostart-enabled=false")
    })
}

pub fn set_enabled(enabled: bool) -> Result<()> {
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
