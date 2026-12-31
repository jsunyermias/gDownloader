//! How big JDownloader's own window is: as the desktop has it, or as the user chooses.

use std::ops::RangeInclusive;
use std::process::Command;

use crate::config;

/// What Java looks at. It leaves out the decimals for the windows of X11, the only ones that it has.
const VARIABLE: &str = "J2D_UISCALE";
/// The same as an option, which goes before the variable.
const OPTION: &str = "-Dsun.java2d.uiScale";
const KEY: &str = "jdownloader_window_scale";

/// Those that can be chosen, in times the normal size.
pub const RANGE: RangeInclusive<u32> = 1..=4;

/// The one of the user, or `None` for that of the desktop.
pub fn chosen() -> Option<u32> {
    parse(&config::get_string(KEY)?)
}

pub fn choose(scale: Option<u32>) {
    config::set_string(KEY, &scale.map(|scale| scale.to_string()).unwrap_or_default());
}

fn parse(saved: &str) -> Option<u32> {
    saved.parse().ok().filter(|scale| RANGE.contains(scale))
}

/// The one that is used if none is chosen. Blocking.
pub fn of_desktop() -> u32 {
    let told = std::env::var(VARIABLE).ok().and_then(|scale| scale.parse::<f64>().ok()).map(|scale| scale as u32);
    told.or_else(of_x11).unwrap_or(1).clamp(*RANGE.start(), *RANGE.end())
}

/// Gives it to a Java that opens JDownloader's window. It has to be called after its other options, for
/// the chosen one to replace theirs.
pub fn set(java: &mut Command) {
    if let Some(scale) = chosen() {
        set_chosen(java, scale);
    } else if std::env::var_os(VARIABLE).is_none() {
        if let Some(scale) = of_x11() {
            java.env(VARIABLE, scale.to_string());
        }
    }
}

fn set_chosen(java: &mut Command, scale: u32) {
    // The variable is for when JDownloader restarts itself, which doesn't keep the option.
    java.env(VARIABLE, scale.to_string()).arg(format!("{OPTION}={scale}"));
}

/// How many times bigger the desktop wants the X11 windows, which Java doesn't look at.
fn of_x11() -> Option<u32> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};
    // Not with `xrdb`, which isn't in the Flatpak.
    let (x11, screen) = x11rb::connect(None).ok()?;
    let root = x11.setup().roots.get(screen)?.root;
    let (name, kind) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
    let resources = x11.get_property(false, root, name, kind, 0, u32::MAX / 4).ok()?.reply().ok()?.value;
    scale_in(&String::from_utf8_lossy(&resources))
}

/// The scale in the X resources, if it isn't the normal one.
fn scale_in(resources: &str) -> Option<u32> {
    let dpi = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:"))?;
    let scale = (dpi.trim().parse::<f64>().ok()? / 96.0).round() as u32;
    (scale > 1).then_some(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_of_the_x11_windows() {
        assert_eq!(scale_in("Xcursor.size:\t48\nXft.dpi:\t192\n"), Some(2));
        assert_eq!(scale_in("Xft.dpi:\t96\n"), None);
        assert_eq!(scale_in("Xcursor.size:\t24\n"), None);
    }

    #[test]
    fn only_takes_the_scales_that_can_be_chosen() {
        assert_eq!(parse("3"), Some(3));
        for wrong in ["", "0", "5", "1.5", "-2", "big"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_chosen_one_goes_after_the_other_options() {
        let mut java = Command::new("java");
        java.arg("-Dsun.java2d.uiScale=1");
        set_chosen(&mut java, 3);
        let args: Vec<_> = java.get_args().collect();
        assert_eq!(args, ["-Dsun.java2d.uiScale=1", "-Dsun.java2d.uiScale=3"]);
        assert!(java.get_envs().any(|(name, value)| name == VARIABLE && value == Some("3".as_ref())));
    }
}
