// gDownloader
// Copyright (c) 2026. Xavier Fuentes <xfuentes-dev@serviam.cc>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use super::JdApi;
use anyhow::{ensure, Result};
use serde_json::Value;

impl JdApi {
    pub fn get_config(&self, interface: &str, key: &str) -> Result<Value> {
        self.get_config_with_storage(interface, "null", key)
    }
    pub fn get_config_with_storage(
        &self,
        interface: &str,
        storage: &str,
        key: &str,
    ) -> Result<Value> {
        self.call("config/get", &[interface, storage, key])
    }
    pub fn require_config(&self, interface: &str, storage: &str, key: &str) -> Result<()> {
        ensure!(
            !self
                .get_config_with_storage(interface, storage, key)?
                .is_null(),
            "JDownloader has no {interface}"
        );
        Ok(())
    }
    pub fn set_config(&self, interface: &str, key: &str, value: &Value) -> Result<bool> {
        self.set_config_with_storage(interface, "null", key, value)
    }
    pub fn set_config_with_storage(
        &self,
        interface: &str,
        storage: &str,
        key: &str,
        value: &Value,
    ) -> Result<bool> {
        Ok(
            self.call("config/set", &[interface, storage, key, &value.to_string()])?
                == Value::Bool(true),
        )
    }
    pub fn set_secret_config(
        &self,
        interface: &str,
        storage: &str,
        key: &str,
        value: &Value,
    ) -> Result<()> {
        ensure!(
            self.set_config_with_storage(interface, storage, key, value)?,
            "JDownloader rejected setting"
        );
        Ok(())
    }
    pub fn get_secret_config(&self, interface: &str, storage: &str, key: &str) -> Result<Value> {
        self.get_config_with_storage(interface, storage, key)
    }
    fn image(&self, method: &str, params: &[&str]) -> Result<Vec<u8>> {
        let (bytes, _) = super::request(method, params, self.choice)?;
        ensure!(bytes.starts_with(b"\x89PNG"), "Invalid icon");
        Ok(bytes)
    }
    pub fn fetch_favicon(&self, host: &str) -> Result<Vec<u8>> {
        self.image("contentV2/getFavIcon", &[host])
    }
    pub fn fetch_icon_description(&self, key: &str) -> Result<Value> {
        self.call(
            "contentV2/getIconDescription",
            &[&serde_json::to_string(key)?],
        )
    }
    pub fn fetch_icon(&self, key: &str, size: u32) -> Result<Vec<u8>> {
        self.image("contentV2/getIcon", &[key, &size.to_string()])
    }
}
