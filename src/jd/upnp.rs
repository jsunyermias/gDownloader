//! Finds the router in the local network, for JDownloader to reconnect it. JDownloader also knows
//! how to, but only from its own window.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use reqwest::Url;

const MULTICAST: &str = "239.255.255.250:1900";
const SERVICES: [&str; 3] = [
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
];
/// How long to wait for the answers.
const WAIT: Duration = Duration::from_secs(3);

/// What JDownloader needs to ask a router for a new connection.
#[derive(Clone, Debug, PartialEq)]
pub struct Router {
    pub name: String,
    pub control_url: String,
    pub service_type: String,
}

/// The first router that answers, if any does.
pub fn find_router() -> Result<Option<Router>> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    for service in SERVICES {
        let search = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {MULTICAST}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {service}\r\n\r\n"
        );
        socket.send_to(search.as_bytes(), MULTICAST).context("searching the router")?;
    }
    // Those of the environment can't reach it.
    let client = reqwest::blocking::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build()?;
    let end = Instant::now() + WAIT;
    let mut seen = Vec::new();
    let mut answer = [0; 2048];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        socket.set_read_timeout(Some(left))?;
        let (length, from) = match socket.recv_from(&mut answer) {
            Ok(received) => received,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => continue,
            Err(e) => return Err(e.into()),
        };
        let Some(location) = location_in(&String::from_utf8_lossy(&answer[..length]), from) else {
            continue;
        };
        if seen.contains(&location) {
            continue;
        }
        seen.push(location.clone());
        let description = client.get(location.clone()).send().and_then(|answer| answer.error_for_status()?.text());
        match description {
            Ok(description) => {
                if let Some(router) = router_in(&description, &location) {
                    return Ok(Some(router));
                }
            }
            Err(e) => log::warn!("reading what a router is: {e}"),
        }
    }
}

/// Where the one that answers describes itself, which has to be in itself.
fn location_in(answer: &str, from: SocketAddr) -> Option<Url> {
    let location = answer.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case("location").then(|| value.trim())
    })?;
    let url = Url::parse(location).ok()?;
    (url.host_str() == Some(from.ip().to_string().as_str())).then_some(url)
}

fn router_in(description: &str, location: &Url) -> Option<Router> {
    let service = description.split("<service>").skip(1).find_map(|service| {
        let service = service.split("</service>").next()?;
        let kind = tag(service, "serviceType")?;
        SERVICES.contains(&kind.as_str()).then_some((kind, tag(service, "controlURL")?))
    });
    let (service_type, path) = service?;
    let base = tag(description, "URLBase").and_then(|base| Url::parse(&base).ok());
    let control_url = base.as_ref().unwrap_or(location).join(&path).ok()?;
    let name = tag(description, "friendlyName").or_else(|| tag(description, "modelName")).unwrap_or_default();
    Some(Router { name, control_url: control_url.to_string(), service_type })
}

/// The text of the first `name`, if it isn't empty.
fn tag(xml: &str, name: &str) -> Option<String> {
    let (_, after) = xml.split_once(&format!("<{name}>"))?;
    let (text, _) = after.split_once(&format!("</{name}>"))?;
    let text = text.trim();
    let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    let text = text.replace("&amp;", "&");
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIPTION: &str = "<root><device><friendlyName>Box &amp; Co</friendlyName><serviceList><service>\
        <serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/l3</controlURL></service>\
        <service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>\
        <controlURL>/ctl/IPConn</controlURL></service></serviceList></device></root>";

    #[test]
    fn reads_a_router() {
        let router = router_in(DESCRIPTION, &Url::parse("http://192.168.1.1:5000/desc.xml").unwrap()).unwrap();
        assert_eq!(router.name, "Box & Co");
        assert_eq!(router.control_url, "http://192.168.1.1:5000/ctl/IPConn");
        assert_eq!(router.service_type, SERVICES[0]);
        assert_eq!(router_in("<root/>", &Url::parse("http://192.168.1.1/").unwrap()), None);
    }

    #[test]
    fn only_trusts_the_one_that_answers() {
        let from = "192.168.1.1:1900".parse().unwrap();
        let answer = |url: &str| format!("HTTP/1.1 200 OK\r\nST: x\r\nLocation: {url}\r\n\r\n");
        assert!(location_in(&answer("http://192.168.1.1:5000/d.xml"), from).is_some());
        assert!(location_in(&answer("http://192.168.1.9/d.xml"), from).is_none());
        assert!(location_in("HTTP/1.1 200 OK\r\n\r\n", from).is_none());
    }
}
