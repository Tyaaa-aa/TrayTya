//! A server's output: what the system or Docker kept of it, and one extra file if it has one.
use crate::{
    docker,
    platform::{self, Tied, file_id},
    registry::{Kind, Server},
};
use anyhow::Result;
use regex::Regex;
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        LazyLock,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::Duration,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    /// Millionths of a second since 1970; 0 when the source does not say.
    pub at: u64,
    pub text: String,
    /// From the extra log file.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub file: bool,
}

const LONGEST: usize = 16 * 1024;

pub fn clean(s: &str) -> String {
    static ANSI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[@-_]|[\x00-\x08\x0b-\x1f\x7f-\u{9f}]").expect("fixed pattern"));
    let s = ANSI.replace_all(s, "");
    let s = s.trim_end();
    // Longer lines, such as a whole bundle printed at once, only make a window slow.
    let end = (0..=LONGEST.min(s.len())).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
    if end < s.len() {
        format!("{} [cut, {} bytes]", &s[..end], s.len())
    } else {
        s.to_owned()
    }
}

pub fn from_docker(line: &str) -> Line {
    match line.split_once(' ').and_then(|(t, rest)| Some((docker::seconds(t)?, rest))) {
        Some((t, rest)) => Line {
            at: t * 1_000_000,
            text: clean(rest),
            file: false,
        },
        None => Line {
            at: 0,
            text: clean(line),
            file: false,
        },
    }
}

fn container_log(name: &str, n: usize, follow: bool) -> Command {
    let n = n.to_string();
    let mut args = vec!["logs", "-t", "--tail", &n];
    if follow {
        args.push("-f");
    }
    args.extend(["--", name]);
    // Docker splits its log over both outputs.
    platform::merged("docker", &args)
}

/// The newest file the pattern matches; a relative one starts in the server's folder.
pub fn extra_file(s: &Server) -> Option<PathBuf> {
    let pattern = s.log_file.as_ref()?;
    // Only what was typed in is a pattern, not a folder that happens to have [brackets].
    let full = if pattern.starts_with('/') {
        pattern.clone()
    } else {
        format!("{}/{pattern}", glob::Pattern::escape(&s.folder.to_string_lossy()))
    }
    .replace("//", "/");
    glob::glob(&full)
        .ok()?
        .flatten()
        .filter(|p| p.is_file())
        .max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

fn note(text: String, file: bool) -> Line {
    Line { at: 0, text, file }
}

/// The last `n` lines, and as many of the extra file.
pub fn tail(s: &Server, prefix: &str, n: usize) -> Result<Vec<Line>> {
    let mut v = vec![];
    match s.kind {
        Kind::Command => v = platform::read_log(prefix, &s.id, n),
        Kind::Container => {
            if let Ok(o) = container_log(&s.command, n, false).output() {
                each_line(&o.stdout[..], |l| {
                    v.push(from_docker(l));
                    true
                });
            }
        }
    }
    if let Some(p) = extra_file(s) {
        match read_from(&p, None, true) {
            Ok((_, text)) => {
                let l: Vec<&str> = text.lines().collect();
                v.extend(l[l.len().saturating_sub(n)..].iter().map(|t| note(clean(t), true)));
            }
            Err(e) => v.push(note(format!("{} can't be read: {e:#}", p.display()), true)),
        }
    }
    Ok(v)
}

/// The most that is read at once: of a file, and of one line.
const CHUNK: u64 = 1 << 20;

/// Each line until `f` says stop. Of a line without an end, only the first part.
pub(crate) fn each_line(from: impl Read, mut f: impl FnMut(&str) -> bool) {
    let mut from = BufReader::new(from);
    let mut inside = false;
    let mut b = vec![];
    while from.by_ref().take(CHUNK).read_until(b'\n', &mut b).is_ok_and(|n| n > 0) {
        let whole = b.last() == Some(&b'\n');
        if !inside && !f(String::from_utf8_lossy(&b).trim_end_matches('\n')) {
            return;
        }
        inside = !whole;
        b.clear();
    }
}

/// The end of a file, or what was added since `from`. Unless `all`, half a line is left for next time.
fn read_from(p: &Path, from: Option<u64>, all: bool) -> Result<(u64, String)> {
    let mut f = File::open(p)?;
    let len = f.metadata()?.len();
    let near = len.saturating_sub(CHUNK);
    let start = from.filter(|&s| s <= len).map_or(near, |s| s.max(near));
    f.seek(SeekFrom::Start(start))?;
    let mut b = vec![];
    f.take(len - start).read_to_end(&mut b)?;
    // Having jumped into the middle of a line, begin with the next.
    let first = if start == 0 || from == Some(start) {
        0
    } else {
        b.iter().position(|&c| c == b'\n').map_or(0, |i| i + 1)
    };
    let end = match b.iter().rposition(|&c| c == b'\n') {
        Some(i) if !all => i + 1,
        None if !all && (b.len() as u64) < CHUNK => 0,
        _ => b.len(),
    };
    Ok((start + end as u64, String::from_utf8_lossy(&b[first.min(end)..end]).into_owned()))
}

/// Sends what is added to the extra log file, also when a newer file takes over.
fn follow_file(s: &Server, n: usize, tx: &SyncSender<Line>) {
    let mut at: Option<(u64, u64)> = None;
    loop {
        if let Some(p) = extra_file(s)
            && let Ok(m) = fs::metadata(&p)
        {
            let from = at.filter(|a| a.0 == file_id(&m)).map(|a| a.1);
            if from != Some(m.len())
                && let Ok((end, text)) = read_from(&p, from, false)
            {
                let l: Vec<&str> = text.lines().collect();
                let first = if from.is_none() { l.len().saturating_sub(n) } else { 0 };
                if l[first..].iter().any(|t| tx.send(note(clean(t), true)).is_err()) {
                    return;
                }
                at = Some((file_id(&m), end));
            }
        }
        thread::sleep(Duration::from_millis(500));
    }
}

/// Prints one JSON line per log line until the source ends or `gone` says that nobody reads any more.
/// `exe` is this program, see `platform::Tied`.
pub fn follow(exe: &Path, s: &Server, prefix: &str, n: usize, out: &mut dyn Write, gone: &dyn Fn() -> bool) -> Result<()> {
    // With a limit, so that a flood waits for a slow reader instead of filling the memory.
    let (tx, rx) = mpsc::sync_channel::<Line>(1000);
    if s.log_file.is_some() {
        let (s, tx) = (s.clone(), tx.clone());
        thread::spawn(move || follow_file(&s, n, &tx));
    }
    let send = move |l| tx.send(l).is_ok();
    let _source = match s.kind {
        Kind::Command => platform::follow_log(exe, prefix, &s.id, n, send)?,
        Kind::Container => Tied::start(exe, &container_log(&s.command, n, true), move |l| send(from_docker(l)))?,
    };
    pass_on(&rx, out, gone)
}
fn pass_on(rx: &Receiver<Line>, out: &mut dyn Write, gone: &dyn Fn() -> bool) -> Result<()> {
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(l) => {
                out.write_all(format!("{}\n", serde_json::to_string(&l)?).as_bytes())?;
                out.flush()?;
            }
            Err(RecvTimeoutError::Timeout) if !gone() => {}
            Err(_) => return Ok(()),
        }
    }
}
