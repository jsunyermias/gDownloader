use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::packagizer_settings::{now_millis, RuleConditions};
use crate::jd::JdApi;

const INTERFACE: &str = "org.jdownloader.controlling.filter.LinkFilterSettings";
const LINK_FILTER_ENABLED_KEY: &str = "LinkFilterEnabled";
const FILTER_LIST_KEY: &str = "FilterList";

/// Mirrors `org.jdownloader.controlling.filter.LinkgrabberFilterRule`: the links like this aren't
/// added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkFilterRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "now_millis")]
    pub created: i64,
    #[serde(flatten)]
    pub conditions: RuleConditions,
    /// What we don't show, to save it as it was.
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl LinkFilterRule {
    pub fn new(name: &str) -> Self {
        Self { name: Some(name.to_string()), enabled: true, created: now_millis(), ..Default::default() }
    }
}

/// Those that accept the links are the views of the window of JDownloader, and filter nothing.
fn is_view(rule: &Value) -> bool {
    rule.get("accept").and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Clone)]
/// Accessor for JDownloader's global LinkFilterSettings.
pub struct LinkFilterSettings {
    api: Arc<JdApi>,
}

impl LinkFilterSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    fn list(&self) -> anyhow::Result<Vec<Value>> {
        match self.api.get_config(INTERFACE, FILTER_LIST_KEY)? {
            Value::Array(rules) => Ok(rules),
            _ => Ok(Vec::new()),
        }
    }

    pub fn get_rules(&self) -> anyhow::Result<Vec<LinkFilterRule>> {
        let rules = self.list()?.into_iter().filter(|rule| !is_view(rule));
        Ok(rules.map(serde_json::from_value).collect::<Result<_, _>>()?)
    }

    pub fn set_rules(&self, rules: &[LinkFilterRule]) -> anyhow::Result<()> {
        let mut list = rules.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
        list.extend(self.list()?.into_iter().filter(is_view));
        // For its length.
        self.api.set_secret_config(INTERFACE, "null", FILTER_LIST_KEY, &Value::Array(list))
    }

    pub fn get_link_filter_enabled(&self) -> anyhow::Result<bool> {
        Ok(self
            .api
            .get_config(INTERFACE, LINK_FILTER_ENABLED_KEY)?
            .as_bool()
            .unwrap_or(true))
    }

    pub fn set_link_filter_enabled(&self, value: bool) -> anyhow::Result<bool> {
        self.api
            .set_config(INTERFACE, LINK_FILTER_ENABLED_KEY, &serde_json::Value::Bool(value))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::jd::settings::packagizer_settings::OnlineStatus;

    #[test]
    fn keeps_what_it_does_not_know() {
        let rule = json!({
            "name": "x", "enabled": true, "created": 5, "iconKey": "error",
            "originFilter": {"enabled": true, "matchType": "IS", "origins": ["CNL"]},
            "onlineStatusFilter": {"enabled": true, "matchType": "ISNOT", "onlineStatus": "ONLINE"},
        });
        let read: LinkFilterRule = serde_json::from_value(rule.clone()).unwrap();
        assert_eq!(read.conditions.online_status_filter.online_status, OnlineStatus::Online);
        let saved = serde_json::to_value(&read).unwrap();
        for (key, value) in rule.as_object().unwrap() {
            assert_eq!(saved.get(key), Some(value), "{key}");
        }
    }

    #[test]
    fn tells_the_views() {
        assert!(is_view(&json!({"accept": true})));
        // JDownloader leaves it out when it's false.
        assert!(!is_view(&json!({"name": "x"})));
    }
}
