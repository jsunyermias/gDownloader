//! The local connection: JDownloader without a window only runs if it can log in to a server of
//! MyJDownloader, and this is one for it alone, with an account that lasts until it's closed. The
//! requests go to JDownloader as with a real account, see [`super`].
use super::*;
use anyhow::bail;
use rustls::{
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::DirBuilderExt,
    process::Command,
    sync::atomic::{AtomicBool, AtomicU16},
    thread::{self, JoinHandle},
};

const EMAIL: &str = "local@gjdownloader.invalid";
/// Where JDownloader listens to the browsers.
const CLICK_N_LOAD: u16 = 9666;
/// How many requests are remembered.
const SEEN: usize = 1024;
/// The options of JDownloader with the account, that it may have changed meanwhile.
const ACCOUNT: [&str; 3] = ["email", "password", "autoconnectenabledv2"];
static ROUTE: RwLock<Option<Arc<Route>>> = RwLock::new(None);
struct Route {
    folder: PathBuf,
    client: Session,
    device: String,
    /// JDownloader takes another one if it's in use.
    port: AtomicU16,
    bound: AtomicBool,
}

pub(crate) fn request(method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
    let route = ROUTE
        .read()
        .unwrap()
        .clone()
        .context("Local session is closed")?;
    ensure!(route.bound.load(Ordering::Acquire), "Waiting for device");
    let port = route.port.load(Ordering::Acquire);
    let ports = crate::jd::process::owned_ports(&route.folder);
    let port = if ports.contains(&port) { port } else { route.find(&ports)? };
    send(&route.client, port, &route.device, method, params)
}

impl Route {
    /// Among those where JDownloader listens, the one that answers.
    fn find(&self, ports: &[u16]) -> Result<u16> {
        let is_it = |port: &&u16| {
            **port != CLICK_N_LOAD && send(&self.client, **port, &self.device, "toolbar/getStatus", &[]).is_ok()
        };
        let port = *ports.iter().find(is_it).context("Waiting for local engine")?;
        self.port.store(port, Ordering::Release);
        Ok(port)
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0; N];
    getrandom::fill(&mut buf).map_err(|_| anyhow::anyhow!("Random source unavailable"))?;
    Ok(buf)
}

fn derive(secret: &[u8; 32], token: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(secret)
        .chain_update(token)
        .finalize()
        .into()
}

struct EngineSession {
    key: [u8; 32],
    regain: String,
}

struct Broker {
    route: Arc<Route>,
    secret: [u8; 32],
    sessions: HashMap<String, EngineSession>,
    /// The signatures of the last requests, as none is made twice.
    seen: VecDeque<[u8; 32]>,
}

impl Broker {
    fn new(folder: &Path, password: &str, port: u16) -> Result<Self> {
        let key = |domain: &str| -> [u8; 32] {
            Sha256::digest(format!("{EMAIL}{password}{domain}")).into()
        };
        let token = random::<20>()?;
        let client = Session {
            token: hex::encode(token),
            key: derive(&key("device"), &token),
        };
        let route = Arc::new(Route {
            folder: folder.into(),
            client,
            device: hex::encode(random::<16>()?),
            port: AtomicU16::new(port),
            bound: AtomicBool::new(false),
        });
        Ok(Self {
            route,
            secret: key("server"),
            sessions: HashMap::new(),
            seen: VecDeque::new(),
        })
    }

