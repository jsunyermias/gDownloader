//! The hashes that the user expects downloaded files to have, which are checked
//! once they finish.
//!
//! JDownloader has them too, but its API doesn't let us read or change them. So
//! they are kept here, by the id of the link, which it keeps between runs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::Read;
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

struct Expected {
    hash: String,
    status: Status,
}

thread_local! {
    /// By link.
    static EXPECTED: RefCell<Option<HashMap<String, Expected>>> = RefCell::default();
    static CHECKING: RefCell<HashSet<String>> = RefCell::default();
}

fn load() -> HashMap<String, Expected> {
    // Each one is `[hash, whether it matched]`, null until it's checked.
    let saved: HashMap<String, (String, Option<bool>)> = crate::config::read_file(FILE);
    saved
        .into_iter()
        .map(|(link, (hash, matched))| {
            let status = match matched {
                None => Status::Waiting,
                Some(true) => Status::Matches,
                Some(false) => Status::Differs,
            };
            (link, Expected { hash, status })
        })
        .collect()
}

fn save(expected: &HashMap<String, Expected>) {
    let saved: HashMap<&str, (&str, Option<bool>)> = expected
        .iter()
        .map(|(link, Expected { hash, status })| {
            let matched = match status {
                Status::Matches => Some(true),
                Status::Differs => Some(false),
                _ => None,
            };
            (link.as_str(), (hash.as_str(), matched))
        })
        .collect();
    crate::config::write_file(FILE, &saved);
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
            Some((_, hash)) => expected.insert(link.to_string(), Expected { hash, status: Status::Waiting }),
            None => expected.remove(link),
        };
        save(expected);
    });
}

/// Checks the file of a link if it has to be. Calls `on_done` when it's done,
/// with how it went.
pub fn check(link: &str, file: PathBuf, finished: bool, on_done: impl FnOnce(Status) + 'static) {
    let hash = with_expected(|expected| {
        let known = expected.get_mut(link)?;
        if !finished {
            // It may be downloaded again.
            if known.status != Status::Waiting {
                known.status = Status::Waiting;
                save(expected);
            }
            return None;
        }
        // That of another hash may still be going on.
        if known.status != Status::Waiting || !CHECKING.with_borrow_mut(|links| links.insert(link.into())) {
            return None;
        }
        known.status = Status::Checking;
        Some(known.hash.clone())
    });
    let Some((kind, hash)) = hash.as_deref().and_then(parse) else {
        return;
    };
    let link = link.to_string();
    super::spawn::api_call(
        move || calculate(&file, kind),
        move |result| {
            CHECKING.with_borrow_mut(|links| links.remove(&link));
            let status = match result {
                Ok(actual) if actual == hash => Status::Matches,
                Ok(_) => Status::Differs,
                Err(e) => Status::Unreadable(e.to_string()),
            };
            let is_current = with_expected(|expected| {
                let known = expected
                    .get_mut(&link)
                    .filter(|known| known.hash == hash && known.status == Status::Checking);
                let Some(known) = known else {
                    return false;
                };
                known.status = status.clone();
                save(expected);
                true
            });
            if is_current {
                on_done(status);
            }
        },
    );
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
