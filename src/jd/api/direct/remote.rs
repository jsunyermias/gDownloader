//! An online JDownloader chosen by the user. No local profile, port discovery or direct fallback.
use super::{send_to, server_request, Account, Expired, Session};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

const RELAY: &str = "https://api.jdownloader.org";
static ACTIVE: RwLock<Option<Arc<Remote>>> = RwLock::new(None);
/// How many times a device has been chosen.
static CHOICES: AtomicUsize = AtomicUsize::new(0);
/// How many changes have begun or ended.
static STEPS: AtomicUsize = AtomicUsize::new(0);
static CHANGES: LazyLock<(async_channel::Sender<Change>, async_channel::Receiver<Change>)> =
    LazyLock::new(async_channel::unbounded);

/// What is told of each change.
pub(crate) enum Change {
    Begun,
    /// `is_shown` if it was of the lists or of how the downloads are.
    Ended { is_shown: bool },
}

/// Tells of a change for as long as it's there.
pub(crate) struct Changing {
    is_shown: bool,
}

impl Changing {
    pub(crate) fn begin(is_shown: bool) -> Self {
        STEPS.fetch_add(1, Ordering::SeqCst);
        let _ = CHANGES.0.try_send(Change::Begun);
        Self { is_shown }
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        STEPS.fetch_add(1, Ordering::SeqCst);
        let _ = CHANGES.0.try_send(Change::Ended { is_shown: self.is_shown });
    }
}

/// How many requests can be waiting for their answer, not to be too many for the relay: as a browser does.
const MOST: usize = 10;
static WAITING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

struct Place;

impl Place {
    fn take() -> Self {
        let mut waiting = WAITING.1.wait_while(WAITING.0.lock().unwrap(), |waiting| *waiting >= MOST).unwrap();
        *waiting += 1;
        Self
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *WAITING.0.lock().unwrap() -= 1;
        WAITING.1.notify_one();
    }
}

/// Whether it's better not to ask what will be asked again soon.
pub(crate) fn is_crowded() -> bool {
    *WAITING.0.lock().unwrap() >= MOST / 2
}

/// When it last answered, and to which choice of device.
static ANSWERED: Mutex<Option<(usize, Instant)>> = Mutex::new(None);

/// Whether it has just answered, so there's no need to ask if it does.
pub(crate) fn has_just_answered() -> bool {
    let answered = *ANSWERED.lock().unwrap();
    answered.is_some_and(|(choice, at)| choice == self::choice() && at.elapsed() < Duration::from_secs(3))
}

/// The changes that are made to the device.
pub(crate) fn changes() -> &'static async_channel::Receiver<Change> {
    &CHANGES.1
}

/// It's different after a change, when what was asked before is old.
pub(crate) fn step() -> usize {
    STEPS.load(Ordering::SeqCst)
}

/// Whether the user has to wait for it: what only reads doesn't change anything, and what
/// answers JDownloader or is done by the program itself doesn't get in the way.
fn is_change(method: &str, params: &[&str]) -> bool {
    let (space, name) = method.trim_start_matches('/').split_once('/').unwrap_or_default();
    let is_read = ["get", "query", "list", "is"].iter().any(|verb| name.starts_with(verb));
    !is_read && !matches!(space, "captcha" | "dialogs") && params.get(2) != Some(&"DelayWriteMode")
}

/// Whether it's seen in the lists or in the buttons above them.
fn is_shown(method: &str) -> bool {
    let space = method.trim_start_matches('/').split('/').next().unwrap_or_default();
    matches!(
        space,
        "downloadsV2" | "linkgrabberv2" | "linkcollector" | "downloadcontroller" | "toolbar" | "extraction"
    )
}

struct Device {
    id: String,
    name: String,
}

pub(crate) struct Devices {
    account: Arc<Account>,
    session: Arc<Session>,
    /// Signs what is asked to the server with this session.
    server: [u8; 32],
    devices: Vec<Device>,
}

pub(crate) struct Remote {
    account: Arc<Account>,
    session: Arc<Session>,
    server: [u8; 32],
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
    let (session, server) = account.connect()?;
    Devices::ask(account, Arc::new(session), server)
}

/// Those that are online now in the account in use, without asking for its password again.
pub(crate) fn others() -> Result<Devices> {
    let ask = || {
        let remote = ACTIVE.read().unwrap().clone().context("Choose a MyJDownloader device")?;
        let devices = Devices::ask(remote.account.clone(), remote.session.clone(), remote.server);
        anyhow::Ok((remote, devices))
    };
    let (remote, devices) = ask()?;
    if devices.is_ok() {
        return devices;
    }
    // The session may have expired.
    remote.renew();
    ask()?.1
}

type Keys = (Arc<Session>, [u8; 32]);

/// The session of the list may have expired since it was read. Only for a probe, as it's sent twice.
fn probe_or_renew<T>(
    known: Keys,
    probe: impl Fn(&Session) -> Result<T>,
    renew: impl FnOnce() -> Result<(Session, [u8; 32])>,
) -> Result<(Keys, T)> {
    match probe(&known.0) {
        Err(e) if e.is::<Expired>() => {
            let (session, server) = renew()?;
            let answer = probe(&session)?;
            Ok(((Arc::new(session), server), answer))
        }
        answer => Ok((known, answer?)),
    }
}

impl Devices {
    fn ask(account: Arc<Account>, session: Arc<Session>, server: [u8; 32]) -> Result<Self> {
        let reply = server_request(list_url(&session.token)?, &server)?;
        Ok(Self { account, session, server, devices: parse_list(&reply)? })
    }

