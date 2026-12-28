mod common;
use common::*;
use std::{collections::HashMap, fs, path::PathBuf, thread, time::Duration};
use traytya::{
    check::{Facts, Verdict, judge},
    command::{keep_settings, quote, suggest},
    kinds::{kind_of, off_limits, root_of},
    manager::State,
    platform::{desktop_entry, temp_in},
    proc::{Listen, Proc, Snapshot, main_port},
    registry::Server,
    scan::{What, launch_files},
};

fn p(pid: u32, ppid: u32, cmd: &str, exe: &str, group: &str) -> Proc {
    Proc {
        pid,
        ppid,
        mine: true,
        argv: cmd.split(' ').map(Into::into).collect(),
        exe: exe.into(),
        group: group.into(),
        cwd: "/home/me/site".into(),
        ..Default::default()
    }
}
fn snap(v: Vec<Proc>) -> Snapshot {
    Snapshot {
        procs: v.into_iter().map(|p| (p.pid, p)).collect(),
        ..Default::default()
    }
}

#[test]
fn the_start_of_a_server_is_found_above_the_process_that_listens() {
    let s = snap(vec![
        p(1, 0, "systemd --user", "/usr/lib/systemd/systemd", ""),
        p(2, 1, "konsole", "/usr/bin/konsole", ""),
        p(3, 2, "/usr/bin/fish", "/usr/bin/fish", ""),
        p(4, 3, "npm run dev", "/usr/bin/node", ""),
        p(5, 4, "sh -c vite", "/usr/bin/bash", ""),
        p(6, 5, "node vite", "/usr/bin/node", ""),
        p(20, 1, "claude", "/home/me/claude", ""),
        p(21, 20, "/bin/zsh -c bun\\ dev", "/usr/bin/zsh", ""),
        p(22, 21, "bun dev", "/home/me/.bun/bin/bun", ""),
        p(30, 2, "bash ./start.sh", "/usr/bin/bash", ""),
        p(31, 30, "php -S localhost:1", "/usr/bin/php", ""),
    ]);
    assert_eq!(root_of(&s, 6), 4, "npm, not the shell someone types in, and not only vite");
    assert_eq!(root_of(&s, 22), 22, "Claude's own shell is not part of the server");
    assert_eq!(root_of(&s, 31), 30, "a script is part of the server");
}

/// A desktop nobody has heard of, a terminal nobody has heard of, and a server in it.
fn odd_desktop() -> Snapshot {
    snap(vec![
        p(1, 0, "systemd --user", "/usr/lib/systemd/systemd", ""),
        p(2, 1, "-bash", "/usr/bin/bash", ""),
        p(3, 2, "/bin/sh /usr/bin/startx", "/usr/bin/bash", ""),
        p(4, 3, "xinit", "/usr/bin/xinit", ""),
        p(5, 4, "sh /home/me/.xinitrc", "/usr/bin/bash", ""),
        p(6, 5, "tinywm", "/usr/local/bin/tinywm", ""),
        p(7, 6, "myterm", "/usr/local/bin/myterm", ""),
        p(8, 7, "zsh -i", "/usr/bin/zsh", ""),
        p(9, 8, "npm run dev", "/usr/bin/node", ""),
        p(10, 9, "node vite", "/usr/bin/node", ""),
        p(20, 6, "node started-by-the-desktop.js", "/usr/bin/node", ""),
        p(21, 7, "bun dev", "/home/me/.bun/bin/bun", ""),
        p(22, 5, "php -S localhost:1", "/usr/bin/php", ""),
        p(30, 8, "make dev", "/usr/bin/make", ""),
        p(31, 30, "/home/me/site/target/debug/api", "/home/me/site/target/debug/api", ""),
        p(32, 31, "node worker.js", "/usr/bin/node", ""),
        p(40, 8, "bash -e ./start.sh", "/usr/bin/bash", ""),
        p(41, 40, "php -S localhost:2", "/usr/bin/php", ""),
        p(50, 7, "bash --init-file /x/integration.sh", "/usr/bin/bash", ""),
        p(51, 50, "node a.js", "/usr/bin/node", ""),
    ])
}

