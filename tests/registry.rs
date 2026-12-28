use std::{fs, os::unix::fs::PermissionsExt, path::Path};
use traytya::registry::{Paths, Registry, Server, slug};

fn setup() -> (tempfile::TempDir, Registry) {
    let t = tempfile::tempdir().unwrap();
    let r = Registry::new(Paths::under(t.path()));
    (t, r)
}
fn server(name: &str, folder: &Path, port: u16) -> Server {
    Server {
        name: name.into(),
        folder: folder.into(),
        command: "echo hi".into(),
        port: Some(port),
        ..Default::default()
    }
}

#[test]
fn slugs_are_safe_unit_names() {
    assert_eq!(slug("Garden site"), "garden-site");
    assert_eq!(slug("  Bo's \"App\" / 2.0 "), "bo-s-app-2-0");
    assert_eq!(slug("日本"), "server");
}

#[test]
fn a_server_comes_back_as_it_was_saved_and_only_i_can_read_it() {
    let (t, r) = setup();
    let folder = t.path().join("it's a \"folder\"");
    fs::create_dir(&folder).unwrap();
    let mut s = server("My site", &folder, 4000);
    s.command = "bun run dev -- --title \"a 'b' c\"".into();
    s.env.insert("SECRET".into(), "a=b\nc".into());
    let saved = r.register(s).unwrap();
    assert_eq!(saved.id, "my-site");
    assert_eq!(r.get("my-site").unwrap(), saved);
    let mode = fs::metadata(r.paths.servers().join("my-site.toml")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn registering_the_same_server_again_updates_it_and_keeps_the_switches() {
    let (t, r) = setup();
    let first = r.register(server("Site", t.path(), 4000)).unwrap();
    r.set_login(&first.id, true).unwrap();
    let mut again = server("Site renamed", t.path(), 4000);
    again.command = "echo new".into();
    let s = r.register(again).unwrap();
    assert_eq!((s.id.as_str(), s.name.as_str(), s.command.as_str(), s.login), ("site", "Site renamed", "echo new", true));
    assert_eq!(r.all().len(), 1);
}

#[test]
fn two_servers_with_the_same_name_in_different_folders_both_stay() {
    let (t, r) = setup();
    let (a, b) = (t.path().join("a"), t.path().join("b"));
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    r.register(server("dev", &a, 1)).unwrap();
    assert_eq!(r.register(server("dev", &b, 2)).unwrap().id, "dev-2");
}

#[test]
fn nonsense_is_refused_with_a_plain_reason() {
    let (t, r) = setup();
    let why = |s: Server| r.register(s).unwrap_err().to_string();
    assert_eq!(why(server(" ", t.path(), 1)), "Give the server a name.");
    assert_eq!(why(server("x", Path::new("/no/such"), 1)), "There is no folder at /no/such.");
    assert_eq!(why(server("x", t.path(), 0)), "0 is not a port.");
    let mut s = server("x", t.path(), 1);
    s.command = String::new();
    assert_eq!(why(s), "Give the command that starts the server.");
    assert_eq!(r.get("../x").unwrap_err().to_string(), "There is no server called \"../x\".");
}

#[test]
fn one_broken_file_does_not_hide_the_others() {
    let (t, r) = setup();
    r.register(server("good", t.path(), 1)).unwrap();
    fs::write(r.paths.servers().join("bad.toml"), "nope = [").unwrap();
    assert_eq!(r.all().len(), 1);
}

#[test]
fn a_server_can_be_found_by_name_and_removed() {
    let (t, r) = setup();
    r.register(server("My site", t.path(), 1)).unwrap();
    assert_eq!(r.get("my SITE").unwrap().id, "my-site");
    r.remove("my-site").unwrap();
    assert!(r.all().is_empty());
}
