//! One app process: how it starts, what it logs, and how it ends.

use std::collections::BTreeMap;
use std::fs::{File, Permissions};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use egui_headless::protocol::{HEADLESS_ENV, READY_ENV, SIZE_ENV, SURFACE_ENV, Surface};
use tempfile::TempDir;

use crate::logs;
use crate::outcome::Fail;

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
    child: Mutex<Child>,
    pub pgid: i32,
    exit: Mutex<Option<ExitStatus>>,
    /// Set once a stop sends TERM: the group then gets its grace even after the leader exits.
    stopping: AtomicBool,
    /// The app exits when this closes, so a lost server leaves no app behind.
    stdin: Mutex<Option<ChildStdin>>,
    dir: TempDir,
    pub started: Instant,
}

impl Launch {
    pub fn start(spec: Spec) -> Result<Self, Fail> {
        let io = |e: std::io::Error| Fail::new("io", e.to_string());
        // The ready file inside holds the app's token, so no other user may read the folder.
        let dir = tempfile::Builder::new()
            .prefix("egui-headless-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir()
            .map_err(io)?;
        let mut child = command(&spec, dir.path(), &ready_file(dir.path()))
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
        Ok(Self {
            stdin: Mutex::new(child.stdin.take()),
            pgid: child.id() as i32,
            child: Mutex::new(child),
            spec,
            exit: Mutex::new(None),
            stopping: AtomicBool::new(false),
            dir,
            started: Instant::now(),
        })
    }

    /// The leader's exit, once seen. Outside a stop, seeing it kills what is left of the
    /// group before the leader is reaped, while the group id cannot yet be reused.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        let mut exit = lock(&self.exit);
        if exit.is_some() || !leader_exited(self.pgid) {
            return *exit;
        }
        if !self.stopping.load(Ordering::Relaxed) {
            self.kill();
        }
        *exit = lock(&self.child).try_wait().ok().flatten();
        *exit
    }

    pub fn is_running(&self) -> bool {
        self.exit_status().is_none()
    }

    /// The leader has exited and nothing else in its group runs.
    pub fn is_done(&self) -> bool {
        self.exit_status().is_some() && !group_alive(self.pgid)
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

    /// Asks the whole group to end.
    pub fn end(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        lock(&self.stdin).take();
        signal_group(self.pgid, libc::SIGTERM);
    }

    pub fn kill(&self) {
        signal_group(self.pgid, libc::SIGKILL);
    }
}

impl Drop for Launch {
    /// A backstop: an app dropped from the list while it runs is killed, not left behind.
    fn drop(&mut self) {
        if self.is_running() {
            self.kill();
            let _ = lock(&self.child).wait();
        }
    }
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

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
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

pub fn pid_alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only checks that the process exists.
    let rc = unsafe { libc::kill(pid as i32, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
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
    use std::time::Duration;

    /// A shell that exits at once.
    fn quick() -> Launch {
        let spec = Spec {
            command: "sh".into(),
            args: vec!["-c".into(), "exit 0".into()],
            ..Default::default()
        };
        Launch::start(spec).expect("start")
    }

    #[test]
    fn a_missing_folder_is_named_when_a_start_fails() {
        let spec = Spec {
            command: "true".into(),
            cwd: Some("/no/such/folder".into()),
            ..Default::default()
        };
        let fail = Launch::start(spec).err().expect("must fail");
        assert_eq!(fail.kind, "spawn_failed");
        assert!(fail.text.contains("/no/such/folder"), "{}", fail.text);
    }

    #[test]
    fn the_log_folder_is_the_owners_alone() {
        let launch = quick();
        let mode = std::fs::metadata(launch.folder())
            .expect("dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }

    #[test]
    fn the_leader_exit_is_seen_before_it_is_reaped() {
        let launch = quick();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !leader_exited(launch.pgid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(leader_exited(launch.pgid), "still unseen after its exit");
        assert!(launch.exit_status().is_some(), "left to reap");
    }
}
