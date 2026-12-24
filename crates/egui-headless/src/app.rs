//! The builder an app's `main` calls: `egui_headless::app(name, build).command(..).run()`.

use crate::bars::SafeArea;
use crate::journal;
use crate::options::{self, Options};
use crate::protocol::{PROTOCOL_VERSION, READY_ENV, Ready, Surface};
use crate::runner::Runner;
use crate::server::{self, Catalog, Msg, Shared};
use serde_json::Value;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

/// How long the app gets to wind down after its stdin closes before the process ends anyway.
const QUIT_GRACE: Duration = Duration::from_secs(2);
/// How often a Windows app looks at whether its agent's pipe has closed.
#[cfg(windows)]
const PIPE_POLL: Duration = Duration::from_millis(100);

type Build<A> = Box<dyn FnOnce(&eframe::CreationContext<'_>) -> A>;
type Run<A> = Box<dyn Fn(&mut A, Value) -> anyhow::Result<Value>>;

/// An app command an agent can run by name, such as loading sample data.
pub(crate) struct Command<A> {
    pub name: String,
    pub help: String,
    pub run: Run<A>,
}

/// An app ready to run off screen. Build one with [`app`].
pub struct HeadlessApp<A> {
    name: String,
    build: Build<A>,
    commands: Vec<Command<A>>,
    options: Options,
    knows_safe_area: bool,
}

/// Starts building an app that runs off screen. `build` gets the same creation context
/// `eframe::run_native` would hand it.
pub fn app<A: eframe::App + 'static>(
    name: &str,
    build: impl FnOnce(&eframe::CreationContext<'_>) -> A + 'static,
) -> HeadlessApp<A> {
    HeadlessApp {
        name: name.to_owned(),
        build: Box::new(build),
        commands: Vec::new(),
        options: Options::default(),
        knows_safe_area: false,
    }
}

impl<A: eframe::App + 'static> HeadlessApp<A> {
    /// Adds a command an agent runs by name. It gets the app and the agent's JSON arguments,
    /// and its JSON result goes back to the agent.
    ///
    /// # Panics
    /// When `name` is already taken: two commands with one name is a bug in the app's `main`.
    pub fn command(
        mut self,
        name: &str,
        help: &str,
        run: impl Fn(&mut A, Value) -> anyhow::Result<Value> + 'static,
    ) -> Self {
        assert!(
            !self.commands.iter().any(|c| c.name == name),
            "egui-headless: command \"{name}\" is added twice"
        );
        self.commands.push(Command {
            name: name.to_owned(),
            help: help.to_owned(),
            run: Box::new(run),
        });
        self
    }

    /// The window sizes from the viewport the app hands eframe in its `NativeOptions`: its
    /// size, and the smallest and largest a person may make it. `EGUI_HEADLESS_SIZE` still
    /// wins over the size.
    pub fn viewport(mut self, viewport: egui::ViewportBuilder) -> Self {
        if let Some(size) = viewport.inner_size {
            self.options.size = size;
        }
        self.options.min_size = viewport.min_inner_size;
        self.options.max_size = viewport.max_inner_size;
        self
    }

    /// Size, scale, address, and token. They replace every option set so far, so call this
    /// before [`Self::viewport`]. Each `EGUI_HEADLESS_*` variable still wins over these.
    pub fn options(mut self, options: Options) -> Self {
        self.options = options;
        self
    }

    /// Says the app's phone build tells egui where the system's bars and keyboard are. A phone
    /// or tablet run then fills `RawInput::safe_area_insets` on every frame, before the app's
    /// `raw_input_hook`, and the app has to lay out in `Context::content_rect`. Without this
    /// the app is told nothing, as stock egui 0.38 on Android. See also
    /// [`crate::keyboard_up`].
    pub fn knows_safe_area(mut self) -> Self {
        self.knows_safe_area = true;
        self
    }

    /// Runs the app off screen until its stdin closes or it panics on the UI thread. When
    /// stdin closes, `run` returns, so `main` unwinds and the app is dropped; if the UI thread
    /// is held, the process ends after a short grace instead. eframe's `save` and `on_exit`
    /// are not called: there is no storage, and the hook's shape depends on eframe's features.
    ///
    /// Returns `eframe::Result` so an app's `main` can return it as it returns
    /// `eframe::run_native`. Start-up failures (a bad setting, a non-loopback address, a port in
    /// use, an unwritable ready file, no GPU adapter) come back as `eframe::Error::AppCreation`.
    pub fn run(self) -> eframe::Result {
        let var = |k: &str| std::env::var(k).ok();
        let options = self.options.with_env(var).map_err(startup)?;
        let safe_area = SafeArea {
            told: self.knows_safe_area,
            shown: options::bars_shown(var).map_err(startup)?,
        };
        // A ready file from an earlier run must never be read as this one's.
        if let Some(path) = std::env::var_os(READY_ENV) {
            let _ = std::fs::remove_file(path);
        }
        let (listener, addr, token) = listen(&options).map_err(startup)?;
        let shared = Arc::new(Shared::new(catalog(
            &self.name,
            &self.commands,
            options.surface,
        )));
        journal::record_panics(Arc::clone(&shared.journal), std::thread::current().id());
        let (tx, rx) = mpsc::channel();
        // First, so an app that hangs as it is built still ends with its agent.
        quit_when_stdin_closes(tx.clone());
        let runner = Runner::new(
            self.build,
            self.commands,
            &options,
            safe_area,
            tx.clone(),
            Arc::clone(&shared),
        )
        .map_err(startup)?;
        server::serve(listener, token.clone(), tx, shared)
            .map_err(|e| startup(format!("could not start the server: {e}")))?;
        announce(&Ready {
            egui_headless: PROTOCOL_VERSION,
            addr: addr.to_string(),
            token,
            pid: std::process::id(),
            app: self.name,
        })
        .map_err(startup)?;
        runner.run(rx);
        Ok(())
    }
}

