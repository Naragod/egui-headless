//! The apps this server started or attached to: their processes, logs, and connections.

use std::collections::BTreeMap;
use std::fs::{File, Permissions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui_headless::protocol::{
    ErrorKind, HEADLESS_ENV, READY_ENV, Ready, Reply, Request, SIZE_ENV, SURFACE_ENV, Surface,
};
use tempfile::TempDir;

use crate::client::{CallError, Conn, check_ready};
use crate::logs;
use crate::outcome::{Fail, kind_name, reply_fail};

const POLL: Duration = Duration::from_millis(25);
const TERM_GRACE: Duration = Duration::from_secs(1);
/// How long an app that closed its connection has to show its exit.
const EXIT_GRACE: Duration = Duration::from_millis(500);
const TAIL_LINES: usize = 20;

/// How to launch an app; a second start with the same spec while it builds keeps waiting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
    pub size: Option<[u32; 2]>,
    pub surface: Option<Surface>,
}

/// An app's state as `app_list` shows it.
#[derive(Debug, PartialEq)]
pub enum State {
    Building,
    Ready,
    /// The last request got `ui_blocked`.
    Blocked,
    Exited(String),
    Panicked(String),
}

enum Link {
    Waiting,
    Ready(Ready),
    Refused(String),
}

struct Launch {
    spec: Spec,
    child: Mutex<Child>,
    pgid: i32,
    exit: Mutex<Option<ExitStatus>>,
    /// Set once a stop sends TERM: the group then gets its grace even after the leader exits.
    stopping: AtomicBool,
    /// The app exits when this closes, so a lost server leaves no app behind.
    stdin: Mutex<Option<ChildStdin>>,
    dir: TempDir,
    started: Instant,
}

pub struct App {
    pub name: String,
    launch: Option<Launch>,
    ready_file: PathBuf,
    link: Mutex<Link>,
    conn: tokio::sync::Mutex<Option<Conn>>,
    blocked: AtomicBool,
    stopped: AtomicBool,
    /// Set once the app is known to run as the surface its start named.
    on_surface: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn signal_group(pgid: i32, signal: i32) {
    // SAFETY: killpg takes plain integers and touches no memory.
    unsafe { libc::killpg(pgid, signal) };
}

/// Whether the leader has exited, seen without reaping it.
fn leader_exited(pid: i32) -> bool {
    // SAFETY: an all-zero siginfo_t is valid; waitid writes into it and nothing else.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: `info` lives across the call; WNOWAIT leaves the child to be reaped later.
    let rc = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) };
    // With WNOHANG and no exit to report, the zeroed record stays zero.
    rc == 0 && info.si_signo == libc::SIGCHLD
}

