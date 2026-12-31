//! MyJDownloader authentication is remote. Device requests have exactly one route.
pub(crate) mod local;
pub(crate) mod remote;

use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, LazyLock, RwLock,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config;
use crate::jd::MyJdError;

const SETTINGS: &str = "org.jdownloader.api.myjdownloader.MyJDownloaderSettings.json";
static SESSION: RwLock<Option<Arc<LocalSession>>> = RwLock::new(None);
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("HTTP client")
});

struct Session {
    token: String,
    key: [u8; 32],
}

struct LocalSession {
    client: Session,
    folder: PathBuf,
}

fn next_id() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let last = LAST
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            Some(now.max(n + 1))
        })
        .unwrap();
    now.max(last + 1)
}

fn encode(key: &[u8; 32], payload: &[u8]) -> Result<String> {
    let mut buffer = payload.to_vec();
    buffer.resize(payload.len() + 16, 0);
    let cipher = cbc::Encryptor::<aes::Aes128>::new((&key[16..]).into(), (&key[..16]).into());
    Ok(STANDARD.encode(
        cipher
            .encrypt_padded_mut::<Pkcs7>(&mut buffer, payload.len())
            .map_err(|_| anyhow::anyhow!("Cannot encode MyJDownloader request"))?,
    ))
}

/// JDownloader only sends in Base64 what is JSON, and not the images.
fn decode(key: &[u8; 32], body: &[u8]) -> Result<Vec<u8>> {
    let mut buffer = STANDARD.decode(body.trim_ascii()).unwrap_or_else(|_| body.to_vec());
    let cipher = cbc::Decryptor::<aes::Aes128>::new((&key[16..]).into(), (&key[..16]).into());
    Ok(cipher
        .decrypt_padded_mut::<Pkcs7>(&mut buffer)
        .map_err(|_| anyhow::anyhow!("Invalid MyJDownloader response"))?
        .to_vec())
}

fn envelope(key: &[u8; 32], text: &str, rid: u64) -> Result<Value> {
    let value: Value = serde_json::from_slice(&decode(key, text.as_bytes())?)?;
    ensure!(
        value["rid"].as_u64() == Some(rid),
        "Unexpected MyJDownloader response ID"
    );
    Ok(value)
}

fn profile(folder: &Path) -> PathBuf {
    folder.join("cfg").join(SETTINGS)
}

