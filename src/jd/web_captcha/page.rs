//! The page from which the extension takes the captcha, and to which it sends the answer, as
//! JDownloader does it when it has a window.

use std::io::{BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::{Answer, WebCaptcha};

const MAX_REQUEST: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long it can be left alone. After it, the site doesn't take the answer.
const FRESH: Duration = Duration::from_secs(100);

/// The extension puts something in the page as soon as it takes it, but while it starts there's a moment in which it
/// doesn't see the pages that are opened.
const UNTIL_TAKEN: &str = "<script>setInterval(() => { if (!document.body.childElementCount) location.reload(); }, 1000);</script>";

pub struct Page {
    pub url: String,
    address: SocketAddr,
    shared: Arc<Shared>,
}

struct Shared {
    host: String,
    /// Nobody else can answer without knowing it.
    id: String,
    html: String,
    answer: Mutex<Option<Answer>>,
    /// When the mouse was last moved over it.
    touched: Mutex<Instant>,
    is_stale: AtomicBool,
    is_closed: AtomicBool,
}

impl Page {
    pub fn open(captcha: &WebCaptcha) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let id = random_id()?;
        let host = address.to_string();
        let kind = if captcha.is_hcaptcha { "hcaptcha" } else { "recaptchav2" };
        // The extension only looks at those of this shape.
        let hoster: String = captcha.hoster.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')).collect();
        let hoster = if hoster.trim_matches('.').is_empty() { "jdownloader" } else { &hoster };
        let url = format!("http://{host}/captcha/{kind}/{hoster}/?id={id}");
        let shared = Arc::new(Shared {
            host,
            id,
            html: html_of(captcha),
            answer: Mutex::default(),
            touched: Mutex::new(Instant::now()),
            is_stale: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
        });
        let for_requests = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if for_requests.is_closed.load(Ordering::Acquire) {
                    break;
                }
                let shared = for_requests.clone();
                std::thread::spawn(move || {
                    if let Err(e) = shared.attend(stream) {
                        log::debug!("page of a captcha: {e:#}");
                    }
                });
            }
        });
        Ok(Self { url, address, shared })
    }

    pub fn answer(&self) -> Option<Answer> {
        self.shared.answer.lock().unwrap().clone()
    }

    pub fn is_stale(&self) -> bool {
        self.shared.is_stale.load(Ordering::Relaxed)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.shared.is_closed.store(true, Ordering::Release);
        // For the thread to see it.
        let _ = TcpStream::connect_timeout(&self.address, TIMEOUT);
    }
}

impl Shared {
    fn attend(&self, mut stream: TcpStream) -> Result<()> {
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let request = read_head(&stream)?;
        let (status, body) = match self.reply(&request) {
            Some(body) => ("200 OK", body),
            None => ("404 Not Found", String::new()),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        Ok(stream.write_all(body.as_bytes())?)
    }

    fn reply(&self, request: &[u8]) -> Option<String> {
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut parsed = httparse::Request::new(&mut headers);
        parsed.parse(request).ok().filter(httparse::Status::is_complete)?;
        let header = |name: &str| parsed.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value);
        // Otherwise it's a site that has taken the name of this computer.
        if parsed.method != Some("GET") || header("Host") != Some(self.host.as_bytes()) {
            return None;
        }
        let url = reqwest::Url::parse(&format!("http://{}{}", self.host, parsed.path?)).ok()?;
        let value = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
        if value("id").as_deref() != Some(&self.id) {
            return None;
        }
        let Some(what) = value("do") else {
            return Some(self.html.clone());
        };
        // Which a site can't add.
        header("X-Myjd-Appkey")?;
        let mut answer = self.answer.lock().unwrap();
        match what.as_str() {
            "solve" => {
                // It may send it twice.
                if let Some(token) = value("response").filter(|token| !token.is_empty()) {
                    answer.get_or_insert(Answer::Token(token));
                }
                Some("true".to_string())
            }
            "skip" => {
                let skip = match value("skiptype").as_deref() {
                    Some("single") => Answer::Skip,
                    Some("hoster") => Answer::SkipHoster,
                    Some("package") => Answer::SkipPackage,
                    Some("all") => Answer::SkipAll,
                    _ => return None,
                };
                answer.get_or_insert(skip);
                Some("true".to_string())
            }
            "canClose" => {
                if value("useractive").is_some() {
                    self.touch(Instant::now());
                }
                Some(answer.is_some().to_string())
            }
            _ => Some(String::new()),
        }
    }

    fn touch(&self, now: Instant) {
        let last = std::mem::replace(&mut *self.touched.lock().unwrap(), now);
        if now.saturating_duration_since(last) > FRESH {
            self.is_stale.store(true, Ordering::Relaxed);
        }
    }
}

