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

pub(crate) mod deprecated;
pub(crate) mod direct;

use std::time::Duration;

use anyhow::{ensure, Result};
use serde_json::Value;

use super::connection::{self, Connection};

#[derive(Clone)]
/// Talks to JDownloader in the way that was chosen: [`Connection`].
pub struct JdApi {
    choice: Option<usize>,
}

impl JdApi {
    pub fn new() -> Self {
        Self { choice: None }
    }

    /// Keep a deferred action and all its follow-up requests on the original device.
    pub(crate) fn for_choice(&self, choice: usize) -> Self {
        Self { choice: Some(choice) }
    }

    pub(super) fn get_v2(&self, endpoint: &str, _query_key: &str, params: Value) -> Result<Value> {
        self.call(endpoint, &[&params.to_string()])
    }

    /// Calls a method with its parameters by position, which the caller writes as JSON if needed.
    pub fn call(&self, method: &str, params: &[&str]) -> Result<Value> {
        self.call_for_choice(method, params, self.choice)
    }

    /// Reject a deferred request if its original remote device is no longer selected.
    pub(super) fn call_for_choice(&self, method: &str, params: &[&str], choice: Option<usize>) -> Result<Value> {
        let (body, rid) = request(method, params, choice)?;
        let reply: Value = serde_json::from_slice(&body)?;
        if let Some(rid) = rid {
            ensure!(reply["rid"].as_u64() == Some(rid), "Unexpected JDownloader response ID");
        }
        Ok(unwrap_value(reply))
    }

    pub fn secret_call(&self, method: &str, params: &[&str]) -> Result<Value> {
        self.call(method, params)
    }
}

/// What it answers, and the number that has to be in it if it's checked.
fn request(method: &str, params: &[&str], choice: Option<usize>) -> Result<(Vec<u8>, Option<u64>)> {
    match connection::current() {
        Connection::DeprecatedApi => Ok((deprecated::request(method, params)?, None)),
        Connection::Local => direct::local::request(method, params).map(|(body, rid)| (body, Some(rid))),
        Connection::Remote => direct::remote::request(method, params, choice).map(|(body, rid)| (body, Some(rid))),
        Connection::MyJDownloader => direct::request(method, params).map(|(body, rid)| (body, Some(rid))),
    }
}

fn timeout(method: &str) -> Duration {
    Duration::from_secs(match method {
        "system/exitJD" => 2,
        "toolbar/getStatus" => 4,
        _ => 10,
    })
}

/// The answer is in `data`, which isn't there when it's null.
fn unwrap_value(mut value: Value) -> Value {
    if let Value::Object(ref mut answer) = value {
        return answer.remove("data").unwrap_or(Value::Null);
    }
    value
}
