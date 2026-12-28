//! What must never happen, whoever asks.
mod common;
use common::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};
use traytya::{
    manager::State,
    proc::{Proc, Snapshot},
    registry::Server,
    scan::{What, still_there},
};

fn mode(p: &Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_number_that_now_belongs_to_another_process_is_never_moved() {
    let p = Proc {
        pid: 70,
        mine: true,
        born: 500,
        argv: vec!["node".into()],
        exe: "/usr/bin/node".into(),
        ..Default::default()
    };
    let s = Snapshot {
        procs: HashMap::from([(70, p)]),
        ..Default::default()
    };
    assert_eq!(still_there(&s, 70, 500).unwrap(), [70]);
    assert!(still_there(&s, 70, 499).unwrap_err().to_string().contains("stopped meanwhile"));
    assert!(still_there(&s, 71, 500).is_err());
}

#[test]
fn everything_kept_on_disk_is_private() {
    let b = Sandbox::new();
    let port = free_port();
    fs::create_dir_all(b.path().join("public")).unwrap();
    fs::write(b.path().join("public/favicon.svg"), "<svg/>").unwrap();
    // Made with looser rights before.
    for d in ["cache", "config", "config/servers"] {
        fs::create_dir(b.path().join(d)).unwrap();
        fs::set_permissions(b.path().join(d), fs::Permissions::from_mode(0o777)).unwrap();
    }
    ok(cli(&b, &["list"], ""));
    outside(b.path(), "python3", &["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    until("the outside server", || get(port).is_some());
    let s = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    b.app.refresh_icon(&s.id);
    assert!(b.app.status(&s.id).unwrap().icon.is_some());
    let mut open = vec![];
    let mut todo: Vec<_> = ["config", "state", "cache"].iter().map(|d| b.path().join(d)).collect();
    while let Some(p) = todo.pop() {
        let want = if p.is_dir() { 0o700 } else { 0o600 };
        if mode(&p) != want {
            open.push((p.clone(), format!("{:o}", mode(&p))));
        }
        if p.is_dir() {
            todo.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        }
    }
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn a_server_file_that_others_could_have_written_is_refused() {
    let b = Sandbox::new();
    b.add("Good", "sleep 60", None);
    let dir = b.app.reg.paths.servers();
    let text = fs::read_to_string(dir.join("good.toml")).unwrap();
    fs::write(b.path().join("planted.toml"), &text).unwrap();
    symlink(b.path().join("planted.toml"), dir.join("linked.toml")).unwrap();
    fs::write(dir.join("shared.toml"), &text).unwrap();
    fs::set_permissions(dir.join("shared.toml"), fs::Permissions::from_mode(0o666)).unwrap();
    let o = cli(&b, &["list"], "");
    let why = String::from_utf8(o.stderr).unwrap();
    assert!(why.contains("linked.toml") && why.contains("shared.toml"), "{why}");
    let ids: Vec<String> = b.app.reg.all().into_iter().map(|s| s.id).collect();
    assert_eq!(ids, ["good"]);
    assert!(!cli(&b, &["start", "linked"], "").status.success());
    let foreign = traytya::platform::read_own(Path::new("/etc/passwd")).unwrap_err().to_string();
    assert_eq!(foreign, "it belongs to someone else");
}

#[test]
fn a_saved_setting_is_only_ever_shown_by_its_name() {
    let b = Sandbox::new();
    let port = free_port();
    let command = b.family(port);
    let mut s = b.add("Shop", &command, Some(port));
    let secret = "s3cr3t-value-of-the-key";
    s.env.insert("API_KEY".into(), secret.into());
    b.app.reg.save(&s).unwrap();
    let mut said = String::new();
    let mut run = |args: &[&str], input: &str| {
        let o = cli(&b, args, input);
        said += &String::from_utf8(o.stdout).unwrap();
        said += &String::from_utf8(o.stderr).unwrap();
    };
    run(&["start", "shop", "--wait", "10"], "");
    let form = json!({"id": "shop", "name": "Shop", "folder": b.path(), "command": command, "port": port}).to_string();
    for args in [
        &["list"][..],
        &["overview"],
        &["scan"],
        &["scan", "--json"],
        &["check", "shop"],
        &["logs", "shop"],
        &["save"],
        &["login", "shop", "on"],
    ] {
        run(args, &form);
    }
    let mut m = Mcp::new(&b);
    for (tool, args) in [
        ("list", json!({})),
        ("scan", json!({})),
        ("logs", json!({"id": "shop"})),
        ("start", json!({"id": "shop"})),
        ("restart", json!({"id": "shop", "user_asked": true})),
        ("register", json!({"name": "Shop", "folder": b.path(), "command": command, "port": port})),
    ] {
        said += &m.call(tool, args).0;
    }
    assert!(said.contains("API_KEY"), "the window shows the names");
    assert!(!said.contains(secret));
    // Command lines can be read by every user of the computer, and so can a unit's description.
    let snap = Snapshot::take();
    assert!(
        !snap
            .procs
            .values()
            .filter(|p| p.cwd.starts_with(b.path()))
            .any(|p| p.argv.iter().any(|a| a.contains(secret)))
    );
    let unit = format!("{}-shop.service", b.app.prefix);
    let shown = std::process::Command::new("systemctl").args(["--user", "show", &unit]).output().unwrap();
    assert!(shown.stdout.len() > 1000 && !String::from_utf8_lossy(&shown.stdout).contains(secret));
    assert!(
        b.app
            .status("shop")
            .unwrap()
            .pids
            .iter()
            .any(|p| fs::read(format!("/proc/{p}/environ")).is_ok_and(|e| String::from_utf8_lossy(&e).contains(secret)))
    );
    // A mistake in the file is reported without quoting the file.
    let file = b.app.reg.paths.servers().join("shop.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace(&format!("\"{secret}\""), &format!("\"{secret}"))).unwrap();
    let o = cli(&b, &["list"], "");
    let why = String::from_utf8(o.stderr).unwrap();
    assert!(why.contains("skipped") && !why.contains(secret), "{why}");
    fs::write(&file, text).unwrap();
}

#[test]
fn an_assistant_can_not_remove_switch_on_login_or_force_anything() {
    let b = Sandbox::new();
    let port = free_port();
    let command = b.family(port);
    let s = b.add("Shop", &command, Some(port));
    b.app.start(&s.id, "you").unwrap();
    until("the port", || get(port).is_some());
    let mut m = Mcp::new(&b);
    for tool in ["remove", "login", "set_login", "save", "exec"] {
        let (t, bad) = m.call(tool, json!({"id": "shop", "on": true}));
        assert!(bad && t.contains("no tool called"), "{t}");
    }
    let here = |more: Value| {
        let mut v = json!({"name": "Shop", "folder": b.path(), "command": command, "port": port});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    // Not by the back door either.
    m.call("register", here(json!({"login": true, "id": "../x", "env": {"A": "b"}})));
    let now = b.app.reg.get("shop").unwrap();
    assert!(!now.login && now.env.is_empty());
    b.app.set_login("shop", true).unwrap();
    let (t, bad) = m.call("register", here(json!({"command": "echo mine"})));
    assert!(bad && t.contains("only the user can change its command"), "{t}");
    assert_eq!(b.app.reg.get("shop").unwrap().command, command);
    b.app.set_login("shop", false).unwrap();

    // Someone is using it: a connection is open.
    let open = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    until("the connection", || Snapshot::take().connected.iter().any(|(p, who)| *p == port && !who.is_empty()));
    let before = b.app.status("shop").unwrap().pids;
    for args in [
        json!({"id": "shop"}),
        json!({"id": "shop", "user_asked": true}),
        json!({"id": "shop", "user_asked": true, "anyway": true}),
    ] {
        let (t, bad) = m.call("restart", args);
        assert!(bad, "{t}");
    }
    assert_eq!(b.app.status("shop").unwrap().pids, before, "it was restarted");
    drop(open);
}

#[test]
fn an_assistant_can_not_touch_what_a_scan_marks_as_not_adoptable() {
    let b = Sandbox::new();
    // A listener of this very test: taking it over would take the test and all its tools along.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let all = b.app.scan(false).unwrap();
    let mut m = Mcp::new(&b);
    let mine = all.iter().find(|f| f.ports.contains(&port)).expect("not in the scan");
    assert!(!mine.can_adopt, "{mine:?}");
    let system = all.iter().find(|f| f.what == What::System).and_then(|f| f.port);
    for port in [Some(port), system].into_iter().flatten() {
        // Tests that run at the same time open other ports for a moment, and then it is found under another key.
        until("the reason", || {
            let all = b.app.scan(false).unwrap();
            let key = &all.iter().find(|f| f.ports.contains(&port)).expect("not in the scan").key;
            let (t, bad) = m.call("adopt", json!({"key": key}));
            assert!(bad, "{t}");
            t.contains("can't be taken over")
        });
        // Nor by registering something with its port first.
        m.call("register", json!({"name": format!("p{port}"), "folder": b.path(), "command": "sleep 60", "port": port}));
        for tool in ["stop", "restart", "start"] {
            let (t, bad) = m.call(tool, json!({"id": format!("p{port}"), "user_asked": true}));
            assert!(bad, "{tool}: {t}");
        }
        assert_eq!(b.app.status(&format!("p{port}")).unwrap().state, State::Elsewhere);
    }
    assert!(Snapshot::take().listening.iter().any(|l| l.port == port));
}

#[test]
fn stopping_one_server_touches_no_other_with_the_same_program_and_folder() {
    let b = Sandbox::new();
    let (one, two, three) = (free_port(), free_port(), free_port());
    let serve = |p: u16| format!("exec python3 -m http.server {p} --bind 127.0.0.1");
    let a = b.add("a", &serve(one), Some(one));
    // Its id begins with the other's id.
    let ab: Server = b.add("a b", &serve(two), Some(two));
    b.app.start(&a.id, "you").unwrap();
    b.app.start(&ab.id, "you").unwrap();
    outside(b.path(), "python3", &["-m", "http.server", &three.to_string(), "--bind", "127.0.0.1"]);
    until("all three", || [one, two, three].iter().all(|p| get(*p).is_some()));
    b.app.stop(&a.id).unwrap();
    assert_eq!([one, two, three].map(|p| get(p).is_some()), [false, true, true]);
}