    fn respond(&mut self, path: &str) -> Result<String> {
        let (signed, sig) = path
            .rsplit_once("&signature=")
            .context("Signature required")?;
        let (method, query) = signed.split_once('?').context("Query required")?;
        let mut args = HashMap::new();
        for (k, v) in reqwest::Url::parse(&format!("https://localhost/?{query}"))?.query_pairs() {
            ensure!(
                args.insert(k.into_owned(), v.into_owned()).is_none(),
                "Duplicate field"
            );
        }
        let arg = |k: &str| args.get(k).map(String::as_str).context("Missing field");
        let rid = arg("rid")?.parse::<u64>()?;
        let key = if method == "/my/connect" {
            ensure!(arg("email")? == EMAIL, "Unknown user");
            self.secret
        } else {
            self.sessions
                .get(arg("sessiontoken")?)
                .context("Unknown session")?
                .key
        };
        let mut mac = Hmac::<Sha256>::new_from_slice(&key)?;
        mac.update(signed.as_bytes());
        let signature: [u8; 32] = hex::decode(sig)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid signature"))?;
        mac.verify_slice(&signature)
            .map_err(|_| anyhow::anyhow!("Invalid signature"))?;
        ensure!(!self.seen.contains(&signature), "Duplicate request");
        // JDownloader asks here with nearly each of our requests, for as long as it's open.
        if self.seen.len() == SEEN {
            self.seen.pop_front();
        }
        self.seen.push_back(signature);
        let mut reply = json!({"rid":rid});
        match method {
            "/my/connect" | "/my/reconnect" => {
                if method == "/my/reconnect" {
                    let old = arg("sessiontoken")?;
                    ensure!(
                        self.sessions[old].regain == arg("regaintoken")?,
                        "Invalid renewal"
                    );
                    self.sessions.remove(old);
                }
                // There's only one JDownloader, which may have ended without telling.
                if method == "/my/connect" {
                    self.sessions.clear();
                }
                let token = random::<20>()?;
                let regain = hex::encode(random::<20>()?);
                self.sessions.insert(
                    hex::encode(token),
                    EngineSession {
                        key: derive(&key, &token),
                        regain: regain.clone(),
                    },
                );
                reply["sessiontoken"] = hex::encode(token).into();
                reply["regaintoken"] = regain.into();
            }
            "/my/disconnect" => {
                self.sessions.remove(arg("sessiontoken")?);
            }
            "/my/binddevice" => {
                ensure!(arg("type")? == "jd", "Invalid device");
                reply["deviceid"] = self.route.device.clone().into();
                self.route.bound.store(true, Ordering::Release);
            }
            "/my/getsessioninfo" => {
                ensure!(
                    arg("queryToken")? == self.route.client.token,
                    "Unknown client"
                );
                reply["sessionToken"] = self.route.client.token.clone().into();
                reply["alive"] = true.into();
            }
            "/my/keepalive" => {}
            "/my/captchas/isEnabled" => reply["successful"] = false.into(),
            "/notify/list" => reply["types"] = json!([]),
            _ => bail!("Unsupported route"),
        }
        encode(&key, &serde_json::to_vec(&reply)?)
    }

    fn handle(&mut self, socket: TcpStream, tls: Arc<ServerConfig>) -> Result<()> {
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut stream = StreamOwned::new(ServerConnection::new(tls)?, socket);
        let mut buf = [0; 16384];
        let mut n = 0;
        let start = std::time::Instant::now();
        loop {
            ensure!(start.elapsed() < Duration::from_secs(4), "Timeout");
            let count = stream.read(&mut buf[n..])?;
            ensure!(count > 0, "Incomplete request");
            n += count;
            let mut headers = [httparse::EMPTY_HEADER; 48];
            let mut req = httparse::Request::new(&mut headers);
            let httparse::Status::Complete(size) = req.parse(&buf[..n])? else {
                continue;
            };
            ensure!(req.method == Some("POST"), "Invalid method");
            let mut len = None;
            for h in req.headers.iter() {
                ensure!(
                    !h.name.eq_ignore_ascii_case("transfer-encoding"),
                    "Unsupported framing"
                );
                if h.name.eq_ignore_ascii_case("content-length") {
                    ensure!(len.is_none(), "Duplicate size");
                    len = Some(std::str::from_utf8(h.value)?.parse::<usize>()?);
                }
            }
            let len = len.unwrap_or(0);
            ensure!(len <= buf.len() - size, "Body too large");
            if n < size + len {
                continue;
            }
            let (status, body) = match self.respond(req.path.context("Missing route")?) {
                Ok(data) => ("200 OK", data),
                // For it to log in again.
                Err(_) => ("403 Forbidden", r#"{"src":"MYJD","type":"TOKEN_INVALID"}"#.to_string()),
            };
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/aesjson-server\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())?;
            stream.flush()?;
            return Ok(());
        }
    }
}

fn needs() -> String {
    tr!("The local connection needs OpenSSL and the keytool of Java.").to_string()
}

fn tls(dir: &Path) -> Result<Arc<ServerConfig>> {
    // The private key travels only through the child pipe. The JVM gets the public certificate.
    let cert = dir.join("localhost.pem");
    let output = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "365",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-keyout",
            "-",
            "-out",
        ])
        .arg(&cert)
        .output()
        .with_context(needs)?;
    ensure!(
        output.status.success(),
        "Could not generate the local certificate"
    );
    let private = PrivateKeyDer::from_pem_slice(&output.stdout)?;
    let public = CertificateDer::from_pem_file(&cert)?;
    let tls = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(vec![public], private)?;
    let java = Command::new("java").args(["-XshowSettings:properties", "-version"]).output()?;
    ensure!(java.status.success(), "Java doesn't start");
    let properties = String::from_utf8_lossy(&java.stderr);
    let home = properties
        .lines()
        .find_map(|l| l.trim().strip_prefix("java.home = "))
        .context("Cannot locate Java trust store")?;
    let store = dir.join("cacerts");
    fs::copy(Path::new(home).join("lib/security/cacerts"), &store)?;
    let mut permissions = fs::metadata(&store)?.permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o600);
    fs::set_permissions(&store, permissions)?;
    let import = Command::new("keytool")
        .args([
            "-importcert",
            "-noprompt",
            "-alias",
            "gjd-local",
            "-storepass",
            "changeit",
            "-file",
        ])
        .arg(&cert)
        .arg("-keystore")
        .arg(store)
        .output()
        .with_context(needs)?;
    ensure!(
        import.status.success(),
        "Could not create a private Java trust store"
    );
    Ok(Arc::new(tls))
}

