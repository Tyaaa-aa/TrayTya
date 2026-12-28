mod common;
use common::*;
use std::{fs, os::unix::fs::MetadataExt, path::Path};
use traytya::platform::{is_passing, keep_program};

#[test]
fn a_program_that_will_be_gone_later_is_recognised() {
    let mounted = Some(Path::new("/tmp/.mount_TrayTyAbc"));
    assert!(is_passing(Path::new("/tmp/.mount_TrayTyAbc/usr/bin/traytya"), mounted));
    assert!(is_passing(Path::new("/data/unpacked/usr/bin/traytya"), Some(Path::new("/data/unpacked"))));
    assert!(is_passing(Path::new("/run/user/1000/x/traytya"), None));
    // Started from a terminal in somebody else's AppImage.
    assert!(!is_passing(Path::new("/home/me/.local/bin/traytya"), Some(Path::new("/tmp/.mount_Editor"))));
    assert!(!is_passing(Path::new("/usr/bin/traytya"), None));
    assert!(!is_passing(Path::new("/home/me/tmp/traytya"), None));
}

#[test]
fn the_copy_is_private_and_only_replaced_when_it_differs() {
    let b = Sandbox::new();
    let (exe, bin) = (b.path().join("new"), b.path().join("data/bin"));
    let id = |p: &Path| fs::metadata(p).unwrap().ino();
    fs::write(&exe, "one").unwrap();
    let to = keep_program(&exe, &bin).unwrap();
    let first = id(&to);
    assert_eq!(fs::metadata(&to).unwrap().mode() & 0o777, 0o700);
    keep_program(&exe, &bin).unwrap();
    assert_eq!(id(&to), first);
    fs::write(&exe, "two").unwrap();
    keep_program(&exe, &bin).unwrap();
    assert_eq!(fs::read_to_string(&to).unwrap(), "two");
    assert_eq!(fs::read_dir(&bin).unwrap().count(), 1, "something was left behind");
    // A link is replaced and not followed.
    let other = b.path().join("other");
    fs::write(&other, "two").unwrap();
    fs::remove_file(&to).unwrap();
    std::os::unix::fs::symlink(&other, &to).unwrap();
    keep_program(&exe, &bin).unwrap();
    assert!(fs::symlink_metadata(&to).unwrap().is_file());
}

#[test]
fn servers_and_login_do_not_depend_on_a_mounted_appimage() {
    let b = Sandbox::new();
    let mount = b.path().join("mount");
    fs::create_dir(&mount).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_traytya"), mount.join("traytya")).unwrap();
    let s = b.add("Shop", "sleep 60", None);
    let run = |args: &[&str]| {
        let mut c = std::process::Command::new(mount.join("traytya"));
        c.env("TRAYTYA_HOME", b.path()).env("TRAYTYA_PREFIX", &b.app.prefix);
        ok(c.env("APPIMAGE", "/x/TrayTya.AppImage").env("APPDIR", &mount).args(args).output().unwrap());
    };
    run(&["login", &s.id, "on"]);
    run(&["start", &s.id, "--wait", "3"]);
    let copy = b.path().join("data/bin/traytya");
    let entry = fs::read_to_string(b.path().join("autostart/traytya-servers.desktop")).unwrap();
    assert!(
        entry.contains(&format!("Exec={} start-login", copy.display())) || entry.contains(&format!("Exec=\"{}\" start-login", copy.display())),
        "{entry}"
    );
    fs::remove_dir_all(&mount).unwrap();
    let o = std::process::Command::new("systemctl")
        .args(["--user", "show", "-p", "ExecStart", &format!("{}-{}.service", b.app.prefix, s.id)])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&o.stdout).contains(copy.to_str().unwrap()));
}
