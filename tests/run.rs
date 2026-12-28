mod common;
use common::*;
use std::{fs, net::TcpListener, time::Instant};
use traytya::manager::State;

#[test]
fn a_server_starts_answers_shows_its_log_and_stops_with_its_children() {
    let b = Sandbox::new();
    let port = free_port();
    let s = b.add("Family", &b.family(port), Some(port));
    assert_eq!(b.app.status(&s.id).unwrap().state, State::Stopped);
    b.app.start(&s.id, "you").unwrap();
    until("the port", || b.app.status(&s.id).unwrap().state == State::Running);
    let st = b.app.status(&s.id).unwrap();
    assert_eq!(st.url.as_deref(), Some(format!("http://localhost:{port}").as_str()));
    assert_eq!(st.started_by.as_deref(), Some("you"));
    assert!(get(port).unwrap().contains("200"));
    until("the log", || b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == "hello from the server"));

    b.app.stop(&s.id).unwrap();
    assert_eq!(b.app.status(&s.id).unwrap().state, State::Stopped);
    assert!(get(port).is_none(), "the child still answers");
    assert!(!b.path().join("lock").exists(), "it was not given time to tidy up");
    until("the last words", || b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == "tidied"));
}

#[test]
fn it_is_not_a_child_of_whoever_started_it() {
    let b = Sandbox::new();
    let port = free_port();
    let s = b.add("Alone", &format!("exec python3 -m http.server {port} --bind 127.0.0.1"), Some(port));
    b.app.start(&s.id, "you").unwrap();
    until("the port", || get(port).is_some());
    let pid = b.app.status(&s.id).unwrap().pids[0];
    let cg = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap();
    assert!(cg.trim().ends_with(&format!("{}-{}.service", b.app.prefix, s.id)), "{cg}");
    assert_ne!(cg, fs::read_to_string("/proc/self/cgroup").unwrap());
}

#[test]
fn a_taken_port_is_refused_by_name_and_shown_as_started_elsewhere() {
    let b = Sandbox::new();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let s = b.add("Late", &b.family(port), Some(port));
    let st = b.app.status(&s.id).unwrap();
    assert_eq!(st.state, State::Elsewhere);
    let why = b.app.start(&s.id, "you").unwrap_err().to_string();
    assert!(why.starts_with(&format!("Port {port} is already used by ")), "{why}");
    assert!(b.app.stop(&s.id).unwrap_err().to_string().contains("started elsewhere"));
}

#[test]
fn a_crash_says_so_with_the_exit_code_and_can_be_started_again() {
    let b = Sandbox::new();
    let s = b.add("Broken", "echo 'no config found' >&2; exit 7", None);
    b.app.start(&s.id, "you").unwrap();
    until("the crash", || b.app.status(&s.id).unwrap().state == State::Crashed);
    assert_eq!(b.app.status(&s.id).unwrap().note, "Stopped by itself with exit code 7.");
    until("the reason", || b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == "no config found"));
    let fixed = traytya::registry::Server {
        command: "sleep 60".into(),
        ..s.clone()
    };
    b.app.reg.save(&fixed).unwrap();
    b.app.start(&s.id, "you").unwrap();
    until("a clean start", || b.app.status(&s.id).unwrap().state == State::Running);
}

#[test]
fn one_that_will_not_stop_is_forced_after_the_time_limit() {
    let b = Sandbox::new();
    let port = free_port();
    let s = b.add("Stubborn", &format!("trap '' TERM; python3 -c \"import signal,http.server as h; signal.signal(15, signal.SIG_IGN); h.HTTPServer(('127.0.0.1',{port}),h.SimpleHTTPRequestHandler).serve_forever()\""), Some(port));
    b.app.start(&s.id, "you").unwrap();
    until("the port", || get(port).is_some());
    let t = Instant::now();
    b.app.stop(&s.id).unwrap();
    assert!(t.elapsed().as_secs_f32() >= 2.5, "tests allow it 3 seconds");
    assert!(get(port).is_none());
    assert_eq!(b.app.status(&s.id).unwrap().state, State::Stopped);
}

#[test]
fn another_port_than_the_saved_one_is_shown_as_it_really_is() {
    let b = Sandbox::new();
    let (saved, real) = (free_port(), free_port());
    let s = b.add("Mover", &format!("python3 -m http.server {real} --bind 127.0.0.1"), Some(saved));
    b.app.start(&s.id, "you").unwrap();
    until("the real port", || get(real).is_some());
    let st = b.app.status(&s.id).unwrap();
    assert_eq!((st.state, st.url), (State::Running, Some(format!("http://localhost:{real}"))));
    assert_eq!(st.note, format!("It is using port {real} instead of {saved}."));
}

