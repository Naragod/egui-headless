//! Drives the MCP server over stdio, as an agent would, against a fake app.
//!
//! The fake app is this test binary run again with `FAKE_APP=1` (see `fake_app_main`): it
//! writes a ready file and answers the wire with canned replies, so no GUI is needed.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui_headless::protocol::{
    Envelope, ErrorKind, PROTOCOL_VERSION, READY_ENV, Ready, Reply, Request, SIZE_ENV, SURFACE_ENV,
    Target,
};
use serde_json::{Value, json};

const TINY_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const TOKEN: &str = "secret";
const REPLY_WAIT: Duration = Duration::from_secs(30);
/// How long a server and its apps have to end. Windows gives an app that pays no heed to its
/// stdin closing 3 s before the kill, and macOS and Linux 1 s.
const END_WAIT: Duration = Duration::from_secs(if cfg!(windows) { 8 } else { 3 });
/// Runs this test binary's `fake_app_main` alone.
const FAKE_APP_ARGS: [&str; 6] = [
    "fake_app_main",
    "--exact",
    "--ignored",
    "--nocapture",
    "--test-threads=1",
    "-q",
];

// ---- the fake app ----

/// Runs as the fake app when started with `FAKE_APP=1`; a no-op otherwise.
#[test]
#[ignore = "the fake app the other tests start"]
fn fake_app_main() {
    if std::env::var("FAKE_APP").is_err() {
        return;
    }
    let env = |name: &str| std::env::var(name).ok();
    if env("FAKE_SLEEP").is_some() {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    if env("FAKE_EXIT").is_some() {
        eprintln!("error: could not compile `fake` due to 1 previous error");
        std::process::exit(3);
    }
    if env("FAKE_PANIC").is_some() {
        // Bytes that are not UTF-8 ahead of the panic must not hide it.
        std::io::stderr().write_all(b"\xff\xfe\n").expect("stderr");
        panic!("fake boom");
    }
    if env("FAKE_PANIC_LINE").is_some() {
        eprintln!("thread 'worker' panicked at src/worker.rs:1:1:\nworker boom");
    }
    if let Some(ms) = env("FAKE_DELAY_MS").and_then(|v| v.parse().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    if let Some(file) = env("FAKE_PIDS") {
        // A grandchild that ignores stdin, so only a kill of all the app started ends it. It is never
        // waited on: it must outlive this process for the kill tests to mean anything.
        #[allow(clippy::zombie_processes)]
        let grandchild = Command::new(std::env::current_exe().expect("exe"))
            .args(FAKE_APP_ARGS)
            .env("FAKE_SLEEP", "1")
            .stdin(Stdio::null())
            .spawn()
            .expect("grandchild");
        std::fs::write(file, format!("{} {}", std::process::id(), grandchild.id())).expect("pids");
    }
    // A real app exits when stdin closes; FAKE_IGNORE_STDIN makes one that only a signal ends.
    if env("FAKE_IGNORE_STDIN").is_none() {
        std::thread::spawn(|| {
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            std::process::exit(0);
        });
    }
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let ready = Ready {
        egui_headless: env("FAKE_VERSION")
            .and_then(|v| v.parse().ok())
            .unwrap_or(PROTOCOL_VERSION),
        addr: listener.local_addr().expect("addr").to_string(),
        token: env("FAKE_READY_TOKEN").unwrap_or_else(|| TOKEN.into()),
        pid: std::process::id(),
        app: "fake".into(),
    };
    let path = PathBuf::from(env(READY_ENV).expect("ready env"));
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string(&ready).expect("json")).expect("write ready");
    std::fs::rename(&tmp, &path).expect("rename ready");
    println!("fake app listening on {}", ready.addr);
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || {
            // As the real app does, so the call times are the server's own.
            stream.set_nodelay(true).expect("no delay");
            let mut writer = stream.try_clone().expect("clone");
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let envelope: Envelope = serde_json::from_str(&line).expect("envelope");
                if clicks(&envelope.request, "wcrash") {
                    crash(&writer);
                }
                let reply = answer(envelope);
                writeln!(writer, "{}", serde_json::to_string(&reply).expect("json"))
                    .expect("write");
            }
        });
    }
}

fn clicks(request: &Request, what: &str) -> bool {
    matches!(request, Request::Click { target: Target::Ref(r), .. } if r == what)
}

/// Ends the app as a panic does, with its socket closed a moment before the process ends.
fn crash(stream: &std::net::TcpStream) -> ! {
    eprintln!("thread 'main' panicked at src/main.rs:1:1:\nclick boom");
    let _ = stream.shutdown(std::net::Shutdown::Both);
    std::thread::sleep(Duration::from_millis(200));
    std::process::exit(101);
}

/// Saves a scene that shows "Milk". The first one has the fault `FAKE_SCENE` names.
fn save_scene(id: u64, path: &str) -> Reply {
    static SAVED: AtomicBool = AtomicBool::new(false);
    let fault = std::env::var("FAKE_SCENE").unwrap_or_default();
    let first = !SAVED.swap(true, Ordering::Relaxed);
    let flags = match first && !fault.is_empty() {
        true => json!([{ "severity": "error", "kind": "CUT", "detail": fault, "refs": [] }]),
        false => json!([]),
    };
    let milk = json!({ "role": "label", "name": "Milk", "value": "", "shown": [0, 0, 9, 9] });
    let scene = json!({ "settled": true, "widgets": [milk], "flags": flags });
    std::fs::write(path, scene.to_string()).expect("write the scene");
    Reply::ok(id, "saved")
}

fn answer(env: Envelope) -> Reply {
    let id = env.id;
    if env.token != TOKEN {
        return Reply::err(id, ErrorKind::BadToken, "wrong token");
    }
    let with = |text: &str, data: Value| Reply {
        data: Some(data),
        ..Reply::ok(id, text)
    };
    match &env.request {
        Request::Info => {
            let size = std::env::var(SIZE_ENV).unwrap_or_default();
            let cwd = std::env::current_dir()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            let text =
                format!("app fake, size {size:?}, cwd {cwd}\ncommands:\n  seed  Load sample tasks");
            // An app on an older crate names no surface.
            match std::env::var(SURFACE_ENV) {
                Ok(surface) if std::env::var("FAKE_OLD").is_err() => {
                    with(&text, json!({ "surface": surface }))
                }
                _ => Reply::ok(id, text),
            }
        }
        Request::Click {
            target: Target::Ref(r),
            ..
        } if r == "wgone" => Reply::err(id, ErrorKind::RefGone, "wgone is gone; same words: w2bcd"),
        Request::Click {
            target: Target::Ref(r),
            ..
        } if r == "wblock" => Reply::err(
            id,
            ErrorKind::UiBlocked,
            "the app's own code has held its UI thread for 2.0 s. This request was dropped before it ran.",
        ),
        request if clicks(request, "wsay") => {
            eprintln!("clicked wsay");
            Reply::ok(id, "ok")
        }
        // An act on a name is refused, so a saved test must act on the ref its reveal gave.
        Request::Reveal { .. } => with("wfound", json!({ "ref": "wfound" })),
        Request::Click {
            target: Target::Named { .. },
            ..
        } if std::env::var("FAKE_SCENE").is_ok() => {
            Reply::err(id, ErrorKind::BadRequest, "not brought into view")
        }
        Request::PressKey { .. } if std::env::var("FAKE_SCENE").is_ok() => {
            Reply::ok(id, "the key was sent; it changed no row or state")
        }
        Request::SaveScene { path, .. } => save_scene(id, path),
        Request::Log { .. } if std::env::var("FAKE_WORKER_PANIC").is_ok() => {
            let panic = json!({ "seq": 0, "kind": "panic", "text": "could not save" });
            with("", json!({ "records": [panic], "next": 1 }))
        }
        Request::WaitFor { text, .. } if text == "slow" => {
            std::thread::sleep(Duration::from_secs(1));
            Reply::ok(id, "found")
        }
        Request::Changes { .. } if std::env::var("FAKE_OLD").is_ok() => {
            Reply::err(id, ErrorKind::BadRequest, "not a request: changes")
        }
        Request::Tap {
            target: Target::Ref(r),
            ..
        } if r == "wslow" => Reply::ok(id, "note: a slow tap\nok · scene 4 · settled"),
        Request::Hold { .. } => Reply::ok(
            id,
            "while held 1000 ms at 5,5:\nscene 3 since 2 · settled\n+ wmenu label \"Menu row\"\nafter the lift:\nok · scene 4 · settled",
        ),
        Request::Screenshot { path: None, .. } => with("", json!({ "png_base64": TINY_PNG })),
        Request::Command { name, .. } if name == "seed" => with(
            "{\"result\":{\"tasks\":20}}\nscene 5 since 4",
            json!({ "result": { "tasks": 20 } }),
        ),
        Request::Command { name, .. } => Reply::err(
            id,
            ErrorKind::UnknownCommand,
            format!("no command {name}; commands: seed"),
        ),
        Request::Log { since } => with(
            &format!("{since} panic: worker panicked"),
            json!({ "records": [], "next": since + 1 }),
        ),
        request => Reply::ok(id, serde_json::to_string(request).expect("json")),
    }
}

// ---- an MCP client over the server's stdio ----

struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
    /// The reply to `initialize`.
    init: Value,
}

