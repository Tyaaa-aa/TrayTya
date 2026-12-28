//! Everything TrayTya can do to a server.
use crate::{
    docker::{self, Container},
    icons,
    logs::{self, Line},
    platform::{self, Group, Phase},
    proc::{Listen, Proc, Snapshot, main_port},
    registry::{Kind, Paths, Registry, Server, lock_file, same_folder, write_private},
    scan::{Found, Overview},
    web,
};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::{
    collections::HashMap,
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    thread::{self, sleep},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
    Elsewhere,
}

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub what: &'static str,
    pub folder: PathBuf,
    pub command: String,
    pub port: Option<u16>,
    pub url: Option<String>,
    pub state: State,
    pub note: String,
    /// Seconds since 1970.
    pub since: Option<u64>,
    /// Taken over while running: its output still goes to where it was started.
    pub adopted: bool,
    /// Started elsewhere, but it is this one: the key to take it over with.
    pub take_over: Option<String>,
    pub login: bool,
    pub icon: Option<PathBuf>,
    pub log_file: Option<String>,
    pub started_by: Option<String>,
    pub added_by: String,
    /// Names only.
    pub settings: Vec<String>,
    pub pids: Vec<u32>,
    /// Where it may be sent a request: an address that its own processes answer.
    #[serde(skip)]
    pub site: Option<String>,
}

/// One look at the computer, shared by everything that needs one.
pub struct View {
    pub snap: Snapshot,
    pub groups: HashMap<String, Group>,
    pub containers: Vec<Container>,
}

#[derive(Clone)]
pub struct App {
    pub reg: Registry,
    pub prefix: String,
    exe: PathBuf,
    stop_secs: u32,
    test_home: Option<PathBuf>,
}

impl App {
    pub fn new() -> Result<Self> {
        let home = env::var_os("TRAYTYA_HOME").map(PathBuf::from);
        let paths = Paths::from_env();
        paths.close()?;
        Ok(Self {
            reg: Registry::new(paths),
            prefix: env::var("TRAYTYA_PREFIX").unwrap_or_else(|_| "traytya".into()),
            // After an update the running program is marked "(deleted)"; the new one is at the same place.
            exe: PathBuf::from(env::current_exe()?.to_string_lossy().trim_end_matches(" (deleted)")),
            stop_secs: 30,
            test_home: home,
        })
    }
    pub fn for_tests(paths: Paths, prefix: &str, exe: &Path) -> Self {
        let home = paths.config.parent().map(Into::into);
        Self {
            reg: Registry::new(paths),
            prefix: prefix.into(),
            exe: exe.into(),
            stop_secs: 3,
            test_home: home,
        }
    }

    pub fn stop_secs(&self) -> u32 {
        self.stop_secs
    }
    /// This program, as another program can start it.
    /// The program for whatever runs later: this one, or a copy of it that stays where it is.
    fn lasting_exe(&self) -> Result<PathBuf> {
        if platform::is_passing(&self.exe, platform::appimage().as_deref()) {
            return platform::keep_program(&self.exe, &self.reg.paths.data.join("bin"));
        }
        Ok(self.exe.clone())
    }
    pub fn exe(&self) -> &Path {
        &self.exe
    }

    pub fn look(&self, servers: &[Server]) -> Result<View> {
        let ids: Vec<&str> = servers.iter().filter(|s| s.kind == Kind::Command).map(|s| s.id.as_str()).collect();
        let groups = platform::states(&self.prefix, &ids)?;
        Ok(View {
            snap: Snapshot::take(),
            groups,
            containers: docker::list(),
        })
    }

    pub fn status(&self, id: &str) -> Result<Status> {
        let s = self.reg.get(id)?;
        let v = self.look(std::slice::from_ref(&s))?;
        Ok(self.status_in(&s, &v))
    }
    pub fn all(&self) -> Result<Vec<Status>> {
        let servers = self.reg.all();
        let v = self.look(&servers)?;
        Ok(servers.iter().map(|s| self.status_in(s, &v)).collect())
    }

