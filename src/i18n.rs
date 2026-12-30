use std::ffi::OsString;
use std::process::Command;
use std::sync::OnceLock;

use i18n_embed::gettext::{gettext_language_loader, GettextLanguageLoader};
use i18n_embed::DesktopLanguageRequester;
use log::{info, warn};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "i18n/mo"]
struct Localizations;

/// The translations, compiled, with the codes of their languages.
pub fn catalogs() -> impl Iterator<Item = (String, Vec<u8>)> {
    Localizations::iter().filter_map(|path| {
        let language = path.strip_suffix("/gjdownloader.mo")?.to_string();
        Some((language, Localizations::get(&path)?.data.into_owned()))
    })
}

/// The key of the language in the configuration.
pub const KEY: &str = "language";

/// Those there are, with their own names.
pub const LANGUAGES: [(&str, &str); 24] = [
    ("id", "Bahasa Indonesia"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("es", "Español"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("hu", "Magyar"),
    ("nl", "Nederlands"),
    ("no", "Norsk"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("fi", "Suomi"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("el", "Ελληνικά"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("ar", "العربية"),
    ("zh", "中文"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];

/// Where GTK looks for its own language.
const VARIABLE: &str = "LANGUAGE";
/// What the system had there.
static SYSTEM: OnceLock<Option<OsString>> = OnceLock::new();

/// To call before starting GTK or any thread.
pub fn init() {
    let chosen = crate::config::get_string(KEY);
    let chosen = LANGUAGES.iter().map(|(code, _)| *code).find(|code| chosen.as_deref() == Some(*code));
    let _ = SYSTEM.set(std::env::var_os(VARIABLE));
    let language_loader: GettextLanguageLoader = gettext_language_loader!();
    let requested_languages = match chosen.and_then(|code| code.parse().ok()) {
        Some(language) => vec![language],
        None => DesktopLanguageRequester::requested_languages(),
    };
    if let Some(code) = chosen {
        // As GTK calls those that it doesn't have with the same code.
        std::env::set_var(VARIABLE, match code {
            "no" => "nb",
            "zh" => "zh_CN",
            code => code,
        });
    }
    info!("Requested languages: {:?}", requested_languages);
    if let Err(e) = i18n_embed::select(&language_loader, &Localizations, &requested_languages) {
        warn!("Failed to load translations: {}", e);
    }
}

/// Gives `command` the language of the system instead of the chosen one.
pub fn with_system_language(command: &mut Command) {
    match SYSTEM.get() {
        Some(Some(language)) => command.env(VARIABLE, language),
        _ => command.env_remove(VARIABLE),
    };
}

#[cfg(test)]
mod tests {
    use super::{Localizations, LANGUAGES};

    #[test]
    fn all_the_languages_can_be_chosen() {
        let mut translated: Vec<String> =
            Localizations::iter().filter_map(|path| Some(path.split_once('/')?.0.to_string())).collect();
        translated.push("en".to_string());
        translated.sort();
        translated.dedup();
        let mut listed: Vec<_> = LANGUAGES.iter().map(|(code, _)| code.to_string()).collect();
        listed.sort();
        assert_eq!(listed, translated);
    }
}
