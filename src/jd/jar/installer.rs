use std::io::{Read, Seek, Write};

use anyhow::{ensure, Result};

/// Check the archive structure before promotion. HTTPS provides transport authenticity.
pub(super) fn receive(
    mut source: impl Read,
    total: Option<u64>,
    file: &mut (impl Read + Write + Seek),
    progress: &mut impl FnMut(f64),
    limit: u64,
) -> Result<()> {
    ensure!(total.is_none_or(|n| n <= limit), "Installer exceeds download limit");
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        ensure!(done <= limit, "Installer exceeds download limit");
        file.write_all(&buf[..n])?;
        progress(total.filter(|n| *n > 0).map_or(-1.0, |n| (done as f64 / n as f64).min(1.0)));
    }
    ensure!(total.is_none_or(|n| n == done), "Incomplete download of JDownloader.jar");
    file.flush()?;
    file.rewind()?;
    let mut archive = zip::ZipArchive::new(file)?;
    ensure!(archive.by_name("META-INF/MANIFEST.MF")?.is_file(), "Missing JAR manifest");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn check(bytes: &[u8], size: Option<u64>, limit: u64) -> Result<()> {
        receive(bytes, size, &mut Cursor::new(Vec::new()), &mut |_| {}, limit)
    }

    #[test]
    fn checks_installer_before_promotion() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("META-INF/MANIFEST.MF", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"Manifest-Version: 1.0\nMain-Class: Example\n").unwrap();
        let data = zip.finish().unwrap().into_inner();
        let len = data.len() as u64;
        check(&data, None, len).unwrap();
        check(&data, Some(len), len).unwrap();
        assert!(check(&data, None, len - 1).is_err());
        assert!(check(&data, Some(len + 1), len + 1).is_err());
        assert!(check(b"<html>offline</html>", None, len).is_err());
    }
}
