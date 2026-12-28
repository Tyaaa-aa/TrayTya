//! What TrayTya knows about each server: one small file per server, readable only by its owner.
use crate::{platform, proc::is_database_port};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    pub data: PathBuf,
    /// Where the entry goes that starts servers at login.
    pub autostart: PathBuf,
}

impl Paths {
    /// `TRAYTYA_HOME` puts everything in one folder, for tests.
    pub fn from_env() -> Self {
        if let Some(t) = env::var_os("TRAYTYA_HOME") {
            return Self::under(Path::new(&t));
        }
        platform::folders()
    }
    pub fn under(dir: &Path) -> Self {
        Self {
            config: dir.join("config"),
            state: dir.join("state"),
            cache: dir.join("cache"),
            data: dir.join("data"),
            autostart: dir.join("autostart"),
        }
    }
    /// What is in them decides what gets run.
    pub fn close(&self) -> Result<()> {
        [&self.config, &self.servers(), &self.state, &self.cache, &self.data]
            .into_iter()
            .try_for_each(|d| platform::close_folder(d))
    }
    pub fn servers(&self) -> PathBuf {
        self.config.join("servers")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Command,
    Container,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub folder: PathBuf,
    /// The shell command that starts it; for a container, the container's name.
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Only when the address is not simply localhost and the port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
    /// One more log to show, for servers that also write to a file. May contain `*`; the newest match counts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_file: Option<String>,
    pub login: bool,
    pub added_by: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl Server {
    pub fn address(&self) -> Option<String> {
        let usual = self.port.filter(|p| !is_database_port(*p)).map(|p| format!("http://localhost:{p}"));
        self.url.clone().or(usual)
    }
}

/// A name that is safe in a file name and as the name of a service.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-');
    if s.is_empty() {
        "server".into()
    } else {
        s.chars().take(60).collect::<String>().trim_end_matches('-').into()
    }
}

/// Writes in one go, so a reader never sees half a file.
pub fn write_whole(path: &Path, text: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    platform::create_private(&tmp)?.write_all(text)?;
    fs::rename(&tmp, path).with_context(|| format!("could not save {}", path.display()))
}
/// The same, in a folder that is private as well.
pub fn write_private(path: &Path, text: &[u8]) -> Result<()> {
    platform::private_folder(path.parent().context("no folder to write to")?)?;
    write_whole(path, text)
}

/// To be locked by whoever changes something, so that two do not do it at once.
pub fn lock_file(path: &Path) -> Result<fs::File> {
    platform::private_folder(path.parent().context("no folder to write to")?)?;
    platform::lockable(path)
}

/// On one line, without anything that does not print.
fn tidy(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Also when one of them goes through a link, as home folders do on some systems.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || fs::canonicalize(a).is_ok_and(|a| fs::canonicalize(b).is_ok_and(|b| a == b))
}

fn check(s: &Server) -> Result<()> {
    ensure!(!s.name.trim().is_empty(), "Give the server a name.");
    ensure!(!s.command.trim().is_empty(), "Give the command that starts the server.");
    ensure!(s.port != Some(0), "0 is not a port.");
    if s.kind == Kind::Command {
        ensure!(s.folder.is_absolute() && s.folder.is_dir(), "There is no folder at {}.", s.folder.display());
        ensure!(
            s.folder.to_str().is_some(),
            "The folder {} has characters in its name that can't be saved.",
            s.folder.display()
        );
    }
    if let Some(u) = &s.url {
        ensure!(u.starts_with("http://") || u.starts_with("https://"), "The address has to start with http:// or https://.");
    }
    Ok(())
}

fn read_server(path: &Path) -> Result<Server> {
    // Not the whole message of a mistake: it quotes the file, and there may be secrets in it.
    toml::from_str(&platform::read_own(path)?).map_err(|e| anyhow!("{}", e.message().to_owned()))
}

#[derive(Clone, Debug)]
pub struct Registry {
    pub paths: Paths,
}

impl Registry {
    pub fn new(paths: Paths) -> Self {
        Self { paths }
    }

