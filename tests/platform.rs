use std::{fs, path::Path};

#[test]
fn only_the_platform_module_knows_the_operating_system() {
    let words = [
        "/proc",
        "systemctl",
        "systemd",
        "cgroup",
        "XDG_",
        "journalctl",
        "\"/tmp",
        "\"/usr",
        "/bin/sh",
        "std::os::",
        "rustix",
    ];
    for f in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap() {
        let f = f.unwrap().path();
        if f.is_dir() {
            continue;
        }
        let text = fs::read_to_string(&f).unwrap();
        let found: Vec<_> = words.iter().filter(|w| text.contains(**w)).collect();
        assert!(found.is_empty(), "{} mentions {found:?}", f.display());
    }
}
