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

use std::sync::Arc;

use crate::jd::JdApi;

const INTERFACE: &str = "org.jdownloader.api.myjdownloader.MyJDownloaderSettings";
const EMAIL_KEY: &str = "Email";

/// Accessor for JDownloader's `MyJDownloaderSettings`.
pub struct MyJDownloaderSettings {
    api: Arc<JdApi>,
}

impl MyJDownloaderSettings {
    pub fn new(api: Arc<JdApi>) -> Self {
        Self { api }
    }

    /// Whether there's an account to control JDownloader with from elsewhere.
    pub fn has_account(&self) -> anyhow::Result<bool> {
        let email = self.api.get_config(INTERFACE, EMAIL_KEY)?;
        Ok(email.as_str().is_some_and(|email| !email.trim().is_empty()))
    }
}