#[test]
fn saved_settings_reach_the_server() {
    let b = Sandbox::new();
    let mut s = b.add("Env", "echo \"got [$MY_KEY]\"; sleep 60", None);
    s.env.insert("MY_KEY".into(), "two words 'q' $HOME".into());
    b.app.reg.save(&s).unwrap();
    b.app.start(&s.id, "you").unwrap();
    until("the value", || b.app.logs(&s.id, 9).unwrap().iter().any(|l| l.text == "got [two words 'q' $HOME]"));
}

#[test]
fn an_extra_log_file_is_read_too_and_the_newest_one_counts() {
    let b = Sandbox::new();
    let mut s = b.add("Files", "sleep 60", None);
    fs::create_dir_all(b.path().join("run-1")).unwrap();
    fs::write(b.path().join("run-1/php.log"), "old\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::create_dir_all(b.path().join("run-2")).unwrap();
    fs::write(b.path().join("run-2/php.log"), "\u{1b}[31mnew\u{1b}[0m\r\n").unwrap();
    s.log_file = Some("run-*/php.log".into());
    b.app.reg.save(&s).unwrap();
    let l = b.app.logs(&s.id, 50).unwrap();
    assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["new"]);
}

#[test]
fn only_servers_with_the_switch_on_start_at_login() {
    let b = Sandbox::new();
    let (on, off) = (b.add("On", "sleep 60", None), b.add("Off", "sleep 60 # off", None));
    b.app.set_login(&on.id, true).unwrap();
    assert!(b.app.start_login().is_empty());
    until("it", || b.app.status(&on.id).unwrap().state == State::Running);
    assert_eq!(b.app.status(&off.id).unwrap().state, State::Stopped);
    let entry = b.path().join("autostart/traytya-servers.desktop");
    assert!(fs::read_to_string(&entry).unwrap().contains("traytya\" start-login"));
    b.app.set_login(&on.id, false).unwrap();
    assert!(!entry.exists(), "nothing is left to start");
}

#[test]
fn a_port_shared_by_registered_servers_is_named_after_the_one_that_runs() {
    let b = Sandbox::new();
    let port = free_port();
    let serve = format!("python3 -m http.server {port} --bind 127.0.0.1");
    let (one, two) = (b.add("One", &serve, Some(port)), b.path().join("two"));
    fs::create_dir(&two).unwrap();
    let two = b
        .app
        .reg
        .register(traytya::registry::Server {
            folder: two,
            id: String::new(),
            name: "Two".into(),
            ..one.clone()
        })
        .unwrap();
    b.app.start(&one.id, "you").unwrap();
    until("the port", || get(port).is_some());
    let st = b.app.status(&two.id).unwrap();
    assert_eq!((st.state, st.note), (State::Elsewhere, format!("Port {port} is used by One.")));
    assert!(st.take_over.is_none());
    assert_eq!(
        b.app.start(&two.id, "you").unwrap_err().to_string(),
        format!("Port {port} is already used by One. Stop that first.")
    );
    assert!(b.app.stop(&two.id).unwrap_err().to_string().contains("used by One"));
    assert!(get(port).is_some(), "stopping Two touched One");
}

#[test]
fn a_command_that_goes_on_in_the_background_keeps_running_and_stops_completely() {
    let b = Sandbox::new();
    let port = free_port();
    let s = b.add("Daemon", &format!("setsid -f python3 -m http.server {port} --bind 127.0.0.1"), Some(port));
    b.app.start(&s.id, "you").unwrap();
    until("the port", || b.app.status(&s.id).unwrap().state == State::Running);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(get(port).is_some(), "it was ended together with its first process");
    b.app.stop(&s.id).unwrap();
    assert!(get(port).is_none());
}

#[test]
fn a_crash_that_leaves_a_helper_behind_is_still_a_crash() {
    let b = Sandbox::new();
    let port = free_port();
    let s = b.add("Half", "sleep 60 & exit 7", Some(port));
    b.app.start(&s.id, "you").unwrap();
    until("the crash", || b.app.status(&s.id).unwrap().state == State::Crashed);
    assert!(b.app.status(&s.id).unwrap().note.starts_with("Stopped by itself with exit code 7."));
    let fixed = traytya::registry::Server {
        command: "sleep 61".into(),
        port: None,
        ..s.clone()
    };
    b.app.reg.save(&fixed).unwrap();
    b.app.start(&s.id, "you").unwrap();
    until("a clean start", || b.app.status(&s.id).unwrap().state == State::Running);
    assert_eq!(b.app.status(&s.id).unwrap().pids.len(), 1, "the old helper is still there");
}

