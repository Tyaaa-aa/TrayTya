//! Processes and ports, read from /proc.
use crate::proc::{Listen, Proc, Snapshot};
use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

fn my_uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX)
}

fn boot_time() -> u64 {
    // The same for all of them, and slow to read.
    static BOOT: LazyLock<u64> = LazyLock::new(read_boot_time);
    *BOOT
}
fn read_boot_time() -> u64 {
    fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok()))
        .unwrap_or(0)
}

/// None when the process has ended meanwhile, which is normal.
pub fn read_process(pid: u32) -> Option<Proc> {
    let dir = PathBuf::from(format!("/proc/{pid}"));
    // A name can be cut in the middle of a letter, so this is not always proper text.
    let stat = String::from_utf8_lossy(&fs::read(dir.join("stat")).ok()?).into_owned();
    // The name is in brackets and may itself contain spaces and brackets.
    let f: Vec<&str> = stat.get(stat.rfind(')')? + 2..)?.split(' ').collect();
    let n = |i: usize| f.get(i).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0).max(0) as u64;
    if f.first() == Some(&"Z") {
        return None;
    }
    let raw = fs::read(dir.join("cmdline")).unwrap_or_default();
    let argv = String::from_utf8_lossy(&raw)
        .trim_end_matches('\0')
        .split('\0')
        .map(str::to_owned)
        .filter(|a| !a.is_empty() || raw.len() > 1)
        .collect();
    let exe = fs::read_link(dir.join("exe")).unwrap_or_default().to_string_lossy().into_owned();
    Some(Proc {
        pid,
        ppid: n(1) as u32,
        mine: fs::metadata(&dir).ok()?.uid() == my_uid(),
        tty: n(4) != 0,
        argv,
        exe_gone: exe.ends_with(" (deleted)"),
        exe: exe.trim_end_matches(" (deleted)").into(),
        cwd: fs::read_link(dir.join("cwd")).unwrap_or_default(),
        group: fs::read_to_string(dir.join("cgroup"))
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("0::").map(str::to_owned)))
            .unwrap_or_default(),
        cpu: n(11) + n(12),
        started: boot_time() + n(19) / 100,
        born: n(19),
    })
}

fn address(hex: &str) -> Option<(IpAddr, u16)> {
    let (a, p) = hex.split_once(':')?;
    let port = u16::from_str_radix(p, 16).ok()?;
    let word = |i: usize| u32::from_str_radix(a.get(i * 8..i * 8 + 8)?, 16).ok().map(u32::to_ne_bytes);
    let ip = if a.len() == 8 {
        IpAddr::V4(Ipv4Addr::from(word(0)?))
    } else {
        let mut b = [0u8; 16];
        for i in 0..4 {
            b[i * 4..i * 4 + 4].copy_from_slice(&word(i)?);
        }
        Ipv6Addr::from(b).to_canonical()
    };
    Some((ip, port))
}

fn socket_owners() -> HashMap<u64, Vec<u32>> {
    let mut m: HashMap<u64, Vec<u32>> = HashMap::new();
    for pid in pids() {
        for fd in fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten() {
            let Ok(l) = fs::read_link(fd.path()) else { continue };
            if let Some(i) = l.to_str().and_then(|l| l.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()) {
                let v = m.entry(i).or_default();
                if !v.contains(&pid) {
                    v.push(pid);
                }
            }
        }
    }
    m
}

fn pids() -> impl Iterator<Item = u32> {
    fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok())
}

/// Names by number, as text because that is how both files have it.
fn users() -> HashMap<String, String> {
    let all = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let pair = |l: &str| {
        let mut f = l.split(':');
        let name = f.next()?.to_owned();
        Some((f.nth(1)?.to_owned(), name))
    };
    all.lines().filter_map(pair).collect()
}

pub fn processes_and_ports() -> Snapshot {
    let users = users();
    let mut s = Snapshot {
        procs: pids().filter_map(|p| Some((p, read_process(p)?))).collect(),
        ..Default::default()
    };
    let owners = socket_owners();
    let my_uid = &my_uid().to_string();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for l in fs::read_to_string(file).unwrap_or_default().lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (Some((addr, port)), Some(state)) = (f.get(1).and_then(|a| address(a)), f.get(3)) else {
                continue;
            };
            let uid = f.get(7).copied().unwrap_or_default();
            let mut pids = f.get(9).and_then(|i| owners.get(&i.parse().ok()?)).cloned().unwrap_or_default();
            pids.sort();
            match *state {
                "0A" => s.listening.push(Listen {
                    addr,
                    port,
                    user: users.get(uid).cloned(),
                    mine: uid == my_uid,
                    pids,
                }),
                "01" => s.connected.push((port, pids)),
                _ => {}
            }
        }
    }
    s.listening.sort_by_key(|l| l.port);
    s
}

