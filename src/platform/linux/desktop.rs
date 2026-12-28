//! The desktop's files: installed applications, and what starts at login.
use super::files::home;
use crate::{
    kinds::{AppInfo, SHELLS, is_tool},
    registry::write_whole,
};
use anyhow::Result;
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
};

/// Terminals and parts of a desktop: a server started from one is not part of it.
#[rustfmt::skip]
pub const DESKTOP_PROGRAMS: &[&str] = &[
    "systemd", "init", "login", "sshd", "sshd-session", "mosh-server", "tmux", "screen", "zellij",
    "konsole", "yakuake", "kitty", "foot", "footclient", "gnome-terminal", "gnome-terminal-server", "ptyxis", "ptyxis-agent", "kgx", "tilix", "xterm", "uxterm", "urxvt", "st", "xfce4-terminal",
    "mate-terminal", "lxterminal", "qterminal", "terminator", "guake", "tilda", "terminology", "deepin-terminal", "cosmic-term", "cosmicterm", "blackbox",
    "plasmashell", "krunner", "dolphin", "kwin_wayland", "kwin_x11", "gnome-shell", "nautilus", "cinnamon", "nemo", "xfce4-panel", "xfdesktop", "thunar", "sway", "hyprland", "niri", "i3",
];
/// Scripts that start a whole desktop.
pub const SESSION_SCRIPTS: &[&str] = &["xinitrc", "xsession", "xprofile", "xsessionrc", "startx"];

/// Installed for everybody, so not something from a project.
pub fn is_system_program(exe: &Path) -> bool {
    ["/usr", "/opt", "/app", "/nix", "/gnu", "/snap"].iter().any(|d| exe.starts_with(d))
}

/// The program's file name, and how the application calls itself.
pub fn desktop_entry(text: &str, id: &str) -> Option<(String, AppInfo)> {
    let main = text.split("\n[").next()?;
    let v = |k: &str| main.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or_default().trim().to_owned();
    let exec = v("Exec");
    let program = match exec.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => exec.split_whitespace().find(|w| *w != "env" && !w.contains('='))?,
    };
    let program = program.rsplit('/').next()?;
    // Many applications share these, so the program says nothing about which one it is.
    let shared = is_tool(program) || SHELLS.contains(&program) || matches!(program, "flatpak" | "snap");
    let key = if shared { id } else { program }.to_owned();
    (!v("Name").is_empty()).then(|| {
        (
            key,
            AppInfo {
                id: id.into(),
                name: v("Name"),
                icon: v("Icon"),
            },
        )
    })
}

/// Where menu entries are, least important first.
fn entry_folders() -> Vec<PathBuf> {
    let own = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"));
    let shared = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut v: Vec<PathBuf> = vec!["/var/lib/snapd/desktop".into(), "/var/lib/flatpak/exports/share".into(), own.join("flatpak/exports/share")];
    v.extend(env::split_paths(&shared).collect::<Vec<_>>().into_iter().rev());
    v.push(own);
    v.into_iter().map(|d| d.join("applications")).collect()
}

pub fn applications() -> HashMap<String, AppInfo> {
    let mut m = HashMap::new();
    // The later ones win, like in the menu.
    for dir in entry_folders() {
        let mut files: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "desktop"))
            .collect();
        files.sort();
        for f in files {
            let id = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if let Some((k, v)) = fs::read_to_string(&f).ok().and_then(|t| desktop_entry(&t, &id)) {
                m.insert(k, v);
            }
        }
    }
    m
}

/// Desktops start what is in the autostart folder, so one entry there covers all switches.
pub fn set_login_entry(folder: &Path, exe: &Path, on: bool) -> Result<()> {
    let f = folder.join("traytya-servers.desktop");
    if !on {
        return if fs::symlink_metadata(&f).is_ok() { Ok(fs::remove_file(f)?) } else { Ok(()) };
    }
    let exe = desktop_quote(&exe.to_string_lossy());
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=TrayTya servers\nComment=Starts the servers that are switched on for login\nExec={exe} start-login\nIcon=traytya\nNoDisplay=true\nX-KDE-autostart-phase=2\n"
    );
    fs::create_dir_all(folder)?;
    write_whole(&f, text.as_bytes())
}

/// One word of an `Exec` line. Quoted first, then escaped again as text.
fn desktop_quote(word: &str) -> String {
    let mut q = String::new();
    for c in word.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    format!("\"{}\"", q.replace('\\', r"\\").replace('%', "%%"))
}
