mod installer;
use std::path::{Path, PathBuf};
use log::warn;

/// Official JDownloader installer location of the standalone jar.
const JAR_DOWNLOAD_URL: &str = "https://installer.jdownloader.org/JDownloader.jar";

/// Local data directory where JDownloader is copied and run from.
fn local_jar_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("gdownloader").join("jdownloader"))
}

/// Whether it has ever been here, which [`find_jar`] may change.
pub fn is_installed() -> bool {
    std::env::var_os("JDOWNLOADER_JAR").is_some()
        || local_jar_dir().is_some_and(|folder| folder.join("JDownloader.jar").exists())
}

/// Where a JDownloader that has never been started will save the downloads.
pub fn set_first_folder(folder: &Path) -> anyhow::Result<()> {
    let settings = local_jar_dir().ok_or_else(|| anyhow::anyhow!("No local data directory"))?.join("cfg");
    let settings = settings.join("org.jdownloader.settings.GeneralSettings.json");
    if settings.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(settings.parent().unwrap_or(folder))?;
    std::fs::write(&settings, serde_json::json!({ "defaultdownloadfolder": folder }).to_string())?;
    Ok(())
}

/// Returns the path to a source JDownloader jar we can bundle/copy.
fn source_jar() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("data/resources/jd/JDownloader.jar"),
        PathBuf::from("data/JDownloader.jar"),
        PathBuf::from("JDownloader.jar"),
    ];

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            candidates.push(exe_dir.join("data/resources/jd/JDownloader.jar"));
            candidates.push(exe_dir.join("data/JDownloader.jar"));
            candidates.push(exe_dir.join("../share/gjdownloader/data/JDownloader.jar"));
        }
    }

    for c in candidates {
        if c.exists() {
            return Some(c);
        }
    }

    if let Some(home) = dirs::home_dir() {
        let sys = home.join("Documents/Projects/jdownloader/dev/JDownloader.jar");
        if sys.exists() {
            return Some(sys);
        }
    }

    None
}

/// Finds JDownloader.jar in the following order:
/// 1. The `JDOWNLOADER_JAR` environment variable (development mode, no copy)
/// 2. The file at `data/JDownloader.jar`, copied into the local data directory
/// 3. The system JDownloader working-copy jar, copied into the local data directory
///
/// The goal is to run JDownloader from its own directory in
/// `~/.local/share/gdownloader/jdownloader/`, with its own local configuration.
pub fn find_jar() -> Option<PathBuf> {
    // Development mode: use the indicated jar without copying it.
    if let Ok(p) = std::env::var("JDOWNLOADER_JAR") {
        let path = PathBuf::from(p);
        if path.exists() {
            return Some(path);
        }
    }

    let local_dir = local_jar_dir()?;
    let local_jar = local_dir.join("JDownloader.jar");

    // Without a bundled source, a previously downloaded local jar is used as is.
    let Some(source) = source_jar() else {
        return local_jar.exists().then_some(local_jar);
    };

    if let Err(e) = std::fs::create_dir_all(&local_dir) {
        warn!(
            "{}",
            tr!(
                "Unable to create local JDownloader directory {}: {}",
                local_dir.display(),
                e
            )
        );
        return None;
    }

    // Only the first time: JDownloader updates it by itself, along with the rest of its files, which
    // wouldn't match an older one.
    if !local_jar.exists() {
        if let Err(e) = std::fs::copy(&source, &local_jar) {
            warn!(
                "{}",
                tr!(
                    "Unable to copy JDownloader.jar to {}: {}",
                    local_jar.display(),
                    e
                )
            );
            return None;
        }
    }

    Some(local_jar)
}

/// Downloads JDownloader.jar into the local data directory, reporting progress as a 0..1 fraction (negative if unknown).
pub fn download_jar(mut on_progress: impl FnMut(f64)) -> anyhow::Result<PathBuf> {
    let local_dir = local_jar_dir().ok_or_else(|| anyhow::anyhow!("No local data directory"))?;
    std::fs::create_dir_all(&local_dir)?;
    let local_jar = local_dir.join("JDownloader.jar");
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(600))
        .build()?;
    let response = client.get(JAR_DOWNLOAD_URL).send()?.error_for_status()?;
    let total = response.content_length();
    let partial = local_dir.join(format!("JDownloader.jar.{}.part", gtk4::glib::uuid_string_random()));
    let mut file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&partial)?;
    let result = installer::receive(response, total, &mut file, &mut on_progress, 128 * 1024 * 1024);
    drop(file);
    if let Err(error) = result.and_then(|()| Ok(std::fs::rename(&partial, &local_jar)?)) {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    Ok(local_jar)
}
