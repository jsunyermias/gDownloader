//! What JDownloader can do with what was downloaded, for not offering the rest.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::jd::{find_jar, ExtensionStorable, JdApi, JdExtensions};

const EXTRACTION: &str = "org.jdownloader.extensions.extraction.ExtractionExtension";

static EXTRACTS: AtomicBool = AtomicBool::new(false);
static HAS_FFMPEG: AtomicBool = AtomicBool::new(false);

/// Whether the extension that extracts archives is enabled. Otherwise JDownloader keeps how each
/// one has to be extracted, and still tells it.
pub fn extracts() -> bool {
    EXTRACTS.load(Ordering::Relaxed)
}

/// Whether JDownloader has ffmpeg, which it needs for the formats of videos and music.
pub fn has_ffmpeg() -> bool {
    HAS_FFMPEG.load(Ordering::Relaxed)
}

/// To call when the extensions are known to have changed.
pub fn extensions_changed(extensions: &[ExtensionStorable]) {
    let extracts = extensions.iter().any(|extension| extension.id == EXTRACTION && extension.enabled);
    EXTRACTS.store(extracts, Ordering::Relaxed);
}

/// Asks JDownloader, as they may have been changed from there. Blocking.
pub fn refresh(api: &std::sync::Arc<JdApi>) {
    match JdExtensions::new(api.clone()).is_enabled(EXTRACTION) {
        Ok(enabled) => EXTRACTS.store(enabled, Ordering::Relaxed),
        Err(e) => log::debug!("whether it extracts: {e}"),
    }
    refresh_ffmpeg(api);
}

/// The same, only for ffmpeg. Blocking.
pub fn refresh_ffmpeg(api: &JdApi) {
    match api.get_config("org.jdownloader.controlling.ffmpeg.FFmpegSetup", "BinaryPath") {
        Ok(path) => {
            let home = find_jar().and_then(|jar| Some(jar.parent()?.to_path_buf())).unwrap_or_default();
            let is_there = path.as_str().is_some_and(|path| {
                !path.is_empty() && (crate::jd::connection::is_remote() || is_program(&home.join(path)))
            });
            HAS_FFMPEG.store(is_there, Ordering::Relaxed);
        }
        Err(e) => log::debug!("where ffmpeg is: {e}"),
    }
}

fn is_program(path: &Path) -> bool {
    path.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use super::is_program;
    use std::path::Path;

    #[test]
    fn only_files_that_can_run_are_programs() {
        assert!(is_program(Path::new("/bin/sh")));
        assert!(!is_program(Path::new("/bin")));
        assert!(!is_program(Path::new("/etc/passwd")));
        assert!(!is_program(Path::new("/no/ffmpeg")));
    }
}
