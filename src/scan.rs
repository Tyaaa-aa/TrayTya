//! What else is running on this computer, and what each thing is.
use crate::{
    check::{self, Judgement, Verdict, judge},
    command::{keep_settings, quote, suggest},
    docker::{self, Container},
    kinds::{AppInfo, kind_of, off_limits, root_of},
    manager::{App, State, Status, View},
    platform,
    proc::{Listen, Proc, Snapshot, main_port},
    registry::{Kind, Server, same_folder, write_private},
    web,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// In order of relevance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    DevServer,
    Container,
    Service,
    Application,
    /// Nothing can reach it: a one-time helper, or a part of something else.
    QuietContainer,
    Claude,
    System,
}
impl What {
    pub fn text(self) -> &'static str {
        match self {
            Self::DevServer => "Dev server",
            Self::Container | Self::QuietContainer => "Container",
            Self::Service => "Background program",
            Self::Application => "Application",
            Self::Claude => "Claude",
            Self::System => "System",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub key: String,
    pub what: What,
    pub label: &'static str,
    pub name: String,
    pub detail: String,
    /// An icon name from the icon theme, or a file.
    pub icon: Option<String>,
    pub running: bool,
    pub port: Option<u16>,
    pub ports: Vec<u16>,
    pub url: Option<String>,
    #[serde(serialize_with = "as_text")]
    pub folder: PathBuf,
    pub command: String,
    #[serde(skip)]
    pub exact: String,
    #[serde(skip)]
    pub also: Option<String>,
    #[serde(skip)]
    pub root: u32,
    #[serde(skip)]
    pub born: u64,
    /// The registered server this really is, when that was started elsewhere.
    #[serde(skip)]
    pub row: Option<String>,
    pub pids: Vec<u32>,
    pub since: Option<u64>,
    pub can_adopt: bool,
    pub why_not: String,
    pub check: Option<Judgement>,
}
/// A folder's name need not be proper text, and one odd folder must not spoil the whole answer.
fn as_text<S: Serializer>(p: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&p.to_string_lossy())
}
impl Found {
    fn new(key: String, what: What, name: String) -> Self {
        Self {
            key,
            what,
            label: what.text(),
            name,
            detail: String::new(),
            icon: None,
            running: true,
            port: None,
            ports: vec![],
            url: None,
            folder: PathBuf::new(),
            command: String::new(),
            exact: String::new(),
            also: None,
            root: 0,
            born: 0,
            row: None,
            pids: vec![],
            since: None,
            can_adopt: false,
            why_not: String::new(),
            check: None,
        }
    }
}

fn folder_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Server".into())
}

/// Servers a project has set up for Claude's browser pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub folder: PathBuf,
    pub command: String,
    pub port: Option<u16>,
}
pub fn launch_files(places: &[PathBuf]) -> Vec<Listed> {
    fn walk(dir: &Path, deep: u8, out: &mut Vec<Listed>) {
        if let Some(v) = fs::read_to_string(dir.join(".claude/launch.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            let all: Vec<(&str, Listed)> = v["configurations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    let words: Vec<String> = c["runtimeExecutable"]
                        .as_str()
                        .into_iter()
                        .chain(c["runtimeArgs"].as_array().into_iter().flatten().filter_map(Value::as_str))
                        .map(Into::into)
                        .collect();
                    c["runtimeExecutable"].as_str()?;
                    let folder = c["cwd"].as_str().map_or(dir.to_owned(), |d| dir.join(d));
                    let port = c["port"].as_u64().and_then(|p| u16::try_from(p).ok());
                    Some((
                        c["name"].as_str().unwrap_or("server"),
                        Listed {
                            name: folder_name(dir),
                            folder,
                            command: quote(&words),
                            port,
                        },
                    ))
                })
                .collect();
            let several = all.len() > 1;
            out.extend(all.into_iter().map(|(n, l)| {
                if several {
                    Listed {
                        name: format!("{}: {n}", l.name),
                        ..l
                    }
                } else {
                    l
                }
            }));
        }
        if deep == 0 {
            return;
        }
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if e.file_type().is_ok_and(|t| t.is_dir()) && !n.starts_with('.') && !matches!(&*n, "node_modules" | "target" | "vendor" | "dist" | "build") {
                walk(&e.path(), deep - 1, out);
            }
        }
    }
    let mut v = vec![];
    for p in places {
        walk(p, 4, &mut v);
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// `settings.toml`: what to leave alone, and where projects are.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Never listed when they belong to someone else.
    pub skip_ports: Vec<u16>,
    /// Programs and projects under these folders are never listed.
    pub skip_folders: Vec<PathBuf>,
    pub projects: Vec<PathBuf>,
}