pub fn settings_of(pid: u32) -> HashMap<String, String> {
    let raw = fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    raw.split(|b| *b == 0)
        .filter_map(|e| std::str::from_utf8(e).ok()?.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// `/tmp/shop-3P/data` in any of the words: `/tmp/shop-3P`. A `tmp` inside another folder is not temporary.
pub fn temp_in(words: &[String]) -> Option<String> {
    words.iter().find_map(|w| {
        let (at, _) = w
            .match_indices("/tmp/")
            .find(|(i, _)| !w[..*i].ends_with(|c: char| c.is_alphanumeric() || "/._-".contains(c)))?;
        let name: String = w[at + 5..].chars().take_while(|c| !matches!(c, '/' | ' ' | '"' | '\'' | ':' | ',')).collect();
        (!name.is_empty()).then(|| format!("/tmp/{name}"))
    })
}

/// A temporary file that this process has open for writing.
pub fn temp_file_of(pid: u32) -> Option<String> {
    let dir = PathBuf::from(format!("/proc/{pid}"));
    fs::read_dir(dir.join("fd")).ok()?.flatten().find_map(|e| {
        let to = fs::read_link(e.path()).ok()?;
        let info = fs::read_to_string(dir.join("fdinfo").join(e.file_name())).ok()?;
        let flags = info.lines().find_map(|l| u32::from_str_radix(l.strip_prefix("flags:")?.trim(), 8).ok())?;
        let real = to.starts_with("/tmp") && flags & 3 != 0 && fs::metadata(&to).is_ok_and(|m| m.is_file());
        real.then(|| temp_in(&[to.to_string_lossy().into_owned()])).flatten()
    })
}
/// Bytes written to disk so far.
pub fn written_by(pids: &[u32]) -> u64 {
    pids.iter()
        .filter_map(|p| {
            fs::read_to_string(format!("/proc/{p}/io"))
                .ok()?
                .lines()
                .find_map(|l| l.strip_prefix("write_bytes: ")?.parse::<u64>().ok())
        })
        .sum()
}

/// What a terminal, a desktop or systemd puts into the settings of everything they start.
#[rustfmt::skip]
pub const SESSION_SETTINGS_START: &[&str] = &[
    "XDG_", "DESKTOP_", "SYSTEMD_", "MEMORY_PRESSURE_", "KDE_", "KONSOLE_", "GNOME_", "VTE_", "TILIX_", "KITTY_", "ALACRITTY_", "WEZTERM_", "GHOSTTY_", "ZELLIJ", "TMUX", "HYPRLAND_", "SWAY",
];
#[rustfmt::skip]
pub const SESSION_SETTINGS: &[&str] = &[
    "WINDOWID", "INVOCATION_ID", "JOURNAL_STREAM", "MANAGERPID", "MANAGERPIDFDID", "PROFILEHOME", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "SHELL_SESSION_ID", "SESSION_MANAGER", "STY",
    "ORIGINAL_XDG_CURRENT_DESKTOP", "GDK_BACKEND", "GIO_LAUNCHED_DESKTOP_FILE", "GIO_LAUNCHED_DESKTOP_FILE_PID", "APPIMAGE", "APPDIR", "ARGV0", "OWD",
];

/// What runs a command line that a person typed.
pub fn shell(line: &str, folder: &Path) -> Command {
    let mut c = Command::new("/bin/sh");
    c.arg("-c").arg(line).current_dir(folder).env("PWD", folder);
    c
}

/// Becomes the program. Only returns when that fails.
pub fn become_program(c: &mut Command, settings: &BTreeMap<String, String>) -> std::io::Error {
    // Otherwise Python keeps its output to itself until it has a page full.
    if env::var_os("PYTHONUNBUFFERED").is_none() {
        c.env("PYTHONUNBUFFERED", "1");
    }
    c.env_remove("TRAYTYA_HOME").env_remove("TRAYTYA_PREFIX").envs(settings).exec()
}

/// The same program with its errors among its output, in the order they were written.
pub fn merged(program: &str, args: &[&str]) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", "exec \"$0\" \"$@\" 2>&1", program]).args(args);
    c
}