    pub fn all(&self) -> Vec<Server> {
        let mut v: Vec<Server> = fs::read_dir(self.paths.servers())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
            .filter_map(|e| {
                let id = e.path().file_stem()?.to_str()?.to_owned();
                // One odd name would make the system refuse the question about all of them.
                if !id.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
                    eprintln!("traytya: skipped {}: use only letters, digits and dashes in its name", e.path().display());
                    return None;
                }
                match read_server(&e.path()) {
                    Ok(s) => Some(Server { id, ..s }),
                    Err(why) => {
                        eprintln!("traytya: skipped {}: {why}", e.path().display());
                        None
                    }
                }
            })
            .collect();
        v.sort_by_key(|s| s.name.to_lowercase());
        v
    }

    /// By id, or by name in any case.
    pub fn get(&self, key: &str) -> Result<Server> {
        let all = self.all();
        if let Some(s) = all.iter().find(|s| s.id == key) {
            return Ok(s.clone());
        }
        let named: Vec<&Server> = all.iter().filter(|s| s.name.eq_ignore_ascii_case(key)).collect();
        match named.as_slice() {
            [s] => Ok((*s).clone()),
            [] => bail!("There is no server called {key:?}."),
            several => bail!(
                "Several servers are called {key:?}. Use one of their ids: {}.",
                several.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// Two programs may add or change servers at the same moment.
    fn lock(&self) -> Result<fs::File> {
        let f = lock_file(&self.paths.state.join(".list.lock"))?;
        f.lock()?;
        Ok(f)
    }

    pub fn save(&self, s: &Server) -> Result<()> {
        write_private(&self.paths.servers().join(format!("{}.toml", s.id)), toml::to_string(s)?.as_bytes())
    }

    /// The registered one that is plainly this one: same folder, and the same port or name.
    pub fn same(&self, s: &Server) -> Option<Server> {
        self.all().into_iter().find(|o| {
            o.kind == s.kind
                && match s.kind {
                    Kind::Container => o.command == s.command,
                    Kind::Command => same_folder(&o.folder, &s.folder) && ((o.port.is_some() && o.port == s.port) || o.name.eq_ignore_ascii_case(tidy(&s.name).as_str())),
                }
        })
    }

    /// Adds a server, or updates the one that is plainly the same.
    pub fn register(&self, mut s: Server) -> Result<Server> {
        s.name = tidy(&s.name);
        check(&s)?;
        let _lock = self.lock()?;
        if let Some(o) = self.same(&s) {
            s.id = o.id.clone();
            s.login = o.login;
            s.icon = s.icon.or_else(|| o.icon.clone());
            s.log_file = s.log_file.or_else(|| o.log_file.clone());
            s.url = s.url.or_else(|| o.url.clone());
            if s.env.is_empty() {
                s.env = o.env.clone();
            }
            s.added_by = o.added_by.clone();
        } else {
            s.id = self.free_id(&s.name);
        }
        self.save(&s)?;
        Ok(s)
    }

    /// Adds a server that is certainly not one of the others, even if it looks like one.
    pub fn add(&self, mut s: Server) -> Result<Server> {
        s.name = tidy(&s.name);
        check(&s)?;
        let _lock = self.lock()?;
        if self.all().iter().any(|o| o.name.eq_ignore_ascii_case(&s.name))
            && let Some(p) = s.port
        {
            s.name = format!("{} {p}", s.name);
        }
        s.id = self.free_id(&s.name);
        self.save(&s)?;
        Ok(s)
    }

    fn free_id(&self, name: &str) -> String {
        let base = slug(name);
        let taken = |id: &str| fs::symlink_metadata(self.paths.servers().join(format!("{id}.toml"))).is_ok();
        let mut id = base.clone();
        let mut n = 1;
        while taken(&id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        id
    }

    /// Changes what a person can edit and keeps the rest.
    pub fn edit(&self, id: &str, new: Server) -> Result<Server> {
        let _lock = self.lock()?;
        let old = self.get(id)?;
        check(&Server { kind: old.kind, ..new.clone() })?;
        let s = Server {
            id: old.id,
            kind: old.kind,
            login: old.login,
            added_by: old.added_by,
            env: old.env,
            name: tidy(&new.name),
            ..new
        };
        self.save(&s)?;
        Ok(s)
    }

    pub fn set_login(&self, id: &str, on: bool) -> Result<()> {
        let _lock = self.lock()?;
        self.save(&Server { login: on, ..self.get(id)? })
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let s = self.get(id)?;
        Ok(fs::remove_file(self.paths.servers().join(format!("{}.toml", s.id)))?)
    }
}
