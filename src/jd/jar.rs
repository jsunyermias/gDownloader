mod installer;
use std::path::{Path, PathBuf};

/// Official JDownloader installer location of the standalone jar.
const JAR_DOWNLOAD_URL: &str = "https://installer.jdownloader.org/JDownloader.jar";

/// Local data directory where JDownloader is copied and run from.
fn local_jar_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("gdownloader").join("jdownloader"))
}

/// Use the same discovery rules for the welcome screen and the launcher.
pub fn is_installed() -> bool {
    find_jar().is_some()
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

/// Neither package bundles an engine. Development builds can opt in explicitly.
pub fn find_jar() -> Option<PathBuf> {
    select_jar(std::env::var_os("JDOWNLOADER_JAR").map(PathBuf::from), local_jar_dir())
}

fn select_jar(explicit: Option<PathBuf>, local: Option<PathBuf>) -> Option<PathBuf> {
    explicit.filter(|p| p.is_file()).or_else(|| {
        local.map(|dir| dir.join("JDownloader.jar")).filter(|p| p.is_file())
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_regular_files_count_as_installed() {
        let dir = std::env::temp_dir().join(format!("gjd-engine-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let local = dir.join("JDownloader.jar");
        let explicit = dir.join("other.jar");
        assert_eq!(select_jar(Some(dir.clone()), Some(dir.clone())), None);
        std::fs::write(&local, b"local").unwrap();
        assert_eq!(select_jar(Some(explicit.clone()), Some(dir.clone())), Some(local));
        std::fs::write(&explicit, b"explicit").unwrap();
        assert_eq!(select_jar(Some(explicit.clone()), Some(dir.clone())), Some(explicit));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
