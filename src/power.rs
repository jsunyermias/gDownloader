//! Turning the computer off, or suspending it, when JDownloader tells to.
//!
//! JD Shutdown decides when, and warns before. But it asks a service that GNOME doesn't have, or runs programs
//! that aren't in the Flatpak. So the `dbus-send` that it runs is ours, which asks the system.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::Context;
use gtk4::{gio, glib, prelude::*};

/// How this program is told to do it, instead of opening.
pub const OPTION: &str = "--power";
const LOGIN: (&str, &str, &str) =
    ("org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager");

/// The method of the system for one of `Shutdown`, `Suspend` and `Hibernate`, as JDownloader calls them.
fn method(action: &str) -> Option<&'static str> {
    match action {
        "Shutdown" => Some("PowerOff"),
        "Suspend" => Some("Suspend"),
        "Hibernate" => Some("Hibernate"),
        _ => None,
    }
}

/// Does it, for [`OPTION`]. Blocking.
pub fn run(action: &str) -> glib::ExitCode {
    let done = method(action).context("unknown action").and_then(|method| {
        let system = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)?;
        // It may ask for the password.
        let arguments = (true,).to_variant();
        let (name, path, interface) = LOGIN;
        let flags = gio::DBusCallFlags::NONE;
        system.call_sync(Some(name), path, interface, method, Some(&arguments), None, flags, -1, gio::Cancellable::NONE)?;
        Ok(())
    });
    match done {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{action}: {e}");
            glib::ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Can {
    Yes,
    /// With the password of the user.
    IfAllowed,
    No,
}

/// Whether the system lets it do one of the actions of [`run`].
pub fn can(action: &str, on_answer: impl FnOnce(Can) + 'static) {
    let Some(method) = method(action) else { return on_answer(Can::Yes) };
    let method = format!("Can{method}");
    glib::spawn_future_local(async move {
        let (name, path, interface) = LOGIN;
        let answer = async {
            let system = gio::bus_get_future(gio::BusType::System).await?;
            system.call_future(Some(name), path, interface, &method, None, None, gio::DBusCallFlags::NONE, 5000).await
        };
        on_answer(match answer.await {
            Ok(answer) => match answer.child_value(0).str() {
                Some("yes") => Can::Yes,
                Some("challenge") => Can::IfAllowed,
                _ => Can::No,
            },
            Err(e) => {
                log::warn!("{method}: {e}");
                Can::No
            }
        });
    });
}

/// Leaves our `dbus-send` in `folder`, and returns the `PATH` where it's found before the one of the system.
pub fn set_up(folder: &Path, program: &Path) -> anyhow::Result<std::ffi::OsString> {
    let program = glib::shell_quote(program).into_string().ok().context("the path of the program isn't text")?;
    let script = format!(
        r#"#!/bin/sh
# Written by gJDownloader each time that it starts JDownloader.
for last; do :; done
case "$last" in
    org.freedesktop.PowerManagement.Shutdown | \
    org.freedesktop.PowerManagement.Suspend | \
    org.freedesktop.PowerManagement.Hibernate) exec {program} {OPTION} "${{last##*.}}" ;;
esac
# The others go to the one of the system.
PATH=${{PATH#*:}}
exec dbus-send "$@"
"#
    );
    std::fs::create_dir_all(folder)?;
    let file = folder.join("dbus-send");
    glib::file_set_contents_full(&file, script.as_bytes(), glib::FileSetContentsFlags::CONSISTENT, 0o700)?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders = std::iter::once(PathBuf::from(folder)).chain(std::env::split_paths(&path));
    Ok(std::env::join_paths(folders)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_takes_the_orders_of_power() {
        let root = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let (ours, system) = (root.join("ours"), root.join("system"));
        std::fs::create_dir_all(&system).unwrap();
        let fake = |path: &Path, text: &str| {
            std::fs::write(path, format!("#!/bin/sh\necho {text} \"$@\"\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        // With what a shell would take for something else.
        let program = root.join("it's $HOME");
        fake(&program, "program");
        fake(&system.join("dbus-send"), "system");
        set_up(&ours, &program).unwrap();
        let path = format!("{}:{}:/usr/bin:/bin", ours.display(), system.display());
        let run = |arguments: &[&str]| {
            // A file that has just been written can be busy for a moment, while others start processes.
            let output = (0..50).find_map(|_| {
                let output = std::process::Command::new(ours.join("dbus-send")).args(arguments).env("PATH", &path).output();
                std::thread::sleep(std::time::Duration::from_millis(5));
                output.ok().filter(|output| output.status.success())
            });
            String::from_utf8(output.unwrap().stdout).unwrap().trim().to_string()
        };
        let as_jdownloader = |action: &str| {
            let method = format!("org.freedesktop.PowerManagement.{action}");
            run(&["--session", "--dest=org.freedesktop.PowerManagement", "/org/freedesktop/PowerManagement", &method])
        };
        for action in ["Shutdown", "Suspend", "Hibernate"] {
            assert!(method(action).is_some());
            assert_eq!(as_jdownloader(action), format!("program --power {action}"));
        }
        assert!(as_jdownloader("CanSuspend").starts_with("system --session"));
        assert_eq!(run(&["--session", "a b"]), "system --session a b");
        std::fs::remove_dir_all(root).unwrap();
    }
}
