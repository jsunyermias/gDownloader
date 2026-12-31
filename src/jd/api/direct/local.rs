//! Single-engine, ephemeral MyJD authentication. Device calls stay on Direct.
use super::*;
use anyhow::bail;
use rustls::{
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::DirBuilderExt,
    process::Command,
    sync::atomic::AtomicBool,
    thread::{self, JoinHandle},
};

const EMAIL: &str = "local@gjdownloader.invalid";
static ROUTE: RwLock<Option<Arc<Route>>> = RwLock::new(None);
struct Route {
    client: Session,
    device: String,
    port: u16,
    bound: AtomicBool,
}

pub(crate) fn request(method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
    let route = ROUTE
        .read()
        .unwrap()
        .clone()
        .context("Local session is closed")?;
    ensure!(route.bound.load(Ordering::Acquire), "Waiting for device");
    ensure!(
        crate::jd::process::owns_port(&route.client.folder, route.port),
        "Waiting for local engine"
    );
    ensure!(loopback(route.port), "Direct listener is not local");
    send(&route.client, route.port, &route.device, method, params)
}

fn loopback(port: u16) -> bool {
    let addr = format!("0100007F:{port:04X}");
    fs::read_to_string("/proc/net/tcp").is_ok_and(|s| {
        s.lines().any(|l| {
            let mut cols = l.split_whitespace();
            cols.nth(1) == Some(&addr) && cols.nth(1) == Some("0A")
        })
    })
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
    seen: HashSet<[u8; 32]>,
}

