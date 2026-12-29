use std::sync::Arc;

use anyhow::Result;
use log::{error, info};
use serde::{Deserialize, Serialize};

use crate::jd::JdApi;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuery {
    pub user_name: bool,
    pub enabled: bool,
    pub valid: bool,
    pub valid_until: bool,
    pub traffic_left: bool,
    pub traffic_max: bool,
    pub error: bool,
    pub start_at: i32,
    pub max_results: i32,
    #[serde(rename = "UUIDList")]
    pub uuid_list: Option<Vec<u64>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct AccountStorable {
    pub uuid: u64,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub valid: bool,
    pub hostname: String,
    pub username: Option<String>,
    pub error_type: Option<String>,
    pub error_string: Option<String>,
    pub valid_until: Option<i64>,
    pub traffic_left: Option<i64>,
    pub traffic_max: Option<i64>,
}

/// Accessor for JDownloader's `accountsV2` RemoteAPI.
#[derive(Clone)]
pub struct JdAccounts {
    api: Arc<JdApi>,
}

impl JdAccounts {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    pub fn api(&self) -> &Arc<JdApi> {
        &self.api
    }

    pub fn is_ready(&self) -> bool {
        self.api.is_ready()
    }

    pub fn list_premium_hoster(&self) -> Result<Vec<String>> {
        let value = self.api.call("accountsV2/listPremiumHoster", &[])?;
        serde_json::from_value(value).map_err(|e| anyhow::anyhow!("Failed to parse hosters: {}", e))
    }

    pub fn list_accounts(&self, query: &AccountQuery) -> Result<Vec<AccountStorable>> {
        let query_json = serde_json::to_string(query)?;
        let p: &str = &query_json;
        let value = self.api.call("accountsV2/listAccounts", &[p])?;
        let result: Result<Vec<AccountStorable>, _> = serde_json::from_value(value);
        match result {
            Ok(list) => {
                info!("list_accounts parsed {} accounts", list.len());
                Ok(list)
            }
            Err(e) => {
                error!("Failed to parse accounts: {}", e);
                Err(anyhow::anyhow!("Failed to parse accounts: {}", e))
            }
        }
    }

    pub fn add_account(&self, hoster: &str, username: &str, password: &str) -> Result<bool> {
        let params = [hoster, username, password].map(|text| serde_json::Value::from(text).to_string());
        let value = self.api.secret_call("accountsV2/addAccount", &params.each_ref().map(String::as_str))?;
        match value {
            serde_json::Value::Bool(b) => Ok(b),
            serde_json::Value::Null => Ok(true),
            serde_json::Value::String(s) if s.is_empty() => Ok(true),
            _ => Ok(false),
        }
    }

    pub fn remove_accounts(&self, ids: &[u64]) -> Result<()> {
        info!("remove_accounts ids: {:?}", ids);
        let ids_json = serde_json::to_string(ids)?;
        let p: &str = &ids_json;
        self.api.call("accountsV2/removeAccounts", &[p])?;
        info!("remove_accounts OK");
        Ok(())
    }

    pub fn enable_accounts(&self, ids: &[u64]) -> Result<()> {
        let ids_json = serde_json::to_string(ids)?;
        let p: &str = &ids_json;
        self.api.call("accountsV2/enableAccounts", &[p])?;
        Ok(())
    }

    pub fn disable_accounts(&self, ids: &[u64]) -> Result<()> {
        let ids_json = serde_json::to_string(ids)?;
        let p: &str = &ids_json;
        self.api.call("accountsV2/disableAccounts", &[p])?;
        Ok(())
    }

    pub fn refresh_accounts(&self, ids: &[u64], force: bool) -> Result<()> {
        let ids_json = serde_json::to_string(ids)?;
        let p1: &str = &ids_json;
        let p2: &str = if force { "true" } else { "false" };
        self.api
            .call("accountsV2/refreshAccounts", &[p1, p2])?;
        Ok(())
    }

    /// Changes how to log in with an account, and checks it.
    pub fn change_login(&self, id: u64, username: &str, password: &str) -> Result<()> {
        let [username, password] = [username, password].map(|text| serde_json::Value::from(text).to_string());
        let changed = self.api.secret_call("accountsV2/setUserNameAndPassword", &[&id.to_string(), &username, &password])?;
        anyhow::ensure!(changed == serde_json::Value::Bool(true), "JDownloader doesn't have the account");
        self.refresh_accounts(&[id], true)
    }

    pub fn web_logins(&self) -> Result<Vec<WebLogin>> {
        Ok(serde_json::from_value(self.api.secret_call("accountsV2/listBasicAuth", &[])?)?)
    }

    /// Makes those that JDownloader has be `logins`.
    pub fn set_web_logins(&self, logins: &[WebLogin]) -> Result<()> {
        let current = self.web_logins()?;
        let removed: Vec<i64> = current
            .iter()
            .filter_map(|login| login.id)
            .filter(|id| !logins.iter().any(|login| login.id == Some(*id)))
            .collect();
        if !removed.is_empty() {
            self.api.call("accountsV2/removeBasicAuths", &[&serde_json::to_string(&removed)?])?;
        }
        for login in logins.iter().filter(|login| !current.contains(login)) {
            if login.id.is_some() {
                self.api.secret_call("accountsV2/updateBasicAuth", &[&serde_json::to_string(login)?])?;
                continue;
            }
            let password = login.password.as_deref().unwrap_or_default();
            let params = [&login.kind, &login.host, &login.username, password]
                .map(|text| serde_json::Value::from(text).to_string());
            self.api.secret_call("accountsV2/addBasicAuth", &params.each_ref().map(String::as_str))?;
        }
        Ok(())
    }
}

/// How to log in to a site that asks for it by itself (Basic Auth), or to an FTP server.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct WebLogin {
    /// `None` until JDownloader has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    /// `HTTP` or `FTP`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "hostmask", default)]
    pub host: String,
    #[serde(default)]
    pub username: String,
    /// JDownloader doesn't tell it, and keeps the one it has if it isn't given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl WebLogin {
    pub fn new() -> Self {
        Self {
            id: None,
            kind: "HTTP".to_string(),
            host: String::new(),
            username: String::new(),
            password: None,
            enabled: true,
            other: Default::default(),
        }
    }
}

/// The host of what may be a whole address, as that's what JDownloader looks for.
pub fn host_of(address: &str) -> &str {
    let address = address.trim();
    let address = address.split_once("://").map_or(address, |(_, rest)| rest);
    let address = address.split(['/', '?', '#']).next().unwrap_or_default();
    let address = address.rsplit_once('@').map_or(address, |(_, host)| host);
    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.bytes().all(|byte| byte.is_ascii_digit()) => host,
        _ => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_host_of_an_address() {
        for address in ["example.com", " https://example.com/a?b ", "ftp://ana:x@example.com:21/a", "example.com:80"] {
            assert_eq!(host_of(address), "example.com", "{address}");
        }
        assert_eq!(host_of("[::1]"), "[::1]");
    }

    #[test]
    fn keeps_what_it_does_not_know_of_a_web_login() {
        let json = serde_json::json!({"id": 5, "type": "FTP", "hostmask": "a.com", "username": "ana",
            "enabled": false, "created": 7, "lastValidated": -1});
        let login: WebLogin = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(&login).unwrap(), json);
    }
}