#[test]
fn a_terminal_or_desktop_is_never_taken_for_part_of_a_server() {
    let s = odd_desktop();
    assert_eq!(root_of(&s, 10), 9, "in an unknown terminal");
    assert_eq!(root_of(&s, 20), 20, "started by the desktop itself");
    assert_eq!(root_of(&s, 21), 21, "a terminal that runs a command without a shell");
    assert_eq!(root_of(&s, 22), 22, "started from the script that starts the desktop");
    assert_eq!(root_of(&s, 32), 30, "make and the project's own program are part of it");
    assert_eq!(root_of(&s, 41), 40, "a script with options is still a script");
    assert_eq!(root_of(&s, 51), 51, "an editor's terminal");
}

#[test]
fn what_would_take_the_desktop_or_ourselves_along_is_off_limits() {
    let me = std::process::id();
    let s = snap(vec![
        p(
            1,
            0,
            "/usr/lib/systemd/systemd --user",
            "/usr/lib/systemd/systemd",
            "/user.slice/user-1.slice/user@1.service/init.scope",
        ),
        p(2, 1, "node a.js", "/usr/bin/node", "/user.slice/tab.scope"),
        p(3, 2, "konsole", "/usr/bin/konsole", "/user.slice/tab.scope"),
        p(4, 1, "node b.js", "/usr/bin/node", "/user.slice/tab.scope"),
        p(me, 4, "traytya mcp", "/usr/bin/traytya", "/user.slice/tab.scope"),
        p(5, 1, "node c.js", "/usr/bin/node", "/system.slice/docker-0123.scope"),
        p(
            6,
            1,
            "node d.js",
            "/usr/bin/node",
            "/user.slice/user-1.slice/user@1.service/user.slice/libpod-0123.scope/container",
        ),
        p(8, 1, "node e.js", "/usr/bin/node", "/user.slice/tab.scope"),
    ]);
    let why = |root: u32| off_limits(&s, root, &s.tree(root));
    assert!(why(1).is_some(), "systemd listens for others");
    assert!(why(2).unwrap().contains("konsole"));
    assert!(why(4).unwrap().contains("this program"));
    assert!(why(5).unwrap().contains("container"));
    assert!(why(6).unwrap().contains("container"));
    assert_eq!(why(8), None);
}

#[test]
fn everything_gets_the_right_label() {
    let mut apps = HashMap::new();
    let (k, v) = desktop_entry(
        "[Desktop Entry]\nName=Vector\nExec=env A=1 /usr/bin/drawtool %U\nIcon=vec\n[Desktop Action x]\nName=Other\n",
        "org.vector",
    )
    .unwrap();
    assert_eq!((k.as_str(), v.name.as_str(), v.icon.as_str()), ("drawtool", "Vector", "vec"));
    apps.insert(k, v);
    let claude = "/user.slice/app-com.anthropic.Claude-1.scope";
    let kind = |cmd: &str, exe: &str, cg: &str| kind_of(&p(9, 1, cmd, exe, cg), "x", &apps).0;
    assert_eq!(kind("bun tests/try.ts", "/home/me/.bun/bin/bun", "/user.slice/tab(1).scope"), What::DevServer);
    assert_eq!(kind("python3.14 -m http.server", "/usr/bin/python3.14", claude), What::DevServer);
    assert_eq!(kind("./target/debug/api", "/home/me/api/target/debug/api", claude), What::DevServer);
    assert_eq!(kind("claude --args", "/home/me/.config/Claude/claude-code/2/claude", claude), What::Claude);
    assert_eq!(kind("drawtool", "/usr/bin/drawtool", claude), What::Application);
    assert_eq!(kind("node main.js", "/usr/bin/node", "/user.slice/app.slice/app-discord-3117.scope"), What::Application);
    assert_eq!(
        kind("sunshine", "/usr/bin/sunshine", "/app.slice/app-dev.lizardbyte.app.Sunshine.service"),
        What::Application
    );
    assert_eq!(kind("node hub.js", "/usr/bin/node", "/app.slice/my-hub.service"), What::Service);
    assert_eq!(kind_of(&p(9, 1, "node x/mcp/server.mjs", "/usr/bin/node", claude), "claude", &apps).0, What::Claude);
    // Desktops put their own name in front, and only escape what belongs to the application's id.
    assert_eq!(kind("node vite", "/usr/bin/node", "/app.slice/app-gnome-kitty-1234.scope"), What::DevServer);
    assert_eq!(kind("node vite", "/usr/bin/node", "/app.slice/app-Hyprland-foot-a1b2c3.scope"), What::DevServer);
    let chrome = kind_of(
        &p(9, 1, "chrome", "/opt/google/chrome/chrome", r"/app.slice/app-gnome-google\x2dchrome-77.scope"),
        "x",
        &apps,
    );
    assert_eq!((chrome.0, chrome.1.unwrap().id.as_str()), (What::Application, "google-chrome"));
    // In a terminal we do not know: it has a terminal, so somebody typed it.
    let typed = Proc {
        tty: true,
        ..p(9, 1, "node vite", "/usr/bin/node", "/app.slice/app-org.example.MyTerm-9.scope")
    };
    assert_eq!(kind_of(&typed, "zsh", &apps).0, What::DevServer);
}

