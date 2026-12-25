//! Start a test app as its own process off screen, and talk to it over the real socket.
//!
//! The test binary doubles as the app: it runs itself again with `child --exact` and
//! [`CHILD_ENV`] naming the app, and the `child` test starts that app instead of testing.

#![allow(dead_code, reason = "each test binary uses a different part")]

pub mod bars_app;
#[path = "../../examples/demo.rs"]
pub mod demo;
pub mod edge;
pub mod names_app;
pub mod probe;
pub mod scrolls_app;
pub mod touch_page;

use egui_headless::protocol::{ErrorKind, READY_ENV, Ready, Reply, SIZE_ENV, SURFACE_ENV};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub const CHILD_ENV: &str = "EGUI_HEADLESS_TEST_CHILD";
/// The file in an app's folder that its ready record goes to.
pub const READY_FILE: &str = "ready.json";
/// The file in an app's folder that its stderr goes to.
pub const STDERR_FILE: &str = "stderr.log";
const SETTINGS: [&str; 7] = [
    SIZE_ENV,
    SURFACE_ENV,
    egui_headless::ADDR_ENV,
    egui_headless::TOKEN_ENV,
    egui_headless::PIXELS_PER_POINT_ENV,
    egui_headless::THEME_ENV,
    egui_headless::BARS_ENV,
];

/// The body of each test binary's `child` test: start the app [`CHILD_ENV`] names, if any.
pub fn run_child() {
    let Ok(app) = std::env::var(CHILD_ENV) else {
        return;
    };
    let result = match app.as_str() {
        "demo" => demo::main(),
        "probe" => probe::main(),
        "edge" => edge::main(),
        "bars" => bars_app::main(),
        "names" => names_app::main(),
        "scrolls" => scrolls_app::main(),
        other => panic!("no test app named {other}"),
    };
    // `run` comes back only when the app could not start.
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(2);
    }
    std::process::exit(0);
}

/// The command that starts `app` in a child process, with its files in `dir`.
pub fn command(app: &str, dir: &Path, envs: &[(&str, &str)]) -> Command {
    let mut c = Command::new(std::env::current_exe().expect("test binary"));
    c.args([
        "child",
        "--exact",
        "--nocapture",
        "--test-threads=1",
        "--quiet",
    ]);
    for name in SETTINGS {
        c.env_remove(name);
    }
    c.env(CHILD_ENV, app)
        .env("EGUI_HEADLESS", "1")
        .env(READY_ENV, dir.join(READY_FILE))
        .envs(envs.iter().copied());
    let stderr = std::fs::File::create(dir.join(STDERR_FILE)).expect("stderr file");
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(stderr);
    c
}

/// An app running off screen in its own process. Dropping it ends the process.
pub struct App {
    child: Child,
    stdin: Option<ChildStdin>,
    pub ready: Ready,
    dir: tempfile::TempDir,
}

impl App {
    pub fn start(app: &str) -> Self {
        Self::start_with(app, &[])
    }

    pub fn start_with(app: &str, envs: &[(&str, &str)]) -> Self {
        Self::start_from(app, |c| c.envs(envs.iter().copied()))
    }

