//! The hashes that the user expects downloaded files to have, which are checked
//! once they finish.
//!
//! JDownloader has them too, but its API doesn't let us read or change them. So
//! they are kept here, by the id of the link, which it keeps between runs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gtk4::glib;

const FILE: &str = "hashes.json";

/// What's read at once.
const CHUNK: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Crc32,
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Crc32 => "CRC32",
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha512 => "SHA-512",
        }
    }
}

/// Reads a hash as it's found in web pages: in any case, and maybe after its
/// kind and a colon. Returns it in lower case, and its kind, which its length
/// tells.
pub fn parse(text: &str) -> Option<(Kind, String)> {
    let hash = text.rsplit(':').next()?.trim().to_ascii_lowercase();
    if !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let kind = match hash.len() {
        8 => Kind::Crc32,
        32 => Kind::Md5,
        40 => Kind::Sha1,
        64 => Kind::Sha256,
        128 => Kind::Sha512,
        _ => return None,
    };
    Some((kind, hash))
}

/// Of the check of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// There's nothing to check it with.
    #[default]
    None,
    /// Until it's downloaded.
    Waiting,
    Checking,
    Matches,
    Differs,
    /// The file couldn't be read, and why.
    Unreadable(String),
}

/// Identify replacements as well as in-place edits, including same-size writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

pub fn version(file: &Path) -> std::io::Result<Version> {
    let meta = file.metadata()?;
    Ok(Version {
        device: meta.dev(),
        inode: meta.ino(),
        size: meta.size(),
        modified: (meta.mtime(), meta.mtime_nsec()),
        changed: (meta.ctime(), meta.ctime_nsec()),
    })
}

