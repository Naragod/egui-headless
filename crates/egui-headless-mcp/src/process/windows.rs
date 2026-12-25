//! Windows: a job object for each app, and stdin closing in place of a signal.

use std::any::Any;
use std::collections::BTreeMap;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitStatus};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::Duration;

use process_wrap::std::{
    ChildWrapper, CommandWrap, CreationFlags, JobObject, JobObjectChild, JobObjectHandle,
    resume_process,
};
use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::core::{PCWSTR, w};

use crate::launch::lock;

/// How long an app asked to end has before it is killed: past the two seconds it gives itself
/// once its stdin closes.
pub const STOP_GRACE: Duration = Duration::from_secs(3);
/// What a [`Tree`] is called here.
pub const TREE: &str = "process tree";

/// Full access for the system, administrators, and the owner, for the folder and all put in
/// it, and none for anyone else.
const OWNER_ONLY: PCWSTR = w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)");

/// An app's process, the leader, and all it started: one job, which Windows ends when this
/// server goes, however it goes.
pub struct Tree {
    leader: Mutex<Box<dyn ChildWrapper>>,
    job: JobObjectHandle,
    id: u32,
}

impl Tree {
    /// Starts `command`, and hands back its stdin when that is a pipe. It runs nothing until
    /// the job has its limits.
    pub fn start(command: Command) -> io::Result<(Self, Option<ChildStdin>)> {
        let mut leader = CommandWrap::from(command)
            .wrap(CreationFlags(CREATE_NO_WINDOW | CREATE_SUSPENDED))
            .wrap(JobObject)
            .spawn()?;
        let job = release(leader.as_ref()).inspect_err(|_| {
            let _ = leader.start_kill();
        })?;
        let stdin = leader.stdin().take();
        let tree = Self {
            id: leader.id(),
            leader: Mutex::new(leader),
            job,
        };
        Ok((tree, stdin))
    }

    /// The leader's pid.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// A running app takes its stdin closing, which its owner has done, as the word to end.
    /// A build takes no notice, so it is killed.
    pub fn ask_to_end(&self, running: bool) {
        if !running {
            self.kill();
        }
    }

    pub fn kill(&self) {
        let _ = self.job.terminate(1);
    }

    pub fn leader_exited(&self) -> bool {
        self.exit_status().is_some()
    }

    /// How the leader exited, once it has. The wrapper's own `try_wait` says nothing until the
    /// whole job has ended, so this asks the process inside.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        let mut leader = lock(&self.leader);
        // SAFETY: a look at the exit changes nothing the wrapper keeps.
        let process = unsafe { leader.try_inner_child_mut() }?;
        process.try_wait().ok().flatten()
    }

    /// Whether any process of the job still runs.
    pub fn is_alive(&self) -> bool {
        let mut counts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the call writes one record of the size given, and `counts` outlives it.
        let read = unsafe {
            QueryInformationJobObject(
                self.job.as_handle().as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut counts).cast(),
                size_of_val(&counts) as u32,
                null_mut(),
            )
        };
        read != 0 && counts.ActiveProcesses > 0
    }

    /// Waits for the leader to exit. The wrapper's own `wait` would wait for the whole job.
    pub fn wait(&self) {
        let mut leader = lock(&self.leader);
        // SAFETY: a wait for the exit changes nothing the wrapper keeps.
        if let Some(process) = unsafe { leader.try_inner_child_mut() } {
            let _ = process.wait();
        }
    }
}

/// Sets the limits of the job a suspended `leader` is in, then lets it run.
fn release(leader: &dyn ChildWrapper) -> io::Result<JobObjectHandle> {
    let leader = (leader as &dyn Any)
        .downcast_ref::<JobObjectChild>()
        .ok_or_else(|| io::Error::other("the app has no job"))?;
    let process = leader
        .process_handle()
        .ok_or_else(|| io::Error::other("the app has no process"))?;
    set_limits(leader.job_handle())?;
    resume_process(process)?;
    Ok(leader.job_handle().clone())
}

/// Ends the job's processes when its last handle closes, as when this server is killed. One
/// that asks to leave the job may, as from cargo's own: a build's shared compiler cache
/// outlives the build.
fn set_limits(job: &JobObjectHandle) -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: the call reads one record of the size given, and `limits` outlives it.
    let set = unsafe {
        SetInformationJobObject(
            job.as_handle().as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    match set {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

pub fn pid_alive(pid: u32) -> bool {
    // SAFETY: OpenProcess takes plain integers.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        // One we may not open is there all the same.
        let denied = Some(ERROR_ACCESS_DENIED as i32);
        return io::Error::last_os_error().raw_os_error() == denied;
    }
    // SAFETY: the handle is open, and nothing else owns it.
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    // SAFETY: `process` keeps the handle open across the call. The handle of a process that
    // has ended still opens while another holds one, so its end is what counts.
    unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT }
}

/// A crash ends a process with a code past 0x80000000, known by its hex form.
pub fn exit_note(exit: ExitStatus) -> String {
    match exit.code() {
        Some(code) if code < 0 => format!("exit code {code:#X}"),
        Some(code) => format!("exit code {code}"),
        None => "gone".into(),
    }
}

/// A temporary folder, removed with all it holds when dropped.
pub struct Folder(PathBuf);

impl Folder {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A new temporary folder that no other user may read.
pub fn private_folder() -> io::Result<Folder> {
    // `make` finds a free name. It would clean up a file, not a folder, so that is off.
    let made = tempfile::Builder::new()
        .prefix("egui-headless-")
        .disable_cleanup(true)
        .make(create_private)?;
    Ok(Folder(made.path().to_owned()))
}

/// Makes the folder with its access list in one call, so it is never open to others.
fn create_private(path: &Path) -> io::Result<()> {
    let mut access = null_mut();
    // SAFETY: the text ends in a zero, and the call writes one pointer into `access`.
    let read = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            OWNER_ONLY,
            SDDL_REVISION_1,
            &mut access,
            null_mut(),
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: access,
        bInheritHandle: 0,
    };
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `name` ends in a zero, and it and `security` outlive the call.
    let made = match unsafe { CreateDirectoryW(name.as_ptr(), &security) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    };
    // SAFETY: the convert call gave this memory to us to free, and nothing reads it again.
    unsafe { LocalFree(access) };
    made
}

/// The program `name` runs, found as a shell finds it: `npm` is `npm.cmd`, and the system by
/// itself looks for `.exe` alone. One found nowhere stays as given, for the start to refuse.
pub fn find_program(name: &str, env: &BTreeMap<String, String>, cwd: Option<&str>) -> PathBuf {
    let path = env
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
        .map(|(_, path)| path.into())
        .or_else(|| std::env::var_os("PATH"));
    let cwd = std::path::absolute(cwd.unwrap_or(".")).unwrap_or_default();
    which::which_in(name, path, cwd).unwrap_or_else(|_| name.into())
}

/// Keeps this server's own streams out of the apps it starts. A child here gets every handle
/// marked to be passed on, and an app holding the server's stdout would keep an agent waiting
/// for its end.
pub fn keep_stdio_private() {
    for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: both calls take plain values, and a missing stream makes the second one fail.
        unsafe { SetHandleInformation(GetStdHandle(stream), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Ends when Ctrl-C, Ctrl-Break, or its console closing asks this server to end.
pub async fn shutdown_signal() {
    let (Ok(mut c), Ok(mut pause), Ok(mut close)) = (ctrl_c(), ctrl_break(), ctrl_close()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = c.recv() => {}
        _ = pause.recv() => {}
        _ = close.recv() => {}
    }
}
