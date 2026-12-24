//! The loopback server: one `Envelope` per line in, one `Reply` per line out, a token on
//! every request, and a watchdog that answers when the app's own code holds the UI thread.

use crate::journal::{self, Journal};
use crate::protocol::{
    Envelope, ErrorKind, MAX_HOLD_MS, MAX_HOVERS, MAX_WAIT_MS, PINCH_SCALES, PROTOCOL_VERSION,
    Ready, Reply, Request, Surface,
};
use serde_json::json;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read as _, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The app's own code holding the UI thread this long while a request waits means it is held.
const BLOCKED_AFTER: Duration = Duration::from_secs(2);
/// How often a waiting request checks whether the app's code still holds the UI thread.
const POLL: Duration = Duration::from_millis(50);
/// The longest request line; a longer one is refused before its token is read.
const MAX_LINE: u64 = 16 * 1024 * 1024;
/// How long a connection may go without a line that carries the token.
const UNTRUSTED_WAIT: Duration = Duration::from_secs(30);
/// How long the accept loop rests after a failed accept, such as when file handles run out.
const ACCEPT_REST: Duration = Duration::from_millis(50);

/// A request on its way to the UI thread, a nudge to wake it for a repaint, or word that the
/// agent side has gone.
pub(crate) enum Msg {
    Request {
        id: u64,
        request: Request,
        reply: Sender<Reply>,
        ticket: Ticket,
    },
    Wake,
    Quit,
}

/// Where a queued request stands. The UI thread starts it or the waiting server drops it,
/// never both, so a request answered `ui_blocked` as dropped never runs later.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ticket(Arc<AtomicU8>);

const QUEUED: u8 = 0;
const RUNNING: u8 = 1;
const DROPPED: u8 = 2;

impl Ticket {
    /// Claims the request for the UI thread; false when the server already dropped it.
    pub fn start(&self) -> bool {
        self.settle(RUNNING)
    }

    /// Drops the request unrun; false when the UI thread already started it.
    fn drop_unrun(&self) -> bool {
        self.settle(DROPPED)
    }

    fn settle(&self, to: u8) -> bool {
        self.0
            .compare_exchange(QUEUED, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// The app's name and its commands, which the server lists without the UI thread.
#[derive(Debug)]
pub(crate) struct Catalog {
    pub app: String,
    pub commands: Vec<(String, String)>,
    pub surface: Option<Surface>,
}

impl Catalog {
    pub fn info(&self, id: u64) -> Reply {
        let surface = self
            .surface
            .map(|s| format!(" · {}", s.name()))
            .unwrap_or_default();
        let mut text = format!("{} · protocol {PROTOCOL_VERSION}{surface}\n", self.app);
        for (name, help) in &self.commands {
            let _ = writeln!(text, "command {name}: {help}");
        }
        let commands: Vec<_> = self
            .commands
            .iter()
            .map(|(name, help)| json!({ "name": name, "help": help }))
            .collect();
        let data = json!({
            "app": self.app,
            "protocol": PROTOCOL_VERSION,
            "commands": commands,
            "surface": self.surface,
        });
        Reply {
            data: Some(data),
            ..Reply::ok(id, text)
        }
    }
}

/// What the server threads and the UI thread share.
#[derive(Debug)]
pub(crate) struct Shared {
    epoch: Instant,
    /// Milliseconds from `epoch` to when the app's own code took the UI thread; 0 while the
    /// runner has it. The runner's own work (a picture, a read) never counts as held.
    app_since_ms: AtomicU64,
    /// The number of the last scene a read handed out.
    last_scene: AtomicU64,
    pub journal: Arc<Mutex<Journal>>,
    pub catalog: Catalog,
}

impl Shared {
    pub fn new(catalog: Catalog) -> Self {
        Self {
            epoch: Instant::now(),
            app_since_ms: AtomicU64::new(0),
            last_scene: AtomicU64::new(0),
            journal: Arc::default(),
            catalog,
        }
    }

    /// Runs the app's own code, a frame or a command, timed for the watchdog.
    pub fn in_app<T>(&self, run: impl FnOnce() -> T) -> T {
        let now = self.epoch.elapsed().as_millis() as u64;
        self.app_since_ms.store(now.max(1), Ordering::Relaxed);
        let out = run();
        self.app_since_ms.store(0, Ordering::Relaxed);
        out
    }

    /// How long the app's own code has held the UI thread; zero while the runner works.
    fn held(&self) -> Duration {
        match self.app_since_ms.load(Ordering::Relaxed) {
            0 => Duration::ZERO,
            since => self
                .epoch
                .elapsed()
                .saturating_sub(Duration::from_millis(since)),
        }
    }

    pub fn note_scene(&self, number: u64) {
        self.last_scene.store(number, Ordering::Relaxed);
    }

    fn last_scene(&self) -> u64 {
        self.last_scene.load(Ordering::Relaxed)
    }
}

pub(crate) fn check_loopback(addr: SocketAddr) -> Result<(), String> {
    if !addr.ip().is_loopback() {
        return Err(format!(
            "refusing to listen on {addr}: the server takes loopback addresses alone, like 127.0.0.1:0, so no other machine can drive the app"
        ));
    }
    Ok(())
}

/// Writes the ready record whole or not at all: a reader never sees half a file. The record
/// holds the token, so only its owner may read it.
pub(crate) fn write_ready(path: &Path, ready: &Ready) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "ready".into());
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let text = serde_json::to_string(ready).map_err(std::io::Error::other)?;
    // A leftover temp file keeps its old mode, so start from a fresh one.
    let _ = std::fs::remove_file(&temp);
    owner_only_file(&temp)?.write_all(text.as_bytes())?;
    std::fs::rename(&temp, path)
}

#[cfg(unix)]
fn owner_only_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn owner_only_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// Accepts connections on their own threads; each line gets its reply in order.
pub(crate) fn serve(
    listener: TcpListener,
    token: String,
    tx: Sender<Msg>,
    shared: Arc<Shared>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("egui-headless-accept".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    std::thread::sleep(ACCEPT_REST);
                    continue;
                };
                let (token, tx, shared) = (token.clone(), tx.clone(), Arc::clone(&shared));
                let _ = std::thread::Builder::new()
                    .name("egui-headless-conn".into())
                    .spawn(move || connection(stream, &token, &tx, &shared));
            }
        })?;
    Ok(())
}

