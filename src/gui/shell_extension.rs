//! The extension of GNOME Shell, which the program has inside to install it by itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{ensure, Context, Result};
use gtk4::gio;
use gtk4::prelude::*;
use rust_embed::RustEmbed;

use super::autostart;
use crate::config;
use crate::sandbox::is_flatpak;

const UUID: &str = "gjdownloader@jsunyermias.github.io";

/// The key in the configuration, if it has to be enabled when GNOME loads it.
const PENDING: &str = "enable_extension";

#[derive(RustEmbed)]
#[folder = "extension"]
struct Files;

const COMPILED: &str = "schemas/gschemas.compiled";

/// GNOME loads what is installed when the session starts.
static INSTALLED_NOW: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Another desktop, or a version of GNOME that it isn't for.
    Unsupported,
    Missing,
    Outdated,
    Disabled,
    /// It's ready, but for the next session.
    Waiting,
    Running,
}

/// Blocking.
pub fn state() -> State {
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
    if !is_flatpak() {
        return enable();
    }
    // GNOME doesn't enable those that it hasn't loaded yet: it's done the next time.
    if !enable_loaded() {
        config::set_string(PENDING, "yes");
    }
    Ok(())
}

/// Updates it if it's installed, for it to go with the program, and enables it if it was left for later.
/// To call when starting. Blocking.
pub fn keep_up() -> Result<()> {
    if is_flatpak() && config::get_string(PENDING).as_deref() == Some("yes") && enable_loaded() {
        config::set_string(PENDING, "");
    }
    let Some(directory) = directory() else { return Ok(()) };
    let Some(installed) = version_of(std::fs::read(directory.join("metadata.json")).ok()) else { return Ok(()) };
    let own = version_of(Files::get("metadata.json").map(|file| file.data.into_owned()));
    // One that is newer has been installed by other means, and a link is of who develops it.
    if own < Some(installed) || directory.is_symlink() || is_current(&directory) {
        return Ok(());
    }
    write(&directory)?;
    INSTALLED_NOW.store(true, Ordering::Relaxed);
    log::info!("The extension for GNOME Shell has been updated");
    Ok(())
}

/// The numbers of the version that `metadata` tells.
fn version_of(metadata: Option<Vec<u8>>) -> Option<Vec<u32>> {
    let metadata: serde_json::Value = serde_json::from_slice(&metadata?).ok()?;
    let version = metadata["version-name"].as_str().unwrap_or_default();
    Some(version.split('.').map(|part| part.parse().unwrap_or(0)).collect())
}

/// The versions of GNOME that it's for.
pub fn versions() -> Vec<String> {
    let metadata = Files::get("metadata.json").and_then(|file| serde_json::from_slice(&file.data).ok());
    let metadata: serde_json::Value = metadata.unwrap_or_default();
    metadata["shell-version"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str()?.to_string())).collect()
}