    pub fn status_in(&self, s: &Server, v: &View) -> Status {
        let mut st = Status {
            id: s.id.clone(),
            name: s.name.clone(),
            what: if s.kind == Kind::Container { "Container" } else { "Dev server" },
            folder: s.folder.clone(),
            command: s.command.clone(),
            port: s.port,
            url: s.address(),
            state: State::Stopped,
            note: String::new(),
            since: None,
            adopted: false,
            take_over: None,
            login: s.login,
            icon: self.icon(s),
            log_file: s.log_file.clone(),
            started_by: fs::read_to_string(self.by_file(&s.id)).ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
            added_by: s.added_by.clone(),
            settings: s.env.keys().cloned().collect(),
            pids: vec![],
            site: None,
        };
        if s.kind == Kind::Container {
            self.container_status(&mut st, v.containers.iter().find(|c| c.name == s.command));
            return st;
        }
        let none = Group::default();
        let g = v.groups.get(&s.id).unwrap_or(&none);
        if matches!(g.phase, Phase::On | Phase::Ending) {
            self.running_status(&mut st, s, g, &v.snap);
            return st;
        }
        st.started_by = None;
        if let Some(l) = blocker(s, &v.snap) {
            st.state = State::Elsewhere;
            st.note = match self.registered_owner(&v.snap, l) {
                Some(other) => format!("Port {} is used by {other}.", l.port),
                None => format!("Port {} is used by {}, started elsewhere.", l.port, v.snap.holder_name(l)),
            };
        } else if g.phase == Phase::Failed {
            st.state = State::Crashed;
            st.note = g.failure.clone().unwrap_or_default();
        }
        st
    }

    fn running_status(&self, st: &mut Status, s: &Server, g: &Group, snap: &Snapshot) {
        st.adopted = g.adopted;
        st.pids = snap.in_group(&g.name);
        st.since = Some(g.since).filter(|t| *t > 0);
        let procs: Vec<&Proc> = st.pids.iter().filter_map(|p| snap.procs.get(p)).collect();
        if st.adopted {
            // When it really started, not when it was taken over.
            st.since = procs.iter().map(|p| p.started).min().or(st.since);
            st.note = "Taken over while running. New output goes to where it was started until you restart it.".into();
        }
        let commands: Vec<String> = procs.iter().map(|p| p.argv.join(" ")).collect();
        let real = main_port(&snap.ports_of(&st.pids), s.port, &commands);
        st.state = match (g.phase, s.port, real) {
            (Phase::Ending, ..) => State::Stopping,
            (_, _, None) if g.headless && g.failure.is_some() => State::Crashed,
            (_, Some(_), None) => State::Starting,
            _ => State::Running,
        };
        if st.state == State::Crashed {
            st.note = format!("{} Something it started is still there.", g.failure.as_deref().unwrap_or_default());
        }
        let Some(real) = real else { return };
        if let Some(want) = s.port.filter(|w| *w != real) {
            st.note = format!("It is using port {real} instead of {want}.");
        }
        let own = snap.site(real, &st.pids);
        if s.url.is_none() {
            st.url = own.clone();
        }
        let named = s.url.clone().filter(|u| web::local_port(u) == Some(real));
        st.site = named.or(own);
    }

    /// The registered server that has this port, if it is one.
    fn registered_owner(&self, snap: &Snapshot, l: &Listen) -> Option<String> {
        let group = &snap.procs.get(l.pids.first()?)?.group;
        self.reg.get(platform::owner(&self.prefix, group)?).ok().map(|s| s.name)
    }

    fn container_status(&self, st: &mut Status, c: Option<&Container>) {
        let Some(c) = c else {
            st.note = format!("Docker is not running, does not answer you, or has no container called {}.", st.command);
            return;
        };
        st.port = c.port;
        st.url = c.url();
        st.login = c.login;
        if c.failing {
            st.state = State::Starting;
            st.note = "It keeps stopping by itself, and Docker keeps starting it again.".into();
        } else if c.running {
            st.state = State::Running;
            st.site = c.url();
            st.since = docker::seconds(&c.started);
        } else if !matches!(c.exit, 0 | 130 | 137 | 143) {
            st.state = State::Crashed;
            st.note = format!("Stopped by itself with exit code {}.", c.exit);
        }
    }

