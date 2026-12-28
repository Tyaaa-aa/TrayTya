//! What a server says goes to systemd's journal.
use super::services::log_name;
use crate::logs::{Line, clean, each_line};
use anyhow::{Result, bail, ensure};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Signal, getppid, getuid, set_parent_process_death_signal},
};
use serde_json::Value;
use std::{
    io::Read,
    os::{fd::AsFd, unix::process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
};

fn journal(prefix: &str, id: &str, n: usize) -> Command {
    let mut c = Command::new("journalctl");
    let (name, me) = (log_name(prefix, id), format!("_UID={}", getuid().as_raw()));
    c.args(["--user", "-a", "-q", "--no-pager", "-o", "json", "--output-fields=MESSAGE", "-n", &n.to_string()]);
    // What `-u` looks for, and the label from `launch`: the lines of a server that ended at once may have nothing else.
    for (i, field) in ["_SYSTEMD_USER_UNIT", "USER_UNIT", "COREDUMP_USER_UNIT", "SYSLOG_IDENTIFIER"].iter().enumerate() {
        if i > 0 {
            c.arg("+");
        }
        c.arg(format!("{field}={name}"));
        if *field != "COREDUMP_USER_UNIT" {
            c.arg(&me);
        }
    }
    c
}

fn read_entry(line: &str) -> Option<Line> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = match &v["MESSAGE"] {
        Value::String(s) => s.clone(),
        // Anything with colours or odd bytes comes as a list of numbers.
        Value::Array(b) => String::from_utf8_lossy(&b.iter().filter_map(|n| n.as_u64().map(|n| n as u8)).collect::<Vec<_>>()).into_owned(),
        _ => return None,
    };
    Some(Line {
        at: v["__REALTIME_TIMESTAMP"].as_str()?.parse().ok()?,
        text: clean(&text),
        file: false,
    })
}

/// Why the journal shows this user nothing, if that is so. An empty log would look like a silent server.
fn trouble() -> Option<Line> {
    let why = match Command::new("journalctl").args(["--user", "--no-pager", "-n", "1", "-o", "cat"]).output() {
        Err(_) => "The log can't be read: journalctl, which comes with systemd, could not be run.",
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains("No journal files were") => {
            "The log can't be read: systemd's journal has nothing this user may see. Being in the group systemd-journal, or Storage=persistent in journald.conf, usually solves that."
        }
        Ok(_) => return None,
    };
    Some(Line {
        at: 0,
        text: why.into(),
        file: false,
    })
}

/// The last `n` lines of a server.
pub fn read_log(prefix: &str, id: &str, n: usize) -> Vec<Line> {
    let mut v = vec![];
    if let Ok(o) = journal(prefix, id, n).output() {
        each_line(&o.stdout[..], |l| {
            v.extend(read_entry(l));
            true
        });
    }
    if v.is_empty() {
        v.extend(trouble());
    }
    v
}

/// The last `n` lines and everything after them, until `send` says stop or the result is dropped.
pub fn follow_log(exe: &Path, prefix: &str, id: &str, n: usize, mut send: impl FnMut(Line) -> bool + Send + 'static) -> Result<Tied> {
    if let Some(t) = trouble() {
        send(t);
    }
    let mut c = journal(prefix, id, n);
    c.arg("-f");
    Tied::start(exe, &c, move |l| read_entry(l).is_none_or(&mut send))
}

/// A program that ends when this value is dropped, and also when we are killed.
pub struct Tied(Child);
impl Tied {
    /// `exe` is this program: as `tied` it asks the system to end it together with us, and then becomes `command`.
    pub fn start(exe: &Path, command: &Command, line: impl FnMut(&str) -> bool + Send + 'static) -> Result<Self> {
        let mut child = Command::new(exe)
            .args(["tied", &std::process::id().to_string()])
            .arg(command.get_program())
            .args(command.get_args())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let out = child.stdout.take().map_or_else(|| Box::new(std::io::empty()) as Box<dyn Read + Send>, |o| Box::new(o));
        thread::spawn(move || each_line(out, line));
        Ok(Self(child))
    }
}
impl Drop for Tied {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The other half of `Tied::start`.
pub fn become_tied(parent: &str, command: &[String]) -> Result<()> {
    set_parent_process_death_signal(Some(Signal::TERM))?;
    let still = getppid().is_some_and(|p| p.as_raw_nonzero().to_string() == parent);
    let [program, args @ ..] = command else { bail!("nothing to run") };
    ensure!(still, "the program that asked for this has ended");
    Err(Command::new(program).args(args).exec().into())
}

/// Has the reader of our output closed its end? Writing would tell too, but only once there is something to write.
pub fn reader_gone(out: impl AsFd) -> bool {
    let mut p = [PollFd::new(&out, PollFlags::empty())];
    let now = Timespec { tv_sec: 0, tv_nsec: 0 };
    poll(&mut p, Some(&now)).is_ok_and(|n| n > 0) && p[0].revents().intersects(PollFlags::ERR | PollFlags::HUP)
}