fn backup(folder: &Path) -> PathBuf {
    profile(folder).with_extension("gjd-backup")
}

pub(crate) fn recover(folder: &Path) -> Result<()> {
    let saved = backup(folder);
    let path = profile(folder);
    if !saved.try_exists()? {
        return Ok(());
    }
    ensure!(
        saved.symlink_metadata()?.file_type().is_file(),
        "Unsafe profile backup"
    );
    // The user may have logged in with the window of JDownloader, if this didn't end well: that
    // account stays, with the rest as it was, since the server written there doesn't exist anymore.
    let now = read_profile(folder).unwrap_or_default();
    let is_theirs = now["email"].as_str().is_some_and(|email| !email.is_empty() && email != EMAIL);
    let theirs = if is_theirs {
        let mut cfg = serde_json::from_slice(&fs::read(&saved)?)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        ACCOUNT.iter().for_each(|key| cfg[key] = now[key].clone());
        Some(cfg)
    } else {
        None
    };
    let session = folder.join("tmp/myjd.session");
    let cache = backup(folder).with_extension("gjd-session-backup");
    if cache.try_exists()? {
        ensure!(
            cache.symlink_metadata()?.file_type().is_file(),
            "Unsafe session backup"
        );
        if cache.metadata()?.len() == 0 {
            if session.try_exists()? {
                fs::remove_file(session)?;
            }
            fs::remove_file(cache)?;
        } else {
            fs::create_dir_all(folder.join("tmp"))?;
            fs::rename(cache, session)?;
        }
    }
    if let Some(cfg) = theirs {
        write_profile(folder, &cfg)?;
        fs::remove_file(saved)?;
    } else if saved.metadata()?.len() == 0 {
        if path.try_exists()? {
            fs::remove_file(path)?;
        }
        fs::remove_file(saved)?;
    } else {
        fs::rename(saved, path)?;
    }
    Ok(())
}

pub(crate) struct Service {
    folder: PathBuf,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    saved: bool,
    address: Option<std::net::SocketAddr>,
}