/// In Flatpak it has permission for this folder, which isn't in that of its own data.
fn directory() -> Option<PathBuf> {
    let data = if is_flatpak() {
        let told = std::env::var_os("HOST_XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        told.or_else(|| Some(dirs::home_dir()?.join(".local/share")))
    } else {
        dirs::data_dir()
    };
    Some(data?.join("gnome-shell/extensions").join(UUID))
}

/// All that it's made of, with the translations of the program.
fn files() -> impl Iterator<Item = (String, Vec<u8>)> {
    // The rest is to make them.
    let own = Files::iter().filter(|path| !path.ends_with(".sh") && !path.ends_with(".py"));
    let own = own.filter_map(|path| Some((path.to_string(), Files::get(&path)?.data.into_owned())));
    let icon = include_bytes!("../../data/resources/icons/hicolor/scalable/apps/io.github.jsunyermias.gjdownloader.svg");
    let own = own.chain(std::iter::once(("icons/gjdownloader.svg".to_owned(), icon.to_vec())));
    own.chain(crate::i18n::catalogs().map(|(language, catalog)| {
        // As the system calls it.
        let language = if language == "no" { "nb" } else { &language };
        (format!("locale/{language}/LC_MESSAGES/gjdownloader.mo"), catalog)
    }))
}

fn is_current(directory: &Path) -> bool {
    directory.join(COMPILED).exists()
        && files().all(|(path, content)| std::fs::read(directory.join(path)).is_ok_and(|installed| installed == content))
}

fn write(directory: &Path) -> Result<()> {
    // It's what tells that all is in place: if this is interrupted, it's done again the next time.
    match std::fs::remove_file(directory.join(COMPILED)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    for (path, content) in files() {
        let place = directory.join(&path);
        std::fs::create_dir_all(place.parent().context("no parent")?)?;
        // Each in place of the old one, which GNOME Shell has open: written over, their texts would be
        // mixed up until the next session.
        let flags = gtk4::glib::FileSetContentsFlags::CONSISTENT;
        gtk4::glib::file_set_contents_full(&place, &content, flags, 0o644).with_context(|| path)?;
    }
    let compiled = Command::new("glib-compile-schemas").arg(directory.join("schemas")).status();
    ensure!(compiled.context("glib-compile-schemas")?.success(), "glib-compile-schemas failed");
    Ok(())
}

/// Calls the service of GNOME for its extensions, which is the only one of its own allowed in Flatpak.
fn call(interface: &str, method: &str, arguments: gtk4::glib::Variant) -> Option<gtk4::glib::Variant> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let answer = bus.call_sync(
        Some("org.gnome.Shell.Extensions"),
        "/org/gnome/Shell/Extensions",
        interface,
        method,
        Some(&arguments),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    );
    answer.inspect_err(|e| log::debug!("{method}: {e}")).ok()
}

/// False if GNOME hasn't loaded it.
fn enable_loaded() -> bool {
    let answer = call("org.gnome.Shell.Extensions", "EnableExtension", (UUID,).to_variant());
    answer.and_then(|answer| answer.get::<(bool,)>()) == Some((true,))
}

fn is_supported() -> bool {
    let property = ("org.gnome.Shell.Extensions", "ShellVersion").to_variant();
    let version = call("org.freedesktop.DBus.Properties", "Get", property);
    let version = version.and_then(|answer| answer.child_value(0).as_variant()?.get::<String>());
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
    if is_flatpak() {
        let information = call("org.gnome.Shell.Extensions", "GetExtensionInfo", (UUID,).to_variant());
        let information = information.map(|answer| gtk4::glib::VariantDict::new(Some(&answer.child_value(0))));
        // It tells nothing of those that it hasn't loaded, which are enabled the next time.
        let enabled = information.and_then(|all| all.lookup::<bool>("enabled").ok().flatten());
        return enabled.unwrap_or_else(|| config::get_string(PENDING).as_deref() == Some("yes"));
    }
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
    fn compares_the_versions() {
        let version = |name: &str| version_of(Some(format!(r#"{{"version-name": "{name}"}}"#).into_bytes()));
        assert!(version("0.6.0") < version("0.10.0"));
        assert!(version("0.6.0") < version("0.6.1"));
        assert!(version("0.6.1") < version("0.6.1.1") && version("0.6.1.1") < version("0.6.2"));
        assert_eq!(version_of(None), None);
        assert_eq!(version_of(Some(b"no".to_vec())), None);
    }

    #[test]
    fn finishes_an_interrupted_update() {
        let directory = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        write(&directory).unwrap();
        assert!(is_current(&directory));
        // Where it stops, as nothing can be written there.
        let blocked = directory.join("prefs.js");
        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(write(&directory).is_err());
        assert!(!directory.join(COMPILED).exists());
        std::fs::remove_dir_all(&blocked).unwrap();
        assert!(!is_current(&directory));
        write(&directory).unwrap();
        assert!(is_current(&directory));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn has_all_that_it_needs() {
        let paths: Vec<String> = files().map(|(path, _)| path).collect();
        for path in ["metadata.json", "extension.js", "prefs.js", "jd.js", "stylesheet.css", "schemes.css"] {
            assert!(paths.iter().any(|each| each == path), "{path}");
        }
        for icon in ["icons/gjdownloader.svg", "icons/gjdownloader-symbolic.svg"] {
            assert!(paths.iter().any(|path| path == icon), "{icon}");
        }
        assert!(paths.iter().any(|path| path.ends_with(".gschema.xml")));
        assert!(paths.iter().any(|path| path == "locale/nb/LC_MESSAGES/gjdownloader.mo"));
        assert!(!paths.iter().any(|path| path.ends_with(".sh") || path.ends_with(".py")));
        assert!(!versions().is_empty());
    }
}
