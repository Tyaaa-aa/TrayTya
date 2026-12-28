//! Logs that are huge, not text, unreadable or endless, and followers that must not stay behind.
mod common;
use common::*;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    time::Duration,
};
use traytya::{platform, proc::Snapshot};

fn follow(b: &Sandbox, id: &str) -> Child {
    program(b).args(["logs", id, "-f", "--json"]).stdout(Stdio::piped()).spawn().unwrap()
}
fn children(pid: u32) -> Vec<u32> {
    let s = Snapshot::take();
    s.tree(pid).into_iter().filter(|p| *p != pid && s.procs.contains_key(p)).collect()
}
fn alive(pids: &[u32]) -> bool {
    let s = Snapshot::take();
    pids.iter().any(|p| s.procs.contains_key(p))
}

#[test]
fn a_follower_ends_when_nobody_reads_even_if_the_server_says_nothing() {
    let b = Sandbox::new();
    let s = b.add("Quiet", "echo one; sleep 60", None);
    b.app.start(&s.id, "you").unwrap();
    let mut c = follow(&b, &s.id);
    let mut out = BufReader::new(c.stdout.take().unwrap());
    // systemd's own lines come first.
    let mut l = String::new();
    while !l.contains("\"text\":\"one\"") {
        l.clear();
        assert!(out.read_line(&mut l).unwrap() > 0);
    }
    let kids = children(c.id());
    assert_eq!(kids.len(), 1, "journalctl should be its only child");
    drop(out);
    until("the follower to end", || c.try_wait().unwrap().is_some());
    until("journalctl to end", || !alive(&kids));
}

#[test]
fn a_killed_follower_leaves_nothing_behind() {
    let b = Sandbox::new();
    let s = b.add("Quiet", "sleep 60", None);
    let mut c = follow(&b, &s.id);
    until("journalctl", || children(c.id()).len() == 1);
    let kids = children(c.id());
    // It is still this program until it has become journalctl.
    until("journalctl to run", || Snapshot::take().procs.get(&kids[0]).is_some_and(|p| p.name() == "journalctl"));
    c.kill().unwrap();
    c.wait().unwrap();
    until("journalctl to end", || !alive(&kids));
}

/// A server that ends at once can be gone before systemd looks up whose line it was. Only the label it was started with is left.
#[test]
fn the_last_words_of_a_server_that_died_at_once_are_not_lost() {
    let b = Sandbox::new();
    let s = b.add("Brief", "echo first", None);
    b.app.start(&s.id, "you").unwrap();
    let said = |t: &str| b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == t);
    until("its own line", || said("first"));
    let label = format!("{}-{}.service", b.app.prefix, s.id);
    ok(Command::new("systemd-cat").args(["-t", &label, "echo", "why it died"]).output().unwrap());
    until("the line without an owner", || said("why it died"));
}

#[test]
fn huge_and_binary_output_stays_readable() {
    let b = Sandbox::new();
    let py = "import sys; o=sys.stdout.buffer; o.write(b'x'*40000+b'\\n'); o.write(bytes(range(256))+b'end\\n'); o.write(b'last\\n'); o.flush()";
    b.script("noise.py", py);
    let s = b.add("Noise", "python3 noise.py; sleep 60", None);
    b.app.start(&s.id, "you").unwrap();
    until("the last line", || b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == "last"));
    let l = b.app.logs(&s.id, 50).unwrap();
    let long = l.iter().find(|l| l.text.starts_with("xxx")).unwrap();
    assert!(long.text.ends_with("[cut, 40000 bytes]") && long.text.len() < 17_000, "{}", long.text.len());
    assert!(l.iter().any(|l| l.text.ends_with("end")));
    assert!(l.iter().all(|l| !l.text.chars().any(|c| c.is_control() && c != '\t')));
}

#[test]
fn an_extra_file_that_never_ends_a_line_is_still_shown_once() {
    let b = Sandbox::new();
    let file = b.path().join("big.log");
    fs::write(&file, "first\n").unwrap();
    let mut s = b.add("Big", "sleep 60", None);
    s.log_file = Some("big.log".into());
    b.app.reg.save(&s).unwrap();
    let mut c = follow(&b, &s.id);
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut next = || {
        let mut l = String::new();
        out.read_line(&mut l).unwrap();
        l
    };
    assert!(next().contains("first"));
    let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
    f.write_all(b"half").unwrap();
    std::thread::sleep(Duration::from_millis(700));
    f.write_all(b" and half\n").unwrap();
    assert!(next().contains("\"half and half\""));
    // Three megabytes without an end, and then a normal line.
    f.write_all(&vec![b'z'; 3 << 20]).unwrap();
    assert!(next().contains("zzz"));
    f.write_all(b"\nafter\n").unwrap();
    let mut seen = String::new();
    while !seen.contains("after") {
        seen = next();
    }
    c.kill().unwrap();
    c.wait().unwrap();
    // Reading the end of a large file begins with a whole line.
    fs::write(&file, format!("{}\n{}\nend\n", "a".repeat(2 << 20), "b".repeat(100))).unwrap();
    let l = b.app.logs(&s.id, 50).unwrap();
    assert_eq!(l.iter().map(|l| l.text.len()).collect::<Vec<_>>(), [100, 3]);
}

#[test]
fn an_unreadable_log_says_so_instead_of_looking_empty() {
    let b = Sandbox::new();
    let s = b.add("Silent", "sleep 60", None);
    b.script("bin/journalctl", "#!/bin/sh\necho 'No journal files were opened due to insufficient permissions.' >&2\n");
    let out = with_tools(&b).args(["logs", &s.id]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("can't be read") && text.contains("systemd-journal"), "{text}");
    let mut c = with_tools(&b).args(["logs", &s.id, "-f"]).stdout(Stdio::piped()).spawn().unwrap();
    c.stdout.take().unwrap().read_to_string(&mut String::new()).unwrap();
    c.wait().unwrap();
}

#[test]
fn a_tied_program_does_not_start_for_a_parent_that_has_gone() {
    assert!(platform::become_tied("1", &["true".into()]).is_err());
    let o = Command::new(env!("CARGO_BIN_EXE_traytya")).args(["tied", "1", "echo", "ran"]).output().unwrap();
    assert!(!o.status.success() && o.stdout.is_empty());
}