fn read_head(stream: &TcpStream) -> Result<Vec<u8>> {
    let mut reader = BufReader::new(stream).take(MAX_REQUEST as u64);
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    Ok(head)
}

/// Only digits, as the extension wants it.
fn random_id() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Random source unavailable"))?;
    Ok(u128::from_le_bytes(bytes).to_string())
}

fn html_of(captcha: &WebCaptcha) -> String {
    let url = captcha.url().unwrap_or_default();
    let domain = reqwest::Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default();
    // The extension decodes this one.
    let action = captcha.v3_action.as_deref().unwrap_or_default().replace('%', "%25");
    let values = [
        ("sitekey", captcha.site_key.as_str()),
        ("sitekeyType", captcha.size.as_deref().unwrap_or("NORMAL")),
        ("siteDomain", &domain),
        ("siteUrl", url),
        ("challengeType", if captcha.is_hcaptcha { "HCaptchaChallenge" } else { "RecaptchaV2Challenge" }),
        ("enterprise", if captcha.enterprise { "true" } else { "false" }),
        ("v3action", &action),
    ];
    let values: String = values.iter().map(|(name, value)| format!("<meta name=\"{name}\" content=\"{}\">", escape(value))).collect();
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><title>Captcha</title>{values}{UNTIL_TAKEN}</head><body></body></html>")
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> Shared {
        Shared {
            host: "127.0.0.1:1".to_string(),
            id: "7".to_string(),
            html: "page".to_string(),
            answer: Mutex::default(),
            touched: Mutex::new(Instant::now()),
            is_stale: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
        }
    }

    fn ask(shared: &Shared, path: &str, headers: &str) -> Option<String> {
        shared.reply(format!("GET /captcha/recaptchav2/a/?{path} HTTP/1.1\r\n{headers}\r\n").as_bytes())
    }

    const HOST: &str = "Host: 127.0.0.1:1\r\n";
    const EXTENSION: &str = "Host: 127.0.0.1:1\r\nX-Myjd-Appkey: webextension-3.3.20\r\n";

    #[test]
    fn only_the_extension_answers() {
        let shared = shared();
        assert_eq!(ask(&shared, "id=7", HOST).as_deref(), Some("page"));
        assert_eq!(ask(&shared, "id=8", HOST), None);
        assert_eq!(ask(&shared, "id=7", "Host: evil.com\r\n"), None);
        assert_eq!(ask(&shared, "id=7&do=solve&response=x", HOST), None);
        assert_eq!(ask(&shared, "id=8&do=solve&response=x", EXTENSION), None);
        assert_eq!(*shared.answer.lock().unwrap(), None);
    }

    #[test]
    fn the_first_answer_stays() {
        let shared = shared();
        assert_eq!(ask(&shared, "id=7&do=canClose", EXTENSION).as_deref(), Some("false"));
        ask(&shared, "id=7&do=solve&response=one", EXTENSION);
        ask(&shared, "id=7&do=solve&response=two", EXTENSION);
        ask(&shared, "id=7&do=skip&skiptype=single", EXTENSION);
        assert_eq!(*shared.answer.lock().unwrap(), Some(Answer::Token("one".to_string())));
        assert_eq!(ask(&shared, "id=7&do=canClose", EXTENSION).as_deref(), Some("true"));
    }

    #[test]
    fn can_be_skipped() {
        for (kind, answer) in [
            ("single", Some(Answer::Skip)),
            ("hoster", Some(Answer::SkipHoster)),
            ("package", Some(Answer::SkipPackage)),
            ("all", Some(Answer::SkipAll)),
            ("other", None),
        ] {
            let shared = shared();
            assert_eq!(ask(&shared, &format!("id=7&do=skip&skiptype={kind}"), HOST), None);
            ask(&shared, &format!("id=7&do=skip&skiptype={kind}"), EXTENSION);
            assert_eq!(*shared.answer.lock().unwrap(), answer);
        }
    }

    #[test]
    fn is_old_when_somebody_comes_back() {
        let shared = shared();
        let start = Instant::now();
        shared.touch(start + FRESH / 2);
        shared.touch(start + FRESH);
        assert!(!shared.is_stale.load(Ordering::Relaxed));
        shared.touch(start + FRESH * 3);
        assert!(shared.is_stale.load(Ordering::Relaxed));
    }

    #[test]
    fn what_comes_from_the_site_is_escaped() {
        let captcha = WebCaptcha {
            site_key: "\"><script>".to_string(),
            v3_action: Some(r#"{"action":"100%"}"#.to_string()),
            site_url: Some("https://a.com/b".to_string()),
            ..Default::default()
        };
        let html = html_of(&captcha);
        assert_eq!(html.matches("<script>").count(), 1);
        assert!(html.contains("{&quot;action&quot;:&quot;100%25&quot;}"));
        assert!(html.contains(r#"name="siteDomain" content="a.com""#));
    }
}
