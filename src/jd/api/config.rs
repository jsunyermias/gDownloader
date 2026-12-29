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

use std::time::Duration;

use anyhow::Result;
use log::debug;
use serde_json::Value;

use super::{unwrap_value, JdApi};

impl JdApi {
    /// Reads a configuration value via `/config/get`.
    ///
    /// The call is of the form `/config/get?{interface}&{storage}&{key}`.
    /// `storage` is `"null"` to use the default storage — true for
    /// JDownloader's own top-level `@ConfigInterface`s, but *not* for a
    /// config interface owned by an extension: `AbstractExtension.buildStore()`
    /// stores those under `cfg/<extension classname>` rather than
    /// `cfg/<config interface name>`, which JDownloader's `StorageHandler`
    /// resolves into a non-null storage id (a relative path string) — use
    /// [`Self::get_config_with_storage`] for those, or the request silently
    /// finds no key handler and returns an empty value.
    pub fn get_config(&self, interface: &str, key: &str) -> Result<Value> {
        self.get_config_with_storage(interface, "null", key)
    }

    /// Like [`Self::get_config`], but for a config interface that isn't
    /// registered under the default (`"null"`) storage — see its docs.
    pub fn get_config_with_storage(&self, interface: &str, storage: &str, key: &str) -> Result<Value> {
        let url = format!("{}/config/get?{}&{}&{}", self.base_url, interface, storage, key);
        debug!("JDownloader API request: {}", url);
        let response = self
            .client
            .get(&url)
            .timeout(Duration::from_secs(5))
            .send()?;
        let status = response.status();
        let text = response.text()?;
        debug!("JDownloader API response ({} {}): {}", status, key, text);
        if !status.is_success() {
            anyhow::bail!("JDownloader API returned {}: {}", status, text);
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("Invalid JSON from JDownloader ({}): {}", e, text))?;
        Ok(unwrap_value(value))
    }

    /// Fails if JDownloader doesn't have some settings, as those of an extension that isn't
    /// running. For one of them it gives the same answer as when it's empty, so `key` has to
    /// be one that never is.
    pub fn require_config(&self, interface: &str, storage: &str, key: &str) -> Result<()> {
        let value = self.get_config_with_storage(interface, storage, key)?;
        anyhow::ensure!(!value.is_null(), "JDownloader has no {interface}");
        Ok(())
    }

    /// Writes a configuration value via `/config/set`.
    ///
    /// The call is of the form `/config/set?{interface}&{storage}&{key}&{value}`.
    /// `value` is JSON-encoded and passed as the last positional parameter.
    /// See [`Self::get_config`] on why `storage` is hardcoded to `"null"`
    /// here — use [`Self::set_config_with_storage`] for an extension-owned
    /// config interface.
    pub fn set_config(&self, interface: &str, key: &str, value: &Value) -> Result<bool> {
        self.set_config_with_storage(interface, "null", key, value)
    }

    /// Like [`Self::set_config`], but for a config interface that isn't
    /// registered under the default (`"null"`) storage — see
    /// [`Self::get_config`]'s docs.
    pub fn set_config_with_storage(
        &self,
        interface: &str,
        storage: &str,
        key: &str,
        value: &Value,
    ) -> Result<bool> {
        let url = format!("{}/config/set", self.base_url);
        let value_json = value.to_string();
        debug!(
            "JDownloader API set request: {}?{}&{}&{}&{}",
            url, interface, storage, key, value_json
        );
        let response = self
            .client
            .get(&url)
            .query(&[
                ("interface", interface),
                ("storage", storage),
                ("key", key),
                ("value", &value_json),
            ])
            .timeout(Duration::from_secs(5))
            .send()?;
        let status = response.status();
        let text = response.text()?;
        debug!(
            "JDownloader API set response ({} {}): {}",
            status, key, text
        );
        if !status.is_success() {
            anyhow::bail!("JDownloader API set returned {}: {}", status, text);
        }
        let value: Value = serde_json::from_str(&text).map_err(|e| {
            anyhow::anyhow!("Invalid JSON from JDownloader set ({}): {}", e, text)
        })?;
        match unwrap_value(value) {
            Value::Bool(b) => Ok(b),
            _ => Ok(false),
        }
    }

    /// Like [`Self::set_config`], for what must not be in any log.
    /// It goes in the body, where it may be of any length too.
    pub fn set_secret_config(&self, interface: &str, storage: &str, key: &str, value: &Value) -> Result<()> {
        let value = value.to_string();
        let response = self
            .client
            .post(format!("{}/config/set", self.base_url))
            .form(&[("interface", interface), ("storage", storage), ("key", key), ("value", &value)])
            .timeout(Duration::from_secs(5))
            .send()?;
        anyhow::ensure!(response.status().is_success(), "JDownloader didn't take {key}: {}", response.status());
        let answer: Value = serde_json::from_str(&response.text()?)?;
        anyhow::ensure!(unwrap_value(answer) == Value::Bool(true), "JDownloader didn't take {key}");
        Ok(())
    }

    /// Like [`Self::get_config_with_storage`], for what must not be in any log.
    pub fn get_secret_config(&self, interface: &str, storage: &str, key: &str) -> Result<Value> {
        let url = format!("{}/config/get?{interface}&{storage}&{key}", self.base_url);
        let response = self.client.get(url).timeout(Duration::from_secs(5)).send()?.error_for_status()?;
        Ok(unwrap_value(serde_json::from_str(&response.text()?)?))
    }

    /// The PNG with the icon of a hoster, via `/contentV2/getFavIcon`.
    ///
    /// It answers right away. The first time, it's one that JDownloader draws with the
    /// initials of the hoster while it downloads that of the site, which it then keeps in
    /// the `images/fav/` directory of its theme.
    pub fn fetch_favicon(&self, host: &str) -> Result<Vec<u8>> {
        let response = self
            .client
            .get(format!("{}/contentV2/getFavIcon", self.base_url))
            .query(&[("hostername", host)])
            .timeout(Duration::from_secs(10))
            .send()?
            .error_for_status()?;
        let image = response.bytes()?.to_vec();
        anyhow::ensure!(image.starts_with(b"\x89PNG"), "it isn't an image");
        Ok(image)
    }

    /// Fetches what an icon is made of via `/contentV2/getIconDescription`:
    /// a tree of `rsc` nodes whose leaves carry the plain theme `key` they
    /// draw (e.g. a favicon merged with `"false"`).
    pub fn fetch_icon_description(&self, key: &str) -> Result<Value> {
        let key = serde_json::to_string(key)?;
        self.call("contentV2/getIconDescription", &[&key])
    }

    /// Fetches an icon's PNG bytes via `/contentV2/getIcon`.
    ///
    /// `key` may be an opaque, server-side composited
    /// descriptor (e.g. a variant's `"kc.<hash>"` icon key) with no file on
    /// disk to begin with.
    pub fn fetch_icon(&self, key: &str, size: u32) -> Result<Vec<u8>> {
        let url = format!("{}/contentV2/getIcon", self.base_url);
        let size_str = size.to_string();
        debug!("JDownloader icon fetch: {} key={} size={}", url, key, size_str);
        let response = self
            .client
            .get(&url)
            .query(&[("key", key), ("size", &size_str)])
            .timeout(Duration::from_secs(10))
            .send()?
            .error_for_status()?;
        Ok(response.bytes()?.to_vec())
    }
}
