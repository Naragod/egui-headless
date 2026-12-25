//! The apps this server started or attached to: their processes, logs, and connections.

use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_headless::protocol::{ErrorKind, Ready, Reply, Request, Surface};

use crate::client::{CallError, Conn, check_ready, reply_wait};
use crate::launch::{Launch, Spec, lock};
use crate::logs;
use crate::outcome::{Fail, kind_name, reply_fail};
use crate::process::{self, STOP_GRACE, pid_alive};

const POLL: Duration = Duration::from_millis(25);
/// How long killed apps have to be gone. Windows gives a server whose console closes 5 s, so
/// this and the longest grace fit in that.
const KILL_WAIT: Duration = Duration::from_secs(1);
/// How long an app that closed its connection has to show its exit.
const EXIT_GRACE: Duration = Duration::from_millis(500);
const TAIL_LINES: usize = 20;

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
        self.exit_status()
            .map_or_else(|| "gone".into(), process::exit_note)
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
            parts.push(format!("logs {}", launch.folder().display()));
        }
        parts.join("  ")
    }

    /// Sends one request, keeping the blocked mark in step with the reply.
    /// One request, with the app's state checked first so a building or dead app says so
    /// instead of timing out.
    pub async fn send(&self, request: &Request) -> Result<Reply, Fail> {
        match self.state() {
            State::Ready | State::Blocked => {
                // A start that said "building" never read the surface.
                if !self.on_surface.load(Ordering::Relaxed) {
                    read_info(self).await?;
                }
                self.call(request).await
            }
            State::Building => Err(Fail::new(
                "building",
                format!(
                    "{} is still building; call app_start again with the same arguments to wait\n{}",
                    self.name,
                    self.tail()
                ),
            )),
            State::Exited(_) | State::Panicked(_) => Err(end_and_fail(self).await),
        }
    }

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
    let launch = Launch::start(spec)?;
    let ready_file = launch.ready_file();
    Ok(App::new(name, Some(launch), ready_file, Link::Waiting))
}

/// Ends launched apps: a word to each to end, a short grace, then a kill for what is left.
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
        launch.end();
    }
    await_exit(&running, STOP_GRACE).await;
    for launch in running.iter().filter(|l| !l.is_done()) {
        launch.kill();
    }
    await_exit(&running, KILL_WAIT).await;
}