impl Mcp {
    fn start() -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_egui-headless-mcp"));
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP,
        );
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn server");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut mcp = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next_id: 0,
            init: Value::Null,
        };
        let init = mcp.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}}));
        assert_eq!(init["serverInfo"]["name"], "egui-headless-mcp", "{init}");
        mcp.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        mcp.init = init;
        mcp
    }

    /// A server with the fake app running.
    fn with_fake_app() -> Self {
        let mut mcp = Self::start();
        let started = text(&mcp.call("app_start", fake(json!({}))));
        assert!(started.starts_with("ready:"), "{started}");
        mcp
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{message}").expect("write");
        stdin.flush().expect("flush");
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let [result] = self.requests([(method, params)]);
        result
    }

    /// Sends every request before reading any reply, so the server runs them at once.
    fn requests<const N: usize>(&mut self, calls: [(&str, Value); N]) -> [Value; N] {
        let first = self.next_id + 1;
        for (method, params) in calls {
            self.next_id += 1;
            let id = self.next_id;
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        }
        let mut results = [const { Value::Null }; N];
        let mut left = N;
        while left > 0 {
            let line = self
                .lines
                .recv_timeout(REPLY_WAIT)
                .expect("a reply in time");
            let message: Value = serde_json::from_str(&line).expect("json line");
            let Some(i) = message["id"].as_u64().and_then(|id| id.checked_sub(first)) else {
                continue;
            };
            assert!(message.get("error").is_none(), "{message}");
            results[i as usize] = message["result"].clone();
            left -= 1;
        }
        results
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": args}))
    }

    /// Closes stdin, as an agent's client does on quit, and waits for the server to exit.
    fn quit(mut self) {
        self.stdin.take();
        let exited = poll_until(Duration::from_secs(10), || {
            self.child.try_wait().expect("wait").is_some()
        });
        assert!(exited, "the server did not exit after stdin closed");
    }
}

impl Drop for Mcp {
    /// Closes stdin first so the server ends its apps even when a test fails.
    fn drop(&mut self) {
        self.stdin.take();
        poll_until(Duration::from_secs(5), || {
            !matches!(self.child.try_wait(), Ok(None))
        });
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_error(result: &Value) -> bool {
    result["isError"] == true
}

/// Asserts the call failed with text starting `prefix`, and hands back the text.
fn assert_fails(result: &Value, prefix: &str) -> String {
    let body = text(result);
    assert!(is_error(result) && body.starts_with(prefix), "{result}");
    body
}

/// Polls every 20 ms until `done` holds or `limit` passes; says whether it held.
fn poll_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Start arguments for the fake app with these extra env vars.
fn fake(env: Value) -> Value {
    let mut vars = json!({"FAKE_APP": "1"});
    vars.as_object_mut()
        .expect("object")
        .extend(env.as_object().expect("object").clone());
    json!({
        "app": "fake",
        "command": std::env::current_exe().expect("exe").display().to_string(),
        "args": FAKE_APP_ARGS,
        "env": vars,
        "wait_s": 20
    })
}

/// The fake app started outside the server, up once `ready_file` is written.
fn run_fake_app(ready_file: &std::path::Path) -> Child {
    let app = Command::new(std::env::current_exe().expect("exe"))
        .args(FAKE_APP_ARGS)
        .env("FAKE_APP", "1")
        .env(READY_ENV, ready_file)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn app");
    let ready = poll_until(Duration::from_secs(20), || ready_file.exists());
    assert!(ready, "the fake app wrote no ready file");
    app
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: OpenProcess takes plain integers; a handle it opens is owned here alone, and stays
    // open across the wait.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let process = OwnedHandle::from_raw_handle(handle);
        WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT
    }
}

/// Asks the server to end as its system does: a signal, or Ctrl-Break on Windows.
#[cfg(unix)]
fn ask_to_end(server: &Child) {
    // SAFETY: plain integers; the pid is our own child.
    unsafe { libc::kill(server.id() as i32, libc::SIGTERM) };
}

#[cfg(windows)]
fn ask_to_end(server: &Child) {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: plain integers; the server leads a process group of its own.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, server.id()) };
    assert!(sent != 0, "{}", std::io::Error::last_os_error());
}

/// Asserts an app and the child it started both end soon after `cause`.
fn assert_gone((app, grandchild): (u32, u32), cause: &str) {
    assert_pid_gone(app, cause);
    assert_pid_gone(grandchild, cause);
}

fn read_pids(file: &std::path::Path) -> (u32, u32) {
    let text = std::fs::read_to_string(file).expect("pids file");
    let mut parts = text
        .split_whitespace()
        .map(|p| p.parse::<u32>().expect("pid"));
    (
        parts.next().expect("app pid"),
        parts.next().expect("grandchild pid"),
    )
}

const TOOLS: [&str; 27] = [
    "app_start",
    "app_attach",
    "app_stop",
    "app_list",
    "app_log",
    "app_commands",
    "app_command",
    "ui_scene",
    "ui_edges",
    "ui_find",
    "ui_screenshot",
    "ui_click",
    "ui_tap",
    "ui_hold",
    "ui_swipe",
    "ui_pinch",
    "ui_hover",
    "ui_hover_many",
    "ui_type_text",
    "ui_press_key",
    "ui_scroll",
    "ui_drag",
    "ui_resize",
    "ui_wait_for",
    "ui_drop_files",
    "ui_set_clipboard",
    "ui_batch",
];

// ---- the tests ----

#[test]
fn lists_every_tool_with_a_schema_and_an_example() {
    let mut mcp = Mcp::start();
    let list = mcp.request("tools/list", json!({}));
    let tools = list["tools"].as_array().expect("tools");
    // Agents read this list and the instructions every session.
    let size = list.to_string().len();
    assert!(size < 9_900, "tools/list is {size} bytes");
    let instructions = mcp.init["instructions"].as_str().expect("instructions");
    assert!(instructions.len() < 1_000, "{instructions}");
    // Some clients keep the first 512 characters alone, so they must be enough to work by.
    let start = instructions.lines().next().expect("a first paragraph");
    assert!(start.len() <= 512, "{} characters: {start}", start.len());
    for word in ["app_start", "ui_scene", "ui_tap", "ui_batch"] {
        assert!(start.contains(word), "no {word} in: {start}");
    }
    for waste in [
        r#""default":null"#,
        r#""null""#,
        r#""oneOf""#,
        r#""format":""#,
    ] {
        assert!(
            !list.to_string().contains(waste),
            "tools/list holds {waste}"
        );
    }
    let mut names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("name"))
        .collect();
    names.sort();
    let mut want = TOOLS.to_vec();
    want.sort();
    assert_eq!(names, want);
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        let description = tool["description"].as_str().expect("description");
        assert!(
            description.contains("Example:"),
            "{}: {description}",
            tool["name"]
        );
    }
    let scene = tools
        .iter()
        .find(|t| t["name"] == "ui_scene")
        .expect("ui_scene");
    assert!(
        scene["inputSchema"]["properties"].get("format").is_some(),
        "{scene}"
    );
    let click = tools
        .iter()
        .find(|t| t["name"] == "ui_click")
        .expect("ui_click");
    for field in [
        "ref",
        "x",
        "y",
        "observe",
        "max_ms",
        "app",
        "button",
        "modifiers",
    ] {
        assert!(
            click["inputSchema"]["properties"].get(field).is_some(),
            "ui_click lacks {field}: {click}"
        );
    }
}