#[derive(Serialize)]
pub struct Overview {
    pub servers: Vec<Status>,
    pub found: Vec<Found>,
}

/// Where people keep their projects, when settings.toml does not say.
#[rustfmt::skip]
const USUAL_FOLDERS: [&str; 14] = ["Projects", "projects", "Developer", "dev", "Dev", "code", "Code", "src", "repos", "git", "workspace", "Work", "work", "Sites"];

fn container_row(c: &Container) -> Found {
    let what = if c.reachable { What::Container } else { What::QuietContainer };
    let mut f = Found::new(format!("container:{}", c.name), what, c.name.clone());
    f.detail = c.image.clone();
    f.command = c.name.clone();
    f.port = c.port;
    f.ports = c.ports.clone();
    f.url = c.url();
    f.folder = c.folder.clone().unwrap_or_default();
    f.since = docker::seconds(&c.started);
    f.can_adopt = true;
    f
}

/// A port whose process can't be seen, because it is not mine.
fn system_row(l: &Listen) -> Found {
    let name = match l.port {
        22 => "Remote login (SSH)",
        53 => "Name lookup (DNS)",
        631 => "Printing",
        5355 => "Local name lookup",
        _ => "System program",
    };
    let mut f = Found::new(format!("system:{}", l.port), What::System, name.into());
    f.detail = format!("runs as {}", l.user.as_deref().unwrap_or("another user"));
    f.port = Some(l.port);
    f.ports = vec![l.port];
    f.why_not = if l.mine {
        "It runs as you, but the system does not show which program it is.".into()
    } else {
        "It belongs to the system, not to you.".into()
    };
    f
}

/// A program of mine, from the process that somebody started.
fn program_row(snap: &Snapshot, r: &Proc, listener: &Proc, what: What, app: Option<AppInfo>) -> Found {
    let pids = snap.tree(r.pid);
    let ports = snap.ports_of(&pids);
    let commands: Vec<String> = pids.iter().filter_map(|p| snap.procs.get(p)).map(|p| p.argv.join(" ")).collect();
    let port = main_port(&ports, None, &commands);
    let server = what == What::DevServer;
    let name = match &app {
        Some(a) => a.name.clone(),
        None if server => folder_name(&r.cwd),
        None => listener.name(),
    };
    let mut f = Found::new(format!("port:{}", port.unwrap_or(0)), what, name);
    let start = suggest(r);
    f.icon = app.map(|a| a.icon).filter(|i| !i.is_empty());
    f.detail = if server { r.cwd.display().to_string() } else { listener.name() };
    f.port = port;
    f.ports = ports;
    f.url = port.filter(|_| server).and_then(|p| snap.site(p, &pids));
    f.folder = r.cwd.clone();
    f.command = start.command;
    f.exact = start.exact;
    f.also = start.also;
    f.root = r.pid;
    f.born = r.born;
    f.since = Some(r.started);
    f.why_not = match (what, platform::kept_by(&listener.group)) {
        (What::Application, _) => "It is an application, so open and close it as usual.".into(),
        (_, Some(s)) => format!("{s} keeps it running."),
        _ => off_limits(snap, r.pid, &pids).unwrap_or_default(),
    };
    f.can_adopt = f.why_not.is_empty();
    f.pids = pids;
    f
}

/// Two servers can have the same port on different addresses; each needs a key of its own.
fn separate_keys(found: &mut [Found]) {
    let keys: Vec<String> = found.iter().map(|f| f.key.clone()).collect();
    for f in found {
        if keys.iter().filter(|k| **k == f.key).count() > 1 {
            f.key = format!("{}:{}", f.key, f.root);
        }
    }
}