    fn by_file(&self, id: &str) -> PathBuf {
        self.reg.paths.state.join(format!("{id}.by"))
    }
    pub fn set_started_by(&self, id: &str, by: &str) -> Result<()> {
        write_private(&self.by_file(id), by.as_bytes())
    }
    fn icon(&self, s: &Server) -> Option<PathBuf> {
        s.icon.clone().filter(|p| p.is_file()).or_else(|| icons::kept(&self.icons(), &s.id))
    }
    fn icons(&self) -> PathBuf {
        self.reg.paths.cache.join("icons")
    }
    /// Asks the running server for its icon, or looks in its folder.
    pub fn refresh_icon(&self, id: &str) {
        let Ok(st) = self.status(id) else { return };
        self.fetch_icon(&st);
    }
    fn fetch_icon(&self, st: &Status) -> Option<PathBuf> {
        let site = st.site.as_deref().and_then(icons::from_site);
        // An icon the site gave earlier is better than a guess from the folder.
        if site.is_none() && icons::kept(&self.icons(), &st.id).is_some() {
            return None;
        }
        icons::keep(&self.icons(), &st.id, &site.or_else(|| icons::from_folder(&st.folder))?)
    }
    pub fn refresh_icons(&self, o: &mut Overview) {
        thread::scope(|sc| {
            for s in &mut o.servers {
                sc.spawn(move || s.icon = self.fetch_icon(s).or(s.icon.take()));
            }
            for f in o.found.iter_mut().filter(|f| f.icon.is_none() && f.can_adopt) {
                sc.spawn(move || {
                    let b = f.url.as_deref().and_then(icons::from_site).or_else(|| icons::from_folder(&f.folder));
                    f.icon = b.and_then(|b| self.keep_found(&f.key, &b));
                });
            }
        });
    }
    pub fn project_icons(&self, found: &mut [Found]) {
        for f in found {
            f.icon = icons::from_folder(&f.folder).and_then(|b| self.keep_found(&f.key, &b));
        }
    }
    fn keep_found(&self, key: &str, icon: &[u8]) -> Option<String> {
        // Not a readable name: long folders would be cut and then share an icon.
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        let p = icons::keep(&self.icons().join("found"), &format!("{:016x}", h.finish()), icon)?;
        Some(p.to_string_lossy().into_owned())
    }

    /// One change to a server at a time, also between programs. Given up when the result is dropped.
    pub fn hold(&self, s: &Server) -> Result<fs::File> {
        let f = lock_file(&self.reg.paths.state.join(format!("{}.lock", s.id)))?;
        let t = Instant::now();
        while f.try_lock().is_err() {
            if t.elapsed() > Duration::from_secs(3) {
                bail!("{} is being started, stopped or taken over right now. Try again when that is done.", s.name);
            }
            sleep(Duration::from_millis(50));
        }
        Ok(f)
    }

    /// Takes it off the list. One that was taken over while running simply keeps running.
    pub fn remove(&self, id: &str) -> Result<()> {
        let s = self.reg.get(id)?;
        let _hold = self.hold(&s)?;
        let st = self.status(&s.id)?;
        if st.what != "Container" && !st.adopted && matches!(st.state, State::Running | State::Starting | State::Stopping) {
            bail!("{} is running. Stop it first.", st.name);
        }
        if st.adopted {
            // Otherwise a later server with the same name would be mistaken for this one, and stop it.
            platform::let_go(&self.prefix, &st.id)?;
        } else if s.kind == Kind::Command {
            platform::stop(&self.prefix, &st.id)?;
        }
        self.reg.remove(&st.id)?;
        icons::forget(&self.icons(), &st.id);
        for x in ["by", "original", "lock"] {
            let _ = fs::remove_file(self.reg.paths.state.join(format!("{}.{x}", st.id)));
        }
        self.login_entry()
    }

    /// One entry covers all switches, and it is only there while one is on.
    fn login_entry(&self) -> Result<()> {
        let on = self.reg.all().iter().any(|s| s.login && s.kind == Kind::Command);
        platform::set_login_entry(&self.reg.paths.autostart, &self.lasting_exe()?, on)
    }

    /// Starts it and returns at once. `by` is who asked.
    pub fn start(&self, id: &str, by: &str) -> Result<()> {
        let s = self.reg.get(id)?;
        let _hold = self.hold(&s)?;
        self.start_held(&s, by)
    }
    pub(crate) fn start_held(&self, s: &Server, by: &str) -> Result<()> {
        let v = self.look(std::slice::from_ref(s))?;
        match self.status_in(s, &v).state {
            State::Running => return Ok(()),
            State::Starting if s.kind == Kind::Command => return Ok(()),
            State::Stopping => bail!("{} is still stopping. Try again in a moment.", s.name),
            State::Elsewhere => bail!("{}", self.taken(s, &v.snap)),
            _ => {}
        }
        if s.kind == Kind::Container {
            docker::docker(&["start", &s.command])?;
        } else {
            if !s.folder.is_dir() {
                bail!("The folder {} is gone.", s.folder.display());
            }
            // What a crash left behind.
            platform::stop(&self.prefix, &s.id)?;
            platform::launch(&platform::Launch {
                prefix: &self.prefix,
                id: &s.id,
                title: &s.name,
                stop_secs: self.stop_secs,
                home: self.test_home.as_deref(),
                command: vec![self.lasting_exe()?.to_string_lossy().into_owned(), "exec".into(), s.id.clone()],
            })
            .with_context(|| format!("{} could not be started", s.name))?;
        }
        self.set_started_by(&s.id, by)
    }

