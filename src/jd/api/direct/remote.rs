//! An online JDownloader chosen by the user. No local profile, port discovery or direct fallback.
use super::{send_to, server_request, Account, Expired, Session};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const RELAY: &str = "https://api.jdownloader.org";
static ACTIVE: RwLock<Option<Arc<Remote>>> = RwLock::new(None);

struct Device {
    id: String,
    name: String,
}

pub(crate) struct Devices {
    account: Arc<Account>,
    session: Arc<Session>,
    devices: Vec<Device>,
}

pub(crate) struct Remote {
    account: Arc<Account>,
    session: Arc<Session>,
    id: String,
    name: String,
    renewed: Mutex<Option<Instant>>,
}

fn list_url(token: &str) -> Result<reqwest::Url> {
    let mut url = reqwest::Url::parse(&format!("{RELAY}/my/listdevices"))?;
    url.query_pairs_mut().append_pair("sessiontoken", token);
    Ok(url)
}

fn parse_list(reply: &Value) -> Result<Vec<Device>> {
    let list = reply["list"].as_array().context("Missing MyJDownloader device list")?;
    let mut devices = Vec::new();
    for item in list {
        if item["type"].as_str().is_some_and(|kind| !kind.eq_ignore_ascii_case("jd")) {
            continue;
        }
        let Some(id) = item["id"].as_str() else { continue };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            continue;
        }
        let name = item["name"].as_str().map(str::trim).filter(|name| !name.is_empty()).unwrap_or(id);
        devices.push(Device { id: id.into(), name: name.into() });
    }
    Ok(devices)
}

pub(crate) fn devices(email: &str, password: &str) -> Result<Devices> {
    let account = Arc::new(Account::new(&email.trim().to_lowercase(), password)?);
    let (session, server_key) = account.connect()?;
    let reply = server_request(list_url(&session.token)?, &server_key)?;
    Ok(Devices { account, session: Arc::new(session), devices: parse_list(&reply)? })
}

impl Devices {
    pub(crate) fn names(&self) -> Vec<String> {
        self.devices
            .iter()
            .map(|d| {
                if self.devices.iter().any(|other| other.name == d.name && other.id != d.id) {
                    format!("{} ({})", d.name, d.id)
                } else {
                    d.name.clone()
                }
            })
            .collect()
    }

    /// Probe the selected device before publishing it to the polling threads.
    pub(crate) fn connect(&self, index: usize) -> Result<Remote> {
        let device = self.devices.get(index).context("Select a device")?;
        let (body, rid) = send_to(&self.session, RELAY, &device.id, "toolbar/getStatus", &[])?;
        let reply: Value = serde_json::from_slice(&body)?;
        ensure!(reply["rid"].as_u64() == Some(rid) && reply["data"].is_object(), "Device unavailable");
        Ok(Remote {
            account: self.account.clone(),
            session: self.session.clone(),
            id: device.id.clone(),
            name: device.name.clone(),
            renewed: Mutex::new(None),
        })
    }
}

impl Remote {
    pub(crate) fn activate(self) {
        *ACTIVE.write().unwrap() = Some(Arc::new(self));
    }

    // Only future requests use the new token. Never replay a command or switch devices.
    fn renew(self: &Arc<Self>) {
        let Ok(mut last) = self.renewed.try_lock() else { return };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *last = Some(Instant::now());
        let Ok((session, _)) = self.account.connect() else { return };
        let mut active = ACTIVE.write().unwrap();
        if active.as_ref().is_some_and(|old| Arc::ptr_eq(old, self)) {
            *active = Some(Arc::new(Self {
                session: Arc::new(session),
                account: self.account.clone(),
                id: self.id.clone(),
                name: self.name.clone(),
                renewed: Mutex::new(*last),
            }));
        }
    }
}

/// Stable across session renewal and device selection. Never put the address in a path.
pub(crate) fn captcha_profile() -> Option<String> {
    use sha2::{Digest, Sha256};
    let active = ACTIVE.read().unwrap();
    let email = &active.as_ref()?.account.email;
    Some(hex::encode(Sha256::digest(email.as_bytes())))
}

pub(crate) fn is_connected() -> bool {
    ACTIVE.read().unwrap().is_some()
}

pub(crate) fn device_name() -> Option<String> {
    ACTIVE.read().unwrap().as_ref().map(|remote| remote.name.clone())
}

pub(crate) fn clear() {
    *ACTIVE.write().unwrap() = None;
}

pub(crate) fn request(method: &str, params: &[&str]) -> Result<(Vec<u8>, u64)> {
    ensure!(method.trim_start_matches('/') != "system/exitJD", "The remote engine is not managed locally");
    let remote = ACTIVE.read().unwrap().clone().context("Choose a MyJDownloader device")?;
    let result = send_to(&remote.session, RELAY, &remote.id, method, params);
    if result.as_ref().is_err_and(|e| e.is::<Expired>()) {
        remote.renew();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_online_jd_devices_with_valid_ids_are_offered() {
        let devices = parse_list(&json!({"list":[
            {"id":"abc-123","name":"Server","type":"jd"},
            {"id":"other","type":"client"}, {"id":"../path"}, {"id":""}, {"id":"def"}
        ]}))
        .unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "Server");
        assert_eq!(devices[1].name, "def");
        assert!(parse_list(&json!({"list":[]})).unwrap().is_empty());
        assert!(parse_list(&json!({})).is_err());
    }

    #[test]
    fn identical_names_can_be_told_apart_before_connecting() {
        let list = Devices {
            account: Arc::new(Account::new("test@example.invalid", "example").unwrap()),
            session: Arc::new(Session { token: "abcd".into(), key: [32; 32] }),
            devices: parse_list(&json!({"list":[
                {"id":"a","name":"Server"}, {"id":"b","name":"Server"}, {"id":"c","name":"Laptop"}
            ]}))
            .unwrap(),
        };
        assert_eq!(list.names(), ["Server (a)", "Server (b)", "Laptop"]);
        assert!(list.connect(3).is_err());
    }

    #[test]
    fn relay_posts_the_encrypted_command_to_the_selected_device() {
        let session = Session { token: "abcd".into(), key: [32; 32] };
        let (request, rid) =
            super::super::device_request(&session, RELAY, "jd-2", "linkgrabberv2/addLinks", &["example", "null"])
                .unwrap();
        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url().as_str(), "https://api.jdownloader.org/t_abcd_jd-2/linkgrabberv2/addLinks");
        let body = request.body().unwrap().as_bytes().unwrap();
        let data = super::super::decode(&session.key, body).unwrap();
        let payload: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(payload, json!({"rid":rid,"url":"/linkgrabberv2/addLinks","apiVer":1,"params":["example",null]}));
    }

    #[test]
    fn remote_requests_never_fall_back_to_a_local_engine() {
        assert_eq!(list_url("abcd").unwrap().as_str(), "https://api.jdownloader.org/my/listdevices?sessiontoken=abcd");
        assert!(request("system/exitJD", &[]).unwrap_err().to_string().contains("remote engine"));
        assert!(request("toolbar/getStatus", &[]).unwrap_err().to_string().contains("Choose"));
    }
}