#[test]
fn drives_the_fake_app_through_the_tools() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();

    let mut args =
        fake(json!({"FAKE_PIDS": pids_file.display().to_string(), "FAKE_IGNORE_STDIN": "1"}));
    args["size"] = json!([800, 600]);
    args["cwd"] = json!(dir.path().display().to_string());
    let started = mcp.call("app_start", args);
    let started_text = text(&started);
    assert!(started_text.contains(r#"size "800x600""#), "{started_text}");
    // Either side may spell the temp folder its own way.
    let cwd = started_text
        .split("cwd ")
        .nth(1)
        .and_then(|t| t.lines().next());
    let cwd = PathBuf::from(cwd.expect("a cwd")).canonicalize();
    assert_eq!(cwd.ok(), dir.path().canonicalize().ok(), "{started_text}");
    assert!(
        !is_error(&started) && started_text.starts_with("ready: fake"),
        "{started_text}"
    );
    assert!(
        started_text.contains("seed  Load sample tasks"),
        "{started_text}"
    );
    let pids = read_pids(&pids_file);

    let scene = text(&mcp.call("ui_scene", json!({"min_severity": "warn"})));
    assert!(
        scene.contains(r#""op":"scene""#) && scene.contains(r#""min_severity":"warn""#),
        "{scene}"
    );

    let click = text(&mcp.call(
        "ui_click",
        json!({"ref": "w3f9a", "observe": "scene", "app": "fake"}),
    ));
    assert!(
        click.contains(r#""op":"click""#)
            && click.contains(r#""ref":"w3f9a""#)
            && click.contains(r#""observe":"scene""#),
        "{click}"
    );

    let at_point = text(&mcp.call("ui_click", json!({"x": 10, "y": 20})));
    assert!(
        at_point.contains(r#""point":[10.0,20.0]"#) && at_point.contains(r#""observe":"diff""#),
        "{at_point}"
    );

    assert_fails(
        &mcp.call("ui_click", json!({"ref": "wgone"})),
        "ref_gone: wgone is gone; same words: w2bcd",
    );
    let blocked = assert_fails(
        &mcp.call("ui_click", json!({"ref": "wblock"})),
        "ui_blocked: the app's own code",
    );
    assert!(
        !blocked.contains("retry") && !blocked.contains("read again"),
        "{blocked}"
    );
    mcp.call("app_log", json!({}));
    let list = text(&mcp.call("app_list", json!({})));
    assert!(
        list.contains("blocked"),
        "a log read must keep the mark: {list}"
    );

    let shot = mcp.call("ui_screenshot", json!({}));
    assert_eq!(shot["content"][0]["type"], "image", "{shot}");
    assert_eq!(shot["content"][0]["data"], TINY_PNG);

    let seeded = text(&mcp.call(
        "app_command",
        json!({"name": "seed", "args": {"tasks": 20}}),
    ));
    assert_eq!(
        seeded.matches(r#"{"result":{"tasks":20}}"#).count(),
        1,
        "{seeded}"
    );
    assert_fails(
        &mcp.call("app_command", json!({"name": "nope"})),
        "unknown_command:",
    );

    let batch = text(&mcp.call(
        "ui_batch",
        json!({"steps": [
            {"tool": "ui_type_text", "ref": "w1", "text": "Milk"},
            {"tool": "ui_press_key", "key": "Enter"}
        ]}),
    ));
    assert!(
        batch.contains(r#""op":"press_key""#) && batch.contains(r#""observe":"diff""#),
        "{batch}"
    );
    let stopped_batch = mcp.call("ui_batch", json!({"steps": [{"tool": "ui_click", "ref": "wgone"}, {"tool": "ui_press_key", "key": "Enter"}]}));
    assert_fails(&stopped_batch, "ref_gone: step 1 of 2");

    for (tool, args, op) in [
        ("ui_find", json!({"text": "Save"}), "find"),
        ("ui_hover", json!({"ref": "w1"}), "hover"),
        ("ui_scroll", json!({"ref": "w1", "dy": -120}), "scroll"),
        ("ui_drag", json!({"from": "w1", "to": [5, 6]}), "drag"),
        ("ui_resize", json!({"width": 800, "height": 600}), "resize"),
        ("ui_wait_for", json!({"text": "Saved"}), "wait_for"),
        (
            "ui_wait_for",
            json!({"text": "Saved", "gone": true}),
            "wait_gone",
        ),
        ("ui_click", json!({"name": "Save"}), "click"),
        (
            "ui_drop_files",
            json!({"paths": ["/tmp/a.csv"]}),
            "drop_files",
        ),
        ("ui_set_clipboard", json!({"text": "hi"}), "set_clipboard"),
    ] {
        let reply = text(&mcp.call(tool, args));
        assert!(
            reply.contains(&format!(r#""op":"{op}""#)),
            "{tool}: {reply}"
        );
    }

    let records = |mcp: &mut Mcp, args: Value| text(&mcp.call("app_log", args));
    let first = records(&mut mcp, json!({"stream": "app"}));
    assert_eq!(first, "app records (next 1):\n0 panic: worker panicked");
    let later = records(&mut mcp, json!({"stream": "app", "since": 1}));
    assert_eq!(later, "app records (next 2):\n1 panic: worker panicked");
    let log = text(&mcp.call("app_log", json!({})));
    assert!(
        log.contains("fake app listening on 127.0.0.1:")
            && log.contains("0 panic: worker panicked"),
        "{log}"
    );
    assert_fails(
        &mcp.call("ui_click", json!({"ref": "w1", "x": 1, "y": 2})),
        "bad_args:",
    );
    assert_fails(
        &mcp.call("ui_click", json!({"ref": "w1", "buton": "secondary"})),
        "bad_args: ui_click takes no buton",
    );

    let stopped = mcp.call("app_stop", json!({}));
    assert!(text(&stopped).starts_with("stopped fake"), "{stopped}");
    assert_gone(pids, "app_stop");
    let list = text(&mcp.call("app_list", json!({})));
    assert!(list.contains("fake  exited (stopped)"), "{list}");
    assert_fails(&mcp.call("ui_scene", json!({})), "exited:");
}

#[test]
fn says_building_while_the_ready_file_is_late_then_ready() {
    let mut mcp = Mcp::start();
    let mut args = fake(json!({"FAKE_DELAY_MS": "1500"}));
    args["wait_s"] = json!(0);
    let first = text(&mcp.call("app_start", args.clone()));
    assert!(first.starts_with("building: fake"), "{first}");
    assert!(text(&mcp.call("app_list", json!({}))).contains("fake  building"));
    assert_fails(&mcp.call("ui_scene", json!({})), "building:");
    args["wait_s"] = json!(20);
    let second = text(&mcp.call("app_start", args));
    assert!(second.starts_with("ready: fake"), "{second}");
}

#[test]
fn an_app_that_exits_before_ready_returns_its_log_tail() {
    let mut mcp = Mcp::start();
    let body = assert_fails(
        &mcp.call("app_start", fake(json!({"FAKE_EXIT": "1"}))),
        "exited: fake exited (exit code 3)",
    );
    assert!(body.contains("could not compile `fake`"), "{body}");
}

#[test]
fn an_app_that_panics_shows_the_panic() {
    let mut mcp = Mcp::start();
    let body = assert_fails(
        &mcp.call("app_start", fake(json!({"FAKE_PANIC": "1"}))),
        "panicked: fake panicked",
    );
    assert!(body.contains("fake boom"), "{body}");
    let list = text(&mcp.call("app_list", json!({})));
    assert!(
        list.contains("fake  panicked:") && list.contains("fake boom"),
        "{list}"
    );
}

#[test]
fn a_stopped_app_reads_stopped_despite_an_old_panic_line() {
    let mut mcp = Mcp::start();
    let started = text(&mcp.call("app_start", fake(json!({"FAKE_PANIC_LINE": "1"}))));
    assert!(started.starts_with("ready: fake"), "{started}");
    mcp.call("app_stop", json!({}));
    let list = text(&mcp.call("app_list", json!({})));
    assert!(list.contains("fake  exited (stopped)"), "{list}");
}

#[test]
fn an_app_that_panics_in_a_call_shows_the_panic_though_its_socket_closed_first() {
    let mut mcp = Mcp::with_fake_app();
    let crashed = mcp.call("ui_click", json!({"ref": "wcrash"}));
    let body = assert_fails(&crashed, "panicked: fake panicked");
    assert!(body.contains("click boom"), "{body}");
}

#[test]
fn a_wrong_token_comes_back_as_bad_token() {
    let mut mcp = Mcp::start();
    assert_fails(
        &mcp.call("app_start", fake(json!({"FAKE_READY_TOKEN": "wrong"}))),
        "bad_token: wrong token",
    );
}

#[test]
fn refuses_an_app_on_another_wire_version() {
    let mut mcp = Mcp::start();
    let result = mcp.call("app_start", fake(json!({"FAKE_VERSION": "99"})));
    let body = text(&result);
    assert!(
        is_error(&result) && body.contains("refused: the app speaks wire version 99"),
        "{body}"
    );
}

#[test]
fn an_app_on_another_wire_version_is_stopped_when_its_build_outlasts_the_start() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();
    start_late(
        &mut mcp,
        fake(json!({"FAKE_VERSION": "99", "FAKE_PIDS": pids_file.display().to_string()})),
    );
    let body = assert_fails(&mcp.call("ui_scene", json!({})), "exited: fake exited");
    assert!(body.contains("wire version 99"), "{body}");
    assert_gone(read_pids(&pids_file), "a refused wire version");
}

#[test]
fn a_start_or_attach_that_fails_says_why() {
    let dir = tempfile::tempdir().expect("dir");
    let ready_file = dir.path().join("ready.json");
    std::fs::write(&ready_file, "not json").expect("write");
    let mut mcp = Mcp::start();
    assert_fails(
        &mcp.call("app_attach", json!({"ready_file": ready_file})),
        "bad_ready:",
    );
    assert_fails(
        &mcp.call("app_start", json!({"command": "/no/such/program"})),
        "spawn_failed:",
    );
}

#[test]
fn starting_a_running_apps_name_restarts_it() {
    let mut mcp = Mcp::start();
    let first = ready_pid(&mcp.call("app_start", fake(json!({}))));
    let second = ready_pid(&mcp.call("app_start", fake(json!({}))));
    assert_ne!(first, second);
    assert_pid_gone(first, "a restart");
    assert!(pid_alive(second));
}

#[test]
fn a_failed_attach_leaves_the_app_with_its_name_running() {
    let dir = tempfile::tempdir().expect("dir");
    let ready_file = dir.path().join("ready.json");
    // Our own pid is alive, and nothing listens on port 1.
    let dead = Ready {
        egui_headless: PROTOCOL_VERSION,
        addr: "127.0.0.1:1".into(),
        token: TOKEN.into(),
        pid: std::process::id(),
        app: "fake".into(),
    };
    std::fs::write(&ready_file, serde_json::to_string(&dead).expect("json")).expect("write");
    let mut mcp = Mcp::with_fake_app();
    let attach = json!({"app": "fake", "ready_file": ready_file});
    assert_fails(&mcp.call("app_attach", attach), "io:");
    ok(mcp.call("ui_find", json!({"text": "x"})));
}

#[test]
fn attaches_to_a_running_app_and_lets_it_go() {
    let dir = tempfile::tempdir().expect("dir");
    let ready_file = dir.path().join("ready.json");
    let mut app = run_fake_app(&ready_file);
    let mut mcp = Mcp::start();
    let attached = text(&mcp.call(
        "app_attach",
        json!({"ready_file": ready_file.display().to_string()}),
    ));
    assert!(attached.starts_with("ready: fake"), "{attached}");
    assert!(text(&mcp.call("ui_find", json!({"text": "Add"}))).contains(r#""op":"find""#));
    let stopped = text(&mcp.call("app_stop", json!({})));
    assert!(stopped.starts_with("detached from fake"), "{stopped}");
    assert!(
        app.try_wait().expect("wait").is_none(),
        "an attached app must keep running"
    );
    drop(app.stdin.take());
    let _ = app.wait();
}

#[test]
fn a_surface_reaches_the_app_and_the_ready_line_says_how_to_act() {
    let mut mcp = Mcp::start();
    let mut args = fake(json!({}));
    args["surface"] = json!("phone");
    let ready = text(&mcp.call("app_start", args));
    let head = ready.lines().next().expect("a line");
    assert!(
        head.ends_with(" · phone: act with ui_tap, ui_hold, ui_swipe, ui_pinch"),
        "{ready}"
    );
    let plain = text(&mcp.call("app_start", fake(json!({}))));
    assert!(!plain.contains("ui_tap"), "{plain}");
}

#[test]
fn an_app_that_takes_no_surface_is_refused_and_stopped() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();
    let mut args = fake(json!({"FAKE_OLD": "1", "FAKE_PIDS": pids_file.display().to_string()}));
    args["surface"] = json!("phone");
    let body = assert_fails(
        &mcp.call("app_start", args),
        "refused: fake did not take surface phone",
    );
    assert!(body.contains("Update that crate"), "{body}");
    assert_gone(read_pids(&pids_file), "a refused surface");
}

#[test]
fn an_app_that_takes_no_surface_is_refused_when_its_build_outlasts_the_start() {
    let mut mcp = Mcp::start();
    let mut args = fake(json!({"FAKE_OLD": "1"}));
    args["surface"] = json!("phone");
    start_late(&mut mcp, args);
    assert_fails(
        &mcp.call("ui_scene", json!({})),
        "refused: fake did not take surface phone",
    );
}

/// Starts the fake app so the start returns "building", then waits until it has built.
fn start_late(mcp: &mut Mcp, mut args: Value) {
    args["env"]["FAKE_DELAY_MS"] = json!("500");
    args["wait_s"] = json!(0);
    let first = text(&mcp.call("app_start", args));
    assert!(first.starts_with("building: fake"), "{first}");
    let built = poll_until(Duration::from_secs(20), || {
        !text(&mcp.call("app_list", json!({}))).contains("fake  building")
    });
    assert!(built, "the fake app never got ready");
}

#[test]
fn a_swipe_from_a_point_written_wrong_says_how_to_write_it() {
    let mut mcp = Mcp::with_fake_app();
    let wrong = mcp.call("ui_swipe", json!({"from": {"x": 5, "y": 5}, "dy": -100}));
    let said = wrong.to_string();
    assert!(
        said.contains("a ref like") && said.contains("[x, y]"),
        "{said}"
    );
}

#[test]
fn finger_tools_send_their_acts_and_a_batch_keeps_what_a_hold_showed() {
    let mut mcp = Mcp::with_fake_app();
    for (tool, args, op) in [
        ("ui_tap", json!({"ref": "w1"}), "tap"),
        ("ui_swipe", json!({"from": "w1", "dy": -300}), "swipe"),
        ("ui_pinch", json!({"ref": "w1", "scale": 2}), "pinch"),
    ] {
        let sent = text(&mcp.call(tool, args));
        assert!(sent.contains(&format!(r#""op":"{op}""#)), "{sent}");
    }
    let steps = |last: &str| json!({"steps": [{"tool": "ui_hold", "ref": "w1"}, {"tool": "ui_click", "ref": last}]});
    let shown = "step 1: while held 1000 ms at 5,5:\nscene 3 since 2 · settled\n+ wmenu label \"Menu row\"\n";
    let reply = text(&mcp.call("ui_batch", steps("w2")));
    assert!(
        reply.starts_with(shown) && !reply.contains("after the lift"),
        "{reply}"
    );
    let failed = assert_fails(
        &mcp.call("ui_batch", steps("wgone")),
        "ref_gone: step 2 of 2: wgone is gone",
    );
    assert!(failed.contains(shown.trim_end()), "{failed}");
}

fn click(r: &str) -> Value {
    json!({"tool": "ui_click", "ref": r})
}

#[test]
fn a_failed_batch_says_which_steps_ran_and_what_they_changed() {
    let mut mcp = Mcp::with_fake_app();
    let mut run = |args: Value| text(&mcp.call("ui_batch", args));
    let gone =
        "ref_gone: step 2 of 3: wgone is gone; same words: w2bcd\nstep 1 ran; step 3 did not";
    let middle = json!([click("w1"), click("wgone"), click("w3")]);
    let changes = r#"{"op":"changes","max_ms":1500}"#;
    assert_eq!(
        run(json!({"steps": middle, "max_ms": 9})),
        format!("{gone}\n{changes}")
    );
    assert_eq!(
        run(json!({"steps": middle, "observe": "none"})),
        format!("{gone}. Next: ui_scene")
    );
    let whole = run(json!({"steps": middle, "observe": "scene"}));
    assert!(
        whole.starts_with(&format!("{gone}\n{{\"op\":\"scene\"")),
        "{whole}"
    );
    let first = run(json!({"steps": [click("wgone"), click("w1")]}));
    assert!(
        first.ends_with("w2bcd\nstep 2 did not run"),
        "nothing ran, so nothing is read: {first}"
    );
    let tap = json!({"tool": "ui_tap", "ref": "wslow"});
    let last = run(json!({"steps": [tap, click("w1"), click("wgone")]}));
    let noted = format!("\nsteps 1 to 2 ran\nstep 1: note: a slow tap\n{changes}");
    assert!(last.ends_with(&noted), "{last}");
    let blocked = run(json!({"steps": [click("w1"), click("wblock")]}));
    assert!(
        blocked.starts_with("ui_blocked: step 2 of 2")
            && blocked.ends_with("\nstep 1 ran. Next: ui_scene"),
        "{blocked}"
    );
    let bad = run(json!({"steps": [click("w1"), {"tool": "ui_find", "text": "x"}]}));
    assert!(
        bad.starts_with("bad_args: step 2:") && bad.ends_with("; no step ran"),
        "{bad}"
    );
}

/// Sends a batch that waits a second, then has the app say so on stderr. Returns its call's id
/// once its first step runs, with no reply read yet.
fn begin_wait_then_say(mcp: &mut Mcp) -> u64 {
    mcp.next_id += 1;
    let id = mcp.next_id;
    let steps = json!([{"tool": "ui_wait_for", "text": "slow"}, click("wsay")]);
    let params = json!({"name": "ui_batch", "arguments": {"steps": steps}});
    mcp.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}));
    std::thread::sleep(Duration::from_millis(300));
    id
}

fn named(name: &str) -> Value {
    let mut args = fake(json!({}));
    args["app"] = json!(name);
    args
}

#[test]
fn a_batch_stays_on_one_app_when_another_starts() {
    let mut mcp = Mcp::start();
    ok(mcp.call("app_start", named("one")));
    begin_wait_then_say(&mut mcp);
    ok(mcp.call("app_start", named("two")));
    let mut log = |app: &str| text(&mcp.call("app_log", json!({"app": app, "stream": "stderr"})));
    assert!(poll_until(Duration::from_secs(5), || log("one")
        .contains("clicked wsay")));
    assert!(!log("two").contains("clicked wsay"));
}

#[test]
fn a_cancelled_batch_sends_no_more_steps() {
    let mut mcp = Mcp::with_fake_app();
    let id = begin_wait_then_say(&mut mcp);
    mcp.send(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id}}),
    );
    // This waits its turn behind the batch's first step, and a second step would run by then.
    ok(mcp.call("ui_find", json!({"text": "x"})));
    std::thread::sleep(Duration::from_millis(300));
    let log = text(&mcp.call("app_log", json!({"stream": "stderr"})));
    assert!(!log.contains("clicked wsay"), "{log}");
}

#[test]
fn a_batch_that_ends_in_a_wait_still_shows_what_its_steps_changed() {
    let mut mcp = Mcp::with_fake_app();
    let wait = json!({"tool": "ui_wait_for", "text": "Saved"});
    let steps = json!({"steps": [click("w1"), wait]});
    let reply = text(&mcp.call("ui_batch", steps));
    assert_eq!(
        reply,
        "step 2 found \"Saved\"\n{\"op\":\"changes\",\"max_ms\":1500}"
    );
    let quiet = json!({"steps": [click("w1"), wait], "observe": "none"});
    let reply = text(&mcp.call("ui_batch", quiet));
    assert!(reply.contains(r#""op":"wait_for""#), "{reply}");
}

#[test]
fn an_app_on_an_older_crate_still_gets_the_steps_named() {
    let mut mcp = Mcp::start();
    let mut start = fake(json!({"FAKE_OLD": "1"}));
    start["app"] = json!("old");
    mcp.call("app_start", start);
    let failed = text(&mcp.call("ui_batch", json!({"steps": [click("w1"), click("wgone")]})));
    assert!(failed.ends_with("\nstep 1 ran. Next: ui_scene"), "{failed}");
}

/// The pid in a "ready: name (pid N)" reply.
fn ready_pid(result: &Value) -> u32 {
    let body = text(result);
    let pid = body
        .split("(pid ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .unwrap_or_else(|| panic!("no pid in {body}"));
    pid.parse().expect("pid")
}

fn assert_pid_gone(pid: u32, cause: &str) {
    let gone = poll_until(END_WAIT, || !pid_alive(pid));
    assert!(gone, "app {pid} outlived {cause}");
}

#[test]
fn an_attach_that_takes_a_name_ends_the_app_that_had_it() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let ready_file = dir.path().join("ready.json");
    let mut other = run_fake_app(&ready_file);
    let mut mcp = Mcp::start();
    mcp.call(
        "app_start",
        fake(json!({"FAKE_PIDS": pids_file.display().to_string(), "FAKE_IGNORE_STDIN": "1"})),
    );
    let pids = read_pids(&pids_file);
    let attached = text(&mcp.call(
        "app_attach",
        json!({"app": "fake", "ready_file": ready_file.display().to_string()}),
    ));
    assert!(attached.starts_with("ready: fake"), "{attached}");
    assert_gone(pids, "an attach that took its name");
    mcp.quit();
    drop(other.stdin.take());
    let _ = other.wait();
}

#[test]
fn an_attach_to_the_servers_own_app_leaves_it_running() {
    let mut mcp = Mcp::with_fake_app();
    let list = text(&mcp.call("app_list", json!({})));
    let ready_file = log_folder(&list).join("ready.json");
    let attach = json!({"app": "fake", "ready_file": ready_file.display().to_string()});
    assert_fails(&mcp.call("app_attach", attach), "refused:");
    ok(mcp.call("ui_find", json!({"text": "x"})));
}

#[test]
fn a_start_does_not_wait_on_an_attach_to_an_app_that_never_answers() {
    let dir = tempfile::tempdir().expect("dir");
    let mute = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let ready = json!({
        "egui_headless": PROTOCOL_VERSION, "addr": mute.local_addr().expect("addr").to_string(),
        "token": "t", "pid": std::process::id(), "app": "mute",
    });
    let ready_file = dir.path().join("ready.json");
    std::fs::write(&ready_file, ready.to_string()).expect("write");
    let mut mcp = Mcp::start();
    mcp.next_id += 1;
    let id = mcp.next_id;
    let params = json!({"name": "app_attach", "arguments": {"ready_file": ready_file}});
    mcp.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params}));
    std::thread::sleep(Duration::from_millis(300));
    let began = Instant::now();
    ok(mcp.call("app_start", named("one")));
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn two_starts_at_once_leave_no_app_behind() {
    let mut mcp = Mcp::start();
    let args = fake(json!({"FAKE_IGNORE_STDIN": "1"}));
    let [first, second] = mcp.requests([
        (
            "tools/call",
            json!({"name": "app_start", "arguments": args.clone()}),
        ),
        (
            "tools/call",
            json!({"name": "app_start", "arguments": args}),
        ),
    ]);
    let pids = [ready_pid(&first), ready_pid(&second)];
    mcp.quit();
    for pid in pids {
        assert_pid_gone(pid, "the server");
    }
}

#[test]
fn a_derived_name_never_replaces_another_running_app() {
    let mut mcp = Mcp::start();
    let unnamed = |env: Value| {
        let mut args = fake(env);
        args.as_object_mut().expect("object").remove("app");
        args
    };
    let first = mcp.call("app_start", unnamed(json!({"FAKE_ONE": "1"})));
    assert!(text(&first).starts_with("ready: "), "{first}");
    assert_fails(
        &mcp.call("app_start", unnamed(json!({"FAKE_TWO": "1"}))),
        "name_taken:",
    );
    assert!(!is_error(&mcp.call("ui_find", json!({"text": "x"}))));
}

#[test]
fn the_default_app_is_the_last_one_running() {
    let mut mcp = Mcp::start();
    mcp.call("app_start", named("one"));
    mcp.call("app_start", named("two"));
    mcp.call("app_stop", json!({"app": "two"}));
    let list = text(&mcp.call("app_list", json!({})));
    assert!(list.contains("* one  ready"), "{list}");
    let found = mcp.call("ui_find", json!({"text": "x"}));
    assert!(!is_error(&found), "{found}");
}

#[test]
fn quitting_the_server_kills_its_apps() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();
    let started = text(&mcp.call(
        "app_start",
        fake(json!({"FAKE_PIDS": pids_file.display().to_string()})),
    ));
    assert!(started.starts_with("ready: fake"), "{started}");
    let pids = read_pids(&pids_file);
    mcp.quit();
    assert_gone(pids, "the server");
}

#[test]
fn a_signal_to_the_server_kills_its_apps() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();
    mcp.call(
        "app_start",
        fake(json!({"FAKE_PIDS": pids_file.display().to_string(), "FAKE_IGNORE_STDIN": "1"})),
    );
    let pids = read_pids(&pids_file);
    let logs = log_folder(&text(&mcp.call("app_list", json!({}))));
    ask_to_end(&mcp.child);
    assert_gone(pids, "the server");
    // stdin stays open: the server must exit on the signal alone.
    let exited = poll_until(END_WAIT, || mcp.child.try_wait().expect("wait").is_some());
    assert!(exited, "the server outlived a signal with stdin open");
    assert!(!logs.exists(), "{} outlived the server", logs.display());
}

/// A server that is killed runs no code of its own, so what ends the app is its stdin closing.
#[test]
fn killing_the_server_outright_ends_its_app() {
    let mut mcp = Mcp::start();
    let pid = ready_pid(&mcp.call("app_start", fake(json!({}))));
    assert!(pid_alive(pid));
    mcp.child.kill().expect("kill");
    assert_pid_gone(pid, "the server");
}

/// On Windows the job ends with the server too, and takes what pays no heed to stdin.
#[cfg(windows)]
#[test]
fn killing_the_server_outright_ends_its_app_and_the_apps_child() {
    let dir = tempfile::tempdir().expect("dir");
    let pids_file = dir.path().join("pids");
    let mut mcp = Mcp::start();
    let args = json!({"FAKE_PIDS": pids_file.display().to_string(), "FAKE_IGNORE_STDIN": "1"});
    ok(mcp.call("app_start", fake(args)));
    let pids = read_pids(&pids_file);
    assert!(pid_alive(pids.0) && pid_alive(pids.1));
    mcp.child.kill().expect("kill");
    assert_gone(pids, "the server");
}

/// The log folder an `app_list` line names.
fn log_folder(list: &str) -> PathBuf {
    let path = list
        .split("logs ")
        .nth(1)
        .unwrap_or_else(|| panic!("no logs in {list}"));
    PathBuf::from(path.trim())
}

/// Start time and per-call overhead against the fake app. Prints the numbers.
#[test]
fn start_and_call_overhead_stay_small() {
    // The first run of a freshly linked binary pays a one-time code signature check on macOS
    // (about 190 ms here), which an installed server pays once, not per start.
    Mcp::start().quit();
    let begin = Instant::now();
    let mut mcp = Mcp::start();
    let start = begin.elapsed();
    mcp.call("app_start", fake(json!({})));
    let mut times: Vec<Duration> = (0..200)
        .map(|_| {
            let t = Instant::now();
            mcp.call("ui_click", json!({"ref": "w1"}));
            t.elapsed()
        })
        .collect();
    times.sort();
    let (p50, p95) = (times[100], times[190]);
    eprintln!(
        "server start to initialize reply: {start:?}; ui_click round trip p50 {p50:?}, p95 {p95:?}"
    );
    // A shared machine is too uneven to hold to a time, so there the numbers are only printed.
    if std::env::var_os("CI").is_some() {
        return;
    }
    // The start budget; a debug build starts in about 10 ms, so this holds for both builds.
    assert!(start < Duration::from_millis(200), "start took {start:?}");
    assert!(p95 < Duration::from_millis(100), "p95 {p95:?}");
}

/// The text of a call that has to succeed.
fn ok(result: Value) -> String {
    assert!(!is_error(&result), "{result}");
    text(&result)
}

/// Start arguments for the demo app, built from this repo, with `extra` ones added.
fn demo_start(extra: Value) -> Value {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut args = json!({
        "command": "cargo",
        "args": ["run", "--example", "demo"],
        "cwd": root.display().to_string(),
        "wait_s": 600
    });
    args.as_object_mut()
        .expect("object")
        .extend(extra.as_object().expect("object").clone());
    args
}

/// The ref a scene gives `what`, like `button "Help"`.
fn ref_of(scene: &str, what: &str) -> String {
    let at = scene
        .find(&format!(":{what}"))
        .unwrap_or_else(|| panic!("no {what} in {scene}"));
    let before = &scene[..at];
    before[before.rfind([' ', '\n']).map_or(0, |i| i + 1)..].to_owned()
}

/// The number after "keys seen: " in a read.
fn keys_seen(read: &str) -> u64 {
    let rest = read.split("keys seen: ").nth(1).expect("keys seen");
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().expect("count")
}

/// Every tool against the real demo app:
/// `cargo test -p egui-headless-mcp --test e2e -- --ignored demo`.
#[test]
#[ignore = "needs the demo app and a GPU adapter"]
fn drives_the_demo_app() {
    let dir = tempfile::tempdir().expect("dir");
    let mut mcp = Mcp::start();

    let started = ok(mcp.call("app_start", demo_start(json!({}))));
    assert!(
        started.starts_with("ready: demo") && started.contains("command seed"),
        "{started}"
    );
    assert!(ok(mcp.call("app_commands", json!({}))).contains("command clear"));
    let scene = ok(mcp.call("ui_scene", json!({})));
    assert!(scene.contains(r#"label "0 open""#), "{scene}");
    let field = ref_of(&scene, r#"textinput "New task""#);
    let help = ref_of(&scene, r#"button "Help""#);
    let open_file = ref_of(&scene, r#"button "Open file…""#);
    assert!(ok(mcp.call("ui_find", json!({"text": "new task"}))).contains(&field));
    let table = ok(mcp.call("ui_scene", json!({"format": "table", "root": field})));
    assert!(table.contains(&field), "{table}");

    // A batch's diff covers every step, not the last alone.
    let batch = ok(mcp.call(
        "ui_batch",
        json!({"steps": [
            {"tool": "ui_type_text", "ref": field, "text": "Milk"},
            {"tool": "ui_press_key", "key": "Enter"},
            {"tool": "ui_click", "ref": help}
        ]}),
    ));
    for want in [r#"label "Milk""#, r#"label "1 open""#, r#"window "Help""#] {
        assert!(batch.contains(want), "the batch diff lacks {want}: {batch}");
    }

    // A Tab walk in one batch names each stop before the last; the diff names the last.
    let tab = json!({"tool": "ui_press_key", "key": "Tab"});
    let walk = ok(mcp.call("ui_batch", json!({"steps": [tab, tab, tab]})));
    assert!(
        walk.starts_with("step 1 focus w") && walk.contains("\nstep 2 focus w"),
        "{walk}"
    );
    assert!(!walk.contains("step 3 focus"), "{walk}");

    // A command's result and an error's kind each show once.
    let seeded = ok(mcp.call("app_command", json!({"name": "seed", "args": {"n": 2}})));
    assert_eq!(
        seeded.matches(r#"{"result":{"tasks":3}}"#).count(),
        1,
        "{seeded}"
    );
    let scene = ok(mcp.call("ui_scene", json!({})));
    let delete = ref_of(&scene, r#"button "Delete""#);
    assert!(ok(mcp.call("ui_click", json!({"ref": delete}))).contains(r#"label "2 open""#));
    let gone = assert_fails(&mcp.call("ui_click", json!({"ref": delete})), "ref_gone: ");
    assert_eq!(gone.matches("ref_gone").count(), 1, "{gone}");

    // A batch that fails part way shows what the steps before it did, once.
    let field_step = |words: &str| json!({"tool": "ui_type_text", "ref": field, "text": words});
    let enter = json!({"tool": "ui_press_key", "key": "Enter"});
    let missing = json!({"tool": "ui_wait_for", "text": "zebra", "max_ms": 200});
    for (words, last, open, kind) in [
        (
            "Rent",
            json!({"tool": "ui_click", "ref": delete}),
            "3 open",
            "ref_gone: ",
        ),
        ("Bread", missing, "4 open", "timeout: "),
    ] {
        let steps = json!({"steps": [field_step(words), enter, last, enter]});
        let failed = assert_fails(&mcp.call("ui_batch", steps), kind);
        assert!(
            failed.contains("steps 1 to 2 ran; step 4 did not"),
            "{failed}"
        );
        assert!(failed.contains(&format!(r#"label "{open}""#)), "{failed}");
        let next = ok(mcp.call("ui_press_key", json!({"key": "F5"})));
        assert!(!next.contains(open), "{next}");
    }
    // A wait or a resize inside a batch takes none of its changes away.
    let shown = json!({"tool": "ui_wait_for", "text": "Eggs"});
    let resize = json!({"tool": "ui_resize", "width": 800, "height": 600});
    let batch = ok(mcp.call(
        "ui_batch",
        json!({"steps": [field_step("Eggs"), enter, shown, resize, shown]}),
    ));
    assert!(batch.contains(r#"label "5 open""#), "{batch}");

    // A batch acts by name on what an earlier step opened, and each step says what it used.
    let named = ok(mcp.call(
        "ui_batch",
        json!({"steps": [
            {"tool": "ui_click", "name": "List", "role": "combobox"},
            {"tool": "ui_click", "name": "Errands"},
            {"tool": "ui_type_text", "name": "New task", "text": "Stamps"},
            {"tool": "ui_click", "name": "Add"},
            {"tool": "ui_wait_for", "text": "Stamps", "role": "textinput", "gone": true},
            {"tool": "ui_wait_for", "text": "6 open"}
        ]}),
    ));
    for want in [
        "step 1: name \"List\" is w",
        "step 2: name \"Errands\" is w",
        "step 5 gone: \"Stamps\"",
        "step 6 found \"6 open\": ",
        "label \"Stamps\"",
    ] {
        assert!(named.contains(want), "no {want} in {named}");
    }

    ok(mcp.call("ui_hover", json!({"ref": help})));
    ok(mcp.call("ui_scroll", json!({"x": 100, "y": 100, "dy": -120})));
    ok(mcp.call("ui_drag", json!({"from": [400, 400], "to": [420, 420]})));
    ok(mcp.call("ui_set_clipboard", json!({"text": "hi"})));
    assert!(ok(mcp.call("ui_wait_for", json!({"text": "Tasks"}))).contains("Tasks"));
    let file = dir.path().join("groceries.csv");
    std::fs::write(&file, "milk\n").expect("file");
    let dropped = ok(mcp.call(
        "ui_drop_files",
        json!({"paths": [file.display().to_string()]}),
    ));
    assert!(dropped.contains("groceries.csv"), "{dropped}");
    assert_fails(
        &mcp.call("ui_resize", json!({"width": 0, "height": 600})),
        "bad_request:",
    );
    ok(mcp.call("ui_resize", json!({"width": 900, "height": 700})));
    let shot = mcp.call("ui_screenshot", json!({}));
    assert_eq!(shot["content"][1]["type"], "image", "{shot}");
    assert!(text(&shot).starts_with("900x700 px PNG"), "{shot}");
    let saved = dir.path().join("shot.png");
    ok(mcp.call(
        "ui_screenshot",
        json!({"path": saved.display().to_string()}),
    ));
    assert!(saved.exists());

    // A scene saved for a script holds refs that work, and says so in one line.
    let saved = dir.path().join("scene.json");
    let path = saved.display().to_string();
    let said = ok(mcp.call("ui_scene", json!({"path": path})));
    assert!(
        said.starts_with(&format!("saved {path} · scene ")),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    let scene = std::fs::read_to_string(&saved).expect("the saved scene");
    let scene: Value = serde_json::from_str(&scene).expect("json");
    assert_eq!(scene["size"], json!([900.0, 700.0]));
    let widgets = scene["widgets"].as_array().expect("widgets");
    assert!(widgets.iter().any(|w| w["ref"] == *field), "{scene}");

    // A scroll inside a batch says what it moved; the last step's line ends the diff.
    ok(mcp.call("app_command", json!({"name": "seed", "args": {"n": 60}})));
    let down = json!({"tool": "ui_scroll", "x": 120, "y": 280, "dy": -100});
    let scrolled = ok(mcp.call("ui_batch", json!({"steps": [down, down]})));
    assert!(scrolled.starts_with("step 1: the list at y"), "{scrolled}");
    let last = scrolled.lines().last().expect("a line");
    for line in [scrolled.lines().next().expect("a line"), last] {
        assert!(line.contains(" moved 100 pt down, "), "{scrolled}");
    }

    // Attach to the same app by its ready file, then let it go.
    let list = ok(mcp.call("app_list", json!({})));
    let ready_file = log_folder(&list).join("ready.json");
    let attached = ok(mcp.call(
        "app_attach",
        json!({"app": "again", "ready_file": ready_file.display().to_string()}),
    ));
    assert!(attached.starts_with("ready: again"), "{attached}");
    assert!(ok(mcp.call("app_stop", json!({"app": "again"}))).starts_with("detached from again"));

    // An action held by a long task runs once: no reply invites a resend, and a key pressed
    // during the hold is seen at most once.
    let before = keys_seen(&ok(mcp.call("ui_find", json!({"text": "keys seen"}))));
    let held = mcp.call("ui_click", json!({"app": "demo", "ref": open_file}));
    let held_text = text(&held);
    assert!(!held_text.contains("retry"), "{held_text}");
    if held_text.starts_with("ui_blocked:") {
        assert!(held_text.contains("Do not send it again"), "{held_text}");
        ok(mcp.call("app_log", json!({})));
        assert!(ok(mcp.call("app_list", json!({}))).contains("blocked"));
    }
    let pressed = text(&mcp.call("ui_press_key", json!({"key": "A"})));
    assert!(!pressed.contains("retry"), "{pressed}");
    std::thread::sleep(Duration::from_secs(5));
    let after = keys_seen(&ok(mcp.call("ui_find", json!({"text": "keys seen"}))));
    assert!(
        after <= before + 1,
        "keys seen went from {before} to {after}"
    );

    let log = ok(mcp.call("app_log", json!({"stream": "app"})));
    assert!(log.contains("app records (next "), "{log}");
    assert!(ok(mcp.call("app_stop", json!({}))).starts_with("stopped demo"));
}

/// A phone run end to end: its screen, a tap, a held tooltip in a batch, a swipe down the list,
/// and a mouse turned away.
#[test]
#[ignore = "needs the demo app and a GPU adapter"]
fn a_finger_drives_the_demo_app_on_a_phone() {
    let mut mcp = Mcp::start();
    ok(mcp.call("app_start", demo_start(json!({"surface": "phone"}))));
    ok(mcp.call("app_command", json!({"name": "seed", "args": {"n": 40}})));
    let scene = ok(mcp.call("ui_scene", json!({})));
    assert!(scene.contains(" · phone · 360x780 pt"), "{scene}");
    let urgent = ref_of(&scene, r#"checkbox "Urgent""#);
    let help = ref_of(&scene, r#"button "Help""#);

    let refused = assert_fails(
        &mcp.call("ui_click", json!({"ref": urgent})),
        "bad_request:",
    );
    assert!(refused.contains("Use ui_tap."), "{refused}");
    let held = ok(mcp.call(
        "ui_batch",
        json!({"steps": [{"tool": "ui_tap", "ref": urgent}, {"tool": "ui_hold", "ref": help}, {"tool": "ui_press_key", "key": "Tab"}]}),
    ));
    assert!(held.starts_with("step 2: while held 1000 ms at "), "{held}");
    assert!(held.contains("Opens a short guide"), "{held}");
    let swiped = ok(mcp.call(
        "ui_swipe",
        json!({"from": [120, 280], "dy": -150, "rest": true}),
    ));
    assert!(swiped.contains(r#"label "Water plants 2""#), "{swiped}");
    let last = swiped.trim_end().lines().last().expect("a line");
    assert!(last.contains(" pt down, "), "{swiped}");
    ok(mcp.call("app_stop", json!({})));
}

/// The demo's planted keyboard fault: a button at the foot of the screen, lost once the
/// keyboard is up, and the same page made to clear it.
#[test]
#[ignore = "needs the demo app and a GPU adapter"]
fn a_phones_keyboard_covers_the_demos_note_sheet() {
    let mut mcp = Mcp::start();
    ok(mcp.call("app_start", demo_start(json!({"surface": "phone"}))));
    let typing_on = |mcp: &mut Mcp, safe: bool| {
        ok(mcp.call(
            "app_command",
            json!({"name": "sheet", "args": {"safe": safe}}),
        ));
        let note = ref_of(&ok(mcp.call("ui_scene", json!({}))), r#"textinput "Note""#);
        ok(mcp.call("ui_tap", json!({"ref": note, "observe": "none"})));
        ok(mcp.call("ui_scene", json!({})))
    };
    let planted = typing_on(&mut mcp, false);
    let flag = planted.lines().find(|l| l.contains("UNDER_BARS"));
    let flag = flag.unwrap_or_else(|| panic!("no flag in {planted}"));
    assert!(flag.contains("keyboard covers 1 control"), "{flag}");
    assert!(flag.contains("Save note"), "{flag}");
    let save = json!({"ref": ref_of(&planted, r#"button "Save note""#)});
    let refused = assert_fails(&mcp.call("ui_tap", save.clone()), "bad_request:");
    assert!(refused.contains("lies under the keyboard"), "{refused}");

    let safe = typing_on(&mut mcp, true);
    assert!(safe.contains("keyboard from y438"), "{safe}");
    assert!(safe.contains(r#"button "Save note""#), "{safe}");
    assert!(!safe.contains("UNDER_BARS"), "{safe}");
    let saved = ok(mcp.call("ui_tap", save));
    assert!(saved.contains("notes saved: 1"), "{saved}");
    ok(mcp.call("app_stop", json!({})));
}

/// The design reads against the real demo: tooltips, a hover card, a hover wall, a hover fade,
/// full words, edges, a row that is one button, region pictures, and the header's pixels:
/// `cargo test -p egui-headless-mcp --test e2e -- --ignored design_reads`.
#[test]
#[ignore = "needs the demo app and a GPU adapter"]
fn design_reads_on_the_demo_app() {
    let dir = tempfile::tempdir().expect("dir");
    let mut mcp = Mcp::start();
    let start = demo_start(json!({"size": [640, 480]}));
    ok(mcp.call("app_start", start.clone()));
    ok(mcp.call("app_command", json!({"name": "seed", "args": {"n": 6}})));
    let scene = ok(mcp.call("ui_scene", json!({})));
    assert!(scene.starts_with("scene 2 · 640x480 pt @1x"), "{scene}");
    let (help, details) = (
        ref_of(&scene, r#"button "Help""#),
        ref_of(&scene, r#"button "Details""#),
    );

    // A hover names its tooltip, and names it again when nothing changed.
    let tip = ok(mcp.call("ui_hover", json!({"ref": help})));
    let line = format!("4 pt below {help} button \"Help\"");
    assert!(
        tip.contains("\ntooltip: \"Opens a short guide to the app\" · y") && tip.ends_with(&line),
        "{tip}"
    );
    let again = ok(mcp.call("ui_hover", json!({"ref": help})));
    assert!(
        again.contains("no changes\ntooltip: \"Opens a short guide"),
        "{again}"
    );

    // A hover whose lead wraps is a wall; find prints its words whole on request.
    let wall = ok(mcp.call("ui_hover", json!({"ref": details})));
    assert!(
        wall.contains("! new warn HOVER_WALL tooltip lead \"Shows more"),
        "{wall}"
    );
    assert!(ok(mcp.call("ui_find", json!({"text": "Shows more"}))).contains("[...]"));
    let whole = ok(mcp.call("ui_find", json!({"text": "Shows more", "full": true})));
    assert!(
        whole.contains("Click it again to hide the details.\""),
        "{whole}"
    );

    // A chart hover fades the other bars: faded, not low contrast. Its tooltip's figures make
    // a column, so it is no wall.
    let chart = ok(mcp.call("ui_hover", json!({"x": 330, "y": 320})));
    assert!(
        chart.contains("tooltip: \"Home\" · ") && chart.contains("3 lines"),
        "{chart}"
    );
    assert!(!chart.contains("HOVER_WALL"), "{chart}");
    let part = mcp.call("ui_scene", json!({"region": [280, 230, 360, 130]}));
    let part_text = text(&part);
    assert!(part_text.contains("\"Work 2\"(faded)"), "{part_text}");
    assert!(!part_text.contains("LOW_CONTRAST"), "{part_text}");
    // The chart's bars read as shapes with their size, so a hover can aim at one.
    assert_eq!(
        part_text.matches("| shape 67x70 \"\" @").count(),
        3,
        "{part_text}"
    );
    // The next diff runs from that region read.
    let number = part_text
        .strip_prefix("scene ")
        .and_then(|t| t.split(' ').next())
        .expect("a scene number")
        .to_owned();
    let next = ok(mcp.call("ui_hover", json!({"x": 420, "y": 320})));
    assert!(next.contains(&format!(" since {number} ")), "{next}");

    // Many hovers in one call: each target's tooltip, its flags, and a point with none.
    let many = ok(mcp.call(
        "ui_hover_many",
        json!({"targets": [help, details, [330, 320], [600, 20]]}),
    ));
    let lines: Vec<&str> = many.lines().collect();
    assert!(lines[0].ends_with(" · 4 hovers"), "{many}");
    assert!(
        lines[1].starts_with(&format!("1 {help}: \"Opens a short guide to the app\" · ")),
        "{many}"
    );
    assert!(
        lines[2].starts_with(&format!("2 {details}: \"Shows more"))
            && lines[3].starts_with("  ! warn HOVER_WALL tooltip lead \"Shows more"),
        "{many}"
    );
    assert!(
        lines[4].starts_with("3 330,320: \"Home\" · ") && lines[4].contains("3 lines"),
        "{many}"
    );
    assert_eq!(lines[5], "4 600,20: no tooltip", "{many}");

    // Edges: the page's columns, and no near miss on the demo.
    let edges = ok(mcp.call("ui_edges", json!({})));
    assert!(
        edges.contains("\nleft x8: ") && edges.contains("\nleft x36: 6 boxes"),
        "{edges}"
    );
    assert!(!edges.contains("near miss"), "{edges}");

    // A hover card on the tooltip order lies over the form; a hover on the field under it
    // lands on the field's centre, and the card goes.
    let (open, field) = (
        ref_of(&scene, r#"button "Open file…""#),
        ref_of(&scene, r#"textinput "New task""#),
    );
    let card = ok(mcp.call("ui_hover", json!({"ref": open})));
    assert!(
        card.contains("tooltip: \"Opens a file of tasks.\" · ")
            && card.contains("below the pointer at "),
        "{card}"
    );
    // The card covers the form, not the button it is shown for: no fault.
    assert!(!card.contains("COVERED"), "{card}");
    let under = ok(mcp.call("ui_hover", json!({"ref": field})));
    assert!(
        under.contains("- ") && under.ends_with("\ntooltip: none"),
        "{under}"
    );

    // A key row in the help window is one button that draws its words apart.
    ok(mcp.call("ui_click", json!({"ref": help})));
    let keys = ok(mcp.call("ui_find", json!({"text": "Add a task"})));
    assert!(
        keys.contains(":button \"Add a task Enter\" @") && keys.contains(" [\"Add a task\" @"),
        "{keys}"
    );

    // A picture of a region, scaled, and one saved into a folder it makes.
    let shot = mcp.call(
        "ui_screenshot",
        json!({"region": [0, 0, 320, 120], "scale": 0.5}),
    );
    assert!(text(&shot).starts_with("160x60 px PNG"), "{shot}");
    let saved = dir.path().join("new/folder/top.png");
    ok(mcp.call(
        "ui_screenshot",
        json!({"path": saved.display().to_string(), "region": [0, 0, 320, 120]}),
    ));
    assert!(saved.exists());
    ok(mcp.call("app_stop", json!({})));

    // At 2 pixels a point the header names both sizes.
    let mut sharp = start;
    sharp["app"] = json!("sharp");
    sharp["env"] = json!({"EGUI_HEADLESS_PIXELS_PER_POINT": "2"});
    ok(mcp.call("app_start", sharp));
    let header = ok(mcp.call("ui_find", json!({"text": "Tasks"})));
    assert!(
        header.starts_with("scene 1 · 640x480 pt (1280x960 px) @2x"),
        "{header}"
    );
    ok(mcp.call("app_stop", json!({})));
}

/// The demo walk for [`measures_reply_sizes`]: a seeded list, then the steps an agent takes
/// most, with two that swap most of the page (clear, then seed again).
fn demo_walk() -> Value {
    json!({
        "start": demo_start(json!({"size": [640, 480]})),
        "steps": [
            {"name": "seed 20", "tool": "app_command", "args": {"name": "seed", "args": {"n": 20}}},
            {"name": "hover Help", "tool": "ui_hover", "on": r#"button "Help""#},
            {"name": "open Help", "tool": "ui_click", "on": r#"button "Help""#},
            {"name": "close Help", "tool": "ui_click", "on": r#"button "Close""#},
            {"name": "tick a task", "tool": "ui_click", "on": r#"checkbox """#},
            {"name": "Tab", "tool": "ui_press_key", "args": {"key": "Tab"}},
            {"name": "Tab walk", "tool": "ui_batch", "args": {"steps": [
                {"tool": "ui_press_key", "key": "Tab"}, {"tool": "ui_press_key", "key": "Tab"},
                {"tool": "ui_press_key", "key": "Tab"}]}},
            {"name": "scroll list", "tool": "ui_scroll", "on": r#"button "Delete""#, "args": {"dy": -300}},
            {"name": "add a task", "tool": "ui_batch", "args": {"steps": [
                {"tool": "ui_type_text", "ref": "{New task}", "text": "Buy milk"},
                {"tool": "ui_press_key", "key": "Enter"}]}},
            {"name": "clear", "tool": "app_command", "args": {"name": "clear"}},
            {"name": "seed 20 again", "tool": "app_command", "args": {"name": "seed", "args": {"n": 20}}},
            {"name": "resize", "tool": "ui_resize", "args": {"width": 900, "height": 700}}
        ]
    })
}

/// A step's arguments with `{words}` refs filled from `scene`, and `ref` from its `on`.
fn step_args(step: &Value, scene: &str) -> Value {
    let fill = |text: &str| match text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        Some(words) => ref_of(scene, &format!(r#"textinput "{words}""#)),
        None => text.to_owned(),
    };
    let mut args = step.get("args").cloned().unwrap_or_else(|| json!({}));
    let steps = args.get_mut("steps").and_then(Value::as_array_mut);
    for inner in steps.into_iter().flatten() {
        if let Some(r) = inner["ref"].as_str() {
            inner["ref"] = json!(fill(r));
        }
    }
    if let Some(what) = step["on"].as_str() {
        args["ref"] = json!(ref_of(scene, what));
    }
    args
}

/// Words a reply holds when its action swapped most of the page.
const PAGE_SWAP: &str = "most of the page changed";

fn median(mut v: Vec<usize>) -> usize {
    v.sort_unstable();
    v.get(v.len() / 2).copied().unwrap_or(0)
}

/// What each read costs an agent, in chars (tokens estimated as chars / 4): the tool list and
/// instructions it reads at setup, a whole scene, an action's reply, and a reply to an action
/// that swapped most of the page. Each step's reply is followed by one whole scene, which
/// also serves the next step's refs.
/// `cargo test -p egui-headless-mcp --test e2e -- --ignored measures --nocapture`;
/// `EGUI_HEADLESS_WALK=walk.json` walks another app with the same shape as [`demo_walk`].
#[test]
#[ignore = "a measurement; needs the demo app and a GPU adapter"]
fn measures_reply_sizes() {
    let walk = match std::env::var("EGUI_HEADLESS_WALK") {
        Ok(path) => {
            serde_json::from_str(&std::fs::read_to_string(path).expect("walk")).expect("json")
        }
        Err(_) => demo_walk(),
    };
    let mut mcp = Mcp::start();
    let tools = mcp.request("tools/list", json!({})).to_string().len();
    let init = mcp.init["instructions"].as_str().unwrap_or("").len();
    ok(mcp.call("app_start", walk["start"].clone()));
    let mut scene = ok(mcp.call("ui_scene", json!({})));
    let (mut scenes, mut replies, mut swaps) = (vec![scene.len()], Vec::new(), Vec::new());
    println!("step\ttool\treply\tscene\tswap\tlines");
    for step in walk["steps"].as_array().expect("steps") {
        let tool = step["tool"].as_str().expect("tool");
        let reply = ok(mcp.call(tool, step_args(step, &scene)));
        if std::env::var("EGUI_HEADLESS_SHOW").is_ok() {
            println!("{reply}");
        }
        scene = ok(mcp.call("ui_scene", json!({})));
        let swap = reply.contains(PAGE_SWAP) || reply.len() > scene.len();
        let count = |mark: &str| reply.lines().filter(|l| l.starts_with(mark)).count();
        println!(
            "{}\t{tool}\t{}\t{}\t{swap}\t+{} -{} ~{}",
            step["name"],
            reply.len(),
            scene.len(),
            count("+ "),
            count("- "),
            count("~ ")
        );
        scenes.push(scene.len());
        match swap {
            true => swaps.push(reply.len()),
            false => replies.push(reply.len()),
        }
    }
    ok(mcp.call("app_stop", json!({})));
    let swap_total: usize = swaps.iter().sum();
    println!(
        "tools/list {tools} chars (~{} tokens); instructions {init} chars\n\
         scene median {} chars over {}; reply median {} over {}; page swap total {swap_total} over {} (median {})",
        tools / 4,
        median(scenes.clone()),
        scenes.len(),
        median(replies.clone()),
        replies.len(),
        swaps.len(),
        median(swaps.clone())
    );
}

// ---- saved tests ----

/// Runs `egui-headless-mcp test` on `file`: its exit code, and all it printed.
fn run_saved(file: &std::path::Path) -> (Option<i32>, String) {
    run_saved_with(&[], file)
}

/// The same from a shell with these settings of its own.
fn run_saved_with(vars: &[(&str, &str)], file: &std::path::Path) -> (Option<i32>, String) {
    let ran = Command::new(env!("CARGO_BIN_EXE_egui-headless-mcp"))
        .arg("test")
        .arg(file)
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("run");
    let said = [ran.stdout, ran.stderr].concat();
    (
        ran.status.code(),
        String::from_utf8_lossy(&said).into_owned(),
    )
}

/// Writes a saved test, `demo.json` with `change` made to it, into `dir`.
fn saved_demo(dir: &std::path::Path, change: impl FnOnce(&mut Value)) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let text = std::fs::read_to_string(folder.join("demo.json")).expect("read");
    let mut test: Value = serde_json::from_str(&text).expect("json");
    test["app"]["cwd"] = json!(folder.join("../../../..").display().to_string());
    change(&mut test);
    let file = dir.join("changed.json");
    std::fs::write(&file, test.to_string()).expect("write");
    file
}

#[test]
fn a_wrong_saved_test_exits_with_2_and_says_why() {
    let dir = tempfile::tempdir().expect("dir");
    let file = saved_demo(dir.path(), |test| test["screens"] = json!(["watch"]));
    let (code, said) = run_saved(&file);
    assert_eq!(code, Some(2), "{said}");
    assert!(
        said.contains("changed.json: ") && said.contains("watch"),
        "{said}"
    );
}

/// Writes a saved test of the fake app on one screen, with these steps after a click on Add.
fn saved_fake(dir: &std::path::Path, env: Value, steps: Value) -> PathBuf {
    saved_demo(dir, |test| {
        let app = fake(env);
        test["app"] = json!({"command": app["command"], "args": app["args"], "env": app["env"]});
        test["screens"] = json!(["mac"]);
        let add = [json!({"tool": "ui_click", "name": "Add"})];
        let steps = steps.as_array().expect("steps");
        test["steps"] = add.iter().chain(steps).cloned().collect();
    })
}

#[test]
fn a_saved_test_acts_on_the_ref_its_reveal_gave_and_doubts_what_proves_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let steps = json!([
        {"tool": "ui_wait_for", "text": "Milk"},
        {"tool": "ui_press_key", "key": "F5"},
        {"tool": "ui_press_key", "key": "F5", "only": ["phone"]}
    ]);
    let file = saved_fake(dir.path(), json!({"FAKE_SCENE": ""}), steps);
    let (code, said) = run_saved(&file);
    assert_eq!(code, Some(0), "{said}");
    for line in [
        "warn  step 2 waits for \"Milk\", which already showed before step 1",
        "warn  step 3 ui_press_key \"F5\" changed nothing",
        "note  step 4 ui_press_key \"F5\" is for no screen here",
    ] {
        assert!(said.contains(line), "{line} in {said}");
    }
}

#[test]
fn a_fault_before_the_first_step_fails_a_saved_test() {
    let dir = tempfile::tempdir().expect("dir");
    let env = json!({"FAKE_SCENE": "\"Total\" shows 5 of 9 pt wide"});
    let (code, said) = run_saved(&saved_fake(dir.path(), env, json!([])));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("error CUT \"Total\" shows"), "{said}");
}

#[test]
fn a_panic_that_no_screen_shows_fails_a_saved_test() {
    let dir = tempfile::tempdir().expect("dir");
    let env = json!({"FAKE_SCENE": "", "FAKE_WORKER_PANIC": "1"});
    let (code, said) = run_saved(&saved_fake(dir.path(), env, json!([])));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("main thread: could not save"), "{said}");
}

#[test]
fn a_saved_test_refuses_a_shell_with_settings_of_its_own() {
    let dir = tempfile::tempdir().expect("dir");
    let file = saved_fake(dir.path(), json!({}), json!([]));
    let (code, said) = run_saved_with(&[("EGUI_HEADLESS_THEME", "light")], &file);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("EGUI_HEADLESS_THEME is set"), "{said}");
}

#[test]
fn a_saved_test_whose_app_never_starts_fails_with_its_last_words() {
    let dir = tempfile::tempdir().expect("dir");
    let file = saved_fake(dir.path(), json!({"FAKE_EXIT": "1"}), json!([]));
    let (code, said) = run_saved(&file);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("FAIL  mac: ") && said.contains("could not compile"),
        "{said}"
    );
}

/// The file in this folder passes. On a phone the demo's Add button lies past the right edge,
/// where no finger reaches it, and with no `allow` its known faults fail it.
#[test]
#[ignore = "needs the demo app and a GPU adapter"]
fn a_saved_test_runs_the_demo_app_on_its_screens() {
    let saved = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let (code, said) = run_saved(&saved);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("ok    mac\n") && said.contains("ok    windows-125\n"),
        "{said}"
    );
    assert!(
        said.ends_with("1 test, 2 screens: 0 failed, 0 faults\n"),
        "{said}"
    );

    let dir = tempfile::tempdir().expect("dir");
    let phone = saved_demo(dir.path(), |test| test["screens"] = json!(["phone"]));
    let (code, said) = run_saved(&phone);
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains(r#"FAIL  phone: step 2 ui_click "Add""#),
        "{said}"
    );
    let strict = saved_demo(dir.path(), |test| {
        test["screens"] = json!(["mac"]);
        test["allow"] = json!([]);
    });
    let (code, said) = run_saved(&strict);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("error LOW_CONTRAST \"v0.1"), "{said}");
}
