//! A Firefox only for the captchas, which isn't the one of the system: it's downloaded from
//! Mozilla when this program is first opened, with its long-term version, as JDownloader's
//! extension is from its site, and both are kept up to date here, as its
//! window isn't open for long enough to do it by itself.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::Look;

/// Where Mozilla tells the last version.
const LATEST: &str = "https://download.mozilla.org/?product=firefox-esr-latest-ssl&lang=en-US&os=";
const RELEASES: &str = "https://download-installer.cdn.mozilla.net/pub/firefox/releases";
/// That of MyJDownloader, signed by Mozilla.
const MY_JDOWNLOADER: &str = "https://extensions.jdownloader.org/firefox.xpi";
/// What Mozilla tells of the last version of uBlock Origin.
const UBLOCK: &str = "https://addons.mozilla.org/api/v5/addons/addon/ublock-origin/";
const ADDONS: &str = "https://addons.mozilla.org/";
/// The identifiers of both, and their files.
const EXTENSIONS: [(&str, &str); 2] = [("jid1-OY8Xu5BsKZQa6A@jetpack", "myjdownloader.xpi"), ("uBlock0@raymondhill.net", "ublock.xpi")];
const MAX_FIREFOX: u64 = 400 * 1024 * 1024;
const MAX_EXTENSION: u64 = 30 * 1024 * 1024;
const BETWEEN_CHECKS: Duration = Duration::from_secs(24 * 60 * 60);
/// Those that it doesn't have to do, or that this program does. They also put the extensions in
/// its toolbar.
const POLICIES: &str = include_str!("policies.json");
/// What makes Firefox read [`CONFIGURATION`], which is the only way to choose what a new tab shows.
const USE_CONFIGURATION: &str = "pref(\"general.config.filename\", \"gjdownloader.cfg\");\npref(\"general.config.obscure_value\", 0);\npref(\"general.config.sandbox_enabled\", false);\n";
/// Its first line isn't read.
const CONFIGURATION: &str = r#"//
try {
  ChromeUtils.importESModule("resource:///modules/AboutNewTab.sys.mjs").AboutNewTab.newTabURL = "%START%";
} catch (e) {}
"#;
/// Its language, in the folder of its version.
const LANGUAGE: &str = "language";

/// Only one can run, and it can't be updated meanwhile.
static IN_USE: Mutex<()> = Mutex::new(());

/// How much of it is downloaded, in thousandths, for who waits for another one to do it.
static DOWNLOADED: AtomicU32 = AtomicU32::new(0);

/// The names of this architecture for Mozilla: to ask for the last one and in its folders.
fn platform() -> Option<(&'static str, &'static str)> {
    match std::env::consts::ARCH {
        "x86_64" => Some(("linux64", "linux-x86_64")),
        "aarch64" => Some(("linux64-aarch64", "linux-aarch64")),
        _ => None,
    }
}

pub fn is_supported() -> bool {
    platform().is_some()
}

fn folder() -> PathBuf {
    gtk4::glib::user_data_dir().join("gdownloader/firefox")
}

/// By its number, for the last one to be the newest.
fn number_of(version: &str) -> Option<Vec<u32>> {
    version.strip_suffix("esr").unwrap_or(version).split('.').map(|part| part.parse().ok()).collect()
}

fn installed_in(folder: &Path) -> Option<String> {
    let names = fs::read_dir(folder).ok()?.flatten().filter_map(|entry| entry.file_name().into_string().ok());
    names.filter(|name| number_of(name).is_some() && folder.join(name).join("firefox/firefox").is_file()).max_by_key(|name| number_of(name))
}

/// If there's enough to answer a captcha.
pub fn is_installed() -> bool {
    installed_in(&folder()).is_some() && folder().join(EXTENSIONS[0].1).is_file()
}

fn profile_for(folder: &Path, remote: bool, account: Option<&str>) -> Option<PathBuf> {
    if !remote {
        return Some(folder.join("mozilla"));
    }
    let id = account.filter(|id| id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()))?;
    Some(folder.join("accounts").join(id))
}

/// The one that is going to be used. Nothing else uses it until it's dropped.
pub struct Running {
    pub program: PathBuf,
    pub profile: PathBuf,
    folder: PathBuf,
    _in_use: MutexGuard<'static, ()>,
}