fn read_profile(folder: &Path) -> Result<Value> {
    let path = profile(folder);
    if !path.try_exists()? {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    ensure!(value.is_object(), "Invalid MyJDownloader settings");
    Ok(value)
}

pub(crate) fn saved(folder: &Path) -> Result<()> {
    if SESSION
        .read()
        .unwrap()
        .as_ref()
        .is_some_and(|s| s.folder == folder)
    {
        return Ok(());
    }
    let cfg = read_profile(folder)?;
    check(
        folder,
        cfg["email"].as_str().unwrap_or_default(),
        cfg["password"].as_str().unwrap_or_default(),
    )?
    .save()
}

/// An account that is right, but isn't kept yet.
pub(crate) struct Login {
    session: LocalSession,
    email: String,
    password: String,
}

/// Only checks it. See [`Login::save`].
pub(crate) fn check(folder: &Path, email: &str, password: &str) -> Result<Login> {
    let email = email.trim().to_lowercase();
    let session = authenticate(folder, &email, password)?;
    Ok(Login { session, email, password: password.to_owned() })
}

impl Login {
    /// Leaves it to JDownloader, which can't be running.
    pub(crate) fn save(self) -> Result<()> {
        let folder = &self.session.folder;
        // Use the engine's own profile. Never put credentials on the Java command line.
        let mut cfg = read_profile(folder)?;
        cfg["email"] = json!(self.email);
        cfg["password"] = json!(self.password);
        cfg["autoconnectenabledv2"] = json!(true);
        cfg["directconnectmode"] = json!("LAN");
        cfg["serverhost"] = json!("api.jdownloader.org");
        cfg["debugenabled"] = json!(false);
        // Otherwise the new one would be forgotten.
        config::try_set_strings(&[(FORGET, "")])?;
        write_profile(folder, &cfg)?;
        *SESSION.write().unwrap() = Some(Arc::new(self.session));
        Ok(())
    }
}

fn write_profile(folder: &Path, cfg: &Value) -> Result<()> {
    std::fs::create_dir_all(folder.join("cfg"))?;
    gtk4::glib::file_set_contents_full(
        profile(folder),
        &serde_json::to_vec(cfg)?,
        gtk4::glib::FileSetContentsFlags::CONSISTENT,
        0o600,
    )?;
    Ok(())
}

/// The setting that tells that the account has to be forgotten. It's removed once JDownloader ends, as
/// it's connected with it until then and would write it again, and it's tried until it's done:
/// [`forget_if_asked`].
pub(crate) const FORGET_ACCOUNT: (&str, &str) = (FORGET, "yes");
const FORGET: &str = "forget_account";

/// To call while JDownloader isn't running.
pub(crate) fn forget_if_asked(folder: &Path) -> Result<()> {
    if config::get_string(FORGET).as_deref() != Some(FORGET_ACCOUNT.1) {
        return Ok(());
    }
    forget(folder)?;
    clear();
    config::try_set_strings(&[(FORGET, "")])
}

fn forget(folder: &Path) -> Result<()> {
    let content = match std::fs::read(profile(folder)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        // It may be there the next time: it isn't written over.
        content => content?,
    };
    // JDownloader wouldn't understand it either if it was spoiled, but the password may still be there.
    let cfg: Option<Value> = serde_json::from_slice(&content).ok();
    let mut cfg = cfg.filter(Value::is_object).unwrap_or_else(|| json!({}));
    cfg["email"] = Value::Null;
    cfg["password"] = Value::Null;
    cfg["autoconnectenabledv2"] = json!(false);
    write_profile(folder, &cfg)
}

fn authenticate(folder: &Path, email: &str, password: &str) -> Result<LocalSession> {
    let (client, _) = Account::new(email, password)?.connect()?;
    Ok(LocalSession { client, folder: folder.to_owned() })
}

struct Account {
    email: String,
    server: [u8; 32],
    device: [u8; 32],
}

impl Account {
    fn new(email: &str, password: &str) -> Result<Self> {
        ensure!(
            email.contains('@') && !password.is_empty(),
            "MyJDownloader login required"
        );
        let secret = |domain: &str| -> [u8; 32] {
            Sha256::new()
                .chain_update(email)
                .chain_update(password)
                .chain_update(domain)
                .finalize()
                .into()
        };
        Ok(Self { email: email.to_owned(), server: secret("server"), device: secret("device") })
    }

    fn connect(&self) -> Result<(Session, [u8; 32])> {
        let mut url = reqwest::Url::parse("https://api.jdownloader.org/my/connect")?;
        url.query_pairs_mut()
            .append_pair("email", &self.email)
            .append_pair("appkey", "io.github.jsunyermias.gjdownloader");
        let answer = server_request(url, &self.server)?;
        let token = answer["sessiontoken"].as_str().context("Missing MyJDownloader session")?;
        ensure!(!token.is_empty(), "Empty session");
        let bytes = hex::decode(token)?;
        let derive = |secret: &[u8; 32]| -> [u8; 32] {
            Sha256::new().chain_update(secret).chain_update(&bytes).finalize().into()
        };
        Ok((Session { token: token.to_owned(), key: derive(&self.device) }, derive(&self.server)))
    }
}

fn server_request(mut url: reqwest::Url, server: &[u8; 32]) -> Result<Value> {
    let rid = next_id();
    url.query_pairs_mut().append_pair("rid", &rid.to_string());
    let mut mac = Hmac::<Sha256>::new_from_slice(server)?;
    mac.update(url.path().as_bytes());
    mac.update(b"?");
    mac.update(url.query().unwrap().as_bytes());
    url.query_pairs_mut()
        .append_pair("signature", &hex::encode(mac.finalize().into_bytes()));
    let answer = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?
        .get(url)
        .send()
        .and_then(|response| Ok((response.status(), response.text()?)));
    let (status, text) = answer.map_err(|e| {
        log::warn!("MyJDownloader: {}", e.without_url());
        MyJdError::Offline
    })?;
    if !status.is_success() {
        let error = refusal(&text);
        log::warn!("MyJDownloader request failed ({status}): {error}");
        return Err(error.into());
    }
    envelope(server, &text, rid)
}

/// Why MyJDownloader doesn't let in, which it tells without encrypting.
fn refusal(text: &str) -> MyJdError {
    let answer: Value = serde_json::from_str(text).unwrap_or_default();
    match answer["type"].as_str().unwrap_or_default() {
        "AUTH_FAILED" | "EMAIL_INVALID" => MyJdError::BadLogins,
        "ERROR_EMAIL_NOT_CONFIRMED" => MyJdError::Unconfirmed,
        "OUTDATED" => MyJdError::Outdated,
        _ => MyJdError::Offline,
    }
}

pub(crate) fn clear() {
    *SESSION.write().unwrap() = None;
}

fn target(cfg: &Value) -> Result<(u16, &str)> {
    let port = u16::try_from(cfg["lastlocalport"].as_u64().unwrap_or_default())?;
    let id = cfg["uniquedeviceidv2"].as_str().unwrap_or_default();
    ensure!(
        port > 1024
            && port != 5128
            && !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Direct Connection unavailable"
    );
    Ok((port, id))
}

pub(super) fn request(method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
    let session = SESSION
        .read()
        .unwrap()
        .clone()
        .context("MyJDownloader login required")?;
    let cfg = read_profile(&session.folder)?;
    let (port, id) = target(&cfg)?;
    ensure!(
        crate::jd::process::owns_port(&session.folder, port),
        "Waiting for local JDownloader"
    );
    let result = send(&session.client, port, id, method, params);
    // Renew an expired login for subsequent requests. Never replay a command.
    if result.as_ref().is_err_and(|e| e.is::<Expired>()) {
        renew(&session, &cfg);
    }
    result
}

#[derive(Debug)]
struct Expired;
impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MyJDownloader session expired")
    }
}
impl std::error::Error for Expired {}

