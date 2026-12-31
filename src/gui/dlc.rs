//! Creates DLC files with links, as JDownloader does, which has nothing in its API for it.
//!
//! What's in them is encrypted here, with a random key. Only that key is sent to the service
//! of JDownloader, which encrypts it for only the programs that it knows to be able to read it.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use adw::prelude::*;
use aes::cipher::{BlockEncrypt, KeyInit};
use anyhow::{Context, Result};
use gtk4::glib;
use tr::tr;

use crate::gui::downloads_panel::{DownloadRow, PackageRow, ShownRows};
use crate::gui::package_info::show_in_files;

const SERVICE: &str = "https://service.jdownloader.org/dlcrypt/service.php";
/// Of a key as the service returns it. They're the last ones of the file.
const KEY_LENGTH: usize = 88;
const BLOCK: usize = 16;

struct File {
    url: String,
    name: String,
    size: i64,
}

struct Package {
    name: String,
    comment: String,
    files: Vec<File>,
}

/// Lets the user choose where to create a file with the links of a list whose ids are given.
/// `name` is the suggested one.
pub(crate) fn save(widget: &impl IsA<gtk4::Widget>, rows: &ShownRows, links: &[i64], name: &str) {
    let (packages, are_all) = pack(rows, links);
    if packages.is_empty() {
        let reason = tr!("Some links have no address and weren't included");
        show_toast(widget.as_ref(), adw::Toast::new(tr!("The DLC couldn't be created: {}", reason).as_ref()));
        return;
    }
    let dialog = gtk4::FileDialog::new();
    dialog.set_title(tr!("Create DLC…").trim_end_matches('…'));
    dialog.set_initial_name(Some(&format!("{}.dlc", name.replace('/', "_"))));
    let widget = widget.as_ref().clone();
    let window = widget.root().and_downcast::<gtk4::Window>();
    glib::MainContext::default().spawn_local(async move {
        let Ok(file) = dialog.save_future(window.as_ref()).await else {
            return;
        };
        let Some(path) = file.path() else {
            return;
        };
        let write = {
            let path = path.clone();
            move || write(&path, &packages)
        };
        crate::gui::spawn::api_call(write, move |result| {
            let toast = match result {
                Ok(()) => {
                    let mut text = tr!("DLC created").to_string();
                    if !are_all {
                        text = format!("{text}. {}", tr!("Some links have no address and weren't included"));
                    }
                    let toast = adw::Toast::new(&text);
                    if !crate::jd::connection::is_remote() {
                        toast.set_button_label(Some(tr!("Browse in Files").as_ref()));
                        let widget = widget.clone();
                        toast.connect_button_clicked(move |_| show_in_files(&widget, path.clone()));
                    }
                    toast
                }
                Err(e) => {
                    log::warn!("creating a DLC: {e:#}");
                    adw::Toast::new(tr!("The DLC couldn't be created: {}", e).as_ref())
                }
            };
            show_toast(&widget, toast);
        });
    });
}

fn show_toast(widget: &gtk4::Widget, toast: adw::Toast) {
    toast.set_use_markup(false);
    let overlay = widget.ancestor(adw::ToastOverlay::static_type()).and_downcast::<adw::ToastOverlay>();
    if let Some(overlay) = overlay {
        overlay.add_toast(toast);
    }
}

/// The links in their packages, in the order of the list, and whether they are all there.
fn pack(rows: &ShownRows, links: &[i64]) -> (Vec<Package>, bool) {
    let links: HashSet<i64> = links.iter().copied().collect();
    let mut are_all = true;
    let mut packages = Vec::new();
    for row in rows.store.iter::<glib::BoxedAnyObject>().flatten() {
        let Ok(package) = row.try_borrow::<PackageRow>() else {
            continue;
        };
        let children = rows.child_stores.borrow().get(&package.uuid).cloned();
        let mut files = Vec::new();
        for link in children.iter().flat_map(|links| links.iter::<glib::BoxedAnyObject>().flatten()) {
            let link = link.borrow::<DownloadRow>();
            if !link.uuid.parse().is_ok_and(|uuid| links.contains(&uuid)) {
                continue;
            }
            if link.url.is_empty() {
                are_all = false;
                continue;
            }
            files.push(File { url: link.url.clone(), name: link.name.clone(), size: link.bytes_total.max(0) });
        }
        if !files.is_empty() {
            packages.push(Package { name: package.name.clone(), comment: package.comment.clone(), files });
        }
    }
    (packages, are_all)
}

/// Blocking.
fn write(path: &Path, packages: &[Package]) -> Result<()> {
    let key: String = [glib::uuid_string_random(), glib::uuid_string_random()].iter().map(|uuid| &uuid[..8]).collect();
    let links = encrypt(&xml(packages), &key);
    let key = encrypt_key(&key).with_context(|| tr!("JDownloader's service isn't available").to_string())?;
    std::fs::write(path, links + &key)?;
    Ok(())
}

