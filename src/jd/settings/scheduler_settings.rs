use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::jd::JdApi;

const INTERFACE: &str = "org.jdownloader.extensions.schedulerV2.SchedulerConfig";
const STORAGE: &str = "cfg/org.jdownloader.extensions.schedulerV2.SchedulerExtension";
const PLANS: &str = "EntryList";

/// When a [`Plan`] runs: `TIME_OPTIONS` of JDownloader's extension.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanTime {
    #[default]
    #[serde(rename = "ONLYONCE")]
    Once,
    /// At the time of [`Plan::timestamp`], in the [`Plan::days`].
    #[serde(rename = "SPECIFICDAYS")]
    Days,
    /// At the minute of [`Plan::timestamp`].
    #[serde(rename = "HOURLY")]
    Hourly,
    /// Since [`Plan::timestamp`].
    #[serde(rename = "CHOOSEINTERVAL")]
    Interval,
}

/// Something that JDownloader does at some time: its `ScheduleEntryStorable`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plan {
    pub id: i64,
    pub enabled: bool,
    pub name: String,
    #[serde(rename = "actionID")]
    pub action: String,
    /// JSON in a text, which depends on the action.
    pub action_config: String,
    pub time_type: PlanTime,
    /// In seconds.
    pub timestamp: i64,
    pub interval_hour: i32,
    pub interval_minute: i32,
    /// `MONDAY`...
    #[serde(rename = "selectedDays")]
    pub days: Vec<String>,
}

impl Plan {
    /// A value of the settings of its action.
    pub fn parameter(&self, key: &str) -> Value {
        serde_json::from_str::<Value>(&self.action_config).map(|mut config| config[key].take()).unwrap_or_default()
    }
}

/// The plans of JDownloader's extension to do things at some time.
#[derive(Clone)]
pub struct SchedulerSettings {
    api: Arc<JdApi>,
}

impl SchedulerSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    pub fn plans(&self) -> Result<Vec<Plan>> {
        self.api.require_config(INTERFACE, STORAGE, "DebugMode")?;
        match self.api.get_config_with_storage(INTERFACE, STORAGE, PLANS)? {
            Value::Null => Ok(Vec::new()),
            plans => Ok(serde_json::from_value(plans)?),
        }
    }

    pub fn set_plans(&self, plans: &[Plan]) -> Result<bool> {
        self.api.set_config_with_storage(INTERFACE, STORAGE, PLANS, &json!(plans))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_are_as_jdownloader_has_them() {
        let text = r#"{"actionConfig":"{\"chunks\":7}","actionID":"SET_CHUNKS","id":3,"intervalHour":0,"intervalMinute":1,
            "name":"x","selectedDays":["MONDAY"],"timeType":"CHOOSEINTERVAL","timestamp":9,"enabled":true}"#;
        let value: Value = serde_json::from_str(text).unwrap();
        let plan: Plan = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(plan.parameter("chunks"), json!(7));
        assert_eq!(plan.parameter("other"), Value::Null);
        assert_eq!(json!(plan), value);
    }
}
