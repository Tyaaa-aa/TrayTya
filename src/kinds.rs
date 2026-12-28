//! What a process is, where its server begins, and what must never be taken over.
use crate::{
    platform::{DESKTOP_PROGRAMS, SESSION_SCRIPTS, app_of, in_container, is_system_program, kept_by},
    proc::{Proc, Snapshot},
    scan::What,
};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct AppInfo {
    pub id: String,
    pub name: String,
    pub icon: String,
}

pub(crate) const SHELLS: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "ksh", "busybox"];
const WRAPPERS: &[&str] = &["setsid", "timeout", "nohup", "script", "nice", "ionice", "stdbuf"];
/// Terminals, editors and assistants: a server started from one is not part of it. The system's own are in `platform`.
#[rustfmt::skip]
const HOSTS: &[&str] = &[
    "alacritty", "wezterm", "wezterm-gui", "ghostty", "rio", "warp", "warp-terminal", "tabby",
    "electron", "code", "code-oss", "code-insiders", "codium", "vscodium", "cursor", "windsurf", "zed", "zed-editor", "kate", "sublime_text", "vim", "nvim", "emacs",
    "idea", "webstorm", "phpstorm", "pycharm", "goland", "rubymine", "clion", "rider", "rustrover", "studio",
    "claude", "claude-desktop", "codex", "gemini", "opencode",
];
/// Too common as a program's name, but clear as the end of an application's id.
const HOST_IDS: &[&str] = &["terminal", "console"];
#[rustfmt::skip]
const TOOLS: &[&str] = &[
    "node", "nodejs", "bun", "deno", "php", "php-cgi", "php-fpm", "frankenphp", "python", "ruby", "java", "perl", "go", "cargo", "dotnet", "beam.smp", "hugo", "caddy", "nginx", "httpd", "uvicorn", "gunicorn",
    "esbuild", "vite", "workerd",
];
/// They start servers for a project, so a server's start can be found above them.
#[rustfmt::skip]
const RUNNERS: &[&str] = &[
    "npm", "npx", "pnpm", "yarn", "bunx", "turbo", "make", "gmake", "just", "task", "mise", "direnv", "watchexec", "entr", "air", "uv", "uvx", "poetry", "pipenv", "pdm", "hatch", "bundle", "composer",
    "symfony", "gradle", "mvn", "foreman", "goreman", "hivemind", "overmind", "honcho",
];

pub(crate) fn is_tool(name: &str) -> bool {
    // `python3.14` and `php8.3` are python and php.
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    TOOLS.contains(&plain) || TOOLS.contains(&name)
}

fn is_host_name(name: &str) -> bool {
    let name = name.to_lowercase();
    HOSTS.contains(&name.as_str()) || DESKTOP_PROGRAMS.contains(&name.as_str())
}
fn is_host(p: &Proc) -> bool {
    let first = p.argv.first().map_or("", String::as_str);
    let ide = p.name() == "java" && p.argv.iter().any(|a| a.starts_with("-Didea.") || a.starts_with("com.intellij."));
    ide || is_host_name(&p.name()) || first.starts_with("PM2") || first.starts_with("tmux")
}

#[derive(PartialEq)]
enum Shell {
    /// Someone types in it.
    Typing,
    /// `sh -c command`.
    Carrying,
    Script(String),
}
fn shell(p: &Proc) -> Option<Shell> {
    if !SHELLS.contains(&p.name().as_str()) {
        return None;
    }
    for a in p.argv.iter().skip(1) {
        if matches!(a.as_str(), "--init-file" | "--rcfile" | "--init-command" | "-C") {
            return Some(Shell::Typing);
        }
        if a.starts_with('-') && !a.starts_with("--") && a.contains('c') {
            return Some(Shell::Carrying);
        }
        if !a.starts_with(['-', '+']) {
            return Some(Shell::Script(a.rsplit('/').next().unwrap_or(a).trim_start_matches('.').to_lowercase()));
        }
    }
    Some(Shell::Typing)
}

