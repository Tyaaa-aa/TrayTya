#![allow(dead_code)]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread::sleep,
    time::{Duration, Instant},
};
use traytya::{
    manager::App,
    proc::Snapshot,
    registry::{Paths, Server},
};

/// Its own folders and its own unit names, and everything it started is stopped at the end.
pub struct Sandbox {
    pub dir: tempfile::TempDir,
    pub app: App,
}
impl Sandbox {
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        // Not in /tmp: files there are one of the things a scan warns about.
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).unwrap();
        let dir = tempfile::tempdir_in(base).unwrap();
        let prefix = format!("traytya-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let app = App::for_tests(Paths::under(dir.path()), &prefix, Path::new(env!("CARGO_BIN_EXE_traytya")));
        Self { dir, app }
    }
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
    pub fn add(&self, name: &str, command: &str, port: Option<u16>) -> Server {
        let s = Server {
            name: name.into(),
            folder: self.path().into(),
            command: command.into(),
            port,
            ..Default::default()
        };
        self.app.reg.register(s).unwrap()
    }
    pub fn script(&self, name: &str, text: &str) -> PathBuf {
        let p = self.path().join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, text).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    /// Like a dev server behind `bun run`: a parent, a child that listens, and three beats of tidying up at the end.
    pub fn family(&self, port: u16) -> String {
        self.script(
            "family.sh",
            &format!(
                "#!/bin/bash\ntouch lock\ntrap 'echo tidying; sleep 1; rm -f lock; echo tidied; exit 0' TERM\necho 'hello from the server'\npython3 -m http.server {port} --bind 127.0.0.1 &\nwait\n"
            ),
        );
        "./family.sh".into()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        for s in self.app.reg.all() {
            let _ = self.app.stop(&s.id);
        }
        // Servers that were started outside TrayTya: all that run in this test's own folder.
        let s = Snapshot::take();
        for p in s.procs.values().filter(|p| p.mine && p.pid != std::process::id() && p.cwd.starts_with(self.path())) {
            let _ = Command::new("kill").args(["-9", &p.pid.to_string()]).stderr(Stdio::null()).status();
        }
    }
}

/// The real program, with this sandbox's folders and unit names.
pub fn program(b: &Sandbox) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_traytya"));
    c.env("TRAYTYA_HOME", b.path()).env("TRAYTYA_PREFIX", &b.app.prefix).current_dir(b.path());
    c
}
/// The same, but the scripts in `bin` come before the computer's own programs.
pub fn with_tools(b: &Sandbox) -> Command {
    let mut c = program(b);
    c.env("PATH", format!("{}:{}", b.path().join("bin").display(), std::env::var("PATH").unwrap()));
    c
}
pub fn cli(b: &Sandbox, args: &[&str], input: &str) -> Output {
    feed(program(b).args(args), input)
}
pub fn feed(c: &mut Command, input: &str) -> Output {
    let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // It may end without reading.
    let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
    c.wait_with_output().unwrap()
}
pub fn ok(o: Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

pub struct Mcp(Child, ChildStdin, BufReader<ChildStdout>, u64);
impl Mcp {
    pub fn new(b: &Sandbox) -> Self {
        let mut c = program(b).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (i, o) = (c.stdin.take().unwrap(), BufReader::new(c.stdout.take().unwrap()));
        let mut m = Self(c, i, o, 0);
        let r = m.ask(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
        );
        assert_eq!(
            (r["result"]["protocolVersion"].as_str(), r["result"]["serverInfo"]["name"].as_str()),
            (Some("2025-06-18"), Some("traytya"))
        );
        writeln!(m.1, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        m
    }
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        self.3 += 1;
        writeln!(self.1, "{}", json!({"jsonrpc": "2.0", "id": self.3, "method": method, "params": params})).unwrap();
        let mut l = String::new();
        self.2.read_line(&mut l).unwrap();
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_eq!(v["id"], self.3);
        v
    }
    /// The text, and whether it is an error.
    pub fn call(&mut self, tool: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({"name": tool, "arguments": args}));
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{r}")).to_owned();
        (text, r["result"]["isError"].as_bool().unwrap_or(false))
    }
}
impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Something in /tmp, where a scan must notice it, that is gone when the test ends.
pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new(name: &str) -> Self {
        Self(format!("/tmp/traytya-test-{}-{name}", std::process::id()).into())
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}
pub fn get(port: u16) -> Option<String> {
    let mut c = TcpStream::connect(("127.0.0.1", port)).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    c.write_all(b"GET / HTTP/1.0\r\n\r\n").ok()?;
    let mut s = String::new();
    c.read_to_string(&mut s).ok()?;
    s.lines().next().map(str::to_owned)
}
pub fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(15), "gave up waiting for {what}");
        sleep(Duration::from_millis(50));
    }
}
/// Started the way a terminal would: outside TrayTya, and no child of this test.
pub fn outside(dir: &Path, program: &str, args: &[&str]) {
    Command::new("setsid")
        .arg("-f")
        .arg(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
}
