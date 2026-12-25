//! One app process: how it starts, what it logs, and how it ends.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use egui_headless::protocol::{HEADLESS_ENV, READY_ENV, SIZE_ENV, SURFACE_ENV, Surface};

use crate::logs;
use crate::outcome::Fail;
use crate::process::{self, Folder, Tree};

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

pub struct Launch {
    pub spec: Spec,
    pub tree: Tree,
    exit: Mutex<Option<ExitStatus>>,
    /// Set once a stop asks the app to end: what it started then gets its grace even after the
    /// leader exits.
    stopping: AtomicBool,
    /// The app exits when this closes, so a lost server leaves no app behind.
    stdin: Mutex<Option<ChildStdin>>,
    dir: Folder,
    pub started: Instant,
}

impl Launch {
    pub fn start(spec: Spec) -> Result<Self, Fail> {
        let io = |e: std::io::Error| Fail::new("io", e.to_string());
        // The ready file inside holds the app's token, so no other user may read the folder.
        let dir = process::private_folder().map_err(io)?;
        let command = command(&spec, dir.path(), &ready_file(dir.path())).map_err(io)?;
        let (tree, stdin) = Tree::start(command).map_err(|e| {
            let folder = spec.cwd.iter().map(|cwd| format!(" in {cwd}"));
            let folder: String = folder.collect();
            Fail::new(
                "spawn_failed",
                format!("cannot run {:?}{folder}: {e}", spec.command),
            )
        })?;
        Ok(Self {
            stdin: Mutex::new(stdin),
            tree,
            spec,
            exit: Mutex::new(None),
            stopping: AtomicBool::new(false),
            dir,
            started: Instant::now(),
        })
    }

    /// The leader's exit, once seen. Outside a stop, seeing it kills what is left of the
    /// tree before the leader is reaped, while its id cannot yet be reused.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        let mut exit = lock(&self.exit);
        if exit.is_some() || !self.tree.leader_exited() {
            return *exit;
        }
        if !self.stopping.load(Ordering::Relaxed) {
            self.kill();
        }
        *exit = self.tree.exit_status();
        *exit
    }

    pub fn is_running(&self) -> bool {
        self.exit_status().is_none()
    }

    /// The leader has exited and nothing else it started runs.
    pub fn is_done(&self) -> bool {
        self.exit_status().is_some() && !self.tree.is_alive()
    }

    /// A captured stream from `since` on, or its end, capped; empty when there is none.
    pub fn read_log(&self, stream: &str, since: Option<u64>) -> logs::Chunk {
        read_chunk(&log_path(self.dir.path(), stream), since).unwrap_or_default()
    }

    pub fn folder(&self) -> &Path {
        self.dir.path()
    }

    /// Where the app writes its ready record.
    pub fn ready_file(&self) -> PathBuf {
        ready_file(self.folder())
    }

    /// Asks the app and all it started to end.
    pub fn end(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        lock(&self.stdin).take();
        self.tree.ask_to_end(self.ready_file().exists());
    }

    pub fn kill(&self) {
        self.tree.kill();
    }
}

impl Drop for Launch {
    /// A backstop: an app dropped from the list while it runs is killed, not left behind.
    fn drop(&mut self) {
        if self.is_running() {
            self.kill();
            self.tree.wait();
        }
    }
}

/// The app's command: off screen, its output in `dir`.
fn command(spec: &Spec, dir: &Path, ready_file: &Path) -> std::io::Result<Command> {
    let program = process::find_program(&spec.command, &spec.env, spec.cwd.as_deref());
    let mut command = Command::new(program);
    command
        .args(&spec.args)
        .envs(&spec.env)
        .env(HEADLESS_ENV, "1")
        .env(READY_ENV, ready_file)
        .stdin(Stdio::piped())
        .stdout(File::create(log_path(dir, "stdout"))?)
        .stderr(File::create(log_path(dir, "stderr"))?);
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

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log_path(dir: &Path, stream: &str) -> PathBuf {
    dir.join(format!("{stream}.log"))
}

fn ready_file(dir: &Path) -> PathBuf {
    dir.join("ready.json")
}

fn read_chunk(path: &Path, since: Option<u64>) -> std::io::Result<logs::Chunk> {
    let mut file = File::open(path)?;
    let start = logs::read_start(file.metadata()?.len(), since);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(logs::READ_CAP).read_to_end(&mut bytes)?;
    Ok(logs::Chunk::new(&bytes, start, since))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::helper;
    use std::time::Duration;

    #[test]
    fn a_missing_folder_is_named_when_a_start_fails() {
        let spec = Spec {
            cwd: Some("/no/such/folder".into()),
            ..helper::spec("exit 0")
        };
        let fail = Launch::start(spec).err().expect("must fail");
        assert_eq!(fail.kind, "spawn_failed");
        assert!(fail.text.contains("/no/such/folder"), "{}", fail.text);
    }

    #[test]
    fn the_leader_exit_is_seen_before_it_is_reaped() {
        let launch = Launch::start(helper::spec("exit 0")).expect("start");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !launch.tree.leader_exited() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(launch.tree.leader_exited(), "still unseen after its exit");
        assert!(launch.exit_status().is_some(), "left to reap");
        assert!(!process::pid_alive(launch.tree.id()), "reads as alive");
    }

    #[test]
    fn what_the_leader_leaves_running_is_killed() {
        let mut spec = helper::spec("start;exit 3");
        spec.env.insert(helper::CHILD.into(), "sleep 30000".into());
        let launch = Launch::start(spec).expect("start");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !launch.is_done() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(launch.is_done(), "its child outlived it");
        let code = launch.exit_status().and_then(|exit| exit.code());
        assert_eq!(code, Some(3), "the leader's own code");
    }
}
