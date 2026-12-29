//! The desktop entry of the program, which puts it in the menu of applications. GNOME also
//! needs it to show the notifications of a program. Packages have it, but not what is built.

use std::path::PathBuf;

use anyhow::{Context, Result};
use gtk4::glib;

use crate::gui::autostart;

const ENTRY: &str = include_str!("../../data/io.github.jsunyermias.gjdownloader.desktop");
const ICON: &[u8] =
    include_bytes!("../../data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg");
const PLACE: &str = "applications/io.github.jsunyermias.gjdownloader.desktop";
const ICON_PLACE: &str = "icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg";

pub fn is_installed() -> bool {
    std::iter::once(glib::user_data_dir()).chain(glib::system_data_dirs()).any(|dir| dir.join(PLACE).exists())
}

/// For the user, and for the program where it is now.
pub fn install() -> Result<()> {
    let (program, directory) = autostart::program()?;
    let write = |place: &str, content: &[u8]| -> Result<PathBuf> {
        let path = glib::user_data_dir().join(place);
        std::fs::create_dir_all(path.parent().context("no parent")?)?;
        std::fs::write(&path, content)?;
        Ok(path)
    };
    write(ICON_PLACE, ICON)?;
    let path = write(PLACE, entry(&program, directory.as_deref()).as_bytes())?;
    log::info!("{} added", path.display());
    Ok(())
}

fn entry(program: &str, directory: Option<&std::path::Path>) -> String {
    let lines = ENTRY.lines().map(|line| match line.strip_prefix("Exec=gjdownloader") {
        Some(arguments) => {
            let directory = directory.map(|path| format!("\nPath={}", path.display())).unwrap_or_default();
            format!("Exec={}{arguments}{directory}", autostart::quote(program))
        }
        None => line.to_string(),
    });
    lines.collect::<Vec<_>>().join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_this_program() {
        let text = entry("/opt/my apps/gjdownloader", Some(std::path::Path::new("/src")));
        assert!(text.contains("\nExec=\"/opt/my apps/gjdownloader\" %U\nPath=/src\nMimeType="));
        assert!(text.contains("\nX-GNOME-UsesNotifications=true\n"));
    }
}