impl Service {
    pub(crate) fn start(folder: &Path, java: &mut Command) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("gjd-{}", hex::encode(random::<16>()?)));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let stop = Arc::new(AtomicBool::new(false));
        let mut service = Self {
            folder: folder.into(),
            dir: dir.clone(),
            stop: stop.clone(),
            worker: None,
            saved: false,
            address: None,
        };
        let tls = tls(&dir)?;
        java.arg(format!("-Djavax.net.ssl.trustStore={}", dir.join("cacerts").display())).arg("-Djavax.net.ssl.trustStorePassword=changeit");
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        service.address = Some(addr);
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        ensure!(
            (1025..=65000).contains(&port) && port != 5128,
            "Invalid local port"
        );
        let password = hex::encode(random::<32>()?);
        let mut broker = Broker::new(folder, &password, port)?;
        let cfg = json!({"email":EMAIL,"password":password,"serverhost":format!("localhost:{}",addr.port()),
            "directconnectmode":"LAN","lastlocalport":port,"autoconnectenabledv2":true,"debugenabled":false});
        let path = profile(folder);
        let saved = backup(folder);
        ensure!(
            !saved.try_exists()? && !saved.with_extension("gjd-session-backup").try_exists()?,
            "Existing MyJDownloader backup"
        );
        if path.try_exists()? {
            ensure!(
                path.symlink_metadata()?.file_type().is_file(),
                "Unsafe settings file"
            );
            fs::rename(&path, &saved)?;
        } else {
            fs::File::create_new(saved)?;
        }
        service.saved = true;
        let session = folder.join("tmp/myjd.session");
        let cache = backup(folder).with_extension("gjd-session-backup");
        // An empty one is as if there was none.
        if session.try_exists()? && session.metadata()?.len() > 0 {
            ensure!(
                session.symlink_metadata()?.file_type().is_file(),
                "Invalid session file"
            );
            fs::rename(session, cache)?;
        } else {
            fs::File::create_new(cache)?;
        }
        gtk4::glib::file_set_contents_full(
            &path,
            &serde_json::to_vec(&cfg)?,
            gtk4::glib::FileSetContentsFlags::CONSISTENT,
            0o600,
        )?;
        let route = broker.route.clone();
        service.worker = Some(thread::Builder::new().name("local-session".into()).spawn(
            move || {
                for socket in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(socket) = socket else { break };
                    let _ = broker.handle(socket, tls.clone());
                }
            },
        )?);
        *ROUTE.write().unwrap() = Some(route);
        Ok(service)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            *ROUTE.write().unwrap() = None;
            self.stop.store(true, Ordering::Release);
            if let Some(addr) = self.address {
                let _ = TcpStream::connect_timeout(&addr, Duration::from_millis(100));
            }
            let _ = worker.join();
        }
        if self.saved && recover(&self.folder).is_err() {
            log::error!("Could not restore MyJDownloader profile");
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn signed(key: &[u8; 32], query: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
        mac.update(query.as_bytes());
        format!(
            "{query}&signature={}",
            hex::encode(mac.finalize().into_bytes())
        )
    }

    #[test]
    fn authentication_is_scoped_and_replay_safe() -> Result<()> {
        let mut broker = Broker::new(Path::new("."), "fixture", 12345)?;
        let query = format!("/my/connect?email={EMAIL}&rid=4");
        let login = signed(&broker.secret, &query);
        assert!(broker.respond(&signed(&[0; 32], &query)).is_err());
        let body = broker.respond(&login)?;
        let reply = envelope(&broker.secret, &body, 4)?;
        assert!(broker.respond(&login).is_err());
        let token = reply["sessiontoken"].as_str().unwrap();
        let key = broker.sessions[token].key;
        let query = format!("/my/getsessioninfo?sessiontoken={token}&queryToken=unknown&rid=5");
        assert!(broker.respond(&signed(&key, &query)).is_err());
        let query = format!(
            "/my/getsessioninfo?sessiontoken={token}&queryToken={}&rid=6",
            broker.route.client.token
        );
        let reply = envelope(&key, &broker.respond(&signed(&key, &query))?, 6)?;
        assert_eq!(reply["alive"], true);
        let regain = &broker.sessions[token].regain;
        let renew = format!("/my/reconnect?sessiontoken={token}&regaintoken={regain}&rid=7");
        let reply = envelope(&key, &broker.respond(&signed(&key, &renew))?, 7)?;
        assert!(!broker.sessions.contains_key(token));
        assert!(broker
            .sessions
            .contains_key(reply["sessiontoken"].as_str().unwrap()));
        Ok(())
    }

    #[test]
    fn many_requests_dont_exhaust_it() -> Result<()> {
        let mut broker = Broker::new(Path::new("."), "fixture", 12345)?;
        let login = signed(&broker.secret, &format!("/my/connect?email={EMAIL}&rid=1"));
        broker.respond(&login)?;
        let (token, key) = broker.sessions.iter().map(|(token, session)| (token.clone(), session.key)).next().unwrap();
        for rid in 2..SEEN * 2 {
            broker.respond(&signed(&key, &format!("/my/keepalive?sessiontoken={token}&rid={rid}")))?;
        }
        assert_eq!(broker.seen.len(), SEEN);
        // JDownloader starts again by itself after an update.
        broker.respond(&signed(&broker.secret, &format!("/my/connect?email={EMAIL}&rid=9")))?;
        assert_eq!(broker.sessions.len(), 1);
        assert!(!broker.sessions.contains_key(&token));
        Ok(())
    }

    #[test]
    fn the_settings_come_back() -> Result<()> {
        let folder = std::env::temp_dir().join(hex::encode(random::<16>()?));
        fs::create_dir_all(folder.join("cfg"))?;
        let left = json!({"email":EMAIL,"password":"x","serverhost":"localhost:1"});
        let start = |before: &[u8], now: &Value| -> Result<()> {
            fs::write(backup(&folder), before)?;
            fs::write(profile(&folder), serde_json::to_vec(now)?)?;
            recover(&folder)?;
            assert!(!backup(&folder).exists());
            Ok(())
        };
        start(br#"{"email":"a@b.c","devicename":"d"}"#, &left)?;
        assert_eq!(read_profile(&folder)?, json!({"email":"a@b.c","devicename":"d"}));
        start(b"", &left)?;
        assert!(!profile(&folder).exists());
        // Someone logged in with the window of JDownloader.
        let new = json!({"email":"n@b.c","password":"y","autoconnectenabledv2":true,"serverhost":"localhost:1"});
        let account = json!({"email":"n@b.c","password":"y","autoconnectenabledv2":true});
        for before in ["", "spoiled"] {
            start(before.as_bytes(), &new)?;
            assert_eq!(read_profile(&folder)?, account);
        }
        start(br#"{"email":"a@b.c","devicename":"d"}"#, &new)?;
        assert_eq!(read_profile(&folder)?["devicename"], "d");
        assert_eq!(read_profile(&folder)?["email"], "n@b.c");
        fs::remove_dir_all(folder)?;
        Ok(())
    }
}