/// The server's own processes, but only if it is still the one that was found and may be moved.
pub fn still_there(snap: &Snapshot, root: u32, born: u64) -> Result<Vec<u32>> {
    if snap.procs.get(&root).is_none_or(|p| p.born != born) {
        bail!("it stopped meanwhile");
    }
    let pids = snap.tree(root);
    match off_limits(snap, root, &pids) {
        Some(why) => bail!("{why}"),
        None => Ok(pids),
    }
}

impl App {
    pub fn settings(&self) -> Result<Settings> {
        let file = self.reg.paths.config.join("settings.toml");
        // Going on without it could touch what it says to leave alone.
        let mut s: Settings = match fs::read_to_string(&file) {
            Ok(t) => toml::from_str(&t).with_context(|| format!("{} has a mistake in it", file.display()))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e).with_context(|| format!("{} can't be read", file.display())),
        };
        let home = platform::home();
        if s.projects.is_empty() {
            s.projects = USUAL_FOLDERS.iter().map(|d| home.join(d)).filter(|d| d.is_dir()).collect();
        }
        for p in s.projects.iter_mut().chain(&mut s.skip_folders) {
            if let Ok(rest) = p.strip_prefix("~") {
                *p = home.join(rest);
            }
        }
        Ok(s)
    }

    /// Registered servers with their state, and everything else that listens.
    pub fn overview(&self, check: bool) -> Result<Overview> {
        let servers = self.reg.all();
        let view = self.look(&servers)?;
        let mut o = self.everything(&servers, &view)?;
        o.found.retain(|f| f.row.is_none());
        if check {
            check_all(&mut o.found, &servers, &view.snap);
        }
        Ok(o)
    }

    /// Also what is registered but was started somewhere else: `row` says which server that is.
    fn everything(&self, servers: &[Server], view: &View) -> Result<Overview> {
        let mut status: Vec<Status> = servers.iter().map(|s| self.status_in(s, view)).collect();
        let registered = |c: &Container| servers.iter().any(|s| s.kind == Kind::Container && s.command == c.name);
        let mut found: Vec<Found> = view.containers.iter().filter(|c| c.running && !registered(c)).map(container_row).collect();
        let ours: Vec<u32> = status.iter().flat_map(|s| s.pids.iter().copied()).collect();
        found.extend(self.listeners(view, &ours)?);
        for f in found.iter_mut().filter(|f| f.can_adopt && f.root != 0) {
            let same = |s: &&mut Status| s.state == State::Elsewhere && s.take_over.is_none() && s.port == f.port && same_folder(&s.folder, &f.folder);
            if let Some(s) = status.iter_mut().find(same) {
                s.take_over = Some(f.key.clone());
                f.row = Some(s.id.clone());
            }
        }
        found.sort_by_key(|f| (f.what, f.name.to_lowercase(), f.port));
        Ok(Overview { servers: status, found })
    }

    /// Everything that listens, except `ours` and containers.
    fn listeners(&self, view: &View, ours: &[u32]) -> Result<Vec<Found>> {
        let settings = self.settings()?;
        let snap = &view.snap;
        // By the process that somebody started.
        let mut groups: BTreeMap<u32, u32> = BTreeMap::new();
        let mut system: BTreeMap<u16, Found> = BTreeMap::new();
        for l in &snap.listening {
            if view.containers.iter().any(|c| c.running && c.ports.contains(&l.port)) {
                continue;
            }
            match l.pids.first().copied().filter(|p| snap.procs.get(p).is_some_and(|p| p.mine)) {
                Some(p) if ours.contains(&p) => {}
                Some(p) => _ = groups.entry(root_of(snap, p)).or_insert(p),
                None if settings.skip_ports.contains(&l.port) => {}
                None => _ = system.entry(l.port).or_insert_with(|| system_row(l)),
            }
        }
        let apps = platform::applications();
        let mut claude: Option<Found> = None;
        let mut found: Vec<Found> = vec![];
        for (root, listener) in groups {
            let (Some(r), Some(p)) = (snap.procs.get(&root), snap.procs.get(&listener)) else {
                continue;
            };
            if settings.skip_folders.iter().any(|d| p.exe.starts_with(d) || p.cwd.starts_with(d)) {
                continue;
            }
            let parent = snap.procs.get(&p.ppid).map(Proc::name).unwrap_or_default();
            let (what, app) = kind_of(p, &parent, &apps);
            let f = program_row(snap, r, p, what, app);
            if what != What::Claude {
                found.push(f);
                continue;
            }
            let c = claude.get_or_insert_with(|| Found {
                icon: Some("com.anthropic.Claude".into()),
                why_not: "It is part of Claude.".into(),
                ..Found::new("claude".into(), What::Claude, "Claude sessions and helpers".into())
            });
            c.ports.extend(f.ports);
            c.pids.extend(f.pids);
            c.detail = format!("{} programs", c.pids.len());
        }
        separate_keys(&mut found);
        found.extend(system.into_values());
        found.extend(claude);
        Ok(found)
    }

    pub fn scan(&self, check: bool) -> Result<Vec<Found>> {
        Ok(self.overview(check)?.found)
    }

    /// Set up in a project but neither registered nor running.
    pub fn projects(&self) -> Result<Vec<Found>> {
        let settings = self.settings()?;
        let servers = self.reg.all();
        let busy: Vec<u16> = Snapshot::take().listening.iter().map(|l| l.port).collect();
        let skip = |l: &Listed| settings.skip_folders.iter().any(|d| l.folder.starts_with(d)) || l.port.is_some_and(|p| settings.skip_ports.contains(&p) || busy.contains(&p));
        let mut seen: Vec<(PathBuf, Option<u16>, String)> = vec![];
        let mut found = vec![];
        for l in launch_files(&settings.projects) {
            // With a port, that is what tells two servers of one folder apart.
            let k = (l.folder.clone(), l.port, if l.port.is_some() { String::new() } else { l.command.clone() });
            let registered = servers
                .iter()
                .any(|s| same_folder(&s.folder, &l.folder) && if l.port.is_some() { s.port == l.port } else { s.command == l.command });
            if skip(&l) || registered || seen.contains(&k) {
                continue;
            }
            seen.push(k);
            found.push(project_row(l));
        }
        Ok(found)
    }

    fn original_file(&self, id: &str) -> PathBuf {
        self.reg.paths.state.join(format!("{id}.original"))
    }

    /// Registers something a scan found. If it is running, it keeps running and does not notice.
    pub fn adopt(&self, key: &str, by: &str) -> Result<Server> {
        let gone = || format!("Nothing found under {key:?}. Scan again, it may have stopped.");
        let servers = self.reg.all();
        let found = if key.starts_with("project:") {
            self.projects()?
        } else {
            self.everything(&servers, &self.look(&servers)?)?.found
        };
        let f = found.into_iter().find(|f| f.key == key).with_context(gone)?;
        if !f.can_adopt {
            bail!("{} can't be taken over. {}", f.name, f.why_not);
        }
        let mut new = Server {
            name: f.name.clone(),
            folder: f.folder.clone(),
            command: f.command.clone(),
            port: f.port,
            added_by: by.into(),
            ..Default::default()
        };
        if matches!(f.what, What::Container | What::QuietContainer) {
            return self.reg.register(Server { kind: Kind::Container, ..new });
        }
        if !f.running {
            return self.reg.add(new);
        }
        let s = match &f.row {
            Some(id) => self.reg.get(id)?,
            // Never an update of one that looks the same: that one may be running too.
            None => {
                new.env = keep_settings(&platform::settings_of(f.root), &platform::usual_settings());
                self.reg.add(new)?
            }
        };
        if let Err(e) = self.move_in(&s, &f) {
            if f.row.is_none() {
                let _ = self.reg.remove(&s.id);
            }
            return Err(e.context(format!("{} was not taken over", s.name)));
        }
        Ok(s)
    }

    fn move_in(&self, s: &Server, f: &Found) -> Result<()> {
        let _hold = self.hold(s)?;
        write_private(&self.original_file(&s.id), f.exact.as_bytes())?;
        let moved = platform::take_in(&self.prefix, &s.id, &s.name, self.stop_secs(), &|snap| still_there(snap, f.root, f.born));
        if moved.is_err() {
            let _ = platform::let_go(&self.prefix, &s.id);
        }
        moved?;
        self.set_started_by(&s.id, "outside TrayTya")
    }

    /// Can this registered server be restarted without harm?
    pub fn check(&self, id: &str) -> Result<Judgement> {
        let s = self.reg.get(id)?;
        if s.kind == Kind::Container {
            bail!("{} is a container, and only servers that run on their own can be checked.", s.name);
        }
        let servers = self.reg.all();
        let v = self.look(std::slice::from_ref(&s))?;
        let st = self.status_in(&s, &v);
        let Some(pid) = st.pids.first().copied() else { bail!("{} is not running.", s.name) };
        let on_top = |p: &u32| v.snap.procs.get(p).is_some_and(|p| !st.pids.contains(&p.ppid));
        let root = st.pids.iter().copied().find(on_top).unwrap_or(pid);
        let mut facts = check::gather(&v.snap, root, &st.pids, st.site.as_deref());
        facts.same_port = servers.iter().find(|o| o.id != s.id && o.port.is_some() && o.port == s.port).map(|o| o.name.clone());
        Ok(judge(&facts))
    }

    /// Restarts a server. One that was taken over becomes fully TrayTya's, but only when that is safe or `anyway` is set.
    pub fn take_over(&self, id: &str, by: &str, anyway: bool, limit: Duration) -> Result<Status> {
        let s = self.reg.get(id)?;
        let _hold = self.hold(&s)?;
        let st = self.status(&s.id)?;
        if !st.adopted {
            self.stop_held(&s)?;
            self.start_held(&s, by)?;
            return self.settle(&s.id, limit);
        }
        let j = self.check(&s.id)?;
        if j.verdict != Verdict::Safe && !anyway {
            bail!("{} was not restarted. {}: {}", s.name, j.text, j.reasons.join(" "));
        }
        let before = answer(&st);
        self.stop_held(&s)?;
        let Err(why) = self.try_start(&s, by, before, limit) else {
            return self.status(&s.id);
        };
        self.stop_held(&s).or_else(|_| Ok::<(), anyhow::Error>(()))?;
        let original = platform::read_own(&self.original_file(&s.id)).unwrap_or_else(|_| s.command.clone());
        let old = Server { command: original, ..s.clone() };
        self.reg.save(&old)?;
        match self.try_start(&old, by, before, limit) {
            Ok(()) => bail!("{} did not work with `{}`. {why} The original command is running again.", s.name, s.command),
            Err(again) => bail!(
                "{} did not work with `{}`. {why} The original command does not work either: {again} See its log.",
                s.name,
                s.command
            ),
        }
    }

    /// Starts it and says what is wrong if it does not answer the way it did `before`.
    fn try_start(&self, s: &Server, by: &str, before: Option<u16>, limit: Duration) -> Result<(), String> {
        self.start_held(s, by).map_err(|e| format!("{e:#}"))?;
        let st = self.settle(&s.id, limit).map_err(|e| format!("{e:#}"))?;
        match st.state {
            State::Running if before.is_some() && answer(&st) != before => Err("It does not answer the way it did before.".into()),
            State::Running => Ok(()),
            State::Crashed => Err(st.note),
            State::Starting => Err(format!("It did not open its port within {} seconds.", limit.as_secs())),
            _ => Err("It stopped by itself.".into()),
        }
    }
}

