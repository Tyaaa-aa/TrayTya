use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use std::{io::Write, path::PathBuf, time::Duration};
use traytya::{
    check::Verdict,
    logs,
    manager::{App, State, Status},
    mcp, platform,
    registry::Server,
    scan::Found,
};

const HELP: &str = "TrayTya: every local server in one place.

  traytya list                         registered servers and their state
  traytya scan                         what else is running, and what it is
  traytya add NAME FOLDER COMMAND [PORT]
  traytya start|stop|restart ID        restart --anyway skips the safety check
  traytya logs ID [-n LINES] [-f]
  traytya adopt KEY...                 take over what a scan found, without a restart
  traytya adopt --all-safe
  traytya check ID                     would a restart do harm?
  traytya login ID on|off              start it when you log in
  traytya remove ID
  traytya mcp                          for assistants such as Claude Code

The window is a program of its own: traytya-window";

fn main() {
    if let Err(e) = run() {
        // Whoever read our output has gone, for example `traytya logs x -f | head`.
        if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) {
            return;
        }
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}

/// What the window's form sends.
#[derive(Deserialize)]
struct Form {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    folder: PathBuf,
    #[serde(default)]
    command: String,
    port: Option<u16>,
    url: Option<String>,
    log_file: Option<String>,
    /// Not there: keep the one it has. Empty: none.
    icon: Option<PathBuf>,
}

fn row(s: &Status) -> String {
    let st = serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    format!("{:<24} {:<10} {:<28} {}", s.id, st, s.url.as_deref().unwrap_or("-"), s.note)
}

/// The words of a command, its switches, and the switches that come with a number.
#[derive(Default)]
struct Args<'a> {
    words: Vec<&'a str>,
    flags: Vec<&'a str>,
    numbers: Vec<(&'a str, u64)>,
}
impl<'a> Args<'a> {
    fn read(args: &'a [String]) -> Result<Self> {
        let mut a = Self::default();
        let mut it = args.iter().map(String::as_str);
        while let Some(w) = it.next() {
            match w {
                "-n" | "--wait" => {
                    let n = it.next().and_then(|n| n.parse().ok()).with_context(|| format!("{w} needs a number"))?;
                    a.numbers.push((w, n));
                }
                "-f" | "--json" | "--anyway" | "--all-safe" => a.flags.push(w),
                _ => a.words.push(w),
            }
        }
        Ok(a)
    }
    fn flag(&self, f: &str) -> bool {
        self.flags.contains(&f)
    }
    fn number(&self, f: &str) -> Option<u64> {
        self.numbers.iter().find(|n| n.0 == f).map(|n| n.1)
    }
    fn id(&self) -> Result<&'a str> {
        self.words.first().copied().context("Which server? See: traytya list")
    }
}

/// `println!` would stop with a panic when the reader has gone, as in `traytya list | head -1`.
fn say(line: impl std::fmt::Display) -> Result<()> {
    Ok(writeln!(std::io::stdout(), "{line}")?)
}

fn scan(app: &App, a: &Args) -> Result<()> {
    let mut o = app.overview(true)?;
    app.refresh_icons(&mut o);
    let mut p = app.projects()?;
    app.project_icons(&mut p);
    o.found.extend(p);
    if a.flag("--json") {
        return say(serde_json::to_value(o)?);
    }
    for f in o.found {
        let port = f.port.map(|p| p.to_string()).unwrap_or_default();
        let more = f.check.map(|c| format!("{}. {}", c.text, c.reasons.join(" "))).unwrap_or(f.why_not);
        let key = if f.running { f.key } else { format!("not running  {}", f.key) };
        say(format!("{:<19} {:>5}  {:<30} {}\n{:27}{}", f.label, port, f.name, key, "", more))?;
    }
    Ok(())
}

/// Every argument as it is: a name or a command may begin with a dash.
fn add(app: &App, args: &[String]) -> Result<()> {
    let [name, folder, command, port @ ..] = args else {
        bail!("traytya add NAME FOLDER COMMAND [PORT]")
    };
    let port = port.first().map(|p| p.parse().with_context(|| format!("{p} is not a port."))).transpose()?;
    let folder = std::fs::canonicalize(folder).with_context(|| format!("There is no folder at {folder}."))?;
    let s = app.reg.register(Server {
        name: name.clone(),
        folder,
        command: command.clone(),
        port,
        added_by: "you".into(),
        ..Default::default()
    })?;
    app.refresh_icon(&s.id);
    say(s.id)
}