/// A peer that never sends a line with the token loses its thread after a while; one that
/// does keeps it for good.
fn connection(stream: TcpStream, token: &str, tx: &Sender<Msg>, shared: &Shared) {
    let (Ok(writer), Ok(timer)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(UNTRUSTED_WAIT));
    let trusted = || {
        let _ = timer.set_read_timeout(None);
    };
    exchange(BufReader::new(stream), writer, token, tx, shared, trusted);
}

/// Answers each request line in order until the peer goes or sends a line past the cap.
fn exchange(
    mut reader: impl BufRead,
    mut writer: impl Write,
    token: &str,
    tx: &Sender<Msg>,
    shared: &Shared,
    mut trusted: impl FnMut(),
) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.len() as u64 > MAX_LINE {
            let refused = Reply::err(
                0,
                ErrorKind::BadRequest,
                format!("a request line may be at most {MAX_LINE} bytes; closing the connection"),
            );
            let _ = send(&mut writer, &refused);
            return;
        }
        let text = String::from_utf8_lossy(&line);
        if text.trim().is_empty() {
            continue;
        }
        let reply = match envelope(&text, token) {
            Ok((id, request)) => {
                trusted();
                dispatch(id, request, tx, shared)
            }
            Err(refused) => refused,
        };
        if send(&mut writer, &reply).is_err() {
            return;
        }
    }
}

fn send(writer: &mut impl Write, reply: &Reply) -> std::io::Result<()> {
    let text = serde_json::to_string(reply).map_err(std::io::Error::other)?;
    writeln!(writer, "{text}")
}

/// One request line to one reply. Info and Log answer here, so they work while the UI is held.
#[cfg(test)]
fn answer(line: &str, token: &str, tx: &Sender<Msg>, shared: &Shared) -> Reply {
    envelope(line, token)
        .map(|(id, request)| dispatch(id, request, tx, shared))
        .unwrap_or_else(|refused| refused)
}

/// The id and request of a line that parses and carries the token.
fn envelope(line: &str, token: &str) -> Result<(u64, Request), Reply> {
    let Envelope {
        token: given,
        id,
        request,
    } = serde_json::from_str(line).map_err(|e| {
        Reply::err(
            id_of(line),
            ErrorKind::BadRequest,
            format!("not a request: {e}"),
        )
    })?;
    if given != token {
        return Err(Reply::err(
            id,
            ErrorKind::BadToken,
            "bad token: use the token from the ready file",
        ));
    }
    Ok((id, request))
}