/// 2 when it answers normally, 5 when it answers with an error, and so on.
fn answer(st: &Status) -> Option<u16> {
    st.site.as_deref().and_then(web::ask).map(|a| a.status / 100)
}

fn project_row(l: Listed) -> Found {
    let mut f = Found::new(format!("project:{}#{}", l.folder.display(), l.name), What::DevServer, l.name);
    f.running = false;
    f.detail = l.folder.display().to_string();
    f.port = l.port;
    f.ports = l.port.into_iter().collect();
    f.url = l.port.map(|p| format!("http://localhost:{p}"));
    f.folder = l.folder;
    f.command = l.command;
    f.can_adopt = true;
    f
}

/// Only dev servers are sent a request; the rest is judged by looking.
fn check_all(found: &mut [Found], servers: &[Server], snap: &Snapshot) {
    thread::scope(|sc| {
        for f in found.iter_mut().filter(|f| f.can_adopt && f.root != 0) {
            sc.spawn(move || {
                let mut facts = check::gather(snap, f.root, &f.pids, f.url.as_deref());
                facts.same_port = servers.iter().find(|s| s.port.is_some() && s.port == f.port).map(|s| s.name.clone());
                facts.also = f.also.clone().filter(|_| f.command != f.exact);
                f.check = Some(judge(&facts));
            });
        }
    });
}
