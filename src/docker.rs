//! Containers that already exist. Docker runs them; TrayTya only presses its buttons.
use crate::{platform, proc::is_database_port};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{path::PathBuf, process::Command};

#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub running: bool,
    /// It keeps ending and Docker keeps starting it again.
    pub failing: bool,
    pub exit: i64,
    pub started: String,
    /// The first published port, and the address it is published on.
    pub port: Option<u16>,
    pub ports: Vec<u16>,
    pub host: String,
    pub inside: Option<u16>,
    /// Something outside it may get an answer from it.
    pub reachable: bool,
    pub login: bool,
    pub folder: Option<PathBuf>,
}

pub fn docker(args: &[&str]) -> Result<String> {
    let o = Command::new("docker").args(args).output().context("Docker is not installed, or can't be run")?;
    if !o.status.success() {
        bail!("Docker said: {}", String::from_utf8_lossy(&o.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

pub fn parse(inspect: &str) -> Vec<Container> {
    let Ok(Value::Array(all)) = serde_json::from_str(inspect) else { return vec![] };
    let mut v: Vec<Container> = all
        .iter()
        .filter_map(|c| {
            // What was asked for, and what Docker picked itself when no number was given.
            let mut ports: Vec<(u16, String, Option<u16>)> = [&c["HostConfig"]["PortBindings"], &c["NetworkSettings"]["Ports"]]
                .into_iter()
                .filter_map(Value::as_object)
                .flatten()
                .filter(|(inside, _)| !inside.ends_with("/udp"))
                .flat_map(|(inside, b)| b.as_array().into_iter().flatten().map(move |b| (inside, b)))
                .filter_map(|(inside, b)| {
                    let ip = b["HostIp"].as_str().unwrap_or_default();
                    let host = if matches!(ip, "" | "0.0.0.0" | "::" | "127.0.0.1" | "::1") { "localhost" } else { ip };
                    Some((b["HostPort"].as_str()?.parse().ok()?, host.to_owned(), inside.split('/').next()?.parse().ok()))
                })
                .collect();
            ports.sort_by_key(|p| (p.2.is_some_and(is_database_port), p.0, p.1 != "localhost"));
            let mut numbers: Vec<u16> = ports.iter().map(|p| p.0).collect();
            numbers.dedup();
            let first = ports.into_iter().next();
            // On the computer's own network Docker does not know its ports, so it may well have one.
            let udp = |p: &Value| {
                p.as_object()
                    .is_some_and(|p| p.iter().any(|(k, b)| k.ends_with("/udp") && b.as_array().is_some_and(|b| !b.is_empty())))
            };
            let reachable = !numbers.is_empty() || c["HostConfig"]["NetworkMode"] == "host" || udp(&c["HostConfig"]["PortBindings"]) || udp(&c["NetworkSettings"]["Ports"]);
            Some(Container {
                name: c["Name"].as_str()?.trim_start_matches('/').into(),
                image: c["Config"]["Image"].as_str().unwrap_or_default().into(),
                running: c["State"]["Running"].as_bool().unwrap_or(false),
                failing: c["State"]["Restarting"].as_bool().unwrap_or(false),
                exit: c["State"]["ExitCode"].as_i64().unwrap_or(0),
                started: c["State"]["StartedAt"].as_str().unwrap_or_default().into(),
                port: first.as_ref().map(|p| p.0),
                ports: numbers,
                host: first.as_ref().map(|p| p.1.clone()).unwrap_or_default(),
                inside: first.and_then(|p| p.2),
                reachable,
                login: matches!(c["HostConfig"]["RestartPolicy"]["Name"].as_str(), Some("always" | "unless-stopped")),
                folder: c["Config"]["Labels"]["com.docker.compose.project.working_dir"].as_str().map(Into::into),
            })
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

impl Container {
    /// A database port is not something to open in a browser.
    pub fn url(&self) -> Option<String> {
        self.port
            .filter(|_| !self.inside.is_some_and(is_database_port))
            .map(|p| format!("http://{}:{p}", self.host))
    }
}

/// Empty when Docker is not running; asking must not be what turns it on.
pub fn list() -> Vec<Container> {
    if !platform::docker_is_on() {
        return vec![];
    }
    let ids = docker(&["ps", "-aq"]).unwrap_or_default();
    let mut args = vec!["inspect"];
    args.extend(ids.split_whitespace());
    if args.len() == 1 {
        return vec![];
    }
    // It fails when one of them was removed a moment ago, and still tells about the others.
    let all = Command::new("docker").args(&args).output();
    all.map_or(vec![], |o| parse(&String::from_utf8_lossy(&o.stdout)))
}

pub fn set_login(name: &str, on: bool) -> Result<()> {
    docker(&["update", "--restart", if on { "unless-stopped" } else { "no" }, name]).map(drop)
}

/// `2026-12-26T10:00:00.123Z` to seconds since 1970.
pub fn seconds(t: &str) -> Option<u64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Days from 1970, with the year starting in March so the leap day comes last.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 1 - 719_468;
    u64::try_from(days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?).ok()
}