    /// Who has the port, and what to do about it.
    fn taken(&self, s: &Server, snap: &Snapshot) -> String {
        let port = s.port.unwrap_or_default();
        let Some(l) = blocker(s, snap) else { return format!("Port {port} is already used.") };
        match self.registered_owner(snap, l) {
            Some(other) => format!("Port {port} is already used by {other}. Stop that first."),
            None => format!("Port {port} is already used by {}, started elsewhere. Take it over, or stop it first.", snap.holder_name(l)),
        }
    }

    /// Asks every process of the server to finish, waits, then forces what is left.
    pub fn stop(&self, id: &str) -> Result<()> {
        let s = self.reg.get(id)?;
        let _hold = self.hold(&s)?;
        self.stop_held(&s)
    }
    pub(crate) fn stop_held(&self, s: &Server) -> Result<()> {
        if s.kind == Kind::Container {
            return docker::docker(&["stop", "-t", &self.stop_secs.to_string(), &s.command]).map(drop);
        }
        if platform::stop(&self.prefix, &s.id)? {
            return Ok(());
        }
        let v = self.look(std::slice::from_ref(s))?;
        let Some(l) = blocker(s, &v.snap) else { return Ok(()) };
        match self.registered_owner(&v.snap, l) {
            Some(other) => bail!("{} is not running. Its port is used by {other}.", s.name),
            None => bail!("{} was started elsewhere, so it is not TrayTya's to stop. Take it over first.", s.name),
        }
    }

    /// Waits until it is ready, has crashed, or the time is up.
    pub fn settle(&self, id: &str, limit: Duration) -> Result<Status> {
        let t = Instant::now();
        // Something that ends at once needs a moment to show it.
        sleep(Duration::from_millis(300).min(limit));
        loop {
            let st = self.status(id)?;
            if st.state != State::Starting || t.elapsed() >= limit {
                return Ok(st);
            }
            sleep(Duration::from_millis(200));
        }
    }

    pub fn logs(&self, id: &str, n: usize) -> Result<Vec<Line>> {
        let s = self.reg.get(id)?;
        logs::tail(&s, &self.prefix, n)
    }

    pub fn set_login(&self, id: &str, on: bool) -> Result<()> {
        let s = self.reg.get(id)?;
        if s.kind == Kind::Container {
            docker::set_login(&s.command, on)?;
        }
        self.reg.set_login(&s.id, on)?;
        self.login_entry()
    }

    /// Everything with the switch on. Returns what went wrong; one failure does not hold up the rest.
    pub fn start_login(&self) -> Vec<String> {
        self.reg
            .all()
            .iter()
            .filter(|s| s.login && s.kind == Kind::Command)
            .filter_map(|s| self.start(&s.id, "login").err().map(|e| format!("{}: {e:#}", s.name)))
            .collect()
    }

    /// Becomes the server. This is what the system runs.
    pub fn exec(&self, id: &str) -> Result<()> {
        let s = self.reg.get(id)?;
        let e = platform::become_program(&mut platform::shell(&s.command, &s.folder), &s.env);
        Err(e).with_context(|| format!("could not run {:?} in {}", s.command, s.folder.display()))
    }
}

/// Whoever keeps this server from using its port, or is this very server started by hand on an outside address only.
fn blocker<'a>(s: &Server, snap: &'a Snapshot) -> Option<&'a Listen> {
    let port = s.port?;
    let here = |l: &&Listen| {
        let p = l.pids.first().and_then(|p| snap.procs.get(p));
        p.is_some_and(|p| p.mine && same_folder(&p.cwd, &s.folder))
    };
    snap.holder(port).or_else(|| snap.listening.iter().filter(|l| l.port == port).find(here))
}
