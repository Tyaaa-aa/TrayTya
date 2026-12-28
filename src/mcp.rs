//! The same servers for Claude and other assistants: a small MCP server over standard input and output.
use crate::{
    check::Verdict,
    manager::{App, State, Status},
    registry::Server,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, Write},
    path::PathBuf,
    time::Duration,
};

const HELP: &str = "TrayTya runs the local and dev servers on this computer. Servers started here keep running after this session ends, and the user sees and controls the same ones in the TrayTya window. \
Use it instead of starting servers from a shell: list first, register what is missing, then start. \
Do not stop a server this session did not start unless the user asks.";

fn tools() -> Value {
    let id = json!({"type": "string", "description": "The server's id or name, from list."});
    let asked = json!({"type": "boolean", "description": "True only if the user asked for this server to be stopped or restarted."});
    let tool = |name: &str, about: &str, props: Value, need: &[&str], reads: bool| json!({"name": name, "description": about, "inputSchema": {"type": "object", "properties": props, "required": need, "additionalProperties": false}, "annotations": {"readOnlyHint": reads, "openWorldHint": false}});
    json!([
        tool("list", "Every registered server with its state and address.", json!({}), &[], true),
        tool(
            "scan",
            "What else is running on this computer: dev servers, containers, applications. Says whether each dev server can be restarted safely, and why not.",
            json!({}),
            &[],
            true
        ),
        tool(
            "register",
            "Register a server so it can be started. Registering the same folder and port again updates it. It does not start it.",
            json!({
                "name": {"type": "string"},
                "folder": {"type": "string", "description": "Absolute path the command runs in."},
                "command": {"type": "string", "description": "Shell command that runs the server in the foreground, for example: bun run dev"},
                "port": {"type": "integer", "minimum": 1, "maximum": 65535, "description": "The port it listens on. It does not set the port."},
                "url": {"type": "string", "description": "Only if the address is not http://localhost:<port>."},
                "log_file": {"type": "string", "description": "One more log to show, if the server also writes to a file. May contain *; the newest match is used."}
            }),
            &["name", "folder", "command"],
            false
        ),
        tool(
            "adopt",
            "Take over something a scan found. A running server keeps running and does not notice.",
            json!({"key": {"type": "string", "description": "From scan."}}),
            &["key"],
            false
        ),
        tool(
            "start",
            "Start a server and wait until it answers. Reports the address, or the end of its log if it fails.",
            json!({"id": id, "wait_seconds": {"type": "integer", "minimum": 0, "maximum": 120, "description": "Default 30."}}),
            &["id"],
            false
        ),
        tool("stop", "Stop a server and everything it started.", json!({"id": id, "user_asked": asked}), &["id"], false),
        tool("restart", "Stop and start a server.", json!({"id": id, "user_asked": asked}), &["id"], false),
        tool(
            "logs",
            "The end of a server's log.",
            json!({"id": id, "lines": {"type": "integer", "minimum": 1, "maximum": 1000, "description": "Default 60."}}),
            &["id"],
            true
        )
    ])
}

fn short(s: &Status) -> Value {
    let mut v = json!({"id": s.id, "name": s.name, "state": s.state, "url": s.url, "folder": s.folder, "command": s.command, "started_by": s.started_by});
    if !s.note.is_empty() {
        v["note"] = json!(s.note);
    }
    if let Some(k) = &s.take_over {
        v["adopt_key"] = json!(k);
    }
    v
}

struct Session {
    app: App,
    /// Who we say started a server. The number keeps two sessions in one folder apart.
    me: String,
}

impl Session {
    fn tail(&self, id: &str, n: usize) -> String {
        self.app.logs(id, n).unwrap_or_default().into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n")
    }

    fn report(&self, st: &Status) -> Result<String> {
        let at = st.url.as_deref().map(|u| format!(" at {u}")).unwrap_or_default();
        let log = || format!("\n\nEnd of its log:\n{}", self.tail(&st.id, 25));
        Ok(match st.state {
            State::Running => format!("{} is running{at}. {}", st.name, st.note).trim_end().to_owned(),
            State::Starting => format!(
                "{} was started but has not opened its port yet. It keeps going; look again with list or logs.{}",
                st.name,
                log()
            ),
            State::Stopped => bail!("{} ended by itself without an error.{}", st.name, log()),
            _ => bail!("{} did not start. {}{}", st.name, st.note, log()),
        })
    }

    fn mine_or_asked(&self, id: &str, args: &Value) -> Result<()> {
        let st = self.app.status(id)?;
        let running = matches!(st.state, State::Running | State::Starting);
        if running && st.started_by.as_deref() != Some(&self.me) && args["user_asked"] != json!(true) {
            bail!(
                "{} was started by {}, not by this session. Only go on if the user asked for it, and then pass user_asked: true.",
                st.name,
                st.started_by.unwrap_or_else(|| "someone else".into())
            );
        }
        Ok(())
    }