fn dispatch(id: u64, request: Request, tx: &Sender<Msg>, shared: &Shared) -> Reply {
    if let Err(e) = check(&request) {
        return Reply::err(id, ErrorKind::BadRequest, e);
    }
    match request {
        Request::Info => shared.catalog.info(id),
        Request::Log { since } => journal::log_reply(id, &shared.journal, since),
        request => forward(id, request, tx, shared),
    }
}

/// Refuses numbers no request may carry, before the UI thread sees them.
pub(crate) fn check(request: &Request) -> Result<(), String> {
    let max_ms = match request {
        Request::Scene { max_ms, .. }
        | Request::Click { max_ms, .. }
        | Request::Tap { max_ms, .. }
        | Request::Hold { max_ms, .. }
        | Request::Hover { max_ms, .. }
        | Request::HoverMany { max_ms, .. }
        | Request::TypeText { max_ms, .. }
        | Request::PressKey { max_ms, .. }
        | Request::Scroll { max_ms, .. }
        | Request::Drag { max_ms, .. }
        | Request::Swipe { max_ms, .. }
        | Request::Pinch { max_ms, .. }
        | Request::DropFiles { max_ms, .. }
        | Request::Changes { max_ms }
        | Request::WaitFor { max_ms, .. }
        | Request::Command { max_ms, .. } => *max_ms,
        Request::Info
        | Request::Edges { .. }
        | Request::Find { .. }
        | Request::SetClipboard { .. }
        | Request::Resize { .. }
        | Request::Screenshot { .. }
        | Request::Log { .. } => 0,
    };
    if max_ms > MAX_WAIT_MS {
        return Err(format!(
            "max_ms may be at most {MAX_WAIT_MS}; got {max_ms}. Call again to wait longer."
        ));
    }
    if let Request::Scroll { delta, .. } = request
        && !delta.iter().all(|d| d.is_finite())
    {
        return Err(format!("scroll delta must be finite; got {delta:?}"));
    }
    if let Request::Drag { frames_at, .. } = request {
        check_stops(frames_at)?;
    }
    if let Request::Swipe {
        to,
        delta,
        rest,
        frames_at,
        ..
    } = request
    {
        check_swipe(to.is_some(), *delta, *rest, frames_at)?;
    }
    if let Request::HoverMany { targets, .. } = request {
        check_hovers(targets.len())?;
    }
    if let Request::Pinch { scale, .. } = request
        && (!PINCH_SCALES.contains(scale) || *scale == 1.0)
    {
        let (least, most) = (PINCH_SCALES.start(), PINCH_SCALES.end());
        return Err(format!(
            "scale takes {least} to {most}, above 1 to spread and below 1 to close; got {scale}"
        ));
    }
    if let Request::Hold { ms, .. } = request
        && !(1..=MAX_HOLD_MS).contains(ms)
    {
        return Err(format!("ms takes 1 to {MAX_HOLD_MS}; got {ms}"));
    }
    Ok(())
}

fn check_hovers(count: usize) -> Result<(), String> {
    if count == 0 || count > MAX_HOVERS {
        return Err(format!(
            "targets takes 1 to {MAX_HOVERS} refs or points; got {count}"
        ));
    }
    Ok(())
}

/// A swipe ends in one place, moves, and stops on the way only when it rests at the end.
fn check_swipe(to: bool, delta: Option<[f32; 2]>, rest: bool, stops: &[f32]) -> Result<(), String> {
    if to == delta.is_some() {
        return Err("a swipe takes to, or dx and dy, not both".into());
    }
    if let Some(by) = delta.filter(|by| !by.iter().all(|d| d.is_finite()) || *by == [0.0, 0.0]) {
        return Err(format!(
            "a swipe must move by finite dx and dy, not both 0; got {by:?}"
        ));
    }
    if !stops.is_empty() && !rest {
        return Err("frames_at rests the finger at each stop, so it takes rest: true".into());
    }
    check_stops(stops)
}

/// The most stops one drag may make.
const MAX_STOPS: usize = 8;

fn check_stops(stops: &[f32]) -> Result<(), String> {
    let inside = stops.iter().all(|f| *f > 0.0 && *f < 1.0);
    if !inside || stops.len() > MAX_STOPS {
        return Err(format!(
            "frames_at takes at most {MAX_STOPS} fractions, each between 0 and 1 and not either; got {stops:?}"
        ));
    }
    Ok(())
}

