//! The captchas that are answered in the page of the site, such as reCAPTCHA. They are shown in
//! a window of a Firefox of our own with JDownloader's extension, which believes that it talks
//! with a JDownloader with a window: it does it with [`page`], so nobody has to log in.

pub mod firefox;
mod page;

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;

const CHECK: Duration = Duration::from_millis(100);
/// What the extension takes to close it, once it's answered.
const TO_CLOSE: Duration = Duration::from_secs(4);
const TO_END: Duration = Duration::from_secs(3);

/// Of its window, for the desktop to show it with the icon of MyJDownloader: `gui::launcher`.
const NAME: &str = "io.github.jsunyermias.gjdownloader.MyJDownloader";

/// The process of the window that is open, or 0.
static OPEN: AtomicU32 = AtomicU32::new(0);

/// Closes the one that is open, as when this program ends.
pub fn close() {
    let id = OPEN.load(Ordering::Acquire);
    if id != 0 {
        end(id);
    }
}

fn end(process: u32) {
    let _ = Command::new("kill").arg(process.to_string()).stderr(Stdio::null()).status();
}

/// What's needed to show one, as JDownloader tells it.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct WebCaptcha {
    pub site_key: String,
    /// `NORMAL` or `INVISIBLE`.
    #[serde(rename = "type")]
    pub size: Option<String>,
    pub context_url: Option<String>,
    pub site_url: Option<String>,
    pub v3_action: Option<String>,
    pub enterprise: bool,
    #[serde(skip)]
    pub is_hcaptcha: bool,
    /// The extension tells it.
    #[serde(skip)]
    pub hoster: String,
}

impl WebCaptcha {
    /// Where it has to be shown, as it only works in its site.
    pub fn url(&self) -> Option<&str> {
        let is_web = |url: &&str| url.starts_with("https://") || url.starts_with("http://");
        [&self.site_url, &self.context_url].into_iter().filter_map(|url| url.as_deref()).find(is_web)
    }

    pub fn can_be_shown(&self) -> bool {
        firefox::is_supported() && !self.site_key.is_empty() && self.url().is_some()
    }
}

/// That of its window and of its start page. Each color and text has the name of its place.
#[derive(Debug, Clone)]
pub struct Look {
    pub is_dark: bool,
    pub colors: Vec<(&'static str, String)>,
    pub texts: Vec<(&'static str, String)>,
    /// An SVG.
    pub icon: &'static str,
}

impl Look {
    fn fill(&self, template: &str) -> String {
        let mut filled = template.replace("%SCHEME%", if self.is_dark { "dark" } else { "light" }).replace("%ICON%", self.icon);
        for (name, color) in &self.colors {
            filled = filled.replace(&format!("%{name}%"), color);
        }
        for (name, text) in &self.texts {
            filled = filled.replace(&format!("%{name}%"), &page::escape(text));
        }
        filled
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Token(String),
    Skip,
    /// This one and the others of its site.
    SkipHoster,
    /// Or of its package.
    SkipPackage,
    SkipAll,
}

/// Let the user sign in through the official extension itself. This is the same
/// account-specific profile used for subsequent challenges, without a running timer.
pub fn configure_extension(look: &Look, cancelled: &AtomicBool) -> Result<()> {
    let firefox = firefox::Running::new(cancelled).context("Firefox or remote account unavailable")?;
    anyhow::ensure!(crate::jd::connection::is_remote(), "Remote account required");
    if cancelled.load(Ordering::Relaxed) {
        return Ok(());
    }
    firefox.set_up(look)?;
    let start = reqwest::Url::from_file_path(firefox.profile.join("start.html"))
        .map_err(|_| anyhow::anyhow!("Invalid Firefox profile"))?;
    let mut window = Window::open(&firefox, start.as_str())?;
    while !cancelled.load(Ordering::Relaxed) && !window.is_closed() {
        std::thread::sleep(CHECK);
    }
    Ok(())
}

/// Shows it and waits until it's answered, or `None` if the window is closed. Blocking.
pub fn solve(captcha: &WebCaptcha, look: &Look, cancelled: &AtomicBool) -> Result<Option<Answer>> {
    let firefox = firefox::Running::new(cancelled).context("Firefox isn't installed")?;
    // Again if it's too old when somebody comes to answer it.
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        firefox.set_up(look)?;
        let page = page::Page::open(captcha)?;
        let mut window = Window::open(&firefox, &page.url)?;
        loop {
            if let Some(answer) = page.answer() {
                window.wait(TO_CLOSE);
                return Ok(Some(answer));
            }
            if cancelled.load(Ordering::Relaxed) || window.is_closed() {
                return Ok(page.answer());
            }
            if page.is_stale() {
                break;
            }
            std::thread::sleep(CHECK);
        }
    }
}

/// It's closed when it's dropped.
struct Window(Child);

impl Window {
    fn open(firefox: &firefox::Running, url: &str) -> Result<Self> {
        let child = Command::new(&firefox.program)
            // For the desktop to know whose window it is.
            .args(["--name", NAME, "--new-instance", "--profile"])
            .arg(&firefox.profile)
            .arg(url)
            .env("MOZ_CRASHREPORTER_DISABLE", "1")
            .env_remove("MOZ_LEGACY_PROFILES")
            .current_dir(Path::new("/"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        OPEN.store(child.id(), Ordering::Release);
        Ok(Self(child))
    }

    fn is_closed(&mut self) -> bool {
        !matches!(self.0.try_wait(), Ok(None))
    }

    fn wait(&mut self, limit: Duration) {
        let start = Instant::now();
        while !self.is_closed() && start.elapsed() < limit {
            std::thread::sleep(CHECK);
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if !self.is_closed() {
            // For it to save its cookies: with them, the next ones are easier.
            end(self.0.id());
            self.wait(TO_END);
        }
        if !self.is_closed() {
            let _ = self.0.kill();
        }
        OPEN.store(0, Ordering::Release);
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_jdownloader_tells() {
        let captcha: WebCaptcha = serde_json::from_str(
            r#"{"stoken":null,"type":"INVISIBLE","v3Action":null,"enterprise":true,"siteKey":"6Lc","contextUrl":"http://a.com","siteUrl":null,"sameOrigin":true}"#,
        )
        .unwrap();
        assert_eq!(captcha.site_key, "6Lc");
        assert_eq!(captcha.size.as_deref(), Some("INVISIBLE"));
        assert!(captcha.enterprise);
        assert_eq!(captcha.url(), Some("http://a.com"));
    }

    #[test]
    fn only_shows_sites() {
        let captcha = |url: &str| WebCaptcha { site_url: Some(url.to_string()), site_key: "k".to_string(), ..Default::default() };
        assert_eq!(captcha("https://a.com/x").url(), Some("https://a.com/x"));
        assert_eq!(captcha("file:///etc/passwd").url(), None);
        assert_eq!(captcha("javascript:1").url(), None);
    }
}
