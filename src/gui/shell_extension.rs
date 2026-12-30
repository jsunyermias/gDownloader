//! The extension of GNOME Shell, which the program has inside to install it by itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{ensure, Context, Result};
use gtk4::gio;
use gtk4::prelude::*;
use rust_embed::RustEmbed;

use super::autostart;

const UUID: &str = "gjdownloader@jsunyermias.github.io";

#[derive(RustEmbed)]
#[folder = "extension"]
struct Files;

/// GNOME loads what is installed when the session starts.
static INSTALLED_NOW: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Another desktop, or a version of GNOME that it isn't for.
    Unsupported,
    /// From Flatpak it can't be installed, nor known more about it.
    Apart,
    Missing,
    Outdated,
    Disabled,
    /// It's ready, but for the next session.
    Waiting,
    Running,
}

/// Blocking.
pub fn state() -> State {
    if crate::sandbox::is_flatpak() {
        return if autostart::has_extension() { State::Running } else { State::Apart };
    }
    let Some(directory) = directory().filter(|_| is_supported()) else {
        return State::Unsupported;
    };
    if !directory.join("metadata.json").exists() {
        State::Missing
    } else if !is_current(&directory) {
        State::Outdated
    } else if !is_enabled() {
        State::Disabled
    } else if INSTALLED_NOW.load(Ordering::Relaxed) || !autostart::has_extension() {
        State::Waiting
    } else {
        State::Running
    }
}

/// Installs it, or updates it, and enables it. Blocking.
pub fn install() -> Result<()> {
    let directory = directory().context("there's no directory for the data")?;
    if !is_current(&directory) {
        write(&directory)?;
        INSTALLED_NOW.store(true, Ordering::Relaxed);
    }
    enable()
}

/// The versions of GNOME that it's for.
pub fn versions() -> Vec<String> {
    let metadata = Files::get("metadata.json").and_then(|file| serde_json::from_slice(&file.data).ok());
    let metadata: serde_json::Value = metadata.unwrap_or_default();
    metadata["shell-version"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str()?.to_string())).collect()
}

fn directory() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("gnome-shell/extensions").join(UUID))
}

/// All that it's made of, with the translations of the program.
fn files() -> impl Iterator<Item = (String, Vec<u8>)> {
    // The rest is to make them.
    let own = Files::iter().filter(|path| !path.ends_with(".sh") && !path.ends_with(".py"));
    let own = own.filter_map(|path| Some((path.to_string(), Files::get(&path)?.data.into_owned())));
    own.chain(crate::i18n::catalogs().map(|(language, catalog)| {
        // As the system calls it.
        let language = if language == "no" { "nb" } else { &language };
        (format!("locale/{language}/LC_MESSAGES/gjdownloader.mo"), catalog)
    }))
}

fn is_current(directory: &Path) -> bool {
    directory.join("schemas/gschemas.compiled").exists()
        && files().all(|(path, content)| std::fs::read(directory.join(path)).is_ok_and(|installed| installed == content))
}

fn write(directory: &Path) -> Result<()> {
    for (path, content) in files() {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().context("no parent")?)?;
        // GNOME Shell has them open: written over, their texts would be mixed up until the next session.
        if path.exists() {
            std::fs::remove_file(&path)?;
        }
        std::fs::write(&path, content).with_context(|| path.display().to_string())?;
    }
    let compiled = Command::new("glib-compile-schemas").arg(directory.join("schemas")).status();
    ensure!(compiled.context("glib-compile-schemas")?.success(), "glib-compile-schemas failed");
    Ok(())
}

fn is_supported() -> bool {
    let version = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some("org.gnome.Shell"),
            "/org/gnome/Shell",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.gnome.Shell", "ShellVersion").to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
        )
    });
    let version = version.ok().and_then(|answer| answer.child_value(0).as_variant()?.get::<String>());
    version.is_some_and(|version| {
        let major = version.split('.').next().unwrap_or_default();
        versions().iter().any(|supported| supported == major)
    })
}

/// Those of GNOME Shell, if it's there: asking for settings that don't exist ends the program.
fn settings() -> Option<gio::Settings> {
    const SCHEMA: &str = "org.gnome.shell";
    gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    Some(gio::Settings::new(SCHEMA))
}

fn has(settings: &gio::Settings, key: &str) -> bool {
    settings.strv(key).iter().any(|uuid| uuid == UUID)
}

fn is_enabled() -> bool {
    settings().is_some_and(|settings| has(&settings, "enabled-extensions") && !has(&settings, "disabled-extensions"))
}

fn enable() -> Result<()> {
    let settings = settings().context("there are no settings of GNOME Shell")?;
    let others = |key| settings.strv(key).iter().filter(|uuid| *uuid != UUID).map(|uuid| uuid.to_string()).collect::<Vec<_>>();
    if has(&settings, "disabled-extensions") {
        settings.set_strv("disabled-extensions", others("disabled-extensions"))?;
    }
    if !has(&settings, "enabled-extensions") {
        let mut enabled = others("enabled-extensions");
        enabled.push(UUID.to_string());
        settings.set_strv("enabled-extensions", enabled)?;
    }
    gio::Settings::sync();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_all_that_it_needs() {
        let paths: Vec<String> = files().map(|(path, _)| path).collect();
        for path in ["metadata.json", "extension.js", "prefs.js", "jd.js", "stylesheet.css", "schemes.css"] {
            assert!(paths.iter().any(|each| each == path), "{path}");
        }
        assert!(paths.iter().any(|path| path.starts_with("icons/")));
        assert!(paths.iter().any(|path| path.ends_with(".gschema.xml")));
        assert!(paths.iter().any(|path| path == "locale/nb/LC_MESSAGES/gjdownloader.mo"));
        assert!(!paths.iter().any(|path| path.ends_with(".sh") || path.ends_with(".py")));
        assert!(!versions().is_empty());
    }
}