impl Running {
    pub fn new(cancelled: &AtomicBool) -> Option<Self> {
        let in_use = loop {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(guard) = try_lock() {
                break guard;
            }
            std::thread::sleep(super::CHECK);
        };
        let folder = folder();
        let version = installed_in(&folder)?;
        let account = crate::jd::api::direct::remote::captcha_profile();
        let profile = profile_for(&folder, crate::jd::connection::is_remote(), account.as_deref())?;
        Some(Self {
            program: folder.join(version).join("firefox/firefox"),
            profile,
            folder,
            _in_use: in_use,
        })
    }

    /// Its profile is kept: the sites trust more in one that they know.
    pub fn set_up(&self, look: &Look) -> Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.profile)?;
        let extensions = self.profile.join("extensions");
        fs::create_dir_all(&extensions)?;
        for (id, file) in EXTENSIONS {
            let Ok(extension) = fs::read(self.folder.join(file)) else { continue };
            let installed = extensions.join(format!("{id}.xpi"));
            if fs::read(&installed).ok().as_ref() != Some(&extension) {
                fs::write(&installed, extension)?;
            }
        }
        let policies = self.program.with_file_name("distribution");
        fs::create_dir_all(&policies)?;
        fs::write(policies.join("policies.json"), POLICIES)?;
        // The colors of its window, and the page that tells what it's for.
        let style = self.profile.join("chrome");
        fs::create_dir_all(&style)?;
        fs::write(style.join("userChrome.css"), look.fill(include_str!("window_colors.css")))?;
        let start = self.profile.join("start.html");
        fs::write(&start, look.fill(include_str!("start.html")))?;
        let start = reqwest::Url::from_file_path(&start).map_err(|()| anyhow::anyhow!("unexpected folder"))?;
        let defaults = self.program.with_file_name("defaults").join("pref");
        fs::create_dir_all(&defaults)?;
        fs::write(defaults.join("gjdownloader.js"), USE_CONFIGURATION)?;
        fs::write(self.program.with_file_name("gjdownloader.cfg"), CONFIGURATION.replace("%START%", start.as_str()))?;
        let dark = i32::from(look.is_dark);
        let preferences = format!("{}user_pref(\"browser.startup.homepage\", \"{start}\");\nuser_pref(\"ui.systemUsesDarkTheme\", {dark});\n", include_str!("user.js"));
        Ok(fs::write(self.profile.join("user.js"), preferences)?)
    }
}

/// That of Mozilla which is the closest to those of the user, the preferred one first.
fn language_in<'a>(sums: &'a str, place: &str, file: &str, preferred: &[String]) -> &'a str {
    let there: Vec<&str> = sums
        .lines()
        .filter_map(|line| line.split_once("  ")?.1.strip_prefix(place)?.strip_prefix('/')?.strip_suffix(file)?.strip_suffix('/'))
        .collect();
    preferred
        .iter()
        .find_map(|name| {
            let name = name.split(['.', '@']).next().unwrap_or_default().replace('_', "-");
            let base = match name.split('-').next().unwrap_or_default() {
                "no" => "nb",
                base => base,
            };
            // The usual one of those that are only by countries.
            let usual = match base {
                "en" => "en-US".to_string(),
                "zh" => "zh-CN".to_string(),
                "sv" => "sv-SE".to_string(),
                "nb" => "nb-NO".to_string(),
                base => format!("{base}-{}", base.to_uppercase()),
            };
            [name.as_str(), base, &usual].iter().find_map(|name| there.iter().find(|other| *other == name).copied())
        })
        .unwrap_or("en-US")
}

fn client() -> Result<reqwest::blocking::Client> {
    // Mozilla tells the last version with a redirection, which has to be read.
    let client = reqwest::blocking::Client::builder().https_only(true).redirect(reqwest::redirect::Policy::none());
    Ok(client.connect_timeout(Duration::from_secs(20)).timeout(Duration::from_secs(1800)).build()?)
}

fn latest(client: &reqwest::blocking::Client, system: &str) -> Result<String> {
    let response = client.get(format!("{LATEST}{system}")).send()?;
    let location = response.headers().get("location").and_then(|location| location.to_str().ok()).context("Mozilla tells no version")?;
    let version = location.split_once("/releases/").and_then(|(_, rest)| rest.split('/').next()).unwrap_or_default();
    ensure!(number_of(version).is_some(), "unknown version of Firefox");
    Ok(version.to_string())
}