#[test]
fn many_applications_behind_one_program_do_not_lend_it_their_name() {
    let of = |exec: &str, id: &str| desktop_entry(&format!("[Desktop Entry]\nName=N\nExec={exec}\n"), id).unwrap().0;
    assert_eq!(of("/usr/bin/flatpak run org.a.A", "org.a.A"), "org.a.A");
    assert_eq!(of("python3 /opt/tool/main.py", "tool"), "tool");
    assert_eq!(of("sh -c 'x'", "x"), "x");
    assert_eq!(of("\"/opt/My App/app\" %U", "my"), "app");
}

#[test]
fn an_address_never_leads_to_somebody_elses_server() {
    let on = |addr: &str, port: u16, pid: u32| Listen {
        addr: addr.parse().unwrap(),
        port,
        user: None,
        mine: false,
        pids: if pid == 0 { vec![] } else { vec![pid] },
    };
    let at = |v: Vec<Listen>| {
        Snapshot {
            listening: v,
            ..Default::default()
        }
        .site(3000, &[7])
    };
    assert_eq!(at(vec![on("127.0.0.1", 3000, 7)]).as_deref(), Some("http://localhost:3000"));
    assert_eq!(at(vec![on("::1", 3000, 7)]).as_deref(), Some("http://localhost:3000"));
    assert_eq!(at(vec![on("::", 3000, 7)]).as_deref(), Some("http://localhost:3000"));
    assert_eq!(at(vec![on("192.168.1.5", 3000, 7)]).as_deref(), Some("http://192.168.1.5:3000"));
    assert_eq!(at(vec![on("fd00::5", 3000, 7)]).as_deref(), Some("http://[fd00::5]:3000"));
    assert_eq!(at(vec![on("192.168.1.5", 3000, 7), on("127.0.0.1", 3000, 7)]).as_deref(), Some("http://localhost:3000"));
    // Someone else has the other half of localhost.
    assert_eq!(at(vec![on("127.0.0.1", 3000, 7), on("::1", 3000, 0)]).as_deref(), Some("http://127.0.0.1:3000"));
    assert_eq!(at(vec![on("0.0.0.0", 3000, 7), on("::1", 3000, 8)]).as_deref(), Some("http://127.0.0.1:3000"));
    assert_eq!(at(vec![on("::1", 3000, 7), on("0.0.0.0", 3000, 8)]).as_deref(), Some("http://[::1]:3000"));
    assert_eq!(at(vec![on("127.0.0.1", 3000, 8)]), None);
    assert_eq!(at(vec![on("127.0.0.1", 3306, 7)]), None);
}

#[test]
fn a_database_port_is_not_the_one_people_would_visit() {
    assert_eq!(main_port(&[3306, 8080], None, &["mariadbd --port=3306".into()]), Some(8080));
    assert_eq!(main_port(&[3306], None, &[]), Some(3306));
    assert_eq!(main_port(&[3306, 8080], Some(3306), &[]), Some(3306));
}

#[test]
fn only_the_real_tmp_is_temporary() {
    let t = |w: &str| temp_in(&[w.to_owned()]);
    assert_eq!(t("--datadir=/tmp/shop-1/data").as_deref(), Some("/tmp/shop-1"));
    assert_eq!(t("/tmp/a b").as_deref(), Some("/tmp/a"));
    assert_eq!(t("--datadir=/home/me/tmp/data"), None);
    assert_eq!(t("--datadir=/var/tmp/data"), None);
}