fn renew(session: &Arc<LocalSession>, cfg: &Value) {
    // Limit reauthentication attempts across concurrent polling threads.
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let Ok(mut last) = LAST.try_lock() else {
        return;
    };
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    let (Some(email), Some(password)) = (cfg["email"].as_str(), cfg["password"].as_str()) else {
        return;
    };
    if let Ok(new) = authenticate(&session.folder, &email.to_lowercase(), password) {
        let mut current = SESSION.write().unwrap();
        if current.as_ref().is_some_and(|s| Arc::ptr_eq(s, session)) {
            *current = Some(Arc::new(new));
        }
    }
}

fn send(
    session: &Session,
    port: u16,
    id: &str,
    method: &str,
    params: &[&str],
) -> Result<(Vec<u8>, u64)> {
    send_to(session, &format!("http://127.0.0.1:{port}"), id, method, params)
}

fn device_request(
    session: &Session,
    origin: &str,
    id: &str,
    method: &str,
    params: &[&str],
) -> Result<(reqwest::blocking::Request, u64)> {
    let path = format!("/{}", method.trim_start_matches('/'));
    let rid = next_id();
    let params: Vec<_> = params
        .iter()
        .map(|p| if *p == "null" { Value::Null } else { json!(p) })
        .collect();
    let payload = json!({"apiVer":1,"rid":rid,"url":path,"params":params});
    let url = format!("{origin}/t_{}_{id}{path}", session.token);
    let request = CLIENT
        .post(url)
        .timeout(super::timeout(method))
        .header("Content-Type", "application/aesjson-jd; charset=utf-8")
        .body(encode(&session.key, &serde_json::to_vec(&payload)?)?)
        .build()
        .map_err(reqwest::Error::without_url)?;
    Ok((request, rid))
}

