mod common;
use common::*;
use serde_json::{Value, json};
use std::{fs, process::Command};
use traytya::{
    docker::parse,
    registry::{Kind, Server},
};

#[test]
fn a_container_shows_every_port_and_visits_the_right_one() {
    let j = r#"[{"Name":"/shop","State":{"Running":true},"Config":{"Image":"shop:1"},
        "HostConfig":{"PortBindings":{"3306/tcp":[{"HostIp":"","HostPort":"3307"}],"80/tcp":[{"HostIp":"192.168.1.5","HostPort":"8000"}],"53/udp":[{"HostIp":"","HostPort":"53"}],"443/tcp":[{"HostIp":"","HostPort":""}]}},
        "NetworkSettings":{"Ports":{"443/tcp":[{"HostIp":"0.0.0.0","HostPort":"49153"}],"80/tcp":[{"HostIp":"192.168.1.5","HostPort":"8000"}],"9/tcp":null}}},
        {"Name":"/bare","State":{"Running":true,"Restarting":true},"Config":{},"HostConfig":{"PortBindings":null}}]"#;
    let c = parse(j);
    let (bare, shop) = (&c[0], &c[1]);
    assert_eq!((shop.port, shop.url().as_deref()), (Some(8000), Some("http://192.168.1.5:8000")));
    assert_eq!(shop.ports, [8000, 49153, 3307]);
    assert_eq!((bare.port, bare.failing), (None, true));
    assert!(parse("no such thing").is_empty());
}

/// A `docker` that keeps its one container in a file, and a systemd that says Docker is on.
/// The computer's real Docker is never asked.
fn with_docker(b: &Sandbox) -> Command {
    let state = b.path().join("box");
    b.script(
        "bin/docker",
        &format!(
            r#"#!/bin/sh
echo "$*" >> {0}.calls
case "$1" in
  ps) echo 0123; echo 4567;;
  inspect) echo "[{{\"Name\":\"/box\",\"State\":{{\"Running\":$(cat {0}),\"ExitCode\":0}},\"Config\":{{\"Image\":\"img\"}},\"HostConfig\":{{\"PortBindings\":null}}}}]"
    echo 'no such object: 4567' >&2; exit 1;;
  stop) echo false > {0};;
  start) echo true > {0};;
  logs) echo '2026-01-01T00:00:00.5Z to stdout'; echo '2026-01-01T00:00:00.6Z to stderr' >&2;;
esac
"#,
            state.display()
        ),
    );
    b.script(
        "bin/systemctl",
        "#!/bin/sh\ncase \"$*\" in *docker.service*) exit 0;; *) PATH=${PATH#*:} exec systemctl \"$@\";; esac\n",
    );
    if !state.exists() {
        fs::write(&state, "true\n").unwrap();
    }
    with_tools(b)
}

#[test]
fn a_container_is_adopted_restarted_and_read_only_through_docker() {
    let b = Sandbox::new();
    let run = |args: &[&str]| feed(with_docker(&b).args(args), "");
    let o: Value = serde_json::from_str(&ok(run(&["overview"]))).unwrap();
    let f = o["found"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "container:box")
        .expect("one missing container hid the others");
    assert_eq!((&f["running"], &f["can_adopt"]), (&json!(true), &json!(true)));
    assert_eq!(ok(run(&["adopt", "container:box"])).trim(), "box");
    fs::write(b.path().join("box.calls"), "").unwrap();
    assert!(ok(run(&["restart", "box"])).contains("running"));
    let calls = fs::read_to_string(b.path().join("box.calls")).unwrap();
    let did: Vec<&str> = calls.lines().filter(|l| l.starts_with("st")).collect();
    assert_eq!(did, ["stop -t 30 box", "start box"]);
    assert_eq!(ok(run(&["logs", "box"])), "to stdout\nto stderr\n");
    assert!(String::from_utf8(run(&["check", "box"]).stderr).unwrap().contains("is a container"));
    ok(run(&["stop", "box"]));
    let o: Value = serde_json::from_str(&ok(run(&["overview"]))).unwrap();
    assert_eq!(o["servers"][0]["state"], "stopped");
    ok(run(&["remove", "box"]));
}

/// A one-time helper answers nothing, so it must not look like a server somebody runs.
#[test]
fn a_container_that_nothing_can_reach_is_listed_apart_and_still_adoptable() {
    let b = Sandbox::new();
    let mut run = with_docker(&b);
    let one = |name: &str, host: Value, open: Value| json!({"Name": format!("/{name}"), "State": {"Running": true}, "Config": {"Image": "img"}, "HostConfig": host, "NetworkSettings": {"Ports": open}});
    let all = json!([
        one("helper", json!({"NetworkMode": "bridge"}), json!({"80/tcp": null})),
        one("web", json!({"NetworkMode": "bridge"}), json!({"80/tcp": [{"HostIp": "", "HostPort": "8099"}]})),
        // It uses the computer's own ports, and Docker does not know which.
        one("shares", json!({"NetworkMode": "host"}), json!({})),
        one("game", json!({"PortBindings": {"19132/udp": [{"HostIp": "", "HostPort": "19132"}]}}), json!({})),
    ]);
    fs::write(b.path().join("all.json"), all.to_string()).unwrap();
    b.script(
        "bin/docker",
        &format!("#!/bin/sh\ncase $1 in ps) echo 1;; inspect) cat {}/all.json;; esac\n", b.path().display()),
    );
    let o: Value = serde_json::from_str(&ok(run.arg("overview").output().unwrap())).unwrap();
    let kinds: Vec<_> = o["found"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["label"] == "Container")
        .map(|f| (f["name"].as_str().unwrap(), f["what"].as_str().unwrap(), f["can_adopt"] == true))
        .collect();
    assert_eq!(
        kinds,
        [
            ("game", "container", true),
            ("shares", "container", true),
            ("web", "container", true),
            ("helper", "quiet_container", true)
        ]
    );
}

#[test]
fn without_docker_containers_are_simply_not_there() {
    let b = Sandbox::new();
    let c = Server {
        name: "Box".into(),
        kind: Kind::Container,
        command: "box".into(),
        ..Default::default()
    };
    b.app.reg.register(c).unwrap();
    // Only what is in this folder can be found, and docker is not.
    for tool in ["systemctl", "busctl", "systemd-run"] {
        b.script(
            &format!("bin/{tool}"),
            &format!("#!/bin/sh\ncase \"$*\" in *docker.service*) exit 4;; *) exec /usr/bin/{tool} \"$@\";; esac\n"),
        );
    }
    let run = |args: &[&str]| feed(program(&b).env("PATH", b.path().join("bin")).args(args), "");
    let o: Value = serde_json::from_str(&ok(run(&["overview"]))).unwrap();
    assert_eq!(o["servers"][0]["state"], "stopped");
    assert!(o["servers"][0]["note"].as_str().unwrap().starts_with("Docker is not running"));
    let why = String::from_utf8(run(&["start", "box"]).stderr).unwrap();
    assert!(why.contains("Docker is not installed"), "{why}");
}