    /// Starts `app` from its command as `set` leaves it.
    pub fn start_from(app: &str, set: impl FnOnce(&mut Command) -> &mut Command) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut command = command(app, dir.path(), &[]);
        let mut child = set(&mut command).spawn().expect("spawn the app");
        let stdin = child.stdin.take();
        let path = dir.path().join(READY_FILE);
        let end = Instant::now() + Duration::from_secs(120);
        while !path.exists() {
            if let Ok(Some(status)) = child.try_wait() {
                panic!(
                    "the app exited with {status} before it was ready:\n{}",
                    read(&dir.path().join(STDERR_FILE))
                );
            }
            if Instant::now() >= end {
                // No `App` exists yet to end the process on drop.
                let _ = child.kill();
                let _ = child.wait();
                panic!("no ready file after 120 s");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let ready = serde_json::from_str(&read(&path)).expect("ready record");
        Self {
            child,
            stdin,
            ready,
            dir,
        }
    }

    pub fn client(&self) -> Client {
        Client::connect(&self.ready.addr, &self.ready.token)
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn dir(&self) -> PathBuf {
        self.dir.path().to_owned()
    }

    pub fn stderr(&self) -> String {
        read(&self.dir.path().join(STDERR_FILE))
    }

    pub fn write_stdin(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("an open stdin");
        stdin.write_all(bytes).expect("written");
    }

    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    pub fn wait_exit(&mut self, within: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + within;
        while Instant::now() < end {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// One connection that sends requests and reads replies, a line each.
pub struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    token: String,
    next: u64,
}

impl Client {
    pub fn connect(addr: &str, token: &str) -> Self {
        let writer = TcpStream::connect(addr).expect("connect");
        writer
            .set_read_timeout(Some(Duration::from_secs(60)))
            .expect("timeout");
        let reader = BufReader::new(writer.try_clone().expect("clone"));
        Self {
            reader,
            writer,
            token: token.to_owned(),
            next: 1,
        }
    }

    /// Sends `request` (a JSON object with `op`) with this client's token and a fresh id.
    pub fn call(&mut self, mut request: Value) -> Reply {
        self.next += 1;
        request["token"] = json!(self.token);
        request["id"] = json!(self.next);
        let reply = self.send_line(&request.to_string()).expect("a reply");
        assert_eq!(reply.id, self.next, "replies pair with requests");
        reply
    }

    /// Sends a raw line; `None` when the app closed the connection.
    pub fn send_line(&mut self, line: &str) -> Option<Reply> {
        // One write: a newline sent apart can wait 40 ms for Linux to confirm the text.
        self.writer.write_all(format!("{line}\n").as_bytes()).ok()?;
        let mut text = String::new();
        match self.reader.read_line(&mut text) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&text).expect("a reply line")),
        }
    }

    /// Calls and asserts the call worked.
    pub fn ok(&mut self, request: Value) -> Reply {
        let reply = self.call(request.clone());
        assert!(
            reply.ok,
            "{request} failed: {:?} {}",
            reply.error, reply.text
        );
        reply
    }

    /// Calls and asserts the call failed with `kind`.
    pub fn refused(&mut self, request: Value, kind: ErrorKind) -> Reply {
        let reply = self.call(request.clone());
        assert_eq!(reply.error, Some(kind), "{request}: {}", reply.text);
        reply
    }

    pub fn table(&mut self) -> Vec<Row> {
        table(&self.ok(json!({ "op": "scene", "format": "table" })).text)
    }

    /// The ref of the first widget with this role whose words start with `words`.
    pub fn ref_of(&mut self, role: &str, words: &str) -> String {
        find(&self.table(), role, words).r#ref.clone()
    }

    pub fn click(&mut self, r: &str) -> Reply {
        self.ok(json!({ "op": "click", "target": by_ref(r) }))
    }

    pub fn command(&mut self, name: &str, args: Value) -> Reply {
        self.ok(json!({ "op": "command", "name": name, "args": args }))
    }

    /// What the command returned.
    pub fn command_result(&mut self, name: &str, args: Value) -> Value {
        self.command(name, args).data.expect("data")["result"].clone()
    }
}

/// One widget line of the `table` format.
#[derive(Clone, Debug)]
pub struct Row {
    pub r#ref: String,
    pub role: String,
    pub words: String,
    pub value: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The widget lines of a `table` scene, read by their header names.
pub fn table(text: &str) -> Vec<Row> {
    let mut lines = text.lines().skip_while(|l| !l.starts_with("ref\t"));
    let header: Vec<&str> = lines.next().expect("a table header").split('\t').collect();
    let col = |name: &str| {
        header
            .iter()
            .position(|h| *h == name)
            .unwrap_or_else(|| panic!("no {name} column"))
    };
    let (r, role, words, value) = (col("ref"), col("role"), col("words"), col("value"));
    let (x, y, w, h) = (col("x"), col("y"), col("w"), col("h"));
    lines
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .take_while(|cells| cells.len() == header.len())
        .map(|c| Row {
            r#ref: c[r].into(),
            role: c[role].into(),
            words: c[words].into(),
            value: c[value].into(),
            x: c[x].parse().expect("x"),
            y: c[y].parse().expect("y"),
            w: c[w].parse().expect("w"),
            h: c[h].parse().expect("h"),
        })
        .collect()
}

/// The first widget with this role whose words start with `words`.
pub fn find<'a>(rows: &'a [Row], role: &str, words: &str) -> &'a Row {
    rows.iter()
        .find(|r| r.role == role && r.words.starts_with(words))
        .unwrap_or_else(|| panic!("no {role} \"{words}\" in {rows:#?}"))
}

pub fn has(rows: &[Row], words: &str) -> bool {
    rows.iter().any(|r| r.words.contains(words))
}

/// `request` with the fields of `extra` added.
pub fn with(mut request: Value, extra: Value) -> Value {
    for (name, value) in extra.as_object().expect("fields") {
        request[name] = value.clone();
    }
    request
}

pub fn by_ref(r: &str) -> Value {
    json!({ "ref": r })
}

pub fn at(x: f32, y: f32) -> Value {
    json!({ "point": [x, y] })
}