    pub(crate) fn ids(&self) -> Vec<String> {
        self.devices.iter().map(|device| device.id.clone()).collect()
    }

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
        let probe = |session: &Session| send_to(session, RELAY, &device.id, "toolbar/getStatus", &[]);
        let known = (self.session.clone(), self.server);
        let ((session, server), (body, rid)) = probe_or_renew(known, probe, || self.account.connect())?;
        let reply: Value = serde_json::from_slice(&body)?;
        ensure!(reply["rid"].as_u64() == Some(rid) && reply["data"].is_object(), "Device unavailable");
        Ok(Remote {
            account: self.account.clone(),
            session,
            server,
            id: device.id.clone(),
            name: device.name.clone(),
            renewed: Mutex::new(None),
        })
    }
}

impl Remote {
    pub(crate) fn activate(self) {
        let mut active = ACTIVE.write().unwrap();
        *active = Some(Arc::new(self));
        CHOICES.fetch_add(1, Ordering::SeqCst);
    }

    // Only future requests use the new token. Never replay a command or switch devices.
    fn renew(self: &Arc<Self>) {
        let Ok(mut last) = self.renewed.try_lock() else { return };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *last = Some(Instant::now());
        let Ok((session, server)) = self.account.connect() else { return };
        let mut active = ACTIVE.write().unwrap();
        if active.as_ref().is_some_and(|old| Arc::ptr_eq(old, self)) {
            *active = Some(Arc::new(Self {
                session: Arc::new(session),
                server,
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

pub(crate) fn device_id() -> Option<String> {
    ACTIVE.read().unwrap().as_ref().map(|remote| remote.id.clone())
}

/// Changes when another device is chosen: what was asked before may be from the previous one.
pub(crate) fn choice() -> usize {
    CHOICES.load(Ordering::SeqCst)
}

pub(crate) fn clear() {
    *ACTIVE.write().unwrap() = None;
}

pub(crate) fn request(method: &str, params: &[&str], expected: Option<usize>) -> Result<(Vec<u8>, u64)> {
    ensure!(method.trim_start_matches('/') != "system/exitJD", "The remote engine is not managed locally");
    // Take the device and its generation together. Release the lock before network I/O.
    let (choice, remote) = {
        let active = ACTIVE.read().unwrap();
        let choice = choice();
        ensure!(expected.is_none_or(|id| id == choice), "The selected MyJDownloader device changed");
        (choice, active.clone().context("Choose a MyJDownloader device")?)
    };
    let _changing = is_change(method, params).then(|| Changing::begin(is_shown(method)));
    let result = {
        let _place = Place::take();
        send_to(&remote.session, RELAY, &remote.id, method, params)
    };
    if result.is_ok() {
        *ANSWERED.lock().unwrap() = Some((choice, Instant::now()));
    }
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
    fn tells_changes_from_what_only_reads() {
        for method in ["toolbar/getStatus", "/downloadsV2/queryLinks", "config/get", "extensions/isEnabled", "captcha/solve"] {
            assert!(!is_change(method, &[]), "{method}");
        }
        for method in ["downloadsV2/setEnabled", "/linkgrabberv2/addLinks", "toolbar/startDownloads", "downloadsV2/cleanup"] {
            assert!(is_change(method, &[]) && is_shown(method), "{method}");
        }
        assert!(is_change("config/set", &["a", "null", "MaxSimultaneDownloads", "3"]) && !is_shown("config/set"));
        assert!(!is_change("config/set", &["a", "null", "DelayWriteMode", "OFF"]));
    }

    #[test]
    fn identical_names_can_be_told_apart_before_connecting() {
        let list = Devices {
            account: Arc::new(Account::new("test@example.invalid", "example").unwrap()),
            session: Arc::new(Session { token: "abcd".into(), key: [32; 32] }),
            server: [0; 32],
            devices: parse_list(&json!({"list":[
                {"id":"a","name":"Server"}, {"id":"b","name":"Server"}, {"id":"c","name":"Laptop"}
            ]}))
            .unwrap(),
        };
        assert_eq!(list.names(), ["Server (a)", "Server (b)", "Laptop"]);
        assert_eq!(list.ids(), ["a", "b", "c"]);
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
    fn an_expired_session_is_renewed_once_before_connecting() {
        let session = |token: &str| Session { token: token.into(), key: [0; 32] };
        let run = |token: &str, renewed: &str| {
            let probe = |session: &Session| match session.token.as_str() {
                "good" => Ok(7),
                "off" => anyhow::bail!("offline"),
                _ => Err(Expired.into()),
            };
            probe_or_renew((Arc::new(session(token)), [1; 32]), probe, || {
                ensure!(token == "old", "only an expired one is renewed");
                Ok((session(renewed), [2; 32]))
            })
        };
        let ((used, server), answer) = run("good", "").unwrap();
        assert_eq!((used.token.as_str(), server, answer), ("good", [1; 32], 7));
        let ((used, server), answer) = run("old", "good").unwrap();
        assert_eq!((used.token.as_str(), server, answer), ("good", [2; 32], 7));
        assert!(run("old", "old").is_err());
        assert_eq!(run("off", "").err().unwrap().to_string(), "offline");
    }

    #[test]
    fn stale_captcha_actions_are_rejected_before_selecting_a_device() {
        for method in ["captcha/solve", "captcha/skip"] {
            let error = request(method, &["123"], Some(choice().wrapping_add(1))).unwrap_err();
            assert!(error.to_string().contains("device changed"));
        }
    }

    #[test]
    fn remote_requests_never_fall_back_to_a_local_engine() {
        assert_eq!(list_url("abcd").unwrap().as_str(), "https://api.jdownloader.org/my/listdevices?sessiontoken=abcd");
        assert!(request("system/exitJD", &[], None).unwrap_err().to_string().contains("remote engine"));
        assert!(request("toolbar/getStatus", &[], None).unwrap_err().to_string().contains("Choose"));
    }
}
