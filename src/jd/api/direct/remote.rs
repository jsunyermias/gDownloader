//! Account-backed relay. The desktop process never owns the remote engine.
use super::*;

pub struct Account {
    session: Session,
    pub devices: Vec<(String, String)>,
}

#[derive(Clone, Copy)]
pub enum Action {
    Refresh,
    Start,
    TogglePause,
    Stop,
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
            devices: Vec::new(),
        };
        account.devices = devices(&server(&account.session, "listdevices")?)?;
        ensure!(!account.devices.is_empty(), "No connected devices");
        Ok(account)
    }

    fn call(&self, index: usize, method: &str) -> Result<Value> {
        let (id, _) = self.devices.get(index).context("Choose a device")?;
        let (bytes, rid) = device_request(
            &self.session,
            "https://api.jdownloader.org",
            id,
            method.trim_start_matches('/'),
            &[],
        )?;
        let mut reply: Value = serde_json::from_slice(&bytes)?;
        ensure!(reply["rid"].as_u64() == Some(rid), "Unexpected response ID");
        Ok(reply["data"].take())
    }

    pub fn run(&self, index: usize, action: Action) -> Result<(String, u64)> {
        let method = match action {
            Action::Refresh => None,
            Action::Start => Some("/downloadcontroller/start"),
            Action::TogglePause => Some("/toolbar/togglePauseDownloads"),
            Action::Stop => Some("/downloadcontroller/stop"),
        };
        if let Some(method) = method {
            self.call(index, method)?;
        }
        let state = self.call(index, "/downloadcontroller/getCurrentState")?;
        let speed = self.call(index, "/downloadcontroller/getSpeedInBps")?;
        Ok((
            state.as_str().context("Missing state")?.to_owned(),
            speed.as_u64().context("Missing speed")?,
        ))
    }
}

impl Drop for Account {
    fn drop(&mut self) {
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