#[test]
fn a_new_server_does_not_inherit_the_crash_of_a_removed_one() {
    let b = Sandbox::new();
    let s = b.add("Dev", "exit 7", None);
    b.app.start(&s.id, "you").unwrap();
    until("the crash", || b.app.status(&s.id).unwrap().state == State::Crashed);
    b.app.remove(&s.id).unwrap();
    let new = b.add("Dev", "sleep 60", None);
    assert_eq!((new.id == s.id, b.app.status(&new.id).unwrap().state), (true, State::Stopped));
}

#[test]
fn two_starts_at_the_same_moment_make_one_server() {
    let b = Sandbox::new();
    let s = b.add("Twice", "sleep 60", None);
    std::thread::scope(|sc| {
        let t: Vec<_> = (0..4).map(|_| sc.spawn(|| b.app.start(&s.id, "you"))).collect();
        for t in t {
            t.join().unwrap().unwrap();
        }
    });
    assert_eq!(b.app.status(&s.id).unwrap().pids.len(), 1);
}

#[test]
fn servers_on_other_addresses_get_an_address_that_works() {
    let b = Sandbox::new();
    for (name, bind, host) in [("Six", "::1", "localhost"), ("Odd", "127.0.0.2", "127.0.0.2")] {
        let port = free_port();
        let s = b.add(name, &format!("python3 -m http.server {port} --bind {bind}"), Some(port));
        b.app.start(&s.id, "you").unwrap();
        until(name, || b.app.status(&s.id).unwrap().state == State::Running);
        let st = b.app.status(&s.id).unwrap();
        assert_eq!(st.url, Some(format!("http://{host}:{port}")));
        assert_eq!(traytya::web::ask(st.site.as_deref().unwrap()).unwrap().status, 200);
        b.app.stop(&s.id).unwrap();
    }
}

#[test]
fn odd_names_folders_and_commands_work() {
    let b = Sandbox::new();
    let folder = b.path().join("-it's 100% \"$HOME\" [x]\nsecond");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("extra.log"), "from the file\n").unwrap();
    let mut s = b
        .app
        .reg
        .register(traytya::registry::Server {
            name: "--help\n%n 日本 $x".into(),
            folder: folder.clone(),
            command: "echo \"in [$PWD]\"\necho 'a\\b $q %h'; exec sleep 60".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!((s.name.as_str(), s.id.as_str()), ("--help %n 日本 $x", "help-n-x"));
    s.log_file = Some("*.log".into());
    b.app.reg.save(&s).unwrap();
    b.app.start(&s.id, "you").unwrap();
    until("its output", || b.app.logs(&s.id, 50).unwrap().iter().any(|l| l.text == "a\\b $q %h"));
    let l = b.app.logs(&s.id, 50).unwrap();
    assert!(l.iter().any(|l| l.text.starts_with("in [") && l.text.contains("100% \"$HOME\" [x]")), "{l:?}");
    assert_eq!(l.last().unwrap().text, "from the file");
}

#[test]
fn a_name_that_two_servers_have_needs_the_id() {
    let b = Sandbox::new();
    let one = b.add("Dev", "sleep 60", None);
    let other = b.path().join("other");
    fs::create_dir(&other).unwrap();
    let two = b.app.reg.register(traytya::registry::Server { folder: other, ..one.clone() }).unwrap();
    assert_ne!(one.id, two.id);
    assert!(b.app.stop("DEV").unwrap_err().to_string().contains("dev, dev-2"));
}

#[test]
fn a_computer_without_what_we_need_is_told_so() {
    let t = tempfile::tempdir().unwrap();
    assert!(traytya::platform::supported(t.path()).unwrap_err().to_string().contains("cgroup v2"));
    fs::write(t.path().join("cgroup.controllers"), "").unwrap();
    traytya::platform::supported(t.path()).unwrap();
    // No systemd for this user, as in some containers and over sudo.
    let b = Sandbox::new();
    let s = b.add("Site", "sleep 60", None);
    b.script("bin/systemctl", "#!/bin/sh\necho 'Failed to connect to bus: No medium found' >&2\nexit 1\n");
    for args in [&["overview"][..], &["list"], &["stop", &s.id], &["remove", &s.id]] {
        let o = with_tools(&b).args(args).output().unwrap();
        let why = String::from_utf8(o.stderr).unwrap();
        assert!(
            !o.status.success() && why.contains("systemd did not say") && why.contains("No medium found"),
            "{args:?}: {why}"
        );
    }
    assert!(b.app.reg.get(&s.id).is_ok(), "it was removed without knowing whether it runs");
    b.script("bin/systemctl", "#!/bin/sh\necho 'Invalid value: unix.' >&2\nexit 1\n");
    let o = with_tools(&b).arg("list").output().unwrap();
    assert!(String::from_utf8(o.stderr).unwrap().contains("needs systemd 251 or newer"));
}