fn encode(text: &str) -> String {
    glib::base64_encode(text.as_bytes()).to_string()
}

fn xml(packages: &[Package]) -> String {
    let mut xml = format!(
        "<dlc><header><generator><app>{}</app><version>{}</version><url>{}</url></generator>\
         <tribute/><dlcxmlversion>{}</dlcxmlversion></header><content>",
        encode("gJDownloader"),
        encode(&super::version()),
        encode("https://github.com/jsunyermias/gJDownloader"),
        encode("20_02_2008"),
    );
    for Package { name, comment, files } in packages {
        let attributes = [("name", name.as_str()), ("comment", comment), ("category", "various")];
        xml.push_str("<package");
        for (attribute, value) in attributes.iter().filter(|(_, value)| !value.is_empty()) {
            xml.push_str(&format!(" {attribute}=\"{}\"", encode(value)));
        }
        xml.push('>');
        for File { url, name, size } in files {
            let [url, name, size] = [url, name, &size.to_string()].map(|text| encode(text));
            xml.push_str(&format!("<file><url>{url}</url><filename>{name}</filename><size>{size}</size></file>"));
        }
        xml.push_str("</package>");
    }
    xml + "</content></dlc>"
}

/// With AES in CBC mode, and the key also as the first block. `key` has as many bytes as one.
fn encrypt(text: &str, key: &str) -> String {
    let mut data = encode(text).into_bytes();
    data.resize(data.len().next_multiple_of(BLOCK), b' ');
    let cipher = aes::Aes128::new_from_slice(key.as_bytes()).expect("a key of 16 bytes");
    let mut last: Vec<u8> = key.into();
    for block in data.as_chunks_mut::<BLOCK>().0 {
        block.iter_mut().zip(&last).for_each(|(byte, other)| *byte ^= other);
        cipher.encrypt_block(aes::Block::from_mut_slice(block));
        last.copy_from_slice(block);
    }
    glib::base64_encode(&data).to_string()
}

fn encrypt_key(key: &str) -> Result<String> {
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(30)).build()?;
    let form = [("jd", "1"), ("srcType", "plain"), ("data", key)];
    let answer = client.post(SERVICE).form(&form).send()?.error_for_status()?.text()?;
    parse_key(&answer).context("there's no key in the answer")
}

fn parse_key(answer: &str) -> Option<String> {
    let (_, rest) = answer.split_once("<rc>")?;
    let (key, _) = rest.split_once("</rc>")?;
    let key = key.trim();
    (key.len() == KEY_LENGTH).then(|| key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockDecrypt;

    fn package() -> Package {
        let file = File { url: "https://example.com/a?b=1&c=2".into(), name: "Año <1>.zip".into(), size: 5 };
        Package { name: "Fotos & más".into(), comment: String::new(), files: vec![file] }
    }

    #[test]
    fn what_is_encrypted_can_be_read() {
        let (text, key) = (xml(&[package()]), "0123456789abcdef");
        let data = glib::base64_decode(&encrypt(&text, key));
        assert_eq!(data.len() % BLOCK, 0);
        let cipher = aes::Aes128::new_from_slice(key.as_bytes()).unwrap();
        let mut last: Vec<u8> = key.into();
        let mut decrypted = Vec::new();
        for block in data.as_chunks::<BLOCK>().0 {
            let mut plain = *aes::Block::from_slice(block);
            cipher.decrypt_block(&mut plain);
            decrypted.extend(plain.iter().zip(&last).map(|(byte, other)| byte ^ other));
            last = block.to_vec();
        }
        let decrypted = String::from_utf8(decrypted).unwrap();
        assert_eq!(glib::base64_decode(decrypted.trim_end()), text.as_bytes());
    }

    #[test]
    fn values_are_encoded() {
        let text = xml(&[package()]);
        assert!(text.contains(&format!("<package name=\"{}\" category=", encode("Fotos & más"))));
        assert!(text.contains(&format!("<url>{}</url>", encode("https://example.com/a?b=1&c=2"))));
        assert!(!text.contains('&'));
    }

    #[test]
    fn keys_have_to_be_whole() {
        let key = "k".repeat(KEY_LENGTH);
        assert_eq!(parse_key(&format!("<x><rc>{key}</rc></x>")), Some(key));
        assert_eq!(parse_key("<rc>short</rc>"), None);
        assert_eq!(parse_key("error"), None);
    }

    /// It asks the service: `GJD_DLC=file cargo test creates_a_file -- --ignored`
    #[test]
    #[ignore]
    fn creates_a_file() {
        write(Path::new(&std::env::var("GJD_DLC").unwrap()), &[package()]).unwrap();
    }
}
