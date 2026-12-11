//! Each original check owns its actual work independently of the page response.
use crate::Node;
use std::{
    future::Future,
    io::{self, Read},
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, SemaphorePermit, oneshot};

// The extra slot is for private callers of timed() using a diagnostic test key.
static RUNNING: [Semaphore; 15] = [const { Semaphore::const_new(1) }; 15];
static WAITING: [Semaphore; 15] = [const { Semaphore::const_new(8) }; 15];
static FIXES: Semaphore = Semaphore::const_new(1);
static FIX_WAITING: Semaphore = Semaphore::const_new(8);
type Seat = Arc<SemaphorePermit<'static>>;

#[derive(Clone, Default)]
pub(super) struct Work {
    node: Option<Arc<Node>>,
    io: Option<Arc<crate::face_io::Owner>>,
    error: Option<String>,
    direct: bool,
    _seat: Option<Seat>,
}
tokio::task_local! { static WORK: Work; }
fn current() -> Work {
    WORK.try_with(Clone::clone).unwrap_or_default()
}
#[cfg(test)]
pub(super) fn available(key: &str) -> (usize, usize) {
    let index = super::KEYS.iter().position(|v| *v == key).unwrap_or(14);
    (
        RUNNING[index].available_permits(),
        WAITING[index].available_permits(),
    )
}
pub(super) fn owner() -> Option<Arc<Node>> {
    current().node
}
pub(super) fn direct() -> bool {
    current().direct
}
pub(super) fn retain() -> Work {
    current()
}
pub(super) async fn context<T>(
    node: Option<Arc<Node>>,
    direct: bool,
    work: impl Future<Output = T>,
) -> T {
    let (io, error) = match &node {
        Some(node) => match crate::face_io::Owner::node(node.clone()) {
            Ok(owner) => (Some(Arc::new(owner)), None),
            Err(error) => (None, Some(error)),
        },
        None => (None, None),
    };
    WORK.scope(
        Work {
            node,
            io,
            error,
            direct,
            _seat: None,
        },
        work,
    )
    .await
}
pub(super) async fn row<T>(key: &str, work: impl Future<Output = T>) -> Result<T, String> {
    if let Some(error) = current().error {
        return Err(error);
    }
    let index = super::KEYS.iter().position(|v| *v == key).unwrap_or(14);
    let by = crate::deadline::current();
    let waiting = WAITING[index]
        .try_acquire()
        .map_err(|_| khor_catalog::cli::doctor_unmeasured().to_owned())?;
    let permit = crate::deadline::wait(by, RUNNING[index].acquire())
        .await
        .map_err(|_| khor_catalog::cli::doctor_timed_out(super::CHECK_TIMEOUT.as_secs()))?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    let mut retained = current();
    retained._seat = Some(Arc::new(permit));
    Ok(WORK.scope(retained, work).await)
}

/// No borrowed Node crosses into a physical job. Expired queued work never
/// starts; a started job keeps the actual owner and its per-check seat.
pub(super) async fn blocking<T: Send + 'static>(
    run: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    let retained = current();
    if let Some(error) = &retained.error {
        return Err(io::Error::other(error.clone()));
    }
    let runtime = retained
        .io
        .as_ref()
        .map(|owner| owner.runtime())
        .unwrap_or_else(tokio::runtime::Handle::current);
    let by = crate::deadline::current();
    let (send, receive) = oneshot::channel();
    runtime.spawn_blocking(move || {
        if send.is_closed() || crate::deadline::expired(by) {
            return;
        }
        if let Some(owner) = &retained.io {
            if let Err(error) = owner.check() {
                let _ = send.send(Err(error));
                return;
            }
        }
        let value = run();
        drop(retained);
        let _ = send.send(Ok(value));
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "diagnostic deadline elapsed"))?
        .map_err(|_| io::Error::other("diagnostic worker ended without a result"))?
        .map_err(io::Error::other)
}
pub(super) async fn node_read<T: Send + 'static>(
    node: &Node,
    read: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    match owner() {
        Some(node) => blocking(move || read(&node))
            .await
            .map_err(|e| e.to_string())?,
        None => read(node),
    }
}
pub(super) async fn remedy<T: Send + 'static>(
    node: Arc<Node>,
    work: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let owner = Arc::new(crate::face_io::Owner::node(node.clone())?);
    let pending = || khor_catalog::msg::storage_io_write_pending().to_owned();
    let waiting = FIX_WAITING.try_acquire().map_err(|_| pending())?;
    let permit = crate::deadline::wait(crate::deadline::current(), FIXES.acquire())
        .await
        .map_err(|_| pending())?
        .map_err(|_| pending())?;
    drop(waiting);
    WORK.scope(
        Work {
            node: Some(node.clone()),
            io: Some(owner),
            error: None,
            direct: true,
            _seat: Some(Arc::new(permit)),
        },
        blocking(move || work(&node)),
    )
    .await
    .map_err(|_| pending())?
}
pub(super) fn unmeasured(error: io::Error) -> (super::Health, String, Option<String>) {
    (
        super::Health::Unmeasured,
        if error.kind() == io::ErrorKind::TimedOut {
            khor_catalog::cli::doctor_timed_out(super::CHECK_TIMEOUT.as_secs())
        } else {
            error.to_string()
        },
        None,
    )
}
pub(super) fn by() -> Instant {
    crate::deadline::current()
        .map(tokio::time::Instant::into_std)
        .unwrap_or_else(|| Instant::now() + super::CHECK_TIMEOUT)
}