/// The app's name, commands, and surface, for the server to list.
fn catalog<A>(name: &str, commands: &[Command<A>], surface: Option<Surface>) -> Catalog {
    Catalog {
        surface,
        app: name.to_owned(),
        commands: commands
            .iter()
            .map(|c| (c.name.clone(), c.help.clone()))
            .collect(),
    }
}

/// A listener on the loopback address the options name, its bound address, and the token
/// every request must carry.
fn listen(options: &Options) -> Result<(TcpListener, SocketAddr, String), String> {
    server::check_loopback(options.addr)?;
    let token = match options.token.clone() {
        Some(token) => token,
        None => options::random_token()?,
    };
    let listener = TcpListener::bind(options.addr)
        .map_err(|e| format!("could not listen on {}: {e}", options.addr))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    Ok((listener, addr, token))
}

fn startup(message: impl Into<String>) -> eframe::Error {
    eframe::Error::AppCreation(format!("egui-headless: {}", message.into()).into())
}

/// The ready record goes to the file the agent side named, never to stdout, which the app owns.
fn announce(ready: &Ready) -> Result<(), String> {
    let Some(path) = std::env::var_os(READY_ENV) else {
        eprintln!(
            "egui-headless: {} listens on {} with token {}; set {READY_ENV} to get this as a file",
            ready.app, ready.addr, ready.token
        );
        return Ok(());
    };
    server::write_ready(Path::new(&path), ready).map_err(|e| {
        format!(
            "could not write {READY_ENV}={}: {e}",
            Path::new(&path).display()
        )
    })
}

/// An agent spawns the app with piped stdin; when the agent goes, the pipe closes and the app
/// follows, leaving no stray process. A person who starts it from a shell has a terminal on
/// stdin, and the app keeps running.
fn quit_when_stdin_closes(tx: Sender<Msg>) {
    if !stdin_is_pipe() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("egui-headless-stdin".into())
        .spawn(move || {
            wait_until_stdin_closes();
            eprintln!("egui-headless: stdin closed, so the app quits");
            let _ = tx.send(Msg::Quit);
            std::thread::sleep(QUIT_GRACE);
            std::process::exit(0);
        });
}

#[cfg(unix)]
fn stdin_is_pipe() -> bool {
    use std::os::fd::AsFd as _;
    use std::os::unix::fs::FileTypeExt as _;
    let Ok(fd) = std::io::stdin().as_fd().try_clone_to_owned() else {
        return false;
    };
    std::fs::File::from(fd)
        .metadata()
        .is_ok_and(|m| m.file_type().is_fifo() || m.file_type().is_socket())
}

#[cfg(windows)]
fn stdin_is_pipe() -> bool {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
    // SAFETY: GetFileType takes any handle, a bad one too, and touches no memory of ours.
    unsafe { GetFileType(stdin_handle()) == FILE_TYPE_PIPE }
}

#[cfg(not(any(unix, windows)))]
fn stdin_is_pipe() -> bool {
    false
}

#[cfg(not(windows))]
fn wait_until_stdin_closes() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

/// Asks the pipe now and then rather than waiting in a read: a read left waiting holds up any
/// other call on the pipe, and a graphics library that asks about stdin as it loads would hang
/// the app's start. A pipe that no longer answers is read to its end, at once when it closed.
#[cfg(windows)]
fn wait_until_stdin_closes() {
    use std::io::Read as _;
    while let Some(waiting) = bytes_waiting() {
        if waiting == 0 {
            std::thread::sleep(PIPE_POLL);
            continue;
        }
        let mut stdin = std::io::stdin().take(waiting.into());
        let _ = std::io::copy(&mut stdin, &mut std::io::sink());
    }
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
}

/// The bytes waiting on stdin's pipe; `None` when it does not say, as once it has closed.
#[cfg(windows)]
fn bytes_waiting() -> Option<u32> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut waiting = 0;
    // SAFETY: with no buffer to fill, the call writes one u32, and `waiting` outlives it.
    let open = unsafe {
        PeekNamedPipe(
            stdin_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut waiting,
            null_mut(),
        )
    };
    (open != 0).then_some(waiting)
}

#[cfg(windows)]
fn stdin_handle() -> std::os::windows::io::RawHandle {
    use std::os::windows::io::AsRawHandle as _;
    std::io::stdin().as_raw_handle()
}
