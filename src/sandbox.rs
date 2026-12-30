//! Flatpak, where the program only sees a part of the system.
//!
//! It has no permission for the folders of the user but Downloads. The desktop lets it into those that
//! the user chooses in its dialog, now and the next times, but at a path that says nothing. There's a
//! link to them at their real one, for JDownloader and the program to know them only by it.

use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use gtk4::gio;
use gtk4::prelude::*;
use serde::{Deserialize, Serialize};

use crate::config;

const FILE: &str = "folders.json";
/// Where the desktop says which folder it is.
const REAL_PATH: &str = "xattr::document-portal.host-path";

#[derive(Clone, Serialize, Deserialize)]
struct Folder {
    /// Where the desktop has put it.
    inside: PathBuf,
    real: PathBuf,
}

pub fn is_flatpak() -> bool {
    static IS_FLATPAK: LazyLock<bool> = LazyLock::new(|| Path::new("/.flatpak-info").exists());
    *IS_FLATPAK
}

/// Puts again in their place the folders that were chosen the other times.
pub fn set_up() {
    if !is_flatpak() {
        return;
    }
    for folder in config::read_file::<Vec<Folder>>(FILE) {
        // Also if it isn't there now, as in a disk that isn't connected: it fails to be written then.
        if let Err(e) = link(&folder) {
            log::warn!("a folder chosen before can't be used: {e:#}");
        }
    }
    // What was written out of them would be lost with the program.
    for place in [gtk4::glib::home_dir().as_path(), Path::new("/media"), Path::new("/mnt"), Path::new("/")] {
        if temporary(place) == Some(true) {
            let _ = allow_writing(place, false);
        }
    }
}

/// The path to use for a folder that the user has just chosen, which is `path` if it's not in Flatpak.
pub fn chosen(path: PathBuf) -> PathBuf {
    if !is_flatpak() {
        return path;
    }
    let real = match real_path(&path) {
        Ok(real) => real,
        // As those in Downloads, which aren't in another path.
        Err(e) => {
            log::debug!("the chosen folder has no other path: {e:#}");
            return path;
        }
    };
    let folder = Folder { inside: path.clone(), real: real.clone() };
    if let Err(e) = link(&folder) {
        log::warn!("the chosen folder can't be put in its place: {e:#}");
        return path;
    }
    let mut folders: Vec<Folder> = config::read_file(FILE);
    folders.retain(|other| other.real != real);
    folders.push(folder);
    config::write_file(FILE, &folders);
    real
}

/// Whether what is saved in `path` stays there. Always, if it's not in Flatpak.
pub fn is_reachable(path: &Path) -> bool {
    if !is_flatpak() {
        return true;
    }
    existing_directory(path).is_some_and(|dir| temporary(dir) == Some(false))
}

// Only a missing component can be created later. A broken link, a regular file
// or a failed lookup must not inherit the filesystem of an earlier ancestor.
fn existing_directory(path: &Path) -> Option<&Path> {
    if !path.is_absolute() || path.components().any(|c| c == std::path::Component::ParentDir) {
        return None;
    }
    for dir in path.ancestors() {
        match dir.symlink_metadata() {
            Ok(_) => return dir.is_dir().then_some(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Whether what is in `dir` is lost with the program. GIO doesn't know all the types, but it knows this one.
fn temporary(dir: &Path) -> Option<bool> {
    let info = gio::File::for_path(dir)
        .query_filesystem_info("filesystem::type", gio::Cancellable::NONE).ok()?;
    Some(info.attribute_string("filesystem::type").is_some_and(|kind| kind == "tmpfs"))
}

fn real_path(path: &Path) -> Result<PathBuf> {
    let info =
        gio::File::for_path(path).query_info(REAL_PATH, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)?;
    let real = info.attribute_string(REAL_PATH).context("the desktop doesn't say where it is")?;
    let real = decode(&real);
    anyhow::ensure!(real.is_absolute(), "{} isn't a path", real.display());
    Ok(real)
}

/// GIO writes as `\xc3` the bytes that aren't plain text, such as those of accents.
fn decode(text: &str) -> PathBuf {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, others)) = rest.split_first() {
        let code = others.strip_prefix(b"x").and_then(|code| std::str::from_utf8(code.get(..2)?).ok());
        match code.filter(|_| first == b'\\').and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                rest = &others[3..];
            }
            None => {
                bytes.push(first);
                rest = others;
            }
        }
    }
    // As in C.
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    std::ffi::OsString::from_vec(bytes).into()
}

