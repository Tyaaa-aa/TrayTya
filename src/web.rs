//! Requests to local servers.
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};
use ureq::Agent;

static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    // No proxy: these never leave the computer. No redirects: one could point anywhere.
    Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(Duration::from_secs(4)))
        .proxy(None)
        .build()
        .new_agent()
});

pub struct Answer {
    pub status: u16,
    pub millis: u64,
    pub kind: String,
    pub body: Vec<u8>,
}

pub fn ask(url: &str) -> Option<Answer> {
    let t = Instant::now();
    let mut r = AGENT.get(url).call().ok()?;
    let millis = t.elapsed().as_millis() as u64;
    let kind = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    let body = r.body_mut().with_config().limit(2 << 20).read_to_vec().unwrap_or_default();
    Some(Answer {
        status: r.status().as_u16(),
        millis,
        kind,
        body,
    })
}

/// The port of an address on this computer; None for any other address, and for what is not plain HTTP.
pub fn local_port(url: &str) -> Option<u16> {
    let host = url.strip_prefix("http://")?.split(['/', '?', '#']).next()?;
    let (name, port) = match host.rsplit_once(':') {
        Some((n, p)) if !p.ends_with(']') => (n, p.parse().ok()?),
        _ => (host, 80),
    };
    let local = name == "localhost" || name.ends_with(".localhost") || name == "[::1]" || name.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback());
    local.then_some(port)
}