#[test]
fn the_command_is_safe_to_paste_and_prefers_the_project_script() {
    assert_eq!(
        quote(&["php".into(), "-S".into(), "localhost:1".into(), "it's a $b".into(), "".into()]),
        r"php -S localhost:1 'it'\''s a $b' ''"
    );
    let t = tempfile::tempdir().unwrap();
    fs::write(
        t.path().join("package.json"),
        r#"{"scripts":{"build":"astro build","try":"astro build && bun tests/try.ts","dev":"vite --port 5173"}}"#,
    )
    .unwrap();
    fs::write(t.path().join("bun.lock"), "").unwrap();
    let at = |argv: &[&str]| Proc {
        argv: argv.iter().map(|s| s.to_string()).collect(),
        cwd: t.path().into(),
        ..Default::default()
    };
    let s = suggest(&at(&["/home/me/.bun/bin/bun", "tests/try.ts"]));
    assert_eq!(
        (s.command.as_str(), s.exact.as_str(), s.also.as_deref()),
        ("bun run try", "/home/me/.bun/bin/bun tests/try.ts", Some("astro build"))
    );
    assert_eq!(suggest(&at(&["node", "/x/node_modules/.bin/vite", "--port", "5173"])).command, "bun run dev");
    assert_eq!(
        suggest(&at(&["node", "/x/node_modules/.bin/vite", "--port", "1"])).command,
        "node /x/node_modules/.bin/vite --port 1"
    );
    assert_eq!(suggest(&at(&["npm run dev"])).command, "npm run dev", "npm writes its command as one word");
}

#[test]
fn what_a_terminal_or_desktop_leaves_behind_is_not_kept() {
    let names = [
        "GNOME_TERMINAL_SCREEN",
        "VTE_VERSION",
        "KITTY_PID",
        "ALACRITTY_WINDOW_ID",
        "WEZTERM_PANE",
        "GHOSTTY_BIN_DIR",
        "TILIX_ID",
        "TMUX",
        "TMUX_PANE",
        "STY",
        "SWAYSOCK",
        "HYPRLAND_CMD",
        "KONSOLE_VERSION",
        "ZED_TERM",
        "CURSOR_TRACE_ID",
        "DISPLAY",
        "APPIMAGE",
    ];
    let mut now: HashMap<String, String> = names.map(|n| (n.into(), "x".into())).into();
    now.insert("DATABASE_URL".into(), "x".into());
    assert_eq!(keep_settings(&now, &HashMap::new()).into_keys().collect::<Vec<_>>(), ["DATABASE_URL"]);
}

#[test]
fn only_settings_that_matter_are_kept_and_never_claudes() {
    let m = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<HashMap<_, _>>();
    let now = m(&[
        ("PATH", "/a"),
        ("PORT", "3"),
        ("HOME", "/h"),
        ("CLAUDE_CODE_X", "1"),
        ("ANTHROPIC_API_KEY", "s"),
        ("KONSOLE_VERSION", "1"),
        ("npm_config_x", "1"),
        ("TERM", "x"),
        ("SHLVL", "2"),
        ("NODE_ENV", "test"),
        ("bad name", "1"),
    ]);
    let base = m(&[("PATH", "/a"), ("HOME", "/h")]);
    assert_eq!(keep_settings(&now, &base).into_keys().collect::<Vec<_>>(), ["NODE_ENV", "PORT"]);
}

fn fine() -> Facts {
    Facts {
        status: Some(200),
        millis: 3,
        folder_ok: true,
        program_ok: true,
        ..Default::default()
    }
}
#[test]
fn verdicts_name_the_worst_problem_and_say_why() {
    let v = |f: Facts| judge(&f);
    assert_eq!(v(fine()).verdict, Verdict::Safe);
    let j = v(Facts { connections: 2, ..fine() });
    assert_eq!((j.verdict, j.reasons[0].as_str()), (Verdict::Busy, "2 open connections. That can be a browser tab."));
    assert_eq!(v(Facts { cpu_percent: 80, ..fine() }).verdict, Verdict::Busy);
    assert_eq!(v(Facts { written: 1 << 20, ..fine() }).verdict, Verdict::Busy);
    let j = v(Facts {
        temp_database: Some("/tmp/shop-1".into()),
        connections: 1,
        ..fine()
    });
    assert_eq!(
        (j.verdict, j.reasons[0].as_str()),
        (Verdict::LosesData, "Its database is a temporary one in /tmp/shop-1. A restart starts it empty.")
    );
    assert_eq!(
        v(Facts {
            temp_files: Some("/tmp/x".into()),
            ..fine()
        })
        .verdict,
        Verdict::LosesData
    );
    assert_eq!(v(Facts { status: None, ..fine() }).verdict, Verdict::Check);
    assert_eq!(v(Facts { status: Some(500), ..fine() }).verdict, Verdict::Check);
    assert_eq!(v(Facts { folder_ok: false, ..fine() }).verdict, Verdict::Check);
    assert_eq!(v(Facts { program_ok: false, ..fine() }).verdict, Verdict::Check);
    assert_eq!(
        v(Facts {
            same_port: Some("Shop".into()),
            ..fine()
        })
        .verdict,
        Verdict::Check
    );
    assert_eq!(
        v(Facts {
            keeper: Some("pm2".into()),
            ..fine()
        })
        .verdict,
        Verdict::Check
    );
}

