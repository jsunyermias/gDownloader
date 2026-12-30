//! All that can be set in JDownloader, as in its advanced settings: also what has no place of its
//! own, and the settings of each plugin.

use std::sync::Arc;

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use crate::jd::JdApi;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SettingType {
    Boolean,
    Int,
    Long,
    Double,
    String,
    StringList,
    Enum,
    /// The lists of anything else, and the objects.
    #[default]
    #[serde(other)]
    Json,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    #[serde(rename = "interfaceName")]
    pub interface: String,
    /// `None` for the default one.
    pub storage: Option<String>,
    pub key: String,
    #[serde(default, rename = "abstractType")]
    pub kind: SettingType,
    /// In English.
    #[serde(default)]
    pub docs: Option<String>,
    /// The values there are, each with its text if it has one.
    #[serde(default)]
    pub enum_options: Option<Vec<(String, Option<String>)>>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub default_value: Value,
}

impl Setting {
    /// The objects come as text.
    fn with_objects(mut self) -> Self {
        if self.kind == SettingType::Json {
            for value in [&mut self.value, &mut self.default_value] {
                if let Some(object) = value.as_str().and_then(|text| serde_json::from_str(text).ok()) {
                    *value = object;
                }
            }
        }
        self
    }

    fn place(&self) -> [&str; 3] {
        [&self.interface, self.storage.as_deref().unwrap_or("null"), &self.key]
    }
}

/// Those that would leave this program without JDownloader, and the silent mode, which is up to
/// the notifications of the system here.
const HIDDEN: [&str; 3] = [
    "org.jdownloader.api.myjdownloader.MyJDownloaderSettings",
    "org.jdownloader.api.RemoteAPIConfig", "org.jdownloader.settings.SilentModeSettings",
];

pub struct AllSettings {
    api: Arc<JdApi>,
}

impl AllSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    pub fn list(&self) -> Result<Vec<Setting>> {
        let list = self.api.call("config/list", &["", "true", "true", "true", "true"])?;
        let list: Vec<Value> = serde_json::from_value(list)?;
        let read = |value| serde_json::from_value::<Setting>(value).inspect_err(|e| log::debug!("a setting: {e}")).ok();
        let settings = list.into_iter().filter_map(read);
        Ok(settings.filter(|setting| !HIDDEN.contains(&setting.interface.as_str())).map(Setting::with_objects).collect())
    }

    /// Fails if JDownloader doesn't accept the value.
    pub fn set(&self, setting: &Setting, value: &Value) -> Result<()> {
        let [interface, storage, key] = setting.place();
        let done = self.api.call("config/set", &[interface, storage, key, &value.to_string()])?;
        anyhow::ensure!(done == Value::Bool(true), "{key} wasn't changed");
        Ok(())
    }

    /// Gives it its default value, which is the one returned.
    pub fn reset(&self, setting: &Setting) -> Result<Value> {
        let [interface, storage, key] = setting.place();
        let done = self.api.call("config/reset", &[interface, storage, key])?;
        anyhow::ensure!(done == Value::Bool(true), "{key} wasn't reset");
        self.api.call("config/get", &[interface, storage, key])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: Value) -> Setting {
        serde_json::from_value::<Setting>(value).unwrap().with_objects()
    }

    #[test]
    fn reads_what_jdownloader_tells() {
        let setting = read(json!({
            "interfaceName": "a.MegaNzConfig", "storage": "cfg/plugins/HOSTER/mega.nz", "key": "LimitMode",
            "abstractType": "ENUM", "enumOptions": [["ASK", "Ask"], ["OFF", null]], "value": "ASK",
        }));
        assert_eq!(setting.kind, SettingType::Enum);
        assert_eq!(setting.enum_options.unwrap()[1], ("OFF".to_string(), None));
        assert!(setting.default_value.is_null());
    }

    #[test]
    fn objects_come_as_text() {
        let setting = read(json!({
            "interfaceName": "a.B", "key": "Map", "abstractType": "OBJECT", "value": "{\r\n \"b\" : 1, \"a\" : 2\r\n}",
        }));
        assert_eq!(setting.kind, SettingType::Json);
        // In their order, which may matter.
        assert_eq!(setting.value.to_string(), r#"{"b":1,"a":2}"#);
        let text = read(json!({"interfaceName": "a.B", "key": "S", "abstractType": "STRING", "value": "{}"}));
        assert_eq!(text.value, json!("{}"));
    }
}
