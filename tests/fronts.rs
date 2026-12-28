//! The command line and the MCP, as real programs.
mod common;
use common::*;
use serde_json::{Value, json};

#[test]
fn claude_can_do_the_whole_round_and_the_server_outlives_the_session() {
    let b = Sandbox::new();
    let port = free_port();
    let command = b.family(port);
    let mut m = Mcp::new(&b);
    let names: Vec<String> = m.ask("tools/list", json!({}))["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["list", "scan", "register", "adopt", "start", "stop", "restart", "logs"]);

    let (t, bad) = m.call("register", json!({"name": "Family", "folder": b.path(), "command": command, "port": port}));
    assert!(!bad && t.contains("family"), "{t}");
    let (t, bad) = m.call("start", json!({"id": "family"}));
    assert!(!bad && t.contains("running") && t.contains(&format!("http://localhost:{port}")), "{t}");
    drop(m);
    assert!(get(port).unwrap().contains("200"), "it stopped with the session");

    let mut other = Mcp::new(&b);
    let (t, _) = other.call("list", json!({}));
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!((v[0]["id"].as_str(), v[0]["state"].as_str()), (Some("family"), Some("running")));
    let (t, _) = other.call("logs", json!({"id": "family", "lines": 20}));
    assert!(t.contains("hello from the server"), "{t}");
    let (t, bad) = other.call("stop", json!({"id": "family"}));
    assert!(bad && t.contains("user_asked"), "another session's server was stopped: {t}");
    let (t, bad) = other.call("stop", json!({"id": "family", "user_asked": true}));
    assert!(!bad, "{t}");
    assert!(get(port).is_none());
}

#[test]
fn claude_is_told_why_a_start_failed() {
    let b = Sandbox::new();
    let mut m = Mcp::new(&b);
    m.call("register", json!({"name": "Bad", "folder": b.path(), "command": "echo 'port missing'; exit 4"}));
    let (t, bad) = m.call("start", json!({"id": "bad"}));
    assert!(bad && t.contains("exit code 4") && t.contains("port missing"), "{t}");
    let (t, bad) = m.call("start", json!({"id": "nope"}));
    assert!(bad && t.contains("There is no server called"), "{t}");
    let (t, bad) = m.call("register", json!({"name": "x"}));
    assert!(bad && t.contains("folder"), "{t}");
    assert_eq!(m.ask("no/such", json!({}))["error"]["code"], -32601);
}

#[test]
fn claude_may_not_force_an_unsafe_restart() {
    let b = Sandbox::new();
    let port = free_port();
    let file = Temp::new("mcp");
    b.script(
        "temp.sh",
        &format!("#!/bin/bash\nexec 7>{}\nexec python3 -m http.server {port} --bind 127.0.0.1\n", file.0.display()),
    );
    outside(b.path(), "./temp.sh", &[]);
    until("the outside server", || get(port).is_some());
    let mut m = Mcp::new(&b);
    let (t, bad) = m.call("adopt", json!({"key": format!("port:{port}")}));
    assert!(!bad, "{t}");
    let id = b.app.reg.all()[0].id.clone();
    let (t, bad) = m.call("restart", json!({"id": id, "anyway": true, "user_asked": true}));
    assert!(bad && t.contains("window"), "{t}");
    assert!(b.app.status(&id).unwrap().adopted);
}

#[test]
fn the_command_line_and_the_window_see_the_same_thing() {
    let b = Sandbox::new();
    let port = free_port();
    let form = json!({"name": "Shop", "folder": b.path(), "command": b.family(port), "port": port, "log_file": ""});
    let s: Value = serde_json::from_str(&ok(cli(&b, &["save"], &form.to_string()))).unwrap();
    assert_eq!(s["id"], "shop");
    ok(cli(&b, &["login", "shop", "on"], ""));
    let edit = json!({"id": "shop", "name": "Shop two", "folder": b.path(), "command": "./family.sh", "port": port});
    ok(cli(&b, &["save"], &edit.to_string()));
    ok(cli(&b, &["start", "shop", "--wait", "10"], ""));
    let o: Value = serde_json::from_str(&ok(cli(&b, &["overview"], ""))).unwrap();
    let r = &o["servers"][0];
    assert_eq!(
        (r["id"].as_str(), r["name"].as_str(), r["state"].as_str(), r["login"].as_bool()),
        (Some("shop"), Some("Shop two"), Some("running"), Some(true))
    );
    let refused = cli(&b, &["remove", "shop"], "");
    assert!(!refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("Stop it first"));
    ok(cli(&b, &["stop", "shop"], ""));
    ok(cli(&b, &["remove", "shop"], ""));
    assert!(b.app.reg.all().is_empty());
}

#[test]
fn saving_without_an_icon_keeps_it_and_an_empty_one_clears_it() {
    let b = Sandbox::new();
    let icon = b.path().join("own.svg");
    std::fs::write(&icon, "<svg/>").unwrap();
    let form = |more: Value| {
        let mut v = json!({"id": "shop", "name": "Shop", "folder": b.path(), "command": "sleep 60", "port": null, "url": "", "log_file": ""});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v.to_string()
    };
    ok(cli(&b, &["save"], &form(json!({"id": "", "icon": icon, "log_file": "a.log"}))));
    let now = || b.app.reg.get("shop").unwrap();
    assert_eq!(now().icon.as_ref(), Some(&icon));
    ok(cli(&b, &["save"], &form(json!({"name": "New name"}))));
    assert_eq!((now().name.as_str(), now().icon.as_ref(), now().log_file), ("New name", Some(&icon), None));
    ok(cli(&b, &["save"], &form(json!({"icon": ""}))));
    assert_eq!(now().icon, None);
}