#[test]
fn servers_listed_in_projects_are_found() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path().join("Shop/.claude");
    fs::create_dir_all(&d).unwrap();
    fs::write(
        d.join("launch.json"),
        r#"{"configurations":[{"name":"dev","runtimeExecutable":"pnpm","runtimeArgs":["dev","--name","a b"],"port":5173},{"name":"attach","url":"http://localhost:9"}]}"#,
    )
    .unwrap();
    let nm = t.path().join("Shop/node_modules/x/.claude");
    fs::create_dir_all(&nm).unwrap();
    fs::copy(d.join("launch.json"), nm.join("launch.json")).unwrap();
    let f = launch_files(&[t.path().to_owned()]);
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].name.as_str(), f[0].command.as_str(), f[0].port), ("Shop", "pnpm dev --name 'a b'", Some(5173)));
    assert_eq!(f[0].folder, t.path().join("Shop"));
}

#[test]
fn a_running_server_is_adopted_without_missing_a_request_and_then_stops_cleanly() {
    let b = Sandbox::new();
    let port = free_port();
    b.family(port);
    outside(b.path(), "./family.sh", &[]);
    until("the outside server", || get(port).is_some());
    let found = b.app.scan(true).unwrap();
    let f = found.iter().find(|f| f.port == Some(port)).expect("not in the scan");
    assert_eq!((f.what, f.can_adopt), (What::DevServer, true));
    assert_eq!(f.folder, PathBuf::from(b.path()));
    assert_eq!(f.check.as_ref().unwrap().verdict, Verdict::Safe, "{:?}", f.check);

    let asking = thread::spawn(move || {
        (0..60)
            .filter(|_| {
                thread::sleep(Duration::from_millis(10));
                get(port).is_none()
            })
            .count()
    });
    let s = b.app.adopt(&f.key, "you").unwrap();
    assert_eq!(asking.join().unwrap(), 0, "requests failed during adoption");
    let st = b.app.status(&s.id).unwrap();
    assert_eq!((st.state, st.adopted, st.pids.len()), (State::Running, true, f.pids.len()));
    assert!(!b.app.scan(false).unwrap().iter().any(|f| f.port == Some(port)), "still listed as found");

    b.app.stop(&s.id).unwrap();
    assert!(get(port).is_none());
    assert!(!b.path().join("lock").exists());
    b.app.start(&s.id, "you").unwrap();
    until("its own start", || get(port).is_some());
    assert!(!b.app.status(&s.id).unwrap().adopted);
}

#[test]
fn restarting_into_traytya_brings_the_old_command_back_when_the_new_one_fails() {
    let b = Sandbox::new();
    let port = free_port();
    b.family(port);
    outside(b.path(), "./family.sh", &[]);
    until("the outside server", || get(port).is_some());
    let s = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    let mut broken = b.app.reg.get(&s.id).unwrap();
    broken.command = "echo 'cannot find module'; exit 3".into();
    b.app.reg.save(&broken).unwrap();
    let why = b.app.take_over(&s.id, "you", false, Duration::from_secs(10)).unwrap_err().to_string();
    assert!(why.contains("exit code 3") && why.contains("original command is running again"), "{why}");
    assert!(get(port).unwrap().contains("200"));
    assert!(b.app.reg.get(&s.id).unwrap().command.contains("family.sh"));
    assert!(!b.app.status(&s.id).unwrap().adopted);
}

