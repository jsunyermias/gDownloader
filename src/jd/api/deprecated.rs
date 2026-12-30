//! The API that JDownloader calls deprecated, for those who don't want an account. It isn't
//! encrypted and asks for nothing, so it only listens in this computer.

use std::sync::LazyLock;

use anyhow::{ensure, Context, Result};
use reqwest::blocking::Client;

pub(crate) const PORT: u16 = 5128;

static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("HTTP client")
});

pub(super) fn request(method: &str, params: &[&str]) -> Result<Vec<u8>> {
    // It may be that of another JDownloader.
    let jar = crate::jd::find_jar().context("there is no JDownloader.jar")?;
    let folder = jar.parent().context("JDownloader.jar has no parent directory")?;
    ensure!(crate::jd::process::owns_port(folder, PORT), "Waiting for local JDownloader");

    // In the body, where they may be of any length. JDownloader doesn't look at their names.
    let params: Vec<(String, &str)> = params.iter().enumerate().map(|(n, param)| (format!("p{n}"), *param)).collect();
    let response = CLIENT
        .post(format!("http://127.0.0.1:{PORT}/{method}"))
        .timeout(super::timeout(method))
        .form(&params)
        .send()
        .map_err(reqwest::Error::without_url)?;
    ensure!(response.status().is_success(), "JDownloader API {method} returned {}", response.status());
    Ok(response.bytes().map_err(reqwest::Error::without_url)?.to_vec())
}
