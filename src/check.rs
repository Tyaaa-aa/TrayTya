//! Is it safe to restart this server? Facts first, then one plain verdict.
use crate::{
    platform::{read_process, temp_file_of, temp_in, written_by},
    proc::{Proc, Snapshot},
    web,
};
use serde::Serialize;
use std::{env, path::Path, thread::sleep, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Safe,
    Busy,
    LosesData,
    Check,
}
impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Busy => "Busy, wait",
            Self::LosesData => "Will lose data",
            Self::Check => "Needs you to check",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Not a web server as far as anyone can tell, so it was not sent a request.
    pub not_asked: bool,
    /// What it answered to a request for its first page.
    pub status: Option<u16>,
    pub millis: u64,
    pub connections: usize,
    pub cpu_percent: u64,
    pub written: u64,
    pub temp_database: Option<String>,
    pub temp_files: Option<String>,
    pub folder_ok: bool,
    pub program_ok: bool,
    pub program_updated: bool,
    /// Another registered server with this port.
    pub same_port: Option<String>,
    /// Something that would start it again behind our back.
    pub keeper: Option<String>,
    pub also: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Judgement {
    pub verdict: Verdict,
    pub text: &'static str,
    pub reasons: Vec<String>,
    pub notes: Vec<String>,
}

pub fn judge(f: &Facts) -> Judgement {
    let mut why: Vec<(Verdict, String)> = vec![];
    match f.status {
        None if f.not_asked => why.push((
            Verdict::Check,
            "It may not be a web server, so I did not ask it anything and can't tell whether it works.".into(),
        )),
        None => why.push((Verdict::Check, "It does not answer like a website, so I can't tell whether it works.".into())),
        Some(s) if s >= 500 => why.push((Verdict::Check, format!("It answers with error {s}."))),
        _ => {}
    }
    if !f.folder_ok {
        why.push((Verdict::Check, "The folder it was started in is gone.".into()));
    }
    if !f.program_ok {
        why.push((Verdict::Check, "The program it was started with can't be found.".into()));
    }
    if let Some(o) = &f.same_port {
        why.push((Verdict::Check, format!("{o} is registered with the same port, so only one of them can run.")));
    }
    if let Some(k) = &f.keeper {
        why.push((Verdict::Check, format!("{k} would start it again after a stop.")));
    }
    if let Some(d) = &f.temp_database {
        why.push((Verdict::LosesData, format!("Its database is a temporary one in {d}. A restart starts it empty.")));
    } else if let Some(d) = &f.temp_files {
        why.push((Verdict::LosesData, format!("It keeps open files in {d}, which may not survive a restart.")));
    }
    if f.connections > 0 {
        let s = if f.connections == 1 { "" } else { "s" };
        why.push((Verdict::Busy, format!("{} open connection{s}. That can be a browser tab.", f.connections)));
    }
    if f.cpu_percent >= 40 {
        why.push((Verdict::Busy, format!("It is working hard: {} % of a processor core.", f.cpu_percent)));
    }
    if f.written >= 64 * 1024 {
        why.push((Verdict::Busy, "It is writing files right now.".into()));
    }
    why.sort_by_key(|w| std::cmp::Reverse(w.0));
    let verdict = why.first().map_or(Verdict::Safe, |w| w.0);
    let mut notes = vec![];
    if let Some(s) = f.status {
        notes.push(format!("It answers in {} ms (status {s}).", f.millis));
    }
    if let Some(a) = &f.also {
        notes.push(format!("Starting it also runs: {a}"));
    }
    if f.program_updated {
        notes.push("Its program was updated since it started. A restart uses the new version.".into());
    }
    Judgement {
        verdict,
        text: verdict.text(),
        reasons: why.into_iter().map(|w| w.1).collect(),
        notes,
    }
}

const DATABASES: [&str; 7] = ["mariadbd", "mysqld", "postgres", "redis-server", "valkey-server", "mongod", "memcached"];

fn cpu(pids: &[u32]) -> u64 {
    pids.iter().filter_map(|p| read_process(*p)).map(|p| p.cpu).sum()
}
fn findable(program: &str, folder: &Path) -> bool {
    if program.contains('/') {
        return folder.join(program).exists();
    }
    env::var_os("PATH").is_some_and(|p| env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Watches it for a moment. `site` is only given for what may be sent a request.
pub fn gather(snap: &Snapshot, root: u32, pids: &[u32], site: Option<&str>) -> Facts {
    let (cpu0, wrote0) = (cpu(pids), written_by(pids));
    sleep(Duration::from_millis(500));
    let mut f = Facts {
        cpu_percent: cpu(pids).saturating_sub(cpu0) * 2,
        written: written_by(pids).saturating_sub(wrote0),
        ..Default::default()
    };
    f.not_asked = site.is_none();
    let ports = snap.ports_of(pids);
    f.connections = snap.connected.iter().filter(|(p, who)| ports.contains(p) && who.iter().any(|w| pids.contains(w))).count();
    if let Some(a) = site.and_then(web::ask) {
        f.status = Some(a.status);
        f.millis = a.millis;
    }
    let procs: Vec<&Proc> = pids.iter().filter_map(|p| snap.procs.get(p)).collect();
    f.temp_database = procs.iter().filter(|p| DATABASES.contains(&p.name().as_str())).find_map(|p| temp_in(&p.argv));
    f.temp_files = procs.iter().find_map(|p| temp_file_of(p.pid));
    if let Some(r) = snap.procs.get(&root) {
        f.folder_ok = r.cwd.is_dir();
        let word = r.argv.first().map(|a| a.split(' ').next().unwrap_or(a).to_owned()).unwrap_or_default();
        f.program_ok = findable(&word, &r.cwd) || (!r.exe_gone && r.exe.exists());
        f.program_updated = r.exe_gone;
        let mut up = snap.procs.get(&r.ppid);
        while let Some(p) = up {
            if p.argv.first().is_some_and(|a| a.starts_with("PM2")) {
                f.keeper = Some("pm2".into());
            }
            up = snap.procs.get(&p.ppid).filter(|q| q.pid != p.pid);
        }
    }
    f
}