/// The one that Mozilla publishes for a file.
fn checksum<'a>(sums: &'a str, file: &str) -> Option<&'a str> {
    sums.lines().filter_map(|line| line.split_once("  ")).find(|(_, name)| *name == file).map(|(sum, _)| sum)
}

/// Nothing if it's being used or installed.
fn try_lock() -> Option<MutexGuard<'static, ()>> {
    match IN_USE.try_lock() {
        Ok(in_use) => Some(in_use),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Downloads what's missing, or waits for [`keep`] to do it. `progress` is told how much there
/// is, from 0 to 1, and then nothing while it's unpacked. Blocking.
pub fn install(mut progress: impl FnMut(Option<f64>), cancelled: &AtomicBool) -> Result<()> {
    let _in_use = loop {
        if let Some(in_use) = try_lock() {
            break in_use;
        }
        ensure!(!cancelled.load(Ordering::Relaxed), "cancelled");
        let done = DOWNLOADED.load(Ordering::Relaxed);
        progress((done < 1000).then(|| f64::from(done) / 1000.0));
        std::thread::sleep(Duration::from_millis(200));
    };
    if is_installed() {
        return Ok(());
    }
    fetch(progress, cancelled)
}

/// Installs it if it's missing, and brings the last version once a day, unless it's being used.
/// Blocking.
pub fn keep() -> Result<()> {
    if !is_supported() {
        return Ok(());
    }
    let Some(_in_use) = try_lock() else { return Ok(()) };
    let checked = folder().join("checked");
    let age = fs::metadata(&checked).and_then(|data| data.modified()).ok().and_then(|time| time.elapsed().ok());
    let is_whole = is_installed() && EXTENSIONS.iter().all(|(_, file)| folder().join(file).is_file());
    if is_whole && age.is_some_and(|age| age < BETWEEN_CHECKS) {
        return Ok(());
    }
    fetch(|_| (), &AtomicBool::new(false))
}

fn fetch(mut progress: impl FnMut(Option<f64>), cancelled: &AtomicBool) -> Result<()> {
    let mut progress = |done: Option<f64>| {
        DOWNLOADED.store(done.map_or(1000, |done| (done * 999.0) as u32), Ordering::Relaxed);
        progress(done);
    };
    progress(Some(0.0));
    let (system, place) = platform().context("There's no Firefox for this computer")?;
    let folder = folder();
    fs::create_dir_all(&folder)?;
    let client = client()?;
    let version = latest(&client, system)?;
    let current = installed_in(&folder);
    let name = format!("firefox-{version}.tar.xz");
    let sums = client.get(format!("{RELEASES}/{version}/SHA256SUMS")).send()?.error_for_status()?.text()?;
    let preferred: Vec<String> = gtk4::glib::language_names().iter().map(|name| name.to_string()).collect();
    let language = language_in(&sums, place, &name, &preferred);
    let is_newer = current.as_deref().and_then(number_of) < number_of(&version);
    let is_other = current.as_ref().is_some_and(|current| {
        *current == version && fs::read_to_string(folder.join(current).join(LANGUAGE)).ok().as_deref() != Some(language)
    });
    if is_newer || is_other {
        let file = format!("{place}/{language}/{name}");
        let sum = checksum(&sums, &file).context("Mozilla doesn't tell the sum of Firefox")?;
        let partial = folder.join("firefox.tar.xz.part");
        let unpacked = folder.join("unpacking");
        let _ = fs::remove_dir_all(&unpacked);
        let url = format!("{RELEASES}/{version}/{file}");
        let result = download(&client, &url, &partial, MAX_FIREFOX, |done| progress(Some(done)), cancelled).and_then(|found| {
            ensure!(found == sum, "The download of Firefox is damaged");
            progress(None);
            unpack(&partial, &unpacked)?;
            fs::write(unpacked.join(LANGUAGE), language)?;
            let _ = fs::remove_dir_all(folder.join(&version));
            Ok(fs::rename(&unpacked, folder.join(&version))?)
        });
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_dir_all(&unpacked);
        result?;
        log::info!("Firefox {version} is installed for the captchas");
    }
    for (_, file) in EXTENSIONS {
        let extension = folder.join(file);
        let partial = extension.with_extension("part");
        let result = fetch_extension(&client, file, &partial, cancelled).and_then(|_| Ok(fs::rename(&partial, &extension)?));
        let _ = fs::remove_file(&partial);
        // With the previous one it still works.
        match result {
            Err(e) if !extension.is_file() => return Err(e.context(format!("{file} couldn't be downloaded"))),
            Err(e) => log::warn!("{file} couldn't be updated: {e:#}"),
            Ok(()) => {}
        }
    }
    remove_others(&folder);
    Ok(fs::write(folder.join("checked"), "")?)
}

fn fetch_extension(client: &reqwest::blocking::Client, file: &str, to: &Path, cancelled: &AtomicBool) -> Result<()> {
    if file == EXTENSIONS[0].1 {
        download(client, MY_JDOWNLOADER, to, MAX_EXTENSION, |_| (), cancelled)?;
    } else {
        let (url, sum) = client.get(UBLOCK).send()?.error_for_status()?.json::<Addon>()?.file()?;
        ensure!(download(client, &url, to, MAX_EXTENSION, |_| (), cancelled)? == sum, "the download is damaged");
    }
    zip::ZipArchive::new(fs::File::open(to)?)?.by_name("manifest.json")?;
    Ok(())
}

/// What is needed of what Mozilla tells of an extension.
#[derive(Deserialize)]
struct Addon {
    current_version: AddonVersion,
}

#[derive(Deserialize)]
struct AddonVersion {
    file: AddonFile,
}

#[derive(Deserialize)]
struct AddonFile {
    url: String,
    hash: String,
}

impl Addon {
    /// Where it is, and its sum.
    fn file(self) -> Result<(String, String)> {
        let AddonFile { url, hash } = self.current_version.file;
        ensure!(url.starts_with(ADDONS), "unexpected place of an extension");
        let sum = hash.strip_prefix("sha256:").context("Mozilla doesn't tell the sum of an extension")?;
        Ok((url, sum.to_string()))
    }
}

/// Those that aren't the newest.
fn remove_others(folder: &Path) {
    let current = installed_in(folder);
    let Ok(entries) = fs::read_dir(folder) else { return };
    for name in entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()) {
        if number_of(&name).is_some() && Some(&name) != current.as_ref() {
            let _ = fs::remove_dir_all(folder.join(name));
        }
    }
}

