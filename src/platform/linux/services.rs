//! systemd keeps the servers alive: one unit, and so one group of processes, for each.
//! `<prefix>-<id>.service` is one that TrayTya started, `<prefix>-<id>.scope` one that it took over.
use crate::{
    platform::{Group, Launch, Phase},
    proc::Snapshot,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    path::Path,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

fn run(c: &mut Command) -> Result<String> {
    let program = c.get_program().to_string_lossy().into_owned();
    let o = c.output().with_context(|| format!("could not run {program}, which comes with systemd"))?;
    if !o.status.success() {
        bail!("{}", String::from_utf8_lossy(&o.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}
fn systemctl(args: &[&str]) -> Result<String> {
    run(Command::new("systemctl").arg("--user").args(args))
}
fn service(prefix: &str, id: &str) -> String {
    format!("{prefix}-{id}.service")
}
fn scope(prefix: &str, id: &str) -> String {
    format!("{prefix}-{id}.scope")
}
/// The name a server's log is kept under.
pub fn log_name(prefix: &str, id: &str) -> String {
    service(prefix, id)
}

/// Says what is missing, instead of showing every server as stopped.
pub fn supported(cgroups: &Path) -> Result<()> {
    ensure!(
        cgroups.join("cgroup.controllers").is_file(),
        "TrayTya needs systemd with cgroup v2, and this computer does not use that."
    );
    Ok(())
}

fn read_block(block: &str) -> Option<(String, Group)> {
    let f: HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
    let v = |k: &str| f.get(k).copied().unwrap_or_default();
    let exit = v("ExecMainStatus");
    let failure = match (v("Result"), v("ExecMainCode")) {
        ("" | "success", _) => None,
        ("oom-kill", _) => Some("Stopped because the computer ran out of memory.".into()),
        (_, "2" | "3") => Some(format!("Stopped by itself with signal {exit}.")),
        _ => Some(format!("Stopped by itself with exit code {exit}.")),
    };
    let g = Group {
        phase: match v("ActiveState") {
            "active" | "activating" | "reloading" => Phase::On,
            "deactivating" => Phase::Ending,
            "failed" => Phase::Failed,
            _ => Phase::Off,
        },
        adopted: f.get("Id")?.ends_with(".scope"),
        name: v("ControlGroup").into(),
        since: v("ActiveEnterTimestamp").trim_start_matches('@').parse().unwrap_or(0),
        failure,
        headless: v("MainPID") == "0",
    };
    Some(((*f.get("Id")?).to_owned(), g))
}

fn show(units: &[String]) -> Result<HashMap<String, Group>> {
    if units.is_empty() {
        return Ok(HashMap::new());
    }
    const WHAT: &str = "Id,ActiveState,Result,ExecMainStatus,ExecMainCode,ControlGroup,ActiveEnterTimestamp,MainPID";
    let mut args = vec!["show", "--timestamp=unix", "-p", WHAT];
    args.extend(units.iter().map(String::as_str));
    let out = systemctl(&args).map_err(|e| {
        // What versions before 251 and before 247 say to the way we ask for times.
        let old = ["Invalid value: unix", "--timestamp"].iter().any(|t| e.to_string().contains(t));
        e.context(if old {
            "TrayTya needs systemd 251 or newer"
        } else {
            "systemd did not say which servers are running"
        })
    })?;
    Ok(out.split("\n\n").filter_map(read_block).collect())
}

/// Several at once, because the window asks every two seconds.
pub fn states(prefix: &str, ids: &[&str]) -> Result<HashMap<String, Group>> {
    supported(Path::new("/sys/fs/cgroup"))?;
    let mut all = show(&ids.iter().flat_map(|id| [service(prefix, id), scope(prefix, id)]).collect::<Vec<_>>())?;
    let mut pick = |id: &str| {
        let s = all.remove(&scope(prefix, id)).filter(|g| matches!(g.phase, Phase::On | Phase::Ending));
        s.or_else(|| all.remove(&service(prefix, id))).unwrap_or_default()
    };
    Ok(ids.iter().map(|id| ((*id).to_owned(), pick(id))).collect())
}

/// Which server a process belongs to, by its group.
pub fn owner<'a>(prefix: &str, group: &'a str) -> Option<&'a str> {
    group.split('/').find_map(|part| {
        let id = part.strip_prefix(prefix)?.strip_prefix('-')?;
        id.strip_suffix(".service").or_else(|| id.strip_suffix(".scope"))
    })
}

pub fn launch(l: &Launch) -> Result<()> {
    // A crashed unit keeps its name until it is told to forget.
    let _ = systemctl(&["reset-failed", &service(l.prefix, l.id)]);
    let mut c = Command::new("systemd-run");
    c.args(["--user", "--quiet", "--service-type=exec"])
        .arg(format!("--unit={}", service(l.prefix, l.id)))
        .arg(format!("--description={}", l.title))
        // Commands that go on in the background count as running, too.
        .args([
            "-p",
            "ExitType=cgroup",
            "-p",
            "KillMode=control-group",
            "-p",
            "LogRateLimitIntervalSec=0",
            "-p",
            "SuccessExitStatus=130 143",
        ])
        .args(["-p", &format!("TimeoutStopSec={}", l.stop_secs)])
        .args(["-p", &format!("SyslogIdentifier={}", log_name(l.prefix, l.id))]);
    if let Some(h) = l.home {
        c.arg(format!("--setenv=TRAYTYA_HOME={}", h.display()));
    }
    run(c.arg("--").args(&l.command)).map(drop)
}

/// Ends everything in the server's group and returns when it is gone. False when nothing was running.
pub fn stop(prefix: &str, id: &str) -> Result<bool> {
    let mut any = false;
    for (unit, g) in show(&[service(prefix, id), scope(prefix, id)])? {
        if matches!(g.phase, Phase::On | Phase::Ending) {
            systemctl(&["stop", &unit])?;
            any = true;
        }
        if any || g.phase == Phase::Failed {
            let _ = systemctl(&["reset-failed", &unit]);
        }
    }
    Ok(any)
}

fn call(method: &[&str], args: &[&str], pids: &[u32], rest: &[&str]) -> Result<()> {
    let mut c = Command::new("busctl");
    // After `--` a name may begin with a dash.
    c.args(["--user", "--quiet", "--", "call"])
        .args(["org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager"])
        .args(method)
        .args(args)
        .arg(pids.len().to_string())
        .args(pids.iter().map(u32::to_string))
        .args(rest);
    run(&mut c).map(drop)
}

/// Moves the processes that `who` names into a scope, and looks again until none is left outside:
/// children can be born while the others are being moved.
fn gather(scope: &str, title: &str, stop_secs: u32, who: &dyn Fn(&Snapshot) -> Result<Vec<u32>>) -> Result<()> {
    let t = Instant::now();
    loop {
        let snap = Snapshot::take();
        let group = show(&[scope.to_owned()])?.remove(scope).unwrap_or_default().name;
        let inside = snap.in_group(&group);
        let left: Vec<u32> = who(&snap)?.into_iter().filter(|p| snap.procs.contains_key(p) && !inside.contains(p)).collect();
        if left.is_empty() {
            return Ok(());
        }
        let done = if group.is_empty() {
            let time = (u64::from(stop_secs) * 1_000_000).to_string();
            let rest = ["TimeoutStopUSec", "t", &time, "Description", "s", title, "0"];
            call(&["StartTransientUnit", "ssa(sv)a(sa(sv))"], &[scope, "fail", "3", "PIDs", "au"], &left, &rest)
        } else {
            call(&["AttachProcessesToUnit", "ssau"], &[scope, ""], &left, &[])
        };
        if t.elapsed() > Duration::from_secs(3) {
            return done.and_then(|()| bail!("some of its processes could not be moved"));
        }
        sleep(Duration::from_millis(50));
    }
}

/// Moves running processes into a group of their own. They do not notice.
pub fn take_in(prefix: &str, id: &str, title: &str, stop_secs: u32, who: &dyn Fn(&Snapshot) -> Result<Vec<u32>>) -> Result<()> {
    let g = states(prefix, &[id])?.remove(id).unwrap_or_default();
    ensure!(matches!(g.phase, Phase::Off | Phase::Failed), "another server is already running under the name {id}");
    gather(&scope(prefix, id), title, stop_secs, who)
}

/// Takes the running processes out of the server's group, so that nobody finds them under its name again.
pub fn let_go(prefix: &str, id: &str) -> Result<()> {
    let Some(g) = show(&[scope(prefix, id)])?.remove(&scope(prefix, id)).filter(|g| !g.name.is_empty()) else {
        return Ok(());
    };
    let Some(first) = Snapshot::take().in_group(&g.name).first().copied() else {
        return Ok(());
    };
    // The dot keeps this apart from the name of any server.
    let away = format!("{prefix}.free-{first}.scope");
    gather(&away, "Was managed by TrayTya", 30, &|s| Ok(s.in_group(&g.name)))
}

/// The settings every new service gets, which is what a server would see when TrayTya starts it.
pub fn usual_settings() -> HashMap<String, String> {
    systemctl(&["show-environment"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// Is a process of this group in that one, or in one below it?
pub fn within(group: &str, of: &str) -> bool {
    !of.is_empty() && group.strip_prefix(of).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Is it a process in Docker, Podman or the like?
pub fn in_container(cgroup: &str) -> bool {
    cgroup.split('/').any(|part| {
        ["docker-", "libpod-", "crio-", "cri-containerd-", "kubepods", "lxc.", "machine-"]
            .iter()
            .any(|s| part.starts_with(s))
            || matches!(part, "docker" | "machine.slice")
    })
}

/// `app-org.kde.konsole-123.scope` and its many cousins: the application's id.
/// The form is `app-[launcher-]id-random.scope` or `app-[launcher-]id[@random].service`, with the id's own dashes escaped.
pub fn app_of(cgroup: &str) -> Option<String> {
    let mut parts = cgroup.rsplit('/');
    let last = parts.next()?;
    // Some terminals give every tab a group of its own, inside their own.
    let unit = if last.starts_with("app-") {
        last
    } else {
        parts.find(|p| p.starts_with("app-") && !p.ends_with(".slice"))?
    };
    let s = unit.strip_prefix("app-")?;
    let s = match s.strip_suffix(".scope") {
        Some(s) => s.rsplit_once('-').map_or(s, |(id, _)| id),
        None => s.trim_end_matches(".service").split('@').next()?,
    };
    Some(s.rsplit('-').next()?.replace("\\x2d", "-"))
}

/// What keeps it running, if that is a service of its own.
pub fn kept_by(group: &str) -> Option<String> {
    let last = group.rsplit('/').next()?;
    let service = last.ends_with(".service") && !last.starts_with("app-") && !last.starts_with("user@");
    service.then(|| format!("The systemd service {last}"))
}

/// Asks systemd and not Docker, because asking Docker could turn it on.
pub fn docker_is_on() -> bool {
    // The second one is Docker without root.
    ["--system", "--user"].iter().any(|whose| {
        let mut c = Command::new("systemctl");
        c.args([whose, "is-active", "--quiet", "docker.service"]).stderr(Stdio::null());
        c.status().is_ok_and(|s| s.success())
    })
}