/// The `id` of a line that failed to parse, if it has one, so the reply still pairs up.
fn id_of(line: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|v| v["id"].as_u64())
        .unwrap_or(0)
}

/// Hands the request to the UI thread and waits. A request still queued when the app's code
/// has held the thread too long is dropped, so the agent can send it again without doubling it.
fn forward(id: u64, request: Request, tx: &Sender<Msg>, shared: &Shared) -> Reply {
    let (reply, rx) = mpsc::channel();
    let ticket = Ticket::default();
    let msg = Msg::Request {
        id,
        request,
        reply,
        ticket: ticket.clone(),
    };
    if tx.send(msg).is_err() {
        return ui_ended(id);
    }
    let asked = Instant::now();
    loop {
        match rx.recv_timeout(POLL) {
            Ok(r) => return r,
            Err(RecvTimeoutError::Disconnected) => return ui_ended(id),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let held = shared.held().min(asked.elapsed());
        if held < BLOCKED_AFTER {
            continue;
        }
        if ticket.drop_unrun() {
            return ui_blocked(id, held, shared.last_scene(), Fate::Dropped);
        }
        // Started already; it may have finished between the wait and the check.
        if let Ok(r) = rx.try_recv() {
            return r;
        }
        return ui_blocked(id, held, shared.last_scene(), Fate::Running);
    }
}

fn ui_ended(id: u64) -> Reply {
    Reply::err(id, ErrorKind::Io, "the app's UI thread has ended")
}

/// What became of a request answered `ui_blocked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// Never ran, and never will.
    Dropped,
    /// Delivered; the app's code holds the thread inside it, and it runs to its end.
    Running,
}