fn save(app: &App) -> Result<()> {
    let f: Form = serde_json::from_reader(std::io::stdin())?;
    let some = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let icon = match f.icon {
        None if !f.id.is_empty() => app.reg.get(&f.id)?.icon,
        i => i.filter(|i| !i.as_os_str().is_empty()),
    };
    let new = Server {
        name: f.name,
        folder: f.folder,
        command: f.command,
        port: f.port,
        url: some(f.url),
        log_file: some(f.log_file),
        icon,
        added_by: "you".into(),
        ..Default::default()
    };
    let s = if f.id.is_empty() { app.reg.register(new)? } else { app.reg.edit(&f.id, new)? };
    app.refresh_icon(&s.id);
    say(serde_json::json!({"id": s.id}))
}

fn start(app: &App, a: &Args) -> Result<()> {
    app.start(a.id()?, "you")?;
    let Some(n) = a.number("--wait") else { return Ok(()) };
    let st = app.settle(a.id()?, Duration::from_secs(n))?;
    app.refresh_icon(&st.id);
    if st.state == State::Crashed {
        bail!("{} did not start. {}", st.name, st.note);
    }
    say(row(&st))
}

fn adopt(app: &App, a: &Args) -> Result<()> {
    if !a.flag("--all-safe") {
        a.id().context("Which one? See: traytya scan")?;
        for k in &a.words {
            let s = app.adopt(k, "you")?;
            app.refresh_icon(&s.id);
            say(s.id)?;
        }
        return Ok(());
    }
    let safe = |f: &Found| f.can_adopt && f.check.as_ref().is_none_or(|c| c.verdict != Verdict::Check);
    let mut bad = 0;
    for f in app.scan(true)?.into_iter().filter(safe) {
        match app.adopt(&f.key, "you") {
            Ok(s) => say(s.id)?,
            Err(e) => {
                bad += 1;
                eprintln!("{e:#}");
            }
        }
    }
    if bad > 0 {
        bail!("{bad} could not be taken over.");
    }
    Ok(())
}

fn show_logs(app: &App, a: &Args) -> Result<()> {
    let n = a.number("-n").unwrap_or(200) as usize;
    let s = app.reg.get(a.id()?)?;
    let mut out = std::io::stdout();
    if !a.flag("-f") {
        for l in app.logs(&s.id, n)? {
            writeln!(out, "{}", l.text)?;
        }
        return Ok(());
    }
    let mut plain = Plain(std::io::stdout());
    let to: &mut dyn Write = if a.flag("--json") { &mut out } else { &mut plain };
    logs::follow(app.exe(), &s, &app.prefix, n, to, &|| platform::reader_gone(std::io::stdout()))
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().map_err(|a| anyhow!("{} has characters that can't be read.", a.to_string_lossy())))
        .collect::<Result<_>>()?;
    let (command, rest) = args.split_first().map_or(("help", &[][..]), |(c, r)| (c.as_str(), r));
    if command == "tied" {
        let (parent, command) = rest.split_first().context("nothing to run")?;
        return platform::become_tied(parent, command);
    }
    let app = App::new()?;
    if command == "add" {
        return add(&app, rest);
    }
    let a = Args::read(rest)?;
    match command {
        "list" => app.all()?.iter().try_for_each(|s| say(row(s))),
        "overview" => say(serde_json::to_value(app.overview(false)?)?),
        "scan" => scan(&app, &a),
        "save" => save(&app),
        "start" => start(&app, &a),
        "stop" => app.stop(a.id()?),
        "restart" => {
            let wait = Duration::from_secs(a.number("--wait").unwrap_or(90));
            say(row(&app.take_over(a.id()?, "you", a.flag("--anyway"), wait)?))
        }
        "adopt" => adopt(&app, &a),
        "check" => say(serde_json::to_value(app.check(a.id()?)?)?),
        "login" => match a.words.get(1) {
            Some(&"on") => app.set_login(a.id()?, true),
            Some(&"off") => app.set_login(a.id()?, false),
            _ => bail!("traytya login ID on|off"),
        },
        "logs" => show_logs(&app, &a),
        "remove" => app.remove(a.id()?),
        "start-login" => match app.start_login() {
            bad if bad.is_empty() => Ok(()),
            bad => bail!("{}", bad.join("\n")),
        },
        "exec" => app.exec(a.id()?),
        "mcp" => mcp::serve(app),
        "--version" | "-V" => say(format!("traytya {}", env!("CARGO_PKG_VERSION"))),
        "help" | "--help" | "-h" => say(HELP),
        other => bail!("There is no command called {other}.\n\n{HELP}"),
    }
}

/// Turns the followed log's JSON back into plain lines for a terminal.
struct Plain(std::io::Stdout);
impl Write for Plain {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        for l in String::from_utf8_lossy(b).lines() {
            if let Some(t) = serde_json::from_str::<serde_json::Value>(l).ok().and_then(|v| v["text"].as_str().map(str::to_owned)) {
                writeln!(self.0, "{t}")?;
            }
        }
        Ok(b.len())
    }
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.write(b).map(drop)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}
