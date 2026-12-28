//! What is running and who holds which port.
use crate::platform;
use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub mine: bool,
    /// Has a terminal.
    pub tty: bool,
    pub argv: Vec<String>,
    pub exe: PathBuf,
    /// The program was replaced or removed since it started.
    pub exe_gone: bool,
    pub cwd: PathBuf,
    /// The group the system keeps it in. Only `platform` knows what is in the name.
    pub group: String,
    /// Processor time used so far, in hundredths of a second.
    pub cpu: u64,
    /// Seconds since 1970.
    pub started: u64,
    /// The same moment, exact: with the number it tells a process from a later one with the same number.
    pub born: u64,
}

impl Proc {
    pub fn name(&self) -> String {
        let of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
        of(&self.exe)
            .or_else(|| self.argv.first().and_then(|a| of(Path::new(a.split(' ').next().unwrap_or(a)))))
            .unwrap_or_else(|| "?".into())
    }
}

#[derive(Clone, Debug)]
pub struct Listen {
    pub addr: IpAddr,
    pub port: u16,
    /// Whose it is, when known.
    pub user: Option<String>,
    pub mine: bool,
    pub pids: Vec<u32>,
}
impl Listen {
    /// Would `localhost` reach it, and would it stop another server from using the port?
    pub fn is_local(&self) -> bool {
        self.addr.is_loopback() || self.addr.is_unspecified()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub procs: HashMap<u32, Proc>,
    pub listening: Vec<Listen>,
    /// Open connections: the local port, and the processes at this end.
    pub connected: Vec<(u16, Vec<u32>)>,
}

impl Snapshot {
    pub fn take() -> Self {
        platform::processes_and_ports()
    }

    /// The process and everything below it.
    pub fn tree(&self, root: u32) -> Vec<u32> {
        let mut found = vec![root];
        let mut seen = HashSet::from([root]);
        let mut i = 0;
        while i < found.len() {
            let mut kids: Vec<u32> = self.procs.values().filter(|p| p.ppid == found[i] && seen.insert(p.pid)).map(|p| p.pid).collect();
            kids.sort();
            found.extend(kids);
            i += 1;
        }
        found
    }

    pub fn in_group(&self, group: &str) -> Vec<u32> {
        let mut v: Vec<u32> = self.procs.values().filter(|p| platform::within(&p.group, group)).map(|p| p.pid).collect();
        v.sort();
        v
    }

    pub fn ports_of(&self, pids: &[u32]) -> Vec<u16> {
        let mut v: Vec<u16> = self.listening.iter().filter(|l| l.pids.iter().any(|p| pids.contains(p))).map(|l| l.port).collect();
        v.dedup();
        v
    }

    /// Whoever keeps others from using this port on localhost.
    pub fn holder(&self, port: u16) -> Option<&Listen> {
        self.listening.iter().filter(|l| l.port == port && l.is_local()).max_by_key(|l| l.pids.len())
    }

    /// The address of a web server of these processes. `localhost` can mean 127.0.0.1 and ::1,
    /// and the other one may belong to somebody else.
    pub fn site(&self, port: u16, pids: &[u32]) -> Option<String> {
        if is_database_port(port) {
            return None;
        }
        let on: Vec<&Listen> = self.listening.iter().filter(|l| l.port == port).collect();
        let mine = |l: &&Listen| l.pids.iter().any(|p| pids.contains(p));
        // The most exact address wins, as it does in the kernel.
        let half = |order: &[&str]| {
            order.iter().find_map(|a| {
                let at: Vec<_> = on.iter().filter(|l| l.addr.to_string() == *a).collect();
                (!at.is_empty()).then(|| at.iter().any(|l| mine(l)))
            })
        };
        let host = match (half(&["127.0.0.1", "0.0.0.0", "::"]), half(&["::1", "::"])) {
            (Some(true), None | Some(true)) | (None, Some(true)) => "localhost".into(),
            (Some(true), Some(false)) => "127.0.0.1".into(),
            (Some(false), Some(true)) => "[::1]".into(),
            _ => match on.iter().copied().find(mine)?.addr {
                a if a.is_unspecified() => return None,
                IpAddr::V6(a) => format!("[{a}]"),
                a => a.to_string(),
            },
        };
        Some(format!("http://{host}:{port}"))
    }

    pub fn holder_name(&self, l: &Listen) -> String {
        match l.pids.first().and_then(|p| self.procs.get(p)) {
            Some(p) => format!("{} (process {})", p.name(), p.pid),
            None => "a program of another user or the system".into(),
        }
    }
}

pub fn is_database_port(p: u16) -> bool {
    matches!(p, 1433 | 3306 | 5432 | 6379 | 9042 | 11211 | 27017)
}

/// Of several open ports, the one people would visit: the saved one, one named in a command, a normal one, then the lowest.
pub fn main_port(ports: &[u16], saved: Option<u16>, commands: &[String]) -> Option<u16> {
    if let Some(s) = saved.filter(|s| ports.contains(s)) {
        return Some(s);
    }
    let named = |p: u16| {
        let p = p.to_string();
        commands.iter().any(|c| c.split(|c: char| !c.is_ascii_digit()).any(|w| w == p))
    };
    ports.iter().copied().min_by_key(|&p| (is_database_port(p), !named(p), p >= 32768, p))
}
