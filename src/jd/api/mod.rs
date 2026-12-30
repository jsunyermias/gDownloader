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

mod config;
mod downloads;
mod extraction;
mod linkgrabber;
mod system;

pub use linkgrabber::AddLinksOptions;

pub(crate) mod direct;
use anyhow::{ensure, Result};
use serde_json::Value;

#[derive(Clone)]
pub struct JdApi;

impl JdApi {
    pub fn new() -> Self {
        Self
    }

    pub(super) fn get_v2(&self, endpoint: &str, _query_key: &str, params: Value) -> Result<Value> {
        self.call(endpoint, &[&params.to_string()])
    }

    pub fn call(&self, method: &str, params: &[&str]) -> Result<Value> {
        let (body, rid) = direct::request(method, params)?;
        let mut reply: Value = serde_json::from_slice(&body)?;
        ensure!(
            reply["rid"].as_u64() == Some(rid),
            "Unexpected Direct Connection response ID"
        );
        Ok(reply["data"].take())
    }

    pub fn secret_call(&self, method: &str, params: &[&str]) -> Result<Value> {
        self.call(method, params)
    }
}