/// Polls until every launch and all it started have exited or `limit` passes.
async fn await_exit(launches: &[&Launch], limit: Duration) {
    let deadline = Instant::now() + limit;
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

    /// Refuses an attach that takes the name of an app this server started and is that same
    /// app: taking the name would end it.
    fn not_itself(&self, name: &str, ready: &Ready) -> Result<(), Fail> {
        let itself = self
            .pick(Some(name))
            .is_ok_and(|a| a.launch.is_some() && a.ready().is_some_and(|r| r.pid == ready.pid));
        match itself {
            true => Err(Fail::new(
                "refused",
                format!("{name} is that app already, and this server started it; call it as it is"),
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
        let derived = name.is_none();
        let name = name.unwrap_or_else(|| ready.app.clone());
        self.not_itself(&name, &ready)?;
        let app = App::new(name, None, ready_file, Link::Ready(ready));
        if !app.alive() {
            return Err(Fail::new(
                "exited",
                format!("the app in {} is not running", app.ready_file.display()),
            ));
        }
        // It answers before it takes the name, as taking the name ends the app that has it.
        let text = ready_text(&app).await?;
        let _naming = self.naming.lock().await;
        if derived {
            self.taken(&app.name, None)?;
        }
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
            "stopped {} ({} {})",
            app.name,
            process::TREE,
            launch.tree.id()
        ))
    }

    /// Ends every app and lets go of them, which removes their log folders.
    pub async fn stop_all(&self) {
        let all: Vec<Arc<App>> = std::mem::take(&mut *lock(&self.list));
        terminate(&all.iter().map(Arc::as_ref).collect::<Vec<_>>()).await;
        // A start still waiting on an app holds its folder past this list.
        for launch in all.iter().filter_map(|app| app.launch.as_ref()) {
            let _ = std::fs::remove_dir_all(launch.folder());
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

    pub async fn call(&self, name: Option<&str>, request: &Request) -> Result<Reply, Fail> {
        self.pick(name)?.send(request).await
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
    use crate::process::helper;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// An app that follows `script`.
    fn stand_in(script: &str) -> App {
        spawn("app".into(), helper::spec(script)).expect("spawn")
    }

    /// How an app reads once `script` has ended.
    fn state_after(script: &str) -> State {
        let app = stand_in(script);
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
        let panic = "say thread 'worker' panicked at src/w.rs:1:1:";
        assert_eq!(
            state_after(&format!("{panic};exit 0")),
            exited("exit code 0"),
            "a worker's old panic did not end it"
        );
        assert!(matches!(
            state_after(&format!("{panic};exit 101")),
            State::Panicked(_)
        ));
    }

    /// An app that is a shell running `script`.
    #[cfg(unix)]
    fn shell(script: &str) -> Spec {
        Spec {
            command: "sh".into(),
            args: strings(&["-c", script]),
            ..Default::default()
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_that_ended_the_app_is_named() {
        let app = spawn("sh".into(), shell("kill -KILL $$")).expect("spawn");
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.alive() && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        assert_eq!(app.state(), State::Exited("signal 9".into()));
    }

    #[tokio::test]
    async fn stopping_every_app_removes_a_log_folder_still_in_use() {
        let apps = Apps::default();
        let app = Arc::new(stand_in("sleep 30000"));
        apps.put(app.clone()).await;
        apps.stop_all().await;
        assert!(!app.launch.as_ref().expect("launch").folder().exists());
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

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stop_gives_the_group_its_grace_when_the_leader_exits_first() {
        let dir = tempfile::tempdir().expect("dir");
        let mark = dir.path().join("graceful");
        // The leader exits on TERM at once; its child takes 0.3 s to finish on TERM.
        let script = r#"trap 'exit 0' TERM
sh -c 'trap "sleep 0.3; echo done > \"$MARK\"; exit 0" TERM; while :; do sleep 0.05; done' &
wait"#;
        let spec = Spec {
            env: [("MARK".to_owned(), mark.display().to_string())].into(),
            ..shell(script)
        };
        let app = spawn("wrapper".into(), spec).expect("spawn");
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminate(&[&app]).await;
        assert!(mark.exists(), "the child was killed inside its grace");
        assert!(app.launch.as_ref().expect("launch").is_done());
    }

    /// The same where stdin closing is the word to end.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_stop_gives_the_tree_its_grace_when_the_leader_exits_first() {
        let dir = tempfile::tempdir().expect("dir");
        let mark = dir.path().join("graceful");
        let mut spec = helper::spec("start;ready;stdin");
        let child = format!("stdin;sleep 300;write {}", mark.display());
        spec.env.insert(helper::CHILD.into(), child);
        let app = spawn("wrapper".into(), spec).expect("spawn");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !app.ready_file.exists() && Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
        }
        terminate(&[&app]).await;
        assert!(mark.exists(), "the child was killed inside its grace");
        assert!(app.launch.as_ref().expect("launch").is_done());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_stop_does_not_wait_on_a_build_which_hears_nothing() {
        let app = stand_in("sleep 30000");
        let began = Instant::now();
        terminate(&[&app]).await;
        assert!(app.launch.as_ref().expect("launch").is_done());
        assert!(began.elapsed() < STOP_GRACE, "{:?}", began.elapsed());
    }

    #[test]
    fn picking_with_no_apps_says_to_start_one() {
        let fail = Apps::default().pick(None).err().expect("no app");
        assert_eq!(fail.kind, "no_app");
    }
}
