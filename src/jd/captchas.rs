use std::sync::Arc;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::jd::JdApi;

/// A captcha that JDownloader waits to be answered.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct CaptchaJob {
    pub id: i64,
    #[serde(rename = "type")]
    pub type_name: Option<String>,
    pub hoster: Option<String>,
    /// What to do, as the site tells it.
    pub explain: Option<String>,
    /// The download it's for, or 0.
    pub link: i64,
    /// The milliseconds left to answer it, or -1 if there's no limit.
    pub remaining: i64,
}

/// How it's answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptchaKind {
    Text,
    Point,
    Points,
    /// In the page of the site, such as reCAPTCHA.
    Web,
}

impl CaptchaJob {
    pub fn kind(&self) -> CaptchaKind {
        let name = self.type_name.as_deref().unwrap_or_default().to_lowercase();
        if name.contains("multiclick") {
            CaptchaKind::Points
        } else if name.contains("clickcaptcha") {
            CaptchaKind::Point
        } else if ["recaptcha", "hcaptcha", "oauth"].iter().any(|web| name.contains(web)) {
            CaptchaKind::Web
        } else {
            CaptchaKind::Text
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptchaAnswer {
    Text(String),
    /// In pixels of the image.
    Point(i32, i32),
    Points(Vec<(i32, i32)>),
    Skip,
    /// This one and all those of its hoster, until JDownloader is restarted.
    SkipHoster,
}

/// Accessor for JDownloader's `captcha` RemoteAPI.
#[derive(Clone)]
pub struct JdCaptchas {
    api: Arc<JdApi>,
}

impl JdCaptchas {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    pub fn list(&self) -> Result<Vec<CaptchaJob>> {
        Ok(serde_json::from_value(self.api.call("captcha/list", &[])?)?)
    }

    /// The file with the image.
    pub fn image(&self, id: i64) -> Result<Vec<u8>> {
        let value = self.api.call("captcha/get", &[&id.to_string()])?;
        let (_, data) = value.as_str().and_then(|url| url.split_once(";base64,")).context("it has no image")?;
        Ok(gtk4::glib::base64_decode(data))
    }

    pub fn answer(&self, id: i64, answer: &CaptchaAnswer) -> Result<()> {
        let id = id.to_string();
        let result = match answer {
            CaptchaAnswer::Skip => return self.skip(&id, "SINGLE"),
            CaptchaAnswer::SkipHoster => return self.skip(&id, "BLOCK_HOSTER"),
            answer => json!(result_of(answer)).to_string(),
        };
        self.api.call("captcha/solve", &[&id, &result])?;
        Ok(())
    }

    fn skip(&self, id: &str, what: &str) -> Result<()> {
        self.api.call("captcha/skip", &[id, &json!(what).to_string()])?;
        Ok(())
    }
}

/// As JDownloader wants it: the points are JSON inside of a text.
fn result_of(answer: &CaptchaAnswer) -> String {
    match answer {
        CaptchaAnswer::Text(text) => text.clone(),
        CaptchaAnswer::Point(x, y) => json!({"x": x, "y": y}).to_string(),
        CaptchaAnswer::Points(points) => {
            let (x, y): (Vec<i32>, Vec<i32>) = points.iter().copied().unzip();
            json!({"x": x, "y": y}).to_string()
        }
        CaptchaAnswer::Skip | CaptchaAnswer::SkipHoster => Value::Null.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_captcha() {
        let kind = |name: &str| CaptchaJob { type_name: Some(name.to_string()), ..Default::default() }.kind();
        assert_eq!(kind("BasicCaptchaChallenge"), CaptchaKind::Text);
        assert_eq!(kind("ClickCaptchaChallenge"), CaptchaKind::Point);
        assert_eq!(kind("MultiClickCaptchaChallenge"), CaptchaKind::Points);
        assert_eq!(kind("RecaptchaV2Challenge"), CaptchaKind::Web);
        assert_eq!(kind("HCaptchaChallenge"), CaptchaKind::Web);
    }

    #[test]
    fn answers_as_jdownloader_wants_them() {
        assert_eq!(result_of(&CaptchaAnswer::Text("K7\"m".to_string())), "K7\"m");
        assert_eq!(result_of(&CaptchaAnswer::Point(180, 40)), r#"{"x":180,"y":40}"#);
        assert_eq!(result_of(&CaptchaAnswer::Points(vec![(180, 40), (20, 30)])), r#"{"x":[180,20],"y":[40,30]}"#);
    }
}