impl Broker {
    fn new(folder: &Path, password: &str, port: u16) -> Result<Self> {
        let key = |domain: &str| -> [u8; 32] {
            Sha256::digest(format!("{EMAIL}{password}{domain}")).into()
        };
        let token = random::<20>()?;
        let client = Session {
            folder: folder.into(),
            token: hex::encode(token),
            key: derive(&key("device"), &token),
            server_key: derive(&key("server"), &token),
        };
        let route = Arc::new(Route {
            client,
            device: hex::encode(random::<16>()?),
            port,
            bound: AtomicBool::new(false),
        });
        Ok(Self {
            route,
            secret: key("server"),
            sessions: HashMap::new(),
            seen: HashSet::new(),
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
        ensure!(
            self.seen.len() < 65536 && self.seen.insert(signature),
            "Duplicate or exhausted session"
        );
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
                ensure!(self.sessions.len() < 32, "Too many sessions");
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
                Err(_) => ("403 Forbidden", String::new()),
            };
            write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/aesjson-server\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())?;
            stream.flush()?;
            return Ok(());
        }
    }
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
        .context("OpenSSL is required for local mode")?;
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
    let java = Command::new("java")
        .env("LD_PRELOAD", dir.join("loopback.so"))
        .env("GJD_VERIFY_LOOPBACK", "1")
        .args(["-XshowSettings:properties", "-version"])
        .output()?;
    let properties = String::from_utf8_lossy(&java.stderr);
    ensure!(java.status.success() && properties.lines().any(|line|line=="GJD_LOOPBACK_OK"),"Cannot verify the loopback guard. Check whether the temporary directory allows shared libraries.");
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
        .context("Java keytool is required for local mode")?;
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
    if path.try_exists()? {
        let cfg = read_profile(folder)?;
        ensure!(
            cfg["email"] == EMAIL,
            "MyJDownloader profile changed. Review the saved backup before restarting."
        );
    }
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
    if saved.metadata()?.len() == 0 {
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
        ensure!(
            !dir.to_string_lossy().contains([' ', ':', '\n']),
            "Unsafe temporary directory for local mode"
        );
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
        let library = dir.join("loopback.so");
        fs::write(
            &library,
            include_bytes!(concat!(env!("OUT_DIR"), "/loopback.so")),
        )?;
        let tls = tls(&dir)?;
        java.env("LD_PRELOAD", &library)
            .arg("-Djava.net.preferIPv4Stack=true")
            .arg(format!(
                "-Djavax.net.ssl.trustStore={}",
                dir.join("cacerts").display()
            ))
            .arg("-Djavax.net.ssl.trustStorePassword=changeit");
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
            read_profile(folder)?;
            fs::rename(&path, &saved)?;
        } else {
            fs::File::create_new(saved)?;
        }
        service.saved = true;
        let session = folder.join("tmp/myjd.session");
        let cache = backup(folder).with_extension("gjd-session-backup");
        if session.try_exists()? {
            ensure!(
                session.symlink_metadata()?.file_type().is_file() && session.metadata()?.len() > 0,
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
    #[ignore = "requires a trusted JD_CLASSES tree, JD_RESOURCES, Java 21 and loopback"]
    fn headless_local_session() -> Result<()> {
        let home = std::env::temp_dir().join(hex::encode(random::<16>()?));
        let folder = home.join(".jd_home");
        fs::DirBuilder::new().mode(0o700).create(&home)?;
        struct Clean(PathBuf);
        impl Drop for Clean {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Clean(home.clone());
        fs::create_dir_all(folder.join("cfg"))?;
        let original = br#"{"email":"saved@example.invalid","autoconnectenabledv2":false}"#;
        fs::write(profile(&folder), original)?;
        fs::create_dir_all(folder.join("tmp"))?;
        let cache = folder.join("tmp/myjd.session");
        fs::write(&cache, b"fixture")?;
        fs::write(
            folder.join("cfg/org.jdownloader.api.RemoteAPIConfig.json"),
            br#"{"externinterfaceenabled":false,"deprecatedapienabled":false}"#,
        )?;
        fs::write(home.join("hosts"), "127.0.0.1 localhost\n")?;
        ensure!(
            Command::new("cp")
                .arg("-R")
                .arg(std::env::var("JD_CLASSES")?)
                .arg(home.join("classes"))
                .status()?
                .success(),
            "Class copy failed"
        );
        for _ in 0..2 {
            let mut java = Command::new("java");
            java.env_clear();
            let service = Service::start(&folder, &mut java)?;
            let mut child = java
                .current_dir(&folder)
                .env("HOME", &home)
                .env("PATH", "/usr/bin:/bin")
                .env("LANG", "C.UTF-8")
                .args(["-Dgdownloader.internal=1", "-Djava.awt.headless=true"])
                .arg(format!("-Duser.home={}", home.display()))
                .arg(format!(
                    "-Djdk.net.hosts.file={}",
                    home.join("hosts").display()
                ))
                .arg("-cp")
                .arg(format!(
                    "{}:{}",
                    home.join("classes").display(),
                    std::env::var("JD_RESOURCES")?
                ))
                .arg("org.jdownloader.startup.Main")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()?;
            let result = (|| -> Result<()> {
                for _ in 0..100 {
                    if ROUTE
                        .read()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .bound
                        .load(Ordering::Acquire)
                    {
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
                thread::sleep(Duration::from_secs(2));
                let (data, rid) = request("toolbar/getStatus", &[])?;
                let status: Value = serde_json::from_slice(&data)?;
                ensure!(
                    status["rid"] == rid && status["data"].is_object(),
                    "Toolbar not ready"
                );
                println!("Verified toolbar/getStatus");
                for (method, expected) in [
                    ("downloadcontroller/getCurrentState", json!("IDLE")),
                    ("downloadcontroller/getSpeedInBps", json!(0)),
                ] {
                    let (data, rid) = request(method, &[])?;
                    let value: Value = serde_json::from_slice(&data)?;
                    ensure!(
                        value["rid"] == rid && value["data"] == expected,
                        "Unexpected direct response"
                    );
                    println!("Verified {method}: {expected}");
                }
                let route = ROUTE.read().unwrap().clone().context("Missing route")?;
                super::super::remote::exercise_shared_api(route.client.clone(),route.port,route.device.clone())
            })();
            let _ = child.kill();
            child.wait()?;
            drop(service);
            ensure!(fs::read(profile(&folder))? == original, "Profile changed");
            ensure!(fs::read(&cache)? == b"fixture", "Session cache changed");
            result?;
        }
        Ok(())
    }
}
