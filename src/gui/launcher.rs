//! The desktop entry of the program, which puts it in the menu of applications. GNOME also
//! needs it to show the notifications of a program. Packages have it, but not what is built.

use anyhow::{Context, Result};
use gtk4::glib;

use crate::gui::autostart;

const ENTRY: &str = include_str!("../../data/io.github.jsunyermias.gjdownloader.desktop");
const ICON: &[u8] =
    include_bytes!("../../data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg");
const PLACE: &str = "applications/io.github.jsunyermias.gjdownloader.desktop";
const ICON_PLACE: &str = "icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg";
/// Those of the window of the captchas, only for its icon.
const CAPTCHAS: &str = include_str!("../../data/io.github.jsunyermias.gjdownloader.MyJDownloader.desktop");
const CAPTCHAS_ICON: &[u8] = include_bytes!("../../data/resources/jd/images/logo/myjdownloader.png");
const CAPTCHAS_PLACE: &str = "applications/io.github.jsunyermias.gjdownloader.MyJDownloader.desktop";
const CAPTCHAS_ICON_PLACE: &str = "icons/hicolor/64x64/apps/io.github.jsunyermias.gjdownloader.MyJDownloader.png";

pub fn is_installed() -> bool {
    std::iter::once(glib::user_data_dir()).chain(glib::system_data_dirs()).any(|dir| dir.join(PLACE).exists())
}

/// For the user, and for the program where it is now.
pub fn install() -> Result<()> {
    let (program, directory) = autostart::program()?;
    write(ICON_PLACE, ICON)?;
    write(PLACE, entry(ENTRY, &program, directory.as_deref()).as_bytes())?;
    log::info!("the launcher has been added");
    Ok(())
}

/// For the window of the captchas to have its icon. The Flatpak has it.
pub fn add_captchas() -> Result<()> {
    if crate::sandbox::is_flatpak() {
        return Ok(());
    }
    // Without a program that exists, GNOME ignores it.
    let (program, directory) = autostart::program()?;
    write(CAPTCHAS_ICON_PLACE, CAPTCHAS_ICON)?;
    write(CAPTCHAS_PLACE, entry(CAPTCHAS, &program, directory.as_deref()).as_bytes())
}

/// Only if it isn't there already.
fn write(place: &str, content: &[u8]) -> Result<()> {
    let path = glib::user_data_dir().join(place);
    if std::fs::read(&path).is_ok_and(|current| current == content) {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().context("no parent")?)?;
    Ok(std::fs::write(&path, content)?)
}

fn entry(text: &str, program: &str, directory: Option<&std::path::Path>) -> String {
    let lines = text.lines().map(|line| match line.strip_prefix("Exec=gjdownloader") {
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
        let text = entry(ENTRY, "/opt/my apps/gjdownloader", Some(std::path::Path::new("/src")));
        assert!(text.contains("\nExec=\"/opt/my apps/gjdownloader\" %U\nPath=/src\nMimeType="));
        assert!(text.contains("\nX-GNOME-UsesNotifications=true\n"));
    }
}