/// Can this be a part of the server below it? Only what is known to start servers, because taking
/// over too little does no harm and taking over a whole desktop does.
fn leads_to(up: &Proc, below: &Proc) -> bool {
    if up.pid <= 1 || !up.mine || is_host(up) || (below.tty && !up.tty) {
        return false;
    }
    match shell(up) {
        Some(Shell::Typing) => return false,
        Some(Shell::Carrying) => return true,
        Some(Shell::Script(s)) => return !SESSION_SCRIPTS.contains(&s.as_str()),
        None => {}
    }
    let name = up.name();
    let project = up.exe.to_string_lossy().contains("/node_modules/") || (up.cwd.components().count() > 3 && up.exe.starts_with(&up.cwd));
    project || is_tool(&name) || RUNNERS.contains(&name.as_str()) || WRAPPERS.contains(&name.as_str())
}

/// From the process that listens, up to the one somebody started.
pub fn root_of(s: &Snapshot, pid: u32) -> u32 {
    let mut chain = vec![pid];
    while let Some(p) = s.procs.get(&chain[chain.len() - 1])
        && let Some(up) = s.procs.get(&p.ppid)
        && leads_to(up, p)
        && !chain.contains(&up.pid)
    {
        chain.push(up.pid);
    }
    // One that only carries a command is not the server. A script is.
    while chain.len() > 1
        && let Some(p) = s.procs.get(&chain[chain.len() - 1])
        && (shell(p) == Some(Shell::Carrying) || WRAPPERS.contains(&p.name().as_str()))
    {
        chain.pop();
    }
    chain[chain.len() - 1]
}

/// Why a server must not be moved or stopped by us, whatever else it is.
pub fn off_limits(s: &Snapshot, root: u32, pids: &[u32]) -> Option<String> {
    let all = || pids.iter().filter_map(|p| s.procs.get(p));
    if all().any(|p| in_container(&p.group)) {
        return Some("It runs inside a container, so the container's own program looks after it.".into());
    }
    if s.procs.get(&root).is_some_and(is_host) {
        return Some("It is part of the system, the desktop, a terminal or an editor.".into());
    }
    if pids.contains(&std::process::id()) {
        return Some("Stopping it would also end this program, which runs inside it.".into());
    }
    let host = all().find(|p| is_host(p) && p.name() != "electron")?;
    Some(format!("Stopping it would also end {}, which runs inside it.", host.name()))
}

/// What the listening process is. `parent` is the name of the process above it.
pub fn kind_of(p: &Proc, parent: &str, apps: &HashMap<String, AppInfo>) -> (What, Option<AppInfo>) {
    let name = p.name();
    if name == "claude" || p.exe.to_string_lossy().contains("/claude-code/") {
        return (What::Claude, None);
    }
    if parent == "claude" && p.argv.iter().any(|a| a.to_lowercase().contains("mcp")) {
        return (What::Claude, None);
    }
    let tool = is_tool(&name);
    if let Some(id) = app_of(&p.group) {
        let last = id.rsplit('.').next().unwrap_or(&id).to_owned();
        let low = last.to_lowercase();
        let host = is_host_name(&low) || HOST_IDS.contains(&low.as_str()) || low.starts_with("jetbrains-");
        // With a terminal, somebody typed it, also in a terminal that is not in the list.
        if !host && !p.tty {
            let known = apps.values().find(|a| a.id.eq_ignore_ascii_case(&id)).or_else(|| apps.get(&name)).cloned();
            return (What::Application, known.or(Some(AppInfo { name: last, icon: id.clone(), id })));
        }
    } else if kept_by(&p.group).is_some() {
        return match apps.get(&name).filter(|_| !tool) {
            Some(a) => (What::Application, Some(a.clone())),
            None => (What::Service, None),
        };
    }
    if tool {
        return (What::DevServer, None);
    }
    if let Some(a) = apps.get(&name) {
        return (What::Application, Some(a.clone()));
    }
    (if is_system_program(&p.exe) { What::Service } else { What::DevServer }, None)
}