/// Reuse the existing contained child supervisor on Unix and Windows. It owns
/// the process group/job, drains bounded output, kills at the original deadline,
/// and confirms exit and joins both pipe owners before this physical job ends.
pub(super) fn output(mut command: Command, by: Instant) -> io::Result<Output> {
    if Instant::now() >= by {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "diagnostic deadline elapsed",
        ));
    }
    // The supervisor's Windows adapter accepts only an explicit environment.
    // Snapshot the same inherited environment that Command::output used.
    let inherited = std::env::vars_os().collect::<Vec<_>>();
    let overrides = command
        .get_envs()
        .map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned)))
        .collect::<Vec<_>>();
    command.env_clear().envs(inherited);
    for (key, value) in overrides {
        match value {
            Some(value) => {
                command.env(key, value);
            }
            None => {
                command.env_remove(key);
            }
        }
    }
    #[cfg(windows)]
    let command = editor_batch(command)?;
    let control = Arc::new(crate::agent_process::Control::default());
    let (session, pipes) = crate::agent_process::Session::spawn(command, control.clone())?;
    drop(pipes.stdin);
    std::thread::scope(move |scope| {
        // Drop the session before scope joins if spawning a reader panics.
        let mut session = session;
        let done = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
        let stdout_done = done.clone();
        let stderr_done = done.clone();
        let out_control = control.clone();
        let err_control = control.clone();
        let stdout = scope.spawn(move || {
            let result = read_output(pipes.stdout, &out_control);
            stdout_done[0].store(true, Ordering::Release);
            result
        });
        let stderr = scope.spawn(move || {
            let result = read_output(pipes.stderr, &err_control);
            stderr_done[1].store(true, Ordering::Release);
            result
        });
        let mut exit = None;
        let mut expired = false;
        loop {
            if exit.is_none() {
                if let Some(result) = session.poll_exit() {
                    match result {
                        Ok(status) => exit = Some(status),
                        Err(error) => {
                            let _ = session.finish(true);
                            let _ = stdout.join();
                            let _ = stderr.join();
                            return Err(error);
                        }
                    }
                }
            }
            if exit.is_some() && done.iter().all(|v| v.load(Ordering::Acquire)) {
                break;
            }
            if Instant::now() >= by {
                expired = true;
                control.terminate_now();
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let status = session.finish(expired)?;
        let stdout = stdout
            .join()
            .map_err(|_| io::Error::other("diagnostic stdout reader failed"))??;
        let stderr = stderr
            .join()
            .map_err(|_| io::Error::other("diagnostic stderr reader failed"))??;
        if expired {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "diagnostic deadline elapsed",
            ));
        }
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    })
}

/// The editor installer supplies code.cmd on Windows. Preserve that original
/// probe through an explicit interpreter, still inside the same owned Job.
/// Only this fixed --version operation accepts a batch program.
#[cfg(windows)]
fn editor_batch(command: Command) -> io::Result<Command> {
    use std::{
        ffi::OsStr,
        path::{Path, PathBuf},
    };
    if command.get_program() != OsStr::new("code")
        || command.get_args().collect::<Vec<_>>() != [OsStr::new("--version")]
    {
        return Ok(command);
    }
    let paths = command
        .get_envs()
        .find_map(|(key, value)| key.eq_ignore_ascii_case("PATH").then_some(value).flatten())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "editor PATH is missing"))?;
    let executable = std::env::split_paths(paths).find_map(|dir| {
        ["code.exe", "code.cmd", "code.bat"]
            .into_iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
    });
    let Some(executable) = executable else {
        return Ok(command);
    };
    let executable = std::path::absolute(executable)?;
    let is_batch = executable
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
    let mut prepared = if is_batch {
        let root = std::env::var_os("SystemRoot").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Windows system directory is missing",
            )
        })?;
        let mut prepared = crate::console::hidden(PathBuf::from(root).join("System32/cmd.exe"));
        // The path is environment data, not script text. Expansion is quoted
        // once and is not recursively expanded; delayed expansion is disabled.
        prepared.args([
            "/d",
            "/s",
            "/c",
            "setlocal DisableDelayedExpansion & \"%KHOR_DOCTOR_EDITOR_PATH%\" --version",
        ]);
        prepared.env("KHOR_DOCTOR_EDITOR_PATH", &executable);
        prepared
    } else {
        let mut prepared = crate::console::hidden(&executable);
        prepared.arg("--version");
        prepared
    };
    prepared.env_clear();
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            prepared.env(key, value);
        }
    }
    if is_batch {
        prepared.env("KHOR_DOCTOR_EDITOR_PATH", executable);
    }
    if let Some(dir) = command.get_current_dir() {
        prepared.current_dir(Path::new(dir));
    }
    Ok(prepared)
}
fn read_output(
    mut pipe: Box<dyn Read + Send>,
    control: &crate::agent_process::Control,
) -> io::Result<Vec<u8>> {
    const LIMIT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    pipe.by_ref()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        control.terminate_now();
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "diagnostic output exceeds 65536 bytes",
        ));
    }
    Ok(bytes)
}