/// Tells its sum.
fn download(
    client: &reqwest::blocking::Client,
    url: &str,
    to: &Path,
    limit: u64,
    mut progress: impl FnMut(f64),
    cancelled: &AtomicBool,
) -> Result<String> {
    let mut response = client.get(url).send()?.error_for_status()?;
    ensure!(response.status().is_success(), "unexpected answer: {}", response.status());
    let total = response.content_length();
    ensure!(total.is_none_or(|total| total <= limit), "the download is too big");
    let mut file = fs::File::create(to)?;
    let (mut sum, mut done) = (Sha256::new(), 0u64);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        if cancelled.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let read = response.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        done += read as u64;
        ensure!(done <= limit, "the download is too big");
        file.write_all(&buffer[..read])?;
        sum.update(&buffer[..read]);
        if let Some(total) = total.filter(|total| *total > 0) {
            progress((done as f64 / total as f64).min(1.0));
        }
    }
    ensure!(total.is_none_or(|total| total == done), "the download is incomplete");
    Ok(hex::encode(sum.finalize()))
}

fn unpack(archive: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    let tar = Command::new("tar").args(["--no-same-owner", "-xJf"]).arg(archive).arg("-C").arg(to).stdin(Stdio::null()).output()?;
    ensure!(tar.status.success(), "Firefox couldn't be unpacked: {}", String::from_utf8_lossy(&tar.stderr).trim());
    ensure!(to.join("firefox/firefox").is_file(), "the download has no Firefox");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numbers() {
        assert_eq!(number_of("153.9.0esr"), Some(vec![153, 9, 0]));
        assert!(number_of("153.10.0esr") > number_of("153.9.0esr"));
        assert!(None < number_of("1.0"));
        for other in ["", "profile", "unpacking", "../x", "firefox.xpi"] {
            assert_eq!(number_of(other), None, "{other}");
        }
    }

    #[test]
    fn finds_the_newest_and_removes_the_others() {
        let folder = std::env::temp_dir().join(format!("gjd-firefox-{}", gtk4::glib::uuid_string_random()));
        for version in ["153.9.0esr", "153.10.0esr", "profile"] {
            fs::create_dir_all(folder.join(version).join("firefox")).unwrap();
            fs::write(folder.join(version).join("firefox/firefox"), "").unwrap();
        }
        // One that wasn't unpacked.
        fs::create_dir_all(folder.join("160.0")).unwrap();
        assert_eq!(installed_in(&folder).as_deref(), Some("153.10.0esr"));
        remove_others(&folder);
        assert!(!folder.join("153.9.0esr").exists() && folder.join("153.10.0esr").exists() && folder.join("profile").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_sum() {
        let sums = "aa  linux-x86_64/de/firefox-1.tar.xz\nbb  linux-x86_64/en-US/firefox-1.tar.xz\n";
        assert_eq!(checksum(sums, "linux-x86_64/en-US/firefox-1.tar.xz"), Some("bb"));
        assert_eq!(checksum(sums, "firefox-1.tar.xz"), None);
    }

    #[test]
    fn speaks_the_language_of_the_user() {
        let sums: String = ["de", "en-US", "es-ES", "es-MX", "nb-NO", "pt-BR", "pt-PT", "zh-CN"].map(|name| format!("aa  linux/{name}/f.tar.xz\n")).concat()
            + "aa  linux/xpi/fr.xpi\naa  win64/fr/f.tar.xz\n";
        let language = |names: &[&str]| language_in(&sums, "linux", "f.tar.xz", &names.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert_eq!(language(&["es_ES.UTF-8", "es_ES", "es", "C"]), "es-ES");
        assert_eq!(language(&["es_MX"]), "es-MX");
        assert_eq!(language(&["es_AR", "es"]), "es-ES");
        assert_eq!(language(&["de_AT.UTF-8@euro"]), "de");
        assert_eq!(language(&["no"]), "nb-NO");
        assert_eq!(language(&["pt_BR"]), "pt-BR");
        assert_eq!(language(&["zh"]), "zh-CN");
        assert_eq!(language(&["fr", "de"]), "de");
        assert_eq!(language(&["C"]), "en-US");
    }

    #[test]
    fn extensions_only_come_from_mozilla() {
        let file = |url: &str, hash: &str| {
            let text = format!(r#"{{"current_version":{{"file":{{"url":"{url}","hash":"{hash}"}}}}}}"#);
            serde_json::from_str::<Addon>(&text).unwrap().file().ok()
        };
        assert_eq!(file("https://addons.mozilla.org/x.xpi", "sha256:aa"), Some(("https://addons.mozilla.org/x.xpi".into(), "aa".into())));
        assert_eq!(file("https://example.com/x.xpi", "sha256:aa"), None);
        assert_eq!(file("https://addons.mozilla.org/x.xpi", "md5:aa"), None);
    }

    #[test]
    fn styles_and_page_are_filled() {
        let look = Look { is_dark: true, texts: vec![("TITLE", "a <b> & c".into())], colors: vec![("WINDOW", "#123456".into())], icon: "<svg/>" };
        assert_eq!(look.fill("%TITLE% %WINDOW% %ICON% %SCHEME%"), "a &lt;b&gt; &amp; c #123456 <svg/> dark");
    }

    #[test]
    fn captcha_profiles_follow_the_account_and_never_fall_back_to_local() {
        let root = Path::new("/test");
        let first = "a".repeat(64);
        let second = "b".repeat(64);
        assert_eq!(profile_for(root, false, None), Some(root.join("mozilla")));
        assert_eq!(profile_for(root, true, None), None);
        assert_eq!(profile_for(root, true, Some("../mozilla")), None);
        let one = profile_for(root, true, Some(&first)).unwrap();
        assert_eq!(one, root.join("accounts").join(&first));
        assert_ne!(one, profile_for(root, true, Some(&second)).unwrap());
    }

    #[test]
    fn both_extensions_are_in_the_toolbar() {
        let policies: serde_json::Value = serde_json::from_str(POLICIES).unwrap();
        for (id, _) in EXTENSIONS {
            assert_eq!(policies["policies"]["ExtensionSettings"][id]["default_area"], "navbar");
        }
    }
}