#[test]
fn an_unsafe_restart_is_refused_until_someone_says_so() {
    let b = Sandbox::new();
    let file = Temp::new("scan");
    let port = free_port();
    b.script(
        "temp.sh",
        &format!(
            "#!/bin/bash\ntrap 'kill 0; exit 0' TERM\nexec 7>{}\npython3 -m http.server {port} --bind 127.0.0.1 &\nwait\n",
            file.0.display()
        ),
    );
    outside(b.path(), "./temp.sh", &[]);
    until("the outside server", || get(port).is_some());
    let s = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    let why = b.app.take_over(&s.id, "you", false, Duration::from_secs(10)).unwrap_err().to_string();
    assert!(why.contains("/tmp/traytya-test-"), "{why}");
    assert!(b.app.status(&s.id).unwrap().adopted, "it was touched anyway");
    b.app.take_over(&s.id, "you", true, Duration::from_secs(10)).unwrap();
    assert_eq!((get(port).is_some(), b.app.status(&s.id).unwrap().adopted), (true, false));
}

#[test]
fn what_is_not_mine_is_listed_but_cannot_be_adopted() {
    let b = Sandbox::new();
    let all = b.app.scan(false).unwrap();
    for f in all.iter().filter(|f| f.what == What::System) {
        assert!(!f.can_adopt && f.pids.is_empty());
        assert!(b.app.adopt(&f.key, "you").is_err());
    }
    let order: Vec<u8> = all.iter().map(|f| f.what as u8).collect();
    assert!(order.is_sorted(), "not sorted by relevance: {order:?}");
}

#[test]
fn a_second_server_of_the_same_folder_does_not_replace_the_first() {
    let b = Sandbox::new();
    let (first, second) = (free_port(), free_port());
    let name = b.path().file_name().unwrap().to_str().unwrap().to_owned();
    let serve = |p: u16| format!("python3 -m http.server {p} --bind 127.0.0.1");
    let one = b.add(&name, &serve(first), Some(first));
    b.app.start(&one.id, "you").unwrap();
    outside(b.path(), "python3", &["-m", "http.server", &second.to_string(), "--bind", "127.0.0.1"]);
    until("both", || get(first).is_some() && get(second).is_some());
    let two = b.app.adopt(&format!("port:{second}"), "you").unwrap();
    assert_ne!(one.id, two.id);
    assert_eq!((b.app.reg.get(&one.id).unwrap().port, two.port), (Some(first), Some(second)));
    b.app.stop(&two.id).unwrap();
    assert!(get(first).is_some() && get(second).is_none(), "the wrong one was stopped");
}