fn link(folder: &Folder) -> Result<()> {
    let real = &folder.real;
    anyhow::ensure!(folder.inside.is_absolute() && real.is_absolute(), "expected absolute paths");
    anyhow::ensure!(!real.components().any(|c| c == std::path::Component::ParentDir), "invalid alias");
    if real.is_dir() && is_reachable(real) {
        return Ok(());
    }
    let parent = real.parent().context("it has no parent")?;
    // The folders that don't exist here yet, and the one where they start.
    let made: Vec<&Path> = parent.ancestors().take_while(|folder| !folder.exists()).collect();
    let first = existing_directory(parent).context("invalid alias parent")?;
    if is_flatpak() {
        anyhow::ensure!(temporary(first) == Some(true), "not a temporary alias parent");
    }
    allow_writing(first, true)?;
    let result = (|| {
        std::fs::create_dir_all(parent)?;
        clear(real)?;
        std::os::unix::fs::symlink(&folder.inside, real)?;
        Ok(())
    })();
    for folder in made.into_iter().chain([first]) {
        let _ = allow_writing(folder, false);
    }
    result
}

/// Removes the links that there are in `path`, which is one or has those of the folders inside it.
fn clear(path: &Path) -> std::io::Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(data) if data.is_symlink() => std::fs::remove_file(path),
        Ok(data) => {
            if !data.is_dir() || (is_flatpak() && temporary(path) != Some(true)) {
                return Err(std::io::Error::other("not a temporary alias directory"));
            }
            allow_writing(path, true)?;
            for inside in std::fs::read_dir(path)? {
                clear(&inside?.path())?;
            }
            // It fails if there's anything else.
            std::fs::remove_dir(path)
        }
    }
}

fn allow_writing(folder: &Path, is_allowed: bool) -> std::io::Result<()> {
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(if is_allowed { 0o755 } else { 0o555 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_missing_directories_can_be_created_later() {
        let root = std::env::temp_dir().join(format!("gjd-paths-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("file"), b"keep").unwrap();
        std::os::unix::fs::symlink(root.join("missing"), root.join("broken")).unwrap();
        assert_eq!(existing_directory(&root.join("new/sub")), Some(root.as_path()));
        for name in ["file", "file/sub", "broken/sub", "new/../other"] {
            assert_eq!(existing_directory(&root.join(name)), None);
        }
        assert!(clear(&root.join("file")).is_err());
        assert_eq!(std::fs::read(root.join("file")).unwrap(), b"keep");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn paths_are_decoded() {
        assert_eq!(decode("/home/a/Espa\\xc3\\xb1a x\\x00"), Path::new("/home/a/España x"));
        assert_eq!(decode("/a\\x5cb"), Path::new("/a\\b"));
    }

    #[test]
    fn folders_are_at_their_place() {
        let root = std::env::temp_dir().join(format!("gjd-sandbox-{}", std::process::id()));
        let inside = root.join("doc");
        std::fs::create_dir_all(inside.join("films/new")).unwrap();
        let folder = |inside: PathBuf, real: &str| Folder { inside, real: root.join(real) };
        link(&folder(inside.join("films/new"), "home/films/new")).unwrap();
        assert!(root.join("home/films/new").is_dir());
        assert!(std::fs::write(root.join("home/films/lost"), "").is_err());
        // The one that has it, afterwards. It wouldn't be there without Flatpak.
        allow_writing(&root.join("home"), true).unwrap();
        clear(&root.join("home/films")).unwrap();
        assert!(inside.join("films/new").is_dir());
        link(&folder(inside.join("films"), "home/films")).unwrap();
        assert!(root.join("home/films/new").is_dir());
        // One that isn't there now can't be written.
        link(&folder(inside.join("none"), "home/disk")).unwrap();
        assert!(std::fs::create_dir_all(root.join("home/disk/x")).is_err());
        for place in ["", "home"] {
            allow_writing(&root.join(place), true).unwrap();
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
