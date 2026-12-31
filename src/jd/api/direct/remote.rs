//! Account-backed relay. The desktop process never owns the remote engine.
use super::*;

pub struct Account {
    session: Session,
    #[cfg(test)]
    fixture_port: Option<u16>,
    pub devices: Vec<(String, String)>,
}

// A running window owns one destination. Switching requires a fresh window so
// queued mutations and cached package IDs can never cross devices.
static ACTIVE: RwLock<Option<Arc<Device>>> = RwLock::new(None);

pub struct Device {
    account: Arc<Account>,
    id: String,
    label: String,
}

pub fn label() -> Option<String> {
    ACTIVE.read().unwrap().as_ref().map(|d| d.label.clone())
}

pub fn link_key(link: &str) -> String {
    let active = ACTIVE.read().unwrap();
    let id = active.as_ref().map_or("offline", |device| device.id.as_str());
    format!("remote:{id}:{link}")
}

pub fn clear() {
    ACTIVE.write().unwrap().take();
}

impl Device {
    pub fn activate(self) -> Result<()> {
        let mut active = ACTIVE.write().unwrap();
        ensure!(active.is_none(), "Already connected");
        *active = Some(Arc::new(self));
        Ok(())
    }

    fn send(&self, method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
        #[cfg(test)]
        if let Some(port) = self.account.fixture_port {
            return send(&self.account.session, port, &self.id, method, params);
        }
        device_request(
            &self.account.session,
            "https://api.jdownloader.org",
            &self.id,
            method,
            params,
        )
    }
}

fn allowed(method: &str) -> bool {
    let path = method.trim_start_matches('/');
    let Some((namespace, action)) = path.split_once('/') else {
        return false;
    };
    let component = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    component(namespace)
        && component(action)
        && !namespace.eq_ignore_ascii_case("system")
        && !path.eq_ignore_ascii_case("extensions/install")
        && !path.eq_ignore_ascii_case("update/runUpdateCheck")
}

pub(crate) fn request(method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
    ensure!(allowed(method), "Unavailable on a remote engine");
    let device = ACTIVE
        .read()
        .unwrap()
        .clone()
        .context("Select a remote device")?;
    device.send(method, params)
}

fn server(session: &Session, method: &str) -> Result<Value> {
    let rid = next_id();
    let path = format!("/my/{method}?sessiontoken={}&rid={rid}", session.token);
    let mut mac = Hmac::<Sha256>::new_from_slice(&session.server_key)?;
    mac.update(path.as_bytes());
    let signature = hex::encode(mac.finalize().into_bytes());
    let response = CLIENT
        .get(format!(
            "https://api.jdownloader.org{path}&signature={signature}"
        ))
        .send()
        .and_then(|r| r.error_for_status()?.text())
        .map_err(reqwest::Error::without_url)?;
    envelope(&session.server_key, &response, rid)
}

fn devices(value: &Value) -> Result<Vec<(String, String)>> {
    let list = value["list"].as_array().context("Missing device list")?;
    list.iter()
        .map(|d| {
            let id = d["id"].as_str().context("Missing device ID")?;
            ensure!(
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
                "Invalid device ID"
            );
            Ok((id.to_owned(), d["name"].as_str().unwrap_or(id).to_owned()))
        })
        .collect()
}

impl Account {
    pub fn login(email: &str, password: &str) -> Result<Self> {
        let session = authenticate(Path::new(""), &email.trim().to_lowercase(), password)?;
        let mut account = Self {
            session,
            #[cfg(test)]
            fixture_port: None,
            devices: Vec::new(),
        };
        account.devices = devices(&server(&account.session, "listdevices")?)?;
        ensure!(!account.devices.is_empty(), "No connected devices");
        Ok(account)
    }

    pub fn connect(self: Arc<Self>, index: usize) -> Result<Device> {
        let (id, name) = self.devices.get(index).context("Choose a device")?;
        let label = format!("{} · {}", name, &id[..8]);
        let device = Device {
            id: id.clone(),
            label,
            account: self,
        };
        let (bytes, rid) = device.send("toolbar/getStatus", &[])?;
        let reply: Value = serde_json::from_slice(&bytes)?;
        ensure!(
            reply["rid"].as_u64() == Some(rid) && reply["data"].is_object(),
            "Device is not ready"
        );
        Ok(device)
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        #[cfg(test)]
        if self.fixture_port.is_some() {
            return;
        }
        let session = self.session.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = server(&session, "disconnect");
        });
    }
}

#[test]
fn rejects_device_paths() {
    assert!(devices(&json!({"list":[{"id":"../x"}]})).is_err());
    let id = "ab".repeat(16);
    assert_eq!(
        devices(&json!({"list":[{"id":id,"name":"NAS"}]})).unwrap(),
        vec![(id, "NAS".to_owned())]
    );
}

#[test]
fn shared_routes_are_separate_from_local_lifecycle() {
    for name in [
        "downloadsV2/queryPackages",
        "linkgrabberv2/queryLinks",
        "config/get",
        "toolbar/getStatus",
    ] {
        assert!(allowed(name));
        assert!(request(name, &[]).is_err());
    }
    for name in [
        "system/exitJD",
        "/system/restartJD",
        "extensions/install",
        "update/runUpdateCheck",
        "../other",
        "config/get?x",
    ] {
        assert!(!allowed(name));
    }
}

/// Reuse the disposable engine as the target instead of contacting the public relay.
#[cfg(test)]
pub(super) fn exercise_shared_api(session: Session, port: u16, id: String) -> Result<()> {
    let account = Arc::new(Account {
        session,
        fixture_port: Some(port),
        devices: vec![(id, "Test".into())],
    });
    account.connect(0)?.activate()?;
    let result = crate::jd::connection::with_remote_for_test(|| -> Result<()> {
        let api = crate::jd::JdApi::new();
        ensure!(api.is_ready(), "Remote toolbar unavailable");
        let (packages, links) = api.query_downloads()?;
        ensure!(
            packages.is_empty() && links.is_empty(),
            "Unexpected downloads"
        );
        println!("Verified shared Downloads");
        let (packages, links) = api.query_collector()?;
        ensure!(
            packages.is_empty() && links.is_empty(),
            "Unexpected collected links"
        );
        println!("Verified shared LinkGrabber");
        let limit = api.get_config(
            "org.jdownloader.settings.GeneralSettings",
            "MaxSimultaneDownloads",
        )?;
        ensure!(limit.is_number(), "Unexpected remote setting");
        println!("Verified shared Settings");
        ensure!(
            api.system_exit().is_err() && api.is_ready(),
            "Remote shutdown must be blocked"
        );
        Ok(())
    });
    clear();
    result
}