fn send_to(
    session: &Session,
    origin: &str,
    id: &str,
    method: &str,
    params: &[&str],
) -> Result<(Vec<u8>, u64)> {
    let (request, rid) = device_request(session, origin, id, method, params)?;
    let response = CLIENT.execute(request).map_err(reqwest::Error::without_url)?;
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(Expired.into());
    }
    ensure!(
        response.status().is_success(),
        "JDownloader {method} failed ({})",
        response.status()
    );
    Ok((
        decode(
            &session.key,
            &response.bytes().map_err(reqwest::Error::without_url)?,
        )?,
        rid,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_responses_must_match_the_request() {
        let key = [42; 32];
        let body = encode(&key, br#"{"rid":7,"data":true}"#).unwrap();
        // Independent OpenSSL AES-128-CBC fixture.
        assert_eq!(body, "a0hZR/LCPqTNOreo33MdCBJGWtRb1ubMxGlUazDyutE=");
        assert_eq!(envelope(&key, &body, 7).unwrap()["data"], true);
        assert!(envelope(&key, &body, 8).is_err());
        assert!(envelope(&key, "{}", 7).is_err());
    }
    #[test]
    fn forgets_the_account_but_not_the_rest() {
        let folder = std::env::temp_dir().join(gtk4::glib::uuid_string_random().as_str());
        forget(&folder).unwrap();
        assert!(!folder.exists());
        write_profile(&folder, &json!({"email":"a@b.c","password":"x","autoconnectenabledv2":true,"devicename":"d"})).unwrap();
        forget(&folder).unwrap();
        let left = read_profile(&folder).unwrap();
        assert_eq!(left, json!({"email":null,"password":null,"autoconnectenabledv2":false,"devicename":"d"}));
        std::fs::write(profile(&folder), "{\"password\":\"x").unwrap();
        forget(&folder).unwrap();
        assert!(!std::fs::read_to_string(profile(&folder)).unwrap().contains('x'));
        // What can't be read stays as it is.
        std::fs::remove_file(profile(&folder)).unwrap();
        std::fs::create_dir(profile(&folder)).unwrap();
        assert!(forget(&folder).is_err());
        assert!(profile(&folder).is_dir());
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn images_come_without_base64() {
        let key = [42; 32];
        let image = b"\x89PNG\r\n\x1a\nimage";
        let sent = encode(&key, image).unwrap();
        assert_eq!(decode(&key, sent.as_bytes()).unwrap(), image);
        assert_eq!(decode(&key, &STANDARD.decode(sent).unwrap()).unwrap(), image);
        assert!(decode(&key, b"<html>").is_err());
    }
    #[test]
    fn tells_a_wrong_password_from_no_connection() {
        assert_eq!(refusal(r#"{"src":"MYJD","type":"AUTH_FAILED"}"#), MyJdError::BadLogins);
        assert_eq!(refusal(r#"{"src":"MYJD","type":"MAINTENANCE"}"#), MyJdError::Offline);
        assert_eq!(refusal("<html>"), MyJdError::Offline);
    }

    #[test]
    fn requires_a_direct_device() {
        for port in [0, 5128, 65536] {
            assert!(target(&json!({"lastlocalport":port,"uniquedeviceidv2":"abc"})).is_err());
        }
        assert!(target(&json!({"lastlocalport":3129,"uniquedeviceidv2":"bad/id"})).is_err());
        assert!(target(&json!({"lastlocalport":3129,"uniquedeviceidv2":"abc"})).is_ok());
    }

    #[test]
    fn encrypted_post_to_local_device() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let key = [37; 32];
        let peer = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "POST /t_abcd_1234/toolbar/getStatus HTTP/1.1");
            let mut size = 0;
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line.trim().is_empty() {
                    break;
                }
                if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                    size = len.trim().parse::<usize>().unwrap();
                }
            }
            let mut data = vec![0; size];
            reader.read_exact(&mut data).unwrap();
            let body = decode(&key, &data).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["url"], "/toolbar/getStatus");
            assert_eq!(request["params"], json!([]));
            let reply = json!({"rid":request["rid"],"data":{"running":true}});
            let response = encode(&key, reply.to_string().as_bytes()).unwrap();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
            )
            .unwrap();
        });
        let session = Session {
            token: "abcd".into(),
            key,
        };
        let (body, rid) = send(&session, port, "1234", "toolbar/getStatus", &[]).unwrap();
        peer.join().unwrap();
        let reply: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(reply["rid"], rid);
        assert_eq!(reply["data"]["running"], true);
    }
}