fn ui_blocked(id: u64, held: Duration, last_scene: u64, fate: Fate) -> Reply {
    let held_for = format!(
        "the app's own code has held its UI thread for {:.1} s (a modal dialog or a long task)",
        held.as_secs_f32()
    );
    let (word, text) = match fate {
        Fate::Dropped => (
            "dropped",
            format!(
                "{held_for}. This request was dropped before it ran, so nothing happened. Send it again after a read answers."
            ),
        ),
        Fate::Running => (
            "running",
            format!(
                "{held_for}, inside the frame this request started. The request was delivered and runs to its end. Do not send it again; read the scene once the app answers."
            ),
        ),
    };
    Reply {
        data: Some(json!({ "request": word, "last_scene": last_scene })),
        ..Reply::err(id, ErrorKind::UiBlocked, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn shared() -> Shared {
        Shared::new(Catalog {
            app: "demo".into(),
            commands: vec![("seed".into(), "Add tasks".into())],
            surface: None,
        })
    }

    #[test]
    fn only_loopback_addresses_start() {
        assert!(check_loopback("127.0.0.1:0".parse().expect("addr")).is_ok());
        assert!(check_loopback("[::1]:0".parse().expect("addr")).is_ok());
        let err = check_loopback("0.0.0.0:0".parse().expect("addr")).expect_err("refused");
        assert!(err.contains("loopback"), "{err}");
    }

    #[test]
    fn the_ready_file_appears_whole_and_leaves_no_temp() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("ready.json");
        let ready = Ready {
            egui_headless: 1,
            addr: "127.0.0.1:5".into(),
            token: "t".into(),
            pid: 9,
            app: "demo".into(),
        };
        write_ready(&path, &ready).expect("write");
        let back: Ready =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
        assert_eq!(back, ready);
        assert_eq!(std::fs::read_dir(dir.path()).expect("list").count(), 1);
    }

    #[test]
    fn bad_json_and_bad_tokens_are_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let s = shared();
        let r = answer("{nope", "t", &tx, &s);
        assert_eq!(r.error, Some(ErrorKind::BadRequest));
        let r = answer(r#"{"token":"x","id":3,"op":"info"}"#, "t", &tx, &s);
        assert_eq!((r.id, r.error), (3, Some(ErrorKind::BadToken)));
        let r = answer(r#"{"token":"t","id":4,"op":"wiggle"}"#, "t", &tx, &s);
        assert_eq!((r.id, r.error), (4, Some(ErrorKind::BadRequest)));
    }

    #[test]
    fn info_lists_commands_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let r = answer(r#"{"token":"t","id":1,"op":"info"}"#, "t", &tx, &shared());
        assert!(r.ok);
        assert_eq!(r.data.expect("data")["commands"][0]["name"], "seed");
    }

    const SCENE: &str = r#"{"token":"t","id":2,"op":"scene"}"#;

    /// Answers `line` while `ui` plays the UI thread with the message it receives. `ui` also
    /// gets a flag that turns true once the answer is in.
    fn answer_with(
        line: &str,
        ui: impl FnOnce(Msg, &Shared, &AtomicBool) + Send + 'static,
    ) -> Reply {
        let (tx, rx) = mpsc::channel();
        let s = Arc::new(shared());
        let answered = Arc::new(AtomicBool::new(false));
        let (ui_shared, ui_answered) = (Arc::clone(&s), Arc::clone(&answered));
        let thread = std::thread::spawn(move || {
            let msg = rx.recv().expect("a message");
            ui(msg, &ui_shared, &ui_answered);
        });
        let r = answer(line, "t", &tx, &s);
        answered.store(true, Ordering::Relaxed);
        thread.join().expect("the UI stand-in");
        r
    }

    fn until(flag: &AtomicBool) {
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_runners_own_slow_work_never_counts_as_blocked() {
        let r = answer_with(SCENE, |msg, _, _| {
            std::thread::sleep(BLOCKED_AFTER + Duration::from_millis(300));
            let Msg::Request { id, reply, .. } = msg else {
                panic!("a request");
            };
            let _ = reply.send(Reply::ok(id, "done"));
        });
        assert!(r.ok, "{}", r.text);
    }

    #[test]
    fn a_request_queued_behind_held_app_code_is_dropped_unrun() {
        let began = Instant::now();
        let r = answer_with(SCENE, |msg, s, answered| {
            s.in_app(|| until(answered));
            let Msg::Request { ticket, .. } = msg else {
                panic!("a request");
            };
            assert!(!ticket.start(), "a dropped request never starts");
        });
        assert_eq!(r.error, Some(ErrorKind::UiBlocked));
        assert!(began.elapsed() >= BLOCKED_AFTER);
        assert_eq!(r.data.expect("data")["request"], "dropped");
        assert!(r.text.contains("dropped before it ran"), "{}", r.text);
        assert!(!r.text.contains("retry"), "{}", r.text);
    }

    #[test]
    fn a_request_whose_frame_holds_the_thread_says_it_runs_on() {
        let r = answer_with(SCENE, |msg, s, answered| {
            let Msg::Request { ticket, .. } = &msg else {
                panic!("a request");
            };
            assert!(ticket.start());
            s.in_app(|| until(answered));
        });
        assert_eq!(r.error, Some(ErrorKind::UiBlocked));
        assert_eq!(r.data.expect("data")["request"], "running");
        assert!(r.text.contains("Do not send it again"), "{}", r.text);
    }

    #[test]
    fn a_ticket_settles_once() {
        let t = Ticket::default();
        assert!(t.drop_unrun());
        assert!(!t.start());
        let t = Ticket::default();
        assert!(t.start());
        assert!(!t.drop_unrun());
    }

    #[test]
    fn a_line_past_the_cap_is_refused_and_closes() {
        let (tx, _rx) = mpsc::channel();
        let long = vec![b'a'; MAX_LINE as usize + 1024 * 1024];
        let mut out = Vec::new();
        let mut trusted = false;
        exchange(&long[..], &mut out, "t", &tx, &shared(), || trusted = true);
        let text = String::from_utf8(out).expect("utf8");
        assert_eq!(text.lines().count(), 1, "one reply, then closed");
        let reply: Reply = serde_json::from_str(text.trim()).expect("a reply");
        assert_eq!(reply.error, Some(ErrorKind::BadRequest));
        assert!(reply.text.contains("at most"), "{}", reply.text);
        assert!(!trusted);
    }

    #[test]
    fn only_a_line_with_the_token_trusts_the_connection() {
        let (tx, _rx) = mpsc::channel();
        let lines = b"{\"token\":\"x\",\"id\":1,\"op\":\"info\"}\n";
        let mut trusted = false;
        exchange(&lines[..], Vec::new(), "t", &tx, &shared(), || {
            trusted = true
        });
        assert!(!trusted);
        let lines = b"{\"token\":\"t\",\"id\":1,\"op\":\"info\"}\n";
        exchange(&lines[..], Vec::new(), "t", &tx, &shared(), || {
            trusted = true
        });
        assert!(trusted);
    }

    #[test]
    fn an_act_no_finger_can_make_is_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let s = shared();
        for (rest, word) in [
            (r#""op":"swipe""#, "to, or dx and dy"),
            (r#""op":"swipe","to":{"ref":"w"},"delta":[1,1]"#, "not both"),
            (r#""op":"swipe","delta":[0,0]"#, "not both 0"),
            (r#""op":"swipe","delta":[1e39,0]"#, "finite"),
            (
                r#""op":"swipe","delta":[0,9],"frames_at":[0.5]"#,
                "rest: true",
            ),
            (
                r#""op":"swipe","delta":[0,9],"rest":true,"frames_at":[1.5]"#,
                "between 0 and 1",
            ),
            (r#""op":"swipe","delta":[0,9],"max_ms":60001"#, "max_ms"),
            (r#""op":"hold","ms":0"#, "ms takes 1 to 10000"),
            (r#""op":"hold","ms":10001"#, "ms takes 1 to 10000"),
            (r#""op":"hold","max_ms":60001"#, "max_ms"),
            (r#""op":"tap","max_ms":60001"#, "max_ms"),
            (r#""op":"pinch","scale":0"#, "scale takes 0.1 to 10"),
            (r#""op":"pinch","scale":1e39"#, "scale takes 0.1 to 10"),
            (r#""op":"pinch","scale":1"#, "scale takes 0.1 to 10"),
            (r#""op":"pinch","scale":2,"max_ms":60001"#, "max_ms"),
        ] {
            let line = format!(
                r#"{{"token":"t","id":1,"from":{{"ref":"w"}},"target":{{"ref":"w"}},{rest}}}"#
            );
            let r = answer(&line, "t", &tx, &s);
            assert_eq!(r.error, Some(ErrorKind::BadRequest), "{rest}");
            assert!(r.text.contains(word), "{rest}: {}", r.text);
        }
    }

    #[test]
    fn waits_past_the_ceiling_are_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let line = format!(
            r#"{{"token":"t","id":5,"op":"wait_for","text":"zebra","max_ms":{}}}"#,
            MAX_WAIT_MS + 1
        );
        let r = answer(&line, "t", &tx, &shared());
        assert_eq!(r.error, Some(ErrorKind::BadRequest));
        assert!(r.text.contains("max_ms"), "{}", r.text);
    }

    #[test]
    fn a_scroll_by_infinity_is_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let line =
            r#"{"token":"t","id":6,"op":"scroll","target":{"point":[1,1]},"delta":[0,1e39]}"#;
        let r = answer(line, "t", &tx, &shared());
        assert_eq!(r.error, Some(ErrorKind::BadRequest), "{}", r.text);
    }

    #[test]
    fn drag_stops_outside_the_drag_are_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        for stops in [
            "[0]",
            "[1]",
            "[0.5, 1.5]",
            "[0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8,0.9]",
        ] {
            let line = format!(
                r#"{{"token":"t","id":7,"op":"drag","from":{{"point":[1,1]}},"to":{{"point":[9,9]}},"frames_at":{stops}}}"#
            );
            let r = answer(&line, "t", &tx, &shared());
            assert_eq!(r.error, Some(ErrorKind::BadRequest), "{stops}: {}", r.text);
            assert!(r.text.contains("frames_at"), "{}", r.text);
        }
    }

    #[test]
    fn hovers_past_the_limit_or_none_are_refused_without_the_ui() {
        let (tx, _rx) = mpsc::channel();
        let point = r#"{"point":[1,1]}"#;
        let too_many = vec![point; MAX_HOVERS + 1].join(",");
        for targets in [String::new(), too_many] {
            let line = format!(r#"{{"token":"t","id":8,"op":"hover_many","targets":[{targets}]}}"#);
            let r = answer(&line, "t", &tx, &shared());
            assert_eq!(r.error, Some(ErrorKind::BadRequest), "{}", r.text);
            assert!(r.text.starts_with("targets takes 1 to "), "{}", r.text);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_ready_file_is_for_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("ready.json");
        let ready = Ready {
            egui_headless: 1,
            addr: "127.0.0.1:5".into(),
            token: "t".into(),
            pid: 9,
            app: "demo".into(),
        };
        write_ready(&path, &ready).expect("write");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }
}