fn group_alive(pgid: i32) -> bool {
    // SAFETY: killpg with signal 0 only checks that the group exists.
    let rc = unsafe { libc::killpg(pgid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn pid_alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only checks that the process exists.
    let rc = unsafe { libc::kill(pid as i32, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn log_path(dir: &Path, stream: &str) -> PathBuf {
    dir.join(format!("{stream}.log"))
}

fn read_chunk(path: &Path, since: Option<u64>) -> std::io::Result<logs::Chunk> {
    let mut file = File::open(path)?;
    let start = logs::read_start(file.metadata()?.len(), since);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(logs::READ_CAP).read_to_end(&mut bytes)?;
    Ok(logs::Chunk::new(&bytes, start, since))
}

fn read_ready(path: &Path) -> Result<Ready, Fail> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Fail::new("io", format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| {
        Fail::new(
            "bad_ready",
            format!("{} is not a ready record: {e}", path.display()),
        )
    })
}

impl Launch {
    /// The leader's exit, once seen. Outside a stop, seeing it kills what is left of the
    /// group before the leader is reaped, while the group id cannot yet be reused.
    fn exit_status(&self) -> Option<ExitStatus> {
        let mut exit = lock(&self.exit);
        if exit.is_some() || !leader_exited(self.pgid) {
            return *exit;
        }
        if !self.stopping.load(Ordering::Relaxed) {
            signal_group(self.pgid, libc::SIGKILL);
        }
        *exit = lock(&self.child).try_wait().ok().flatten();
        *exit
    }

    fn is_running(&self) -> bool {
        self.exit_status().is_none()
    }

    /// The leader has exited and nothing else in its group runs.
    fn is_done(&self) -> bool {
        self.exit_status().is_some() && !group_alive(self.pgid)
    }

    /// A captured stream from `since` on, or its end, capped; empty when there is none.
    fn read_log(&self, stream: &str, since: Option<u64>) -> logs::Chunk {
        read_chunk(&log_path(self.dir.path(), stream), since).unwrap_or_default()
    }
}

impl Drop for Launch {
    /// A backstop: an app dropped from the list while it runs is killed, not left behind.
    fn drop(&mut self) {
        if self.is_running() {
            signal_group(self.pgid, libc::SIGKILL);
            let _ = lock(&self.child).wait();
        }
    }
}

impl App {
    fn new(name: String, launch: Option<Launch>, ready_file: PathBuf, link: Link) -> Self {
        Self {
            name,
            launch,
            ready_file,
            link: Mutex::new(link),
            conn: Default::default(),
            blocked: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            on_surface: AtomicBool::new(false),
        }
    }

    fn poll_ready_file(&self) {
        let mut link = lock(&self.link);
        if !matches!(*link, Link::Waiting) {
            return;
        }
        // A half-written file fails to parse; the next look reads it whole.
        let Ok(ready) = read_ready(&self.ready_file) else {
            return;
        };
        *link = match check_ready(&ready) {
            Ok(_) => Link::Ready(ready),
            Err(why) => Link::Refused(why),
        };
    }

    fn ready(&self) -> Option<Ready> {
        match &*lock(&self.link) {
            Link::Ready(ready) => Some(ready.clone()),
            _ => None,
        }
    }

    pub fn state(&self) -> State {
        self.poll_ready_file();
        if let Link::Refused(why) = &*lock(&self.link) {
            return State::Exited(format!("refused: {why}"));
        }
        if !self.alive() {
            // After a stop or a clean exit, an old panic line in its log is history.
            let clean = self.exit_status().is_some_and(|exit| exit.success());
            let panic = match clean || self.stopped.load(Ordering::Relaxed) {
                true => None,
                false => self.panic_text(),
            };
            return panic
                .map(State::Panicked)
                .unwrap_or_else(|| State::Exited(self.exit_note()));
        }
        match (self.ready().is_some(), self.blocked.load(Ordering::Relaxed)) {
            (false, _) => State::Building,
            (true, true) => State::Blocked,
            (true, false) => State::Ready,
        }
    }

    fn alive(&self) -> bool {
        match (&self.launch, self.ready()) {
            (Some(launch), _) => launch.is_running(),
            (None, Some(ready)) => pid_alive(ready.pid),
            (None, None) => false,
        }
    }

    fn exit_note(&self) -> String {
        if self.stopped.load(Ordering::Relaxed) {
            return "stopped".into();
        }
        let Some(exit) = self.exit_status() else {
            return "gone".into();
        };
        match (exit.code(), exit.signal()) {
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "gone".into(),
        }
    }

    fn exit_status(&self) -> Option<ExitStatus> {
        self.launch.as_ref()?.exit_status()
    }

    fn building_secs(&self) -> u64 {
        self.launch
            .as_ref()
            .map_or(0, |l| l.started.elapsed().as_secs())
    }

    fn panic_text(&self) -> Option<String> {
        logs::panic_text(&self.launch.as_ref()?.read_log("stderr", None).text)
    }

    /// The last lines of stderr and stdout, for a building or exited app.
    pub fn tail(&self) -> String {
        let Some(launch) = &self.launch else {
            return "(attached: its output is not captured here)".into();
        };
        let sections: Vec<String> = ["stderr", "stdout"]
            .iter()
            .filter_map(|stream| {
                let tail = logs::tail(&launch.read_log(stream, None).text, TAIL_LINES);
                (!tail.is_empty()).then(|| format!("{stream} tail:\n{tail}"))
            })
            .collect();
        match sections.is_empty() {
            true => "(no output yet)".into(),
            false => sections.join("\n"),
        }
    }

    fn state_label(&self) -> String {
        match self.state() {
            State::Building => format!("building {} s", self.building_secs()),
            State::Ready => "ready".into(),
            State::Blocked => "blocked (a modal or long task holds the UI thread)".into(),
            State::Exited(why) => format!("exited ({why})"),
            State::Panicked(text) => format!("panicked: {}", text.replace('\n', " ")),
        }
    }

    fn list_line(&self, is_default: bool) -> String {
        let mark = match is_default {
            true => "*",
            false => " ",
        };
        let mut parts = vec![format!("{mark} {}", self.name), self.state_label()];
        if let Some(ready) = self.ready() {
            parts.push(format!("pid {} at {}", ready.pid, ready.addr));
        }
        if let Some(launch) = &self.launch {
            parts.push(format!("logs {}", launch.dir.path().display()));
        }
        parts.join("  ")
    }

    /// Sends one request, keeping the blocked mark in step with the reply.
    async fn call(&self, request: &Request) -> Result<Reply, Fail> {
        let ready = self
            .ready()
            .ok_or_else(|| Fail::new("building", format!("{} has no ready file yet", self.name)))?;
        let mut slot = self.conn.lock().await;
        let conn = match &mut *slot {
            Some(conn) => conn,
            empty @ None => {
                empty.insert(Conn::new(&ready).map_err(|why| Fail::new("refused", why))?)
            }
        };
        let reply = match conn.call(request, reply_wait(request)).await {
            Ok(reply) => reply,
            Err(error) => {
                if error == CallError::Closed {
                    self.await_death().await;
                }
                return Err(self.call_fail(error));
            }
        };
        // Info and Log answer off the UI thread, so their replies say nothing about it.
        if !matches!(request, Request::Info | Request::Log { .. }) {
            self.blocked
                .store(reply.error == Some(ErrorKind::UiBlocked), Ordering::Relaxed);
        }
        Ok(reply)
    }

    /// Waits a moment for an app that closed its connection to exit: a dying app's socket
    /// closes first, and its panic is known once the exit is.
    async fn await_death(&self) {
        let deadline = Instant::now() + EXIT_GRACE;
        while self.alive() && Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
        }
    }

    fn call_fail(&self, error: CallError) -> Fail {
        if !self.alive() {
            return self.gone_fail();
        }
        match error {
            CallError::Timeout(wait) => Fail::new(
                "no_reply",
                format!(
                    "no reply from {} in {} s. The request may still run, so do not send it again; call ui_scene to see what it did.",
                    self.name,
                    wait.as_secs()
                ),
            ),
            CallError::Closed => Fail::new("io", format!("{} closed the connection", self.name)),
            CallError::Io(why) => Fail::new("io", why),
        }
    }

    fn gone_fail(&self) -> Fail {
        match self.state() {
            State::Panicked(text) => Fail::new(
                "panicked",
                format!("{} panicked: {text}\n{}", self.name, self.tail()),
            ),
            State::Exited(why) => Fail::new(
                "exited",
                format!("{} exited ({why})\n{}", self.name, self.tail()),
            ),
            _ => Fail::new("io", format!("{} stopped answering", self.name)),
        }
    }

    /// The app's own log records from `since` on, or its last ones, read over the wire.
    async fn records(&self, since: Option<u64>) -> String {
        if !matches!(self.state(), State::Ready | State::Blocked) {
            return "app records: (app not ready)".into();
        }
        let request = Request::Log {
            since: since.unwrap_or(0),
        };
        match self.call(&request).await {
            Ok(reply) if reply.ok => logs::section("app records", &records_chunk(reply), since),
            Ok(reply) => format!(
                "app records: {}: {}",
                reply.error.as_ref().map(kind_name).unwrap_or_default(),
                reply.text
            ),
            Err(fail) => format!("app records: {}: {}", fail.kind, fail.text),
        }
    }

    fn output_section(&self, stream: &str, since: Option<u64>) -> String {
        match &self.launch {
            Some(launch) => logs::section(stream, &launch.read_log(stream, since), since),
            None => format!("{stream}: (attached: not captured here)"),
        }
    }

    /// A start with this spec while the app builds keeps waiting rather than restarting.
    fn is_building_from(&self, spec: &Spec) -> bool {
        self.launch.as_ref().is_some_and(|l| l.spec == *spec) && self.state() == State::Building
    }
}

/// A log reply's records, with the number the next read starts from.
fn records_chunk(reply: Reply) -> logs::Chunk {
    let next = reply.data.as_ref().and_then(|data| data["next"].as_u64());
    logs::Chunk {
        text: reply.text,
        end: next.unwrap_or(0),
        skipped: 0,
    }
}

/// How long a request may take before the call gives up: its own wait, once more for each
/// stop a drag or swipe makes and each target a hover list names, the time a finger holds,
/// plus room for slow frames: one second for each hover's own frames, and ten for the rest.
fn reply_wait(request: &Request) -> Duration {
    let (waits, frames) = match request {
        Request::Drag { frames_at, .. } | Request::Swipe { frames_at, .. } => {
            (frames_at.len() as u64 + 1, 0)
        }
        Request::HoverMany { targets, .. } => (targets.len() as u64, targets.len() as u64),
        _ => (1, 0),
    };
    let max_ms = match request {
        Request::Scene { max_ms, .. }
        | Request::Click { max_ms, .. }
        | Request::Tap { max_ms, .. }
        | Request::Hold { max_ms, .. }
        | Request::Swipe { max_ms, .. }
        | Request::Pinch { max_ms, .. }
        | Request::Hover { max_ms, .. }
        | Request::HoverMany { max_ms, .. }
        | Request::TypeText { max_ms, .. }
        | Request::PressKey { max_ms, .. }
        | Request::Scroll { max_ms, .. }
        | Request::Drag { max_ms, .. }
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
    let held = match request {
        Request::Hold { ms, .. } => *ms,
        _ => 0,
    };
    Duration::from_millis(max_ms * waits + held) + Duration::from_secs(10 + frames)
}

/// A short name for an app: cargo's `--example`, `--bin`, or `-p` value, else the program's.
pub fn derive_name(command: &str, args: &[String]) -> String {
    let flagged = args
        .windows(2)
        .find(|w| matches!(w[0].as_str(), "--example" | "--bin" | "-p" | "--package"))
        .map(|w| w[1].clone());
    flagged.unwrap_or_else(|| {
        Path::new(command)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".into())
    })
}

fn spawn(name: String, spec: Spec) -> Result<App, Fail> {
    let io = |e: std::io::Error| Fail::new("io", e.to_string());
    // The ready file inside holds the app's token, so no other user may read the folder.
    let dir = tempfile::Builder::new()
        .prefix("egui-headless-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()
        .map_err(io)?;
    let ready_file = dir.path().join("ready.json");
    let mut child = command(&spec, dir.path(), &ready_file)
        .map_err(io)?
        .spawn()
        .map_err(|e| {
            let folder = spec.cwd.iter().map(|cwd| format!(" in {cwd}"));
            let folder: String = folder.collect();
            Fail::new(
                "spawn_failed",
                format!("cannot run {:?}{folder}: {e}", spec.command),
            )
        })?;
    let launch = Launch {
        stdin: Mutex::new(child.stdin.take()),
        pgid: child.id() as i32,
        child: Mutex::new(child),
        spec,
        exit: Mutex::new(None),
        stopping: AtomicBool::new(false),
        dir,
        started: Instant::now(),
    };
    Ok(App::new(name, Some(launch), ready_file, Link::Waiting))
}

/// The app's command: off screen, in its own process group, its output in `dir`.
fn command(spec: &Spec, dir: &Path, ready_file: &Path) -> std::io::Result<Command> {
    let mut command = Command::new(&spec.command);
    command
        .args(&spec.args)
        .envs(&spec.env)
        .env(HEADLESS_ENV, "1")
        .env(READY_ENV, ready_file)
        .stdin(Stdio::piped())
        .stdout(File::create(log_path(dir, "stdout"))?)
        .stderr(File::create(log_path(dir, "stderr"))?)
        .process_group(0);
    if let Some([w, h]) = spec.size {
        command.env(SIZE_ENV, format!("{w}x{h}"));
    }
    if let Some(surface) = spec.surface {
        command.env(SURFACE_ENV, surface.name());
    }
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    Ok(command)
}

/// Ends launched apps: TERM to each group, a short grace, then KILL to what is left.
async fn terminate(apps: &[&App]) {
    let running: Vec<&Launch> = apps
        .iter()
        .filter_map(|a| a.launch.as_ref())
        .filter(|l| l.is_running())
        .collect();
    for app in apps.iter().filter(|a| a.alive()) {
        app.stopped.store(true, Ordering::Relaxed);
    }
    for launch in &running {
        launch.stopping.store(true, Ordering::Relaxed);
        lock(&launch.stdin).take();
        signal_group(launch.pgid, libc::SIGTERM);
    }
    await_exit(&running).await;
    for launch in running.iter().filter(|l| !l.is_done()) {
        signal_group(launch.pgid, libc::SIGKILL);
    }
    await_exit(&running).await;
}

/// Polls until every launch's whole group has exited or the grace runs out.
async fn await_exit(launches: &[&Launch]) {
    let deadline = Instant::now() + TERM_GRACE;
    while Instant::now() < deadline && !launches.iter().all(|l| l.is_done()) {
        tokio::time::sleep(POLL).await;
    }
}

/// Every app this server knows, oldest first.
#[derive(Default)]
pub struct Apps {
    list: Mutex<Vec<Arc<App>>>,
    /// Held while a start or attach picks a name and adds its app.
    naming: tokio::sync::Mutex<()>,
}

/// The default app: the last one still running, else the last one.
fn default_index(list: &[Arc<App>]) -> Option<usize> {
    list.iter()
        .rposition(|a| a.alive())
        .or(list.len().checked_sub(1))
}

impl Apps {
    pub fn pick(&self, name: Option<&str>) -> Result<Arc<App>, Fail> {
        let list = lock(&self.list);
        let found = match name {
            Some(name) => list.iter().find(|a| a.name == name),
            None => default_index(&list).map(|i| &list[i]),
        };
        if let Some(app) = found {
            return Ok(app.clone());
        }
        match name {
            Some(name) if !list.is_empty() => {
                let names: Vec<&str> = list.iter().map(|a| a.name.as_str()).collect();
                Err(Fail::new(
                    "no_app",
                    format!("no app named {name}; apps: {}", names.join(", ")),
                ))
            }
            _ => Err(Fail::new("no_app", "no app yet; start one with app_start")),
        }
    }

    /// Adds `app` and ends the one it displaces, so no app runs on with no name.
    async fn put(&self, app: Arc<App>) {
        let displaced = {
            let mut list = lock(&self.list);
            let at = list.iter().position(|a| a.name == app.name);
            list.push(app);
            at.map(|i| list.remove(i))
        };
        if let Some(old) = displaced {
            terminate(&[&old]).await;
        }
    }

    /// The app a name the agent did not give would replace, when that would surprise it.
    fn taken(&self, name: &str, spec: Option<&Spec>) -> Result<(), Fail> {
        let Ok(app) = self.pick(Some(name)) else {
            return Ok(());
        };
        let same_spec =
            spec.is_some_and(|spec| app.launch.as_ref().is_some_and(|l| l.spec == *spec));
        match app.alive() && !same_spec {
            true => Err(Fail::new(
                "name_taken",
                format!(
                    "an app named {name} runs already from other arguments; give this one a name with app, or app_stop {name} first"
                ),
            )),
            false => Ok(()),
        }
    }

    /// Starts an app, or keeps waiting on one that is building with the same spec. Starting a
    /// name that runs already restarts it.
    pub async fn start(
        &self,
        name: Option<String>,
        spec: Spec,
        wait: Duration,
    ) -> Result<String, Fail> {
        let app = {
            // Two starts at once would both spawn; the second waits here and finds the first.
            let _naming = self.naming.lock().await;
            let derived = name.is_none();
            let name = name.unwrap_or_else(|| derive_name(&spec.command, &spec.args));
            match self.pick(Some(&name)).ok() {
                Some(app) if app.is_building_from(&spec) => app,
                existing => {
                    if derived {
                        self.taken(&name, Some(&spec))?;
                    }
                    if let Some(old) = existing {
                        terminate(&[&old]).await;
                    }
                    let app = Arc::new(spawn(name, spec)?);
                    self.put(app.clone()).await;
                    app
                }
            }
        };
        await_ready(&app, wait).await
    }

    pub async fn attach(&self, name: Option<String>, ready_file: PathBuf) -> Result<String, Fail> {
        let ready = read_ready(&ready_file)?;
        check_ready(&ready).map_err(|why| Fail::new("refused", why))?;
        let _naming = self.naming.lock().await;
        if name.is_none() {
            self.taken(&ready.app, None)?;
        }
        let name = name.unwrap_or_else(|| ready.app.clone());
        let app = App::new(name, None, ready_file, Link::Ready(ready));
        if !app.alive() {
            return Err(Fail::new(
                "exited",
                format!("the app in {} is not running", app.ready_file.display()),
            ));
        }
        // It answers before it takes the name, as taking the name ends the app that has it.
        let text = ready_text(&app).await?;
        self.put(Arc::new(app)).await;
        Ok(text)
    }

    pub async fn stop(&self, name: Option<&str>) -> Result<String, Fail> {
        let app = self.pick(name)?;
        let Some(launch) = &app.launch else {
            lock(&self.list).retain(|a| !Arc::ptr_eq(a, &app));
            return Ok(format!(
                "detached from {}; it keeps running, as this server did not start it",
                app.name
            ));
        };
        terminate(&[&app]).await;
        Ok(format!(
            "stopped {} (process group {})",
            app.name, launch.pgid
        ))
    }

    /// Ends every app and lets go of them, which removes their log folders.
    pub async fn stop_all(&self) {
        let all: Vec<Arc<App>> = std::mem::take(&mut *lock(&self.list));
        terminate(&all.iter().map(Arc::as_ref).collect::<Vec<_>>()).await;
        // A start still waiting on an app holds its folder past this list.
        for launch in all.iter().filter_map(|app| app.launch.as_ref()) {
            let _ = std::fs::remove_dir_all(launch.dir.path());
        }
    }

    pub fn list(&self) -> String {
        let list: Vec<Arc<App>> = lock(&self.list).clone();
        if list.is_empty() {
            return "no apps; start one with app_start".into();
        }
        let default = default_index(&list);
        list.iter()
            .enumerate()
            .map(|(i, app)| app.list_line(Some(i) == default))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// One request to an app, with the app's state checked first so a building or dead app
    /// says so instead of timing out.
    pub async fn call(&self, name: Option<&str>, request: &Request) -> Result<Reply, Fail> {
        let app = self.pick(name)?;
        match app.state() {
            State::Ready | State::Blocked => {
                // A start that said "building" never read the surface.
                if !app.on_surface.load(Ordering::Relaxed) {
                    read_info(&app).await?;
                }
                app.call(request).await
            }
            State::Building => Err(Fail::new(
                "building",
                format!(
                    "{} is still building; call app_start again with the same arguments to wait\n{}",
                    app.name,
                    app.tail()
                ),
            )),
            State::Exited(_) | State::Panicked(_) => Err(end_and_fail(&app).await),
        }
    }

    /// stdout, stderr, and the app's own records.
    pub async fn log(
        &self,
        name: Option<&str>,
        stream: logs::Stream,
        since: Option<u64>,
    ) -> Result<String, Fail> {
        let app = self.pick(name)?;
        let mut sections: Vec<String> = stream
            .files()
            .iter()
            .map(|file| app.output_section(file, since))
            .collect();
        if stream.has_records() {
            sections.push(app.records(since).await);
        }
        Ok(sections.join("\n"))
    }
}

/// Why an app is gone. A refused one still runs, and nothing will talk to it, so it ends here.
async fn end_and_fail(app: &App) -> Fail {
    terminate(&[app]).await;
    app.gone_fail()
}

/// Polls until the app answers, exits, or `wait` passes.
async fn await_ready(app: &App, wait: Duration) -> Result<String, Fail> {
    let deadline = Instant::now() + wait;
    loop {
        match app.state() {
            State::Ready | State::Blocked => return ready_text(app).await,
            State::Building if Instant::now() >= deadline => return Ok(building_text(app)),
            State::Building => tokio::time::sleep(POLL).await,
            State::Exited(_) | State::Panicked(_) => return Err(end_and_fail(app).await),
        }
    }
}

/// The surface an app says it runs as, if it names one.
fn surface_of(info: &Reply) -> Option<Surface> {
    info.data.as_ref()?.get("surface")?.as_str()?.parse().ok()
}

/// The surface at the end of a ready line, with the tools that act on one with no mouse.
fn surface_words(surface: Surface) -> String {
    let act = match surface {
        Surface::Phone | Surface::Tablet => ": act with ui_tap, ui_hold, ui_swipe, ui_pinch",
        Surface::Mac | Surface::Windows => "",
    };
    format!(" · {}{act}", surface.name())
}

/// What the app says about itself, once it runs as the surface its start named. One that
/// does not is stopped: left running, it would take a phone's test for this machine's.
async fn read_info(app: &App) -> Result<Reply, Fail> {
    let info = app.call(&Request::Info).await?;
    if !info.ok {
        return Err(reply_fail(&info));
    }
    let asked = app.launch.as_ref().and_then(|l| l.spec.surface);
    if let Some(asked) = asked.filter(|asked| surface_of(&info) != Some(*asked)) {
        terminate(&[app]).await;
        return Err(Fail::new(
            "refused",
            format!(
                "{} did not take surface {}, as an app on an older egui-headless does not; it was stopped. Update that crate, or start it with no surface",
                app.name,
                asked.name()
            ),
        ));
    }
    app.on_surface.store(true, Ordering::Relaxed);
    Ok(info)
}

/// "ready" with what the app says about itself, once its first request succeeds.
async fn ready_text(app: &App) -> Result<String, Fail> {
    let head = match app.ready() {
        Some(r) => format!("ready: {} (pid {}) at {}", app.name, r.pid, r.addr),
        None => format!("ready: {}", app.name),
    };
    let reply = read_info(app).await?;
    let surface = surface_of(&reply).map(surface_words);
    let head = format!("{head}{}", surface.unwrap_or_default());
    Ok(match reply.text.is_empty() {
        true => format!("{head}\nNext: ui_scene to read the screen."),
        false => format!("{head}\n{}\nNext: ui_scene to read the screen.", reply.text),
    })
}

fn building_text(app: &App) -> String {
    let secs = app.building_secs();
    format!(
        "building: {} has run {secs} s with no ready file yet (a first cargo build takes minutes). Call app_start again with the same arguments to keep waiting.\n{}",
        app.name,
        app.tail()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// An app that is a shell running `script`.
    fn shell(script: &str) -> App {
        let spec = Spec {
            command: "sh".into(),
            args: strings(&["-c", script]),
            ..Default::default()
        };
        spawn("sh".into(), spec).expect("spawn")
    }

    /// How an app reads once `script` has ended.
    fn state_after(script: &str) -> State {
        let app = shell(script);
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.alive() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        app.state()
    }

    #[test]
    fn an_exit_says_how_the_app_ended() {
        let exited = |why: &str| State::Exited(why.into());
        assert_eq!(state_after("exit 3"), exited("exit code 3"));
        assert_eq!(state_after("kill -KILL $$"), exited("signal 9"));
        let panic = "echo \"thread 'worker' panicked at src/w.rs:1:1:\" >&2";
        assert_eq!(
            state_after(&format!("{panic}; exit 0")),
            exited("exit code 0"),
            "a worker's old panic did not end it"
        );
        assert!(matches!(
            state_after(&format!("{panic}; exit 101")),
            State::Panicked(_)
        ));
    }

    #[test]
    fn a_missing_folder_is_named_when_a_start_fails() {
        let spec = Spec {
            command: "true".into(),
            cwd: Some("/no/such/folder".into()),
            ..Default::default()
        };
        let fail = spawn("a".into(), spec).err().expect("must fail");
        assert_eq!(fail.kind, "spawn_failed");
        assert!(fail.text.contains("/no/such/folder"), "{}", fail.text);
    }

    #[tokio::test]
    async fn stopping_every_app_removes_a_log_folder_still_in_use() {
        let apps = Apps::default();
        let app = Arc::new(shell("sleep 30"));
        apps.put(app.clone()).await;
        apps.stop_all().await;
        assert!(!app.launch.as_ref().expect("launch").dir.path().exists());
    }

    #[test]
    fn names_come_from_cargo_flags_or_the_program() {
        assert_eq!(
            derive_name("cargo", &strings(&["run", "--example", "demo"])),
            "demo"
        );
        assert_eq!(
            derive_name(
                "cargo",
                &strings(&["run", "-p", "todo", "--features", "headless"])
            ),
            "todo"
        );
        assert_eq!(derive_name("/usr/local/bin/my-app", &[]), "my-app");
    }

    #[test]
    fn the_reply_wait_covers_the_request_wait() {
        let scene = Request::Scene {
            format: Default::default(),
            root: None,
            region: None,
            min_severity: Default::default(),
            full: false,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&scene), Duration::from_secs(15));
        assert_eq!(reply_wait(&Request::Info), Duration::from_secs(10));
        let drag = Request::Drag {
            from: egui_headless::protocol::Target::Point([1.0, 1.0]),
            to: egui_headless::protocol::Target::Point([9.0, 9.0]),
            frames_at: vec![0.25, 0.5],
            observe: egui_headless::protocol::Observe::Diff,
            max_ms: 2000,
        };
        assert_eq!(
            reply_wait(&drag),
            Duration::from_secs(16),
            "each stop settles too"
        );
        let target = || egui_headless::protocol::Target::Point([1.0, 1.0]);
        let hold = Request::Hold {
            target: target(),
            ms: 9000,
            path: None,
            observe: egui_headless::protocol::Observe::Diff,
            max_ms: 2000,
        };
        assert_eq!(
            reply_wait(&hold),
            Duration::from_secs(21),
            "held, then settled"
        );
        let swipe = Request::Swipe {
            from: target(),
            to: None,
            delta: Some([0.0, -300.0]),
            rest: true,
            frames_at: vec![0.5],
            observe: egui_headless::protocol::Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&swipe), Duration::from_secs(20), "the stop too");
        let tap = Request::Tap {
            target: target(),
            observe: egui_headless::protocol::Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&tap), Duration::from_secs(15));
        let pinch = Request::Pinch {
            target: target(),
            scale: 2.0,
            observe: egui_headless::protocol::Observe::Diff,
            max_ms: 5000,
        };
        assert_eq!(reply_wait(&pinch), Duration::from_secs(15));
        let hovers = Request::HoverMany {
            targets: vec![egui_headless::protocol::Target::Point([1.0, 1.0]); 4],
            max_ms: 1500,
        };
        assert_eq!(
            reply_wait(&hovers),
            Duration::from_secs(20),
            "each hover settles, with a second for its frames"
        );
    }

    #[test]
    fn the_log_folder_is_the_owners_alone() {
        let app = shell("exit 0");
        let launch = app.launch.as_ref().expect("launch");
        let mode = std::fs::metadata(launch.dir.path())
            .expect("dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }

    /// An attached app whose pid is this test process, so it reads as alive.
    fn attached(name: &str) -> App {
        let ready = Ready {
            egui_headless: egui_headless::protocol::PROTOCOL_VERSION,
            addr: "127.0.0.1:1".into(),
            token: "t".into(),
            pid: std::process::id(),
            app: name.into(),
        };
        App::new(
            name.into(),
            None,
            PathBuf::from("ready.json"),
            Link::Ready(ready),
        )
    }

    #[test]
    fn no_reply_says_not_to_send_again() {
        let fail = attached("demo").call_fail(CallError::Timeout(Duration::from_secs(11)));
        assert_eq!(fail.kind, "no_reply");
        assert!(fail.text.contains("do not send it again"), "{}", fail.text);
        assert!(!fail.text.contains("retry"), "{}", fail.text);
    }

    #[test]
    fn the_leader_exit_is_seen_before_it_is_reaped() {
        let app = shell("exit 0");
        let launch = app.launch.as_ref().expect("launch");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !leader_exited(launch.pgid) && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        assert!(leader_exited(launch.pgid), "still unseen after its exit");
        assert!(launch.exit_status().is_some(), "left to reap");
    }

    #[tokio::test]
    async fn a_stop_gives_the_group_its_grace_when_the_leader_exits_first() {
        let dir = tempfile::tempdir().expect("dir");
        let mark = dir.path().join("graceful");
        // The leader exits on TERM at once; its child takes 0.3 s to finish on TERM.
        let script = r#"trap 'exit 0' TERM
sh -c 'trap "sleep 0.3; echo done > \"$MARK\"; exit 0" TERM; while :; do sleep 0.05; done' &
wait"#;
        let spec = Spec {
            command: "sh".into(),
            args: vec!["-c".into(), script.into()],
            env: [("MARK".to_owned(), mark.display().to_string())].into(),
            ..Default::default()
        };
        let app = spawn("wrapper".into(), spec).expect("spawn");
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminate(&[&app]).await;
        assert!(mark.exists(), "the child was killed inside its grace");
        assert!(!group_alive(app.launch.as_ref().expect("launch").pgid));
    }

    #[test]
    fn picking_with_no_apps_says_to_start_one() {
        let fail = Apps::default().pick(None).err().expect("no app");
        assert_eq!(fail.kind, "no_app");
    }
}
