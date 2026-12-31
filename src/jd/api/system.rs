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

use super::direct::remote;
use super::JdApi;
use crate::jd::connection;
use anyhow::Result;

impl JdApi {
    pub fn is_ready(&self) -> bool {
        if connection::is_remote() && remote::has_just_answered() {
            return true;
        }
        self.call("toolbar/getStatus", &[])
            .is_ok_and(|v| v.is_object())
    }

    pub fn system_exit(&self) -> Result<()> {
        match self.call("system/exitJD", &[]) {
            // It may not answer once it's been asked.
            Err(e) if e.downcast_ref::<reqwest::Error>().is_none_or(reqwest::Error::is_connect) => Err(e),
            _ => Ok(()),
        }
    }

    /// Triggers a reconnect via `/reconnect/doReconnect`.
    pub fn do_reconnect(&self) -> Result<()> {
        self.call("reconnect/doReconnect", &[])?;
        Ok(())
    }

    /// Triggers an update check via `/update/runUpdateCheck`.
    pub fn run_update_check(&self) -> Result<()> {
        self.call("update/runUpdateCheck", &[])?;
        Ok(())
    }

    /// True when an update has been found and is ready to install, via
    /// `/update/isUpdateAvailable`.
    pub fn is_update_available(&self) -> Result<bool> {
        Ok(self
            .call("update/isUpdateAvailable", &[])?
            .as_bool()
            .unwrap_or(false))
    }
}