    /// A server that somebody else is using is only restarted when that does no harm. The window can still do it.
    fn safe_to_restart(&self, id: &str) -> Result<()> {
        let st = self.app.status(id)?;
        let running = matches!(st.state, State::Running | State::Starting);
        if st.what == "Container" || !running || st.started_by.as_deref() == Some(&self.me) {
            return Ok(());
        }
        let j = self.app.check(&st.id)?;
        if j.verdict != Verdict::Safe {
            let why = j.reasons.join(" ");
            bail!("{} was not restarted. {}: {why} The user can still restart it from the TrayTya window.", st.name, j.text);
        }
        Ok(())
    }

    /// An assistant may change servers, but not what starts by itself at the next login.
    fn keeps_login(&self, s: &Server) -> Result<()> {
        match self.app.reg.same(s) {
            Some(o) if o.login && o.command != s.command => bail!(
                "{} starts when the user logs in, so only the user can change its command, in the TrayTya window. It is still `{}`.",
                o.name,
                o.command
            ),
            _ => Ok(()),
        }
    }

    fn call(&self, tool: &str, args: &Value) -> Result<String> {
        let text = |k: &str| args[k].as_str().map(str::to_owned);
        let need = |k: &str| text(k).with_context(|| format!("{k} is missing."));
        let wait = Duration::from_secs(args["wait_seconds"].as_u64().unwrap_or(30).min(120));
        match tool {
            "list" => Ok(serde_json::to_string_pretty(&self.app.all()?.iter().map(short).collect::<Vec<_>>())?),
            "scan" => {
                let v: Vec<Value> = self
                    .app
                    .scan(true)?
                    .iter()
                    .map(|f| json!({"key": f.key, "what": f.label, "name": f.name, "ports": f.ports, "folder": f.folder.to_string_lossy(), "command": f.command, "can_adopt": f.can_adopt, "why_not": f.why_not, "restart": f.check}))
                    .collect();
                Ok(serde_json::to_string_pretty(&v)?)
            }
            "register" => {
                let port = match &args["port"] {
                    Value::Null => None,
                    p => Some(p.as_u64().and_then(|p| u16::try_from(p).ok()).with_context(|| format!("{p} is not a port."))?),
                };
                let new = Server {
                    name: need("name")?,
                    folder: PathBuf::from(need("folder")?),
                    command: need("command")?,
                    port,
                    url: text("url"),
                    log_file: text("log_file"),
                    added_by: self.me.clone(),
                    ..Default::default()
                };
                self.keeps_login(&new)?;
                let s = self.app.reg.register(new)?;
                Ok(format!(
                    "Registered {} with the id {}. Its command is `{}`. It is not started yet.",
                    s.name, s.id, s.command
                ))
            }
            "adopt" => {
                let s = self.app.adopt(&need("key")?, &self.me)?;
                Ok(serde_json::to_string_pretty(&short(&self.app.status(&s.id)?))?)
            }
            "start" => {
                let id = need("id")?;
                self.app.start(&id, &self.me)?;
                self.report(&self.app.settle(&id, wait)?)
            }
            "stop" => {
                let id = need("id")?;
                self.mine_or_asked(&id, args)?;
                self.app.stop(&id)?;
                Ok("Stopped.".into())
            }
            "restart" => {
                let id = need("id")?;
                self.mine_or_asked(&id, args)?;
                self.safe_to_restart(&id)?;
                let st = self.app.take_over(&id, &self.me, false, wait)?;
                self.report(&st)
            }
            "logs" => {
                let id = need("id")?;
                let st = self.app.status(&id)?;
                let t = self.tail(&id, args["lines"].as_u64().unwrap_or(60).clamp(1, 1000) as usize);
                let note = if st.adopted { format!("{}\n\n", st.note) } else { String::new() };
                Ok(format!("{note}{}", if t.is_empty() { "The log is empty." } else { &t }))
            }
            _ => bail!("There is no tool called {tool}."),
        }
    }

    fn answer(&self, method: &str, p: &Value) -> Result<Value, (i32, String)> {
        Ok(match method {
            "initialize" => json!({
                "protocolVersion": p["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "traytya", "title": "TrayTya", "version": env!("CARGO_PKG_VERSION")},
                "instructions": HELP
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": tools()}),
            "tools/call" => {
                let name = p["name"].as_str().unwrap_or_default();
                let (text, bad) = match self.call(name, &p["arguments"]) {
                    Ok(t) => (t, false),
                    Err(e) => (format!("{e:#}"), true),
                };
                json!({"content": [{"type": "text", "text": text}], "isError": bad})
            }
            _ => return Err((-32601, format!("unknown method {method}"))),
        })
    }
}

pub fn serve(app: App) -> Result<()> {
    let place = env::current_dir()
        .ok()
        .and_then(|d| Some(d.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "a session".into());
    let s = Session {
        app,
        me: format!("an assistant in {place} (session {})", std::process::id()),
    };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}),
            // Without an id it is news, not a question.
            Ok(m) if m.get("id").is_none() || m.get("method").is_none() => continue,
            Ok(m) => match s.answer(m["method"].as_str().unwrap_or_default(), &m["params"]) {
                Ok(r) => json!({"jsonrpc": "2.0", "id": m["id"], "result": r}),
                Err((code, message)) => json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": code, "message": message}}),
            },
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
