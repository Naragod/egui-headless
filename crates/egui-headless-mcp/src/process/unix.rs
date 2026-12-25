//! macOS and Linux: a process group for each app, and signals.

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitStatus};
use std::sync::Mutex;
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};

use crate::launch::lock;

/// How long an app asked to end has before it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(1);
/// What a [`Tree`] is called here.
pub const TREE: &str = "process group";

pub type Folder = tempfile::TempDir;

/// An app's process, the leader, and all it started: one process group.
pub struct Tree {
    leader: Mutex<Child>,
    pgid: i32,
}

impl Tree {
    /// Starts `command`, and hands back its stdin when that is a pipe.
    pub fn start(mut command: Command) -> io::Result<(Self, Option<ChildStdin>)> {
        let mut leader = command.process_group(0).spawn()?;
        let stdin = leader.stdin.take();
        let tree = Self {
            pgid: leader.id() as i32,
            leader: Mutex::new(leader),
        };
        Ok((tree, stdin))
    }

    /// The leader's pid.
    pub fn id(&self) -> u32 {
        self.pgid as u32
    }

    /// Asks every process to end. A signal reaches a build as well as a running app.
    pub fn ask_to_end(&self, _running: bool) {
        self.signal(libc::SIGTERM);
    }

    pub fn kill(&self) {
        self.signal(libc::SIGKILL);
    }

    fn signal(&self, signal: i32) {
        // SAFETY: killpg takes plain integers and touches no memory.
        unsafe { libc::killpg(self.pgid, signal) };
    }

    /// Whether the leader has exited, seen without reaping it.
    pub fn leader_exited(&self) -> bool {
        // SAFETY: an all-zero siginfo_t is valid; waitid writes into it and nothing else.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: `info` lives across the call; WNOWAIT leaves the child to be reaped later.
        let rc = unsafe { libc::waitid(libc::P_PID, self.id(), &mut info, flags) };
        // With WNOHANG and no exit to report, the zeroed record stays zero.
        rc == 0 && info.si_signo == libc::SIGCHLD
    }

    /// How the leader exited, once it has. This reaps it, and its group id may then be reused.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        lock(&self.leader).try_wait().ok().flatten()
    }

    /// Whether any process of the group still runs.
    pub fn is_alive(&self) -> bool {
        // SAFETY: killpg with signal 0 only checks that the group exists.
        exists(unsafe { libc::killpg(self.pgid, 0) })
    }

    /// Waits for the leader to exit.
    pub fn wait(&self) {
        let _ = lock(&self.leader).wait();
    }
}

pub fn pid_alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only checks that the process exists.
    exists(unsafe { libc::kill(pid as i32, 0) })
}

/// Reads the result of a signal 0: one we may not signal is there all the same.
fn exists(rc: i32) -> bool {
    rc == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

pub fn exit_note(exit: ExitStatus) -> String {
    match (exit.code(), exit.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        (None, None) => "gone".into(),
    }
}

/// A new temporary folder that no other user may read.
pub fn private_folder() -> io::Result<Folder> {
    tempfile::Builder::new()
        .prefix("egui-headless-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()
}

/// The program `name` runs. The system searches for it by itself here.
pub fn find_program(name: &str, _env: &BTreeMap<String, String>, _cwd: Option<&str>) -> PathBuf {
    name.into()
}

/// A child gets its own three streams and no more here, so there is nothing to do.
pub fn keep_stdio_private() {}

/// Ends when a signal asks this server to end.
pub async fn shutdown_signal() {
    let streams = [
        SignalKind::terminate(),
        SignalKind::interrupt(),
        SignalKind::hangup(),
    ]
    .map(signal);
    let [Ok(mut term), Ok(mut int), Ok(mut hup)] = streams else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
        _ = hup.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::{Launch, Spec};

    #[test]
    fn the_log_folder_is_the_owners_alone() {
        let spec = Spec {
            command: "true".into(),
            ..Default::default()
        };
        let launch = Launch::start(spec).expect("start");
        let mode = std::fs::metadata(launch.folder())
            .expect("dir")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "mode {mode:o}");
    }
}