#[test]
fn one_that_was_removed_while_running_is_never_mistaken_for_a_later_server() {
    let b = Sandbox::new();
    let port = free_port();
    outside(b.path(), "python3", &["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    until("the outside server", || get(port).is_some());
    let s = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    b.app.remove(&s.id).unwrap();
    assert!(get(port).is_some());
    let other = b.path().join("other");
    fs::create_dir(&other).unwrap();
    let new = b
        .app
        .reg
        .register(Server {
            name: s.name.clone(),
            folder: other,
            command: "sleep 60".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!((new.id == s.id, b.app.status(&new.id).unwrap().state), (true, State::Stopped));
    b.app.stop(&new.id).unwrap();
    assert!(get(port).is_some(), "it was stopped under another server's name");
    // And it can be taken over again.
    let again = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    assert!(b.app.status(&again.id).unwrap().adopted);
}

#[test]
fn a_registered_server_started_by_hand_is_taken_over_as_itself() {
    let b = Sandbox::new();
    let port = free_port();
    let real = b.path().join("real");
    fs::create_dir(&real).unwrap();
    // The registered folder goes through a link, as home folders do on some systems.
    std::os::unix::fs::symlink(&real, b.path().join("link")).unwrap();
    let mut s = b.add("Mine", "sleep 60", Some(port));
    s.folder = b.path().join("link");
    b.app.reg.save(&s).unwrap();
    outside(&real, "python3", &["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    until("the outside server", || get(port).is_some());
    let o = b.app.overview(false).unwrap();
    let key = o.servers[0].take_over.clone().expect("not recognised");
    assert!(!o.found.iter().any(|f| f.port == Some(port)));
    assert_eq!(b.app.adopt(&key, "you").unwrap().id, s.id);
    assert_eq!(b.app.reg.get(&s.id).unwrap().command, "sleep 60", "its saved command was replaced");
    assert!(b.app.status(&s.id).unwrap().adopted);
}

#[test]
fn two_programs_on_one_port_have_keys_of_their_own() {
    let b = Sandbox::new();
    let port = free_port();
    for (dir, bind) in [("four", "127.0.0.1"), ("six", "::1")] {
        fs::create_dir(b.path().join(dir)).unwrap();
        outside(&b.path().join(dir), "python3", &["-m", "http.server", &port.to_string(), "--bind", bind]);
    }
    let both = || b.app.scan(false).unwrap().into_iter().filter(|f| f.port == Some(port)).collect::<Vec<_>>();
    until("both", || both().len() == 2);
    let f = both();
    assert_ne!(f[0].key, f[1].key);
    let six = f.iter().find(|f| f.name == "six").unwrap();
    assert_eq!(six.url, Some(format!("http://[::1]:{port}")));
    let s = b.app.adopt(&six.key, "you").unwrap();
    assert_eq!(s.folder, b.path().join("six"));
    b.app.stop(&s.id).unwrap();
    assert!(get(port).is_some(), "the other one was stopped");
}

#[test]
fn a_folder_that_is_not_proper_text_does_not_spoil_the_scan() {
    use std::os::unix::ffi::OsStrExt;
    let b = Sandbox::new();
    let port = free_port();
    let odd = b.path().join(std::ffi::OsStr::from_bytes(b"odd\xff"));
    fs::create_dir(&odd).unwrap();
    outside(&odd, "python3", &["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    until("the outside server", || get(port).is_some());
    let o = b.app.overview(false).unwrap();
    assert!(serde_json::to_string(&o).unwrap().contains(&format!("port:{port}")));
    let why = b.app.adopt(&format!("port:{port}"), "you").unwrap_err();
    assert!(format!("{why:#}").contains("can't be saved"), "{why:#}");
    assert!(b.app.reg.all().is_empty());
}

#[test]
fn a_project_whose_port_is_in_use_is_not_offered() {
    let b = Sandbox::new();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (busy, free) = (l.local_addr().unwrap().port(), free_port());
    for (dir, port) in [("a", busy), ("b", free), ("c", free)] {
        let d = b.path().join("code").join(dir).join(".claude");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("launch.json"),
            format!(r#"{{"configurations":[{{"name":"dev","runtimeExecutable":"bun","port":{port}}}]}}"#),
        )
        .unwrap();
    }
    fs::create_dir_all(&b.app.reg.paths.config).unwrap();
    fs::write(b.app.reg.paths.config.join("settings.toml"), format!("projects = [{:?}]\n", b.path().join("code"))).unwrap();
    let names: Vec<String> = b.app.projects().unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["b", "c"], "two projects may be set up for the same port");
}

#[test]
fn a_mistake_in_the_settings_stops_the_scan_instead_of_forgetting_what_to_skip() {
    let b = Sandbox::new();
    fs::create_dir_all(&b.app.reg.paths.config).unwrap();
    fs::write(b.app.reg.paths.config.join("settings.toml"), "skip_folders = /srv\n").unwrap();
    let why = format!("{:#}", b.app.scan(true).err().unwrap());
    assert!(why.contains("settings.toml has a mistake"), "{why}");
}

#[test]
fn a_stop_during_a_takeover_is_refused_instead_of_undone() {
    let b = Sandbox::new();
    let port = free_port();
    outside(b.path(), "python3", &["-m", "http.server", &port.to_string(), "--bind", "127.0.0.1"]);
    until("the outside server", || get(port).is_some());
    let mut s = b.app.adopt(&format!("port:{port}"), "you").unwrap();
    s.command = format!("sleep 6; {}", s.command);
    b.app.reg.save(&s).unwrap();
    thread::scope(|sc| {
        let t = sc.spawn(|| b.app.take_over(&s.id, "you", true, Duration::from_secs(20)));
        until("the restart", || get(port).is_none());
        let why = b.app.stop(&s.id).unwrap_err().to_string();
        assert!(why.contains("Try again when that is done"), "{why}");
        assert_eq!(t.join().unwrap().unwrap().state, State::Running);
    });
    b.app.stop(&s.id).unwrap();
}