// Older entries are just [hash, matched]. Keep the hash and recheck those once.
#[derive(serde::Deserialize, serde::Serialize)]
struct Saved(String, Option<bool>, #[serde(default)] Option<Version>);

struct Expected {
    hash: String,
    status: Status,
    version: Option<Version>,
}

impl From<Saved> for Expected {
    fn from(Saved(hash, matched, version): Saved) -> Self {
        let status = match (matched, version) {
            (Some(true), Some(_)) => Status::Matches,
            (Some(false), Some(_)) => Status::Differs,
            _ => Status::Waiting,
        };
        Self { hash, status, version }
    }
}

impl Expected {
    fn update(&mut self, current: std::io::Result<Version>) {
        match current {
            Ok(version) if self.version == Some(version) => {}
            Ok(version) => {
                self.version = Some(version);
                self.status = Status::Waiting;
            }
            Err(error) => {
                self.version = None;
                self.status = Status::Unreadable(error.to_string());
            }
        }
    }
}

thread_local! {
    /// By link.
    static EXPECTED: RefCell<Option<HashMap<String, Expected>>> = RefCell::default();
    static CHECKING: RefCell<HashSet<String>> = RefCell::default();
}

fn load() -> HashMap<String, Expected> {
    let saved: HashMap<String, Saved> = crate::config::read_file(FILE);
    saved.into_iter().map(|(link, entry)| (link, entry.into())).collect()
}

fn save(expected: &HashMap<String, Expected>) {
    let saved: HashMap<&str, Saved> = expected
        .iter()
        .map(|(link, entry)| {
            let matched = match entry.status {
                Status::Matches => Some(true),
                Status::Differs => Some(false),
                _ => None,
            };
            (link.as_str(), Saved(entry.hash.clone(), matched, entry.version))
        })
        .collect();
    crate::config::write_file(FILE, &saved);
}

pub fn tracked() -> HashSet<String> {
    with_expected(|expected| expected.keys().cloned().collect())
}

fn with_expected<T>(f: impl FnOnce(&mut HashMap<String, Expected>) -> T) -> T {
    // Local file identities and paths have no meaning on a remote device.
    if crate::jd::connection::is_remote() {
        return f(&mut HashMap::new());
    }
    EXPECTED.with_borrow_mut(|expected| f(expected.get_or_insert_with(load)))
}

/// The hash that a link is expected to have, empty if none, and how its check
/// went.
pub fn of(link: &str) -> (String, Status) {
    with_expected(|expected| {
        let expected = expected.get(link);
        expected.map(|expected| (expected.hash.clone(), expected.status.clone())).unwrap_or_default()
    })
}

/// Sets the hash that a link is expected to have, or none if `text` isn't one.
pub fn set(link: &str, text: &str) {
    if crate::jd::connection::is_remote() {
        return;
    }
    with_expected(|expected| {
        match parse(text) {
            Some((_, hash)) => {
                expected.insert(link.to_string(), Expected { hash, status: Status::Waiting, version: None })
            }
            None => expected.remove(link),
        };
        save(expected);
    });
}

/// Checks the file of a link if it has to be. Calls `on_done` when it's done,
/// with how it went.
pub fn check(
    link: &str,
    file: PathBuf,
    finished: bool,
    current: Option<std::io::Result<Version>>,
    on_done: impl FnOnce(Status) + 'static,
) {
    let job = with_expected(|expected| {
        let known = expected.get_mut(link)?;
        if !finished {
            // It may be downloaded again.
            if known.status != Status::Waiting {
                known.version = None;
                known.status = Status::Waiting;
                save(expected);
            }
            return None;
        }
        // A newly set hash may not have been in the snapshot for this refresh.
        known.update(current?);
        let stamp = known.version?;
        if known.status != Status::Waiting {
            return None;
        }
        let (kind, hash) = parse(&known.hash)?;
        // A worker for an earlier file or expected hash may still be running.
        if !CHECKING.with_borrow_mut(|links| links.insert(link.into())) {
            return None;
        }
        known.status = Status::Checking;
        Some((kind, hash, stamp))
    });
    let Some((kind, hash, stamp)) = job else {
        return;
    };
    let link = link.to_string();
    super::spawn::api_call(
        move || verify(&file, kind, stamp),
        move |result| {
            CHECKING.with_borrow_mut(|links| links.remove(&link));
            let status = match result {
                Ok(Some(actual)) if actual == hash => Status::Matches,
                Ok(Some(_)) => Status::Differs,
                Ok(None) => Status::Waiting,
                Err(e) => Status::Unreadable(e.to_string()),
            };
            let is_current = with_expected(|expected| {
                let known = expected.get_mut(&link).filter(|known| {
                    known.hash == hash && known.status == Status::Checking && known.version == Some(stamp)
                });
                let Some(known) = known else {
                    return false;
                };
                known.status = status.clone();
                save(expected);
                true
            });
            if is_current && status != Status::Waiting {
                on_done(status);
            }
        },
    );
}

// Discard the result if the path changed while queued or while reading it.
fn verify(file: &Path, kind: Kind, stamp: Version) -> std::io::Result<Option<String>> {
    if version(file)? != stamp {
        return Ok(None);
    }
    let result = calculate(file, kind);
    if version(file)? != stamp {
        return Ok(None);
    }
    result.map(Some)
}

fn calculate(file: &Path, kind: Kind) -> std::io::Result<String> {
    let mut file = std::fs::File::open(file)?;
    let checksum_type = match kind {
        Kind::Crc32 => None,
        Kind::Md5 => Some(glib::ChecksumType::Md5),
        Kind::Sha1 => Some(glib::ChecksumType::Sha1),
        Kind::Sha256 => Some(glib::ChecksumType::Sha256),
        Kind::Sha512 => Some(glib::ChecksumType::Sha512),
    };
    let mut checksum = checksum_type.and_then(glib::Checksum::new);
    let table = crc32_table();
    let mut crc = u32::MAX;
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match file.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => &chunk[..read],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        match &mut checksum {
            Some(checksum) => checksum.update(read),
            None => {
                for byte in read {
                    crc = table[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
                }
            }
        }
    }
    Ok(checksum.and_then(|checksum| checksum.string()).unwrap_or_else(|| format!("{:08x}", !crc)))
}

/// GLib doesn't have it.
fn crc32_table() -> [u32; 256] {
    std::array::from_fn(|byte| {
        (0..8).fold(byte as u32, |crc, _| if crc & 1 == 1 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hashes() {
        assert_eq!(parse(" CBF43926\n"), Some((Kind::Crc32, "cbf43926".to_string())));
        let md5 = "900150983cd24fb0d6963f7d28e17f72";
        assert_eq!(parse(&format!("MD5: {}", md5.to_uppercase())), Some((Kind::Md5, md5.to_string())));
        for not in ["", "abc", "zbf43926", "md5:", "ñbf4392"] {
            assert_eq!(parse(not), None);
        }
    }

    #[test]
    fn legacy_results_are_rechecked() {
        let saved: Saved = serde_json::from_str(r#"["cbf43926",true]"#).unwrap();
        let entry = Expected::from(saved);
        assert_eq!(entry.hash, "cbf43926");
        assert_eq!(entry.status, Status::Waiting);
    }

    #[test]
    fn cached_results_follow_the_file() {
        let path = std::env::temp_dir().join(format!("gjd-version-{}", glib::uuid_string_random()));
        std::fs::write(&path, "123456789").unwrap();
        let first = version(&path).unwrap();
        let saved = Saved("cbf43926".into(), Some(true), Some(first));
        let json = serde_json::to_string(&saved).unwrap();
        let mut entry = Expected::from(serde_json::from_str::<Saved>(&json).unwrap());
        entry.update(version(&path));
        assert_eq!(entry.status, Status::Matches);

        let replacement = path.with_extension("new");
        std::fs::write(&replacement, "987654321").unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert_eq!(verify(&path, Kind::Crc32, first).unwrap(), None);
        entry.update(version(&path));
        assert_eq!(entry.status, Status::Waiting);
        let actual = verify(&path, Kind::Crc32, entry.version.unwrap()).unwrap().unwrap();
        assert_ne!(actual, entry.hash);

        entry.status = Status::Differs;
        let moved = path.with_extension("moved");
        std::fs::rename(&path, &moved).unwrap();
        entry.update(version(&path));
        assert!(matches!(entry.status, Status::Unreadable(_)));
        std::fs::rename(moved, &path).unwrap();
        entry.update(version(&path));
        assert_eq!(entry.status, Status::Waiting);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn calculates_hashes() {
        let path = std::env::temp_dir().join(format!("gdownloader-hash-{}", std::process::id()));
        std::fs::write(&path, "123456789").unwrap();
        let known = [
            "cbf43926",
            "25f9e794323b453885f5181f1b624d0b",
            "f7c3bc1d808e04732adf679965ccc34ca7ae3441",
            "15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225",
            "d9e6762dd1c8eaf6d61b3c6192fc408d4d6d5f1176d0c29169bc24e71c3f274ad27fcd5811b313d681f7e55ec02d73d499c95455b6b5bb503acf574fba8ffe85",
        ];
        for hash in known {
            let (kind, hash) = parse(hash).unwrap();
            assert_eq!(calculate(&path, kind).unwrap(), hash);
        }
        std::fs::write(&path, vec![b'a'; 3_000_000]).unwrap();
        let long = calculate(&path, Kind::Sha256);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(long.unwrap(), "2a152c894398719c0570f83fac34ac03a0f6e8e474b995c2403aa5434f7b9dd4");
        assert!(calculate(&path, Kind::Md5).is_err());
    }
}
