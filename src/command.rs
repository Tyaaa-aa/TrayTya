//! From a running process back to the command that starts it.
use crate::{
    platform::{SESSION_SETTINGS, SESSION_SETTINGS_START},
    proc::Proc,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
};

/// One line for a shell that means exactly these words.
pub fn quote(argv: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=@%+,".contains(c);
    argv.iter()
        .map(|a| {
            if !a.is_empty() && a.chars().all(plain) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Start {
    pub command: String,
    /// The words the running one was started with.
    pub exact: String,
    /// What the project's script does first, that the running one no longer shows.
    pub also: Option<String>,
}

fn base(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// `node /x/node_modules/.bin/vite --port 1` is what `vite --port 1` in a script turns into.
fn as_written(argv: &[String]) -> Vec<String> {
    let mut v: Vec<String> = argv.to_vec();
    if v.len() > 1 && base(&v[0]) == "node" && v[1].contains("/node_modules/") {
        v.remove(0);
    }
    if let Some(f) = v.first_mut() {
        *f = base(f).to_owned();
    }
    v
}

fn runner(folder: &Path) -> &'static str {
    let has = |f: &str| folder.join(f).exists();
    match () {
        _ if has("bun.lock") || has("bun.lockb") => "bun",
        _ if has("pnpm-lock.yaml") => "pnpm",
        _ if has("yarn.lock") => "yarn",
        _ => "npm",
    }
}

pub fn suggest(p: &Proc) -> Start {
    // Some programs, npm for one, rewrite their command as a single line.
    let exact = match p.argv.as_slice() {
        [one] if one.contains(' ') => one.clone(),
        all => quote(all),
    };
    let mut s = Start {
        command: exact.clone(),
        exact,
        also: None,
    };
    let Some(scripts) = fs::read_to_string(p.cwd.join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return s;
    };
    let now = as_written(&p.argv);
    for (name, text) in scripts["scripts"].as_object().into_iter().flatten() {
        let Some(text) = text.as_str() else { continue };
        let (before, last) = text.rsplit_once("&&").map_or((None, text), |(b, l)| (Some(b.trim().to_owned()), l));
        if last.split_whitespace().eq(now.iter().map(String::as_str)) {
            s.command = format!("{} run {}", runner(&p.cwd), quote(std::slice::from_ref(name)));
            s.also = before;
            break;
        }
    }
    s
}

/// The settings a server had that it would not get by itself. Leftovers of terminals, editors and assistants are not kept.
pub fn keep_settings(now: &HashMap<String, String>, usual: &HashMap<String, String>) -> BTreeMap<String, String> {
    #[rustfmt::skip]
    const START: [&str; 14] = [
        "CLAUDE", "ANTHROPIC", "AI_AGENT", "MCP_", "npm_", "GIT_", "SSH_", "TERM", "VSCODE_", "ELECTRON_", "CHROME_", "CURSOR_", "ZED_", "TRAYTYA_",
    ];
    #[rustfmt::skip]
    const EXACT: [&str; 14] = [
        "SHLVL", "PWD", "OLDPWD", "_", "LS_COLORS", "COLORTERM", "COLORFGBG", "INIT_CWD", "NODE", "SHELL", "LANG", "EDITOR", "PAGER", "BUN_WHICH_IGNORE_CWD",
    ];
    let valid = |k: &str| !k.is_empty() && !k.starts_with(|c: char| c.is_ascii_digit()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let left_over = |k: &str| EXACT.contains(&k) || SESSION_SETTINGS.contains(&k) || START.iter().chain(SESSION_SETTINGS_START).any(|s| k.starts_with(s));
    now.iter()
        .filter(|(k, v)| usual.get(*k) != Some(*v) && valid(k) && !left_over(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
