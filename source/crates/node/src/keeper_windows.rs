//! Windows supervises the resident with owned runtime-image leases. MSI owns
//! installation replacement; there is no POSIX exec or CLI activation pointer.
use khor_catalog::msg;
#[path = "keeper_windows/foreground.rs"]
mod foreground;
#[path = "keeper_windows/legacy.rs"]
mod legacy;
pub use legacy::handover as handover_legacy;
#[path = "keeper_windows/selection.rs"]
mod selection;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime},
};

pub const INNER_ENV: &str = "KHOR_SERVE_KEPT";
const PARENT: &str = "KHOR_SERVE_KEEPER_PID";
static STOP: AtomicBool = AtomicBool::new(false);

pub fn is_inner() -> bool {
    std::env::var_os(INNER_ENV).is_some()
}
pub(crate) fn parent_gone() -> bool {
    is_inner()
        && std::env::var(PARENT)
            .ok()
            .and_then(|s| s.parse().ok())
            .is_some_and(|pid| !crate::win_process::alive(pid))
}
pub(crate) fn on_network_fs(_path: &Path) -> bool {
    false
}
// The supervisor verifies the authenticated request loop after initialization.
// This callback keeps the common resident startup path unchanged.
pub(crate) fn ready() -> Result<(), String> {
    Ok(())
}

unsafe extern "system" fn stop(event: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT};
    if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT) {
        STOP.store(true, Ordering::SeqCst);
        1
    } else {
        0
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fingerprint {
    selected: PathBuf,
    volume: u32,
    file: u64,
    modified: SystemTime,
    bytes: u64,
}

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let selected = crate::updates::selected_cli_source(path).ok()?;
    let file = std::fs::File::open(&selected).ok()?;
    let metadata = file.metadata().ok()?;
    let mut identity: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut identity) } == 0 {
        return None;
    }
    Some(Fingerprint {
        selected,
        volume: identity.dwVolumeSerialNumber,
        file: (u64::from(identity.nFileIndexHigh) << 32) | u64::from(identity.nFileIndexLow),
        modified: metadata.modified().ok()?,
        bytes: metadata.len(),
    })
}

struct Prepared {
    cli: crate::runtime_image::HostImage,
    server: Option<crate::runtime_image::ServerImage>,
    installation: Fingerprint,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn readiness_fingerprint_sees_a_replacement_with_identical_size_and_time() {
        let root = tempfile::tempdir().unwrap();
        let selected = root.path().join("khor.exe");
        std::fs::write(&selected, b"old-cli").unwrap();
        let before = fingerprint(&selected).unwrap();
        let replacement = root.path().join("next.exe");
        let mut file = std::fs::File::create(&replacement).unwrap();
        file.write_all(b"new-cli").unwrap();
        file.set_times(std::fs::FileTimes::new().set_modified(before.modified))
            .unwrap();
        drop(file);
        std::fs::rename(replacement, &selected).unwrap();
        let after = fingerprint(&selected).unwrap();
        assert_eq!(before.bytes, after.bytes);
        assert_eq!(before.modified, after.modified);
        assert!(
            before != after,
            "A new file object must not reuse the rejected generation stamp"
        );
    }

    #[test]
    fn readiness_fingerprint_does_not_select_an_absent_installation() {
        let root = tempfile::tempdir().unwrap();
        assert!(fingerprint(&root.path().join("missing.exe")).is_none());
    }

    #[test]
    fn cancelled_contender_does_not_replace_the_owner_receipt() {
        let root = tempfile::tempdir().unwrap();
        let _owner = selection::Selection::open(root.path()).unwrap().unwrap();
        let dot = root.path().join(".khor");
        std::fs::create_dir_all(&dot).unwrap();
        std::fs::write(dot.join("serve.pid"), b"owner receipt").unwrap();
        let stop = khor_runtime::windows_foreground::StopRequest::new().unwrap();
        stop.signal().unwrap();
        let runtime = startup_runtime().unwrap();
        assert!(admit(root.path(), &runtime, Some(&stop)).unwrap().is_none());
        assert_eq!(
            std::fs::read(dot.join("serve.pid")).unwrap(),
            b"owner receipt"
        );
        assert!(selection::Selection::open(root.path()).unwrap().is_none());
        runtime.shutdown_background();
    }

    #[test]
    fn unready_owner_times_out_without_replacing_its_receipt() {
        let root = tempfile::tempdir().unwrap();
        let _owner = selection::Selection::open(root.path()).unwrap().unwrap();
        let dot = root.path().join(".khor");
        std::fs::create_dir_all(&dot).unwrap();
        std::fs::write(dot.join("serve.pid"), b"owner receipt").unwrap();
        let runtime = startup_runtime().unwrap();
        let began = Instant::now();
        let error = match admit(root.path(), &runtime, None) {
            Err(error) => error,
            Ok(_) => panic!("an unready owner must not admit its contender"),
        };
        assert!(error.contains("within 30 seconds"), "{error}");
        assert!(began.elapsed() >= STARTUP_LIMIT);
        assert_eq!(
            std::fs::read(dot.join("serve.pid")).unwrap(),
            b"owner receipt"
        );
        assert!(selection::Selection::open(root.path()).unwrap().is_none());
        runtime.shutdown_background();
    }
}

impl Prepared {
    fn at(watched: &Path) -> Result<Self, String> {
        let installation =
            fingerprint(watched).ok_or("cannot inspect the selected installation")?;
        let cli = crate::runtime_image::host_at(&crate::updates::selected_cli_source(watched)?)?;
        let server = crate::runtime_image::server_for_cli(&cli)?;
        if fingerprint(watched).as_ref() != Some(&installation) {
            return Err("the selected installation changed while preparing its runtime".into());
        }
        Ok(Self {
            cli,
            server,
            installation,
        })
    }

    fn spawn(&self, root: &Path) -> Result<std::process::Child, String> {
        let mut command =
            crate::runtime_image::resident_command(&self.cli, self.server.as_ref(), root);
        command
            .env(INNER_ENV, "1")
            .env_remove(legacy::SOURCE)
            .env_remove(khor_runtime::windows_foreground::STOP_ENV)
            .env(PARENT, std::process::id().to_string());
        match &self.server {
            Some(server) => server.spawn(&mut command),
            None => self.cli.spawn(&mut command),
        }
        .map_err(msg::host_wont_start)
    }
}

const STARTUP_LIMIT: Duration = Duration::from_secs(30);

fn startup_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())
}

fn retire(child: &mut std::process::Child) -> Result<std::process::ExitStatus, String> {
    if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
        return Ok(status);
    }
    if let Err(error) = child.kill()
        && child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_none()
    {
        return Err(error.to_string());
    }
    child.wait().map_err(|error| error.to_string())
}

fn stop_requested(
    request: Option<&khor_runtime::windows_foreground::StopRequest>,
) -> Result<bool, String> {
    Ok(STOP.load(Ordering::SeqCst)
        || request
            .map(|request| request.signalled())
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or(false))
}

fn admit(
    root: &Path,
    runtime: &tokio::runtime::Runtime,
    stop_request: Option<&khor_runtime::windows_foreground::StopRequest>,
) -> Result<Option<selection::Selection>, String> {
    let began = Instant::now();
    loop {
        if stop_requested(stop_request)? {
            return Ok(None);
        }
        let budget = STARTUP_LIMIT.saturating_sub(began.elapsed());
        if budget.is_zero() {
            return Err("resident supervisor did not become ready within 30 seconds".into());
        }
        if let Some(selection) = selection::Selection::open(root)? {
            return Ok(Some(selection));
        }
        // Only lock contention reaches this path. The loser never reads or
        // changes selection state or publishes a keeper receipt. Join only
        // the exact authenticated publication, within one unchanged budget.
        let budget = STARTUP_LIMIT.saturating_sub(began.elapsed());
        if let Some(pid) = crate::link::resident_pid_at(root)
            && !budget.is_zero()
            && runtime.block_on(crate::link::resident_ready_at(
                root,
                pid,
                budget.min(Duration::from_secs(1)),
            ))
            && began.elapsed() < STARTUP_LIMIT
        {
            if !stop_requested(stop_request)? {
                eprintln!("{}", khor_catalog::cli::serve_already_here(pid));
            }
            return Ok(None);
        }
        std::thread::sleep(
            Duration::from_millis(200).min(STARTUP_LIMIT.saturating_sub(began.elapsed())),
        );
    }
}

pub fn keep(root: &Path) -> Result<(), String> {
    crate::claim_store_stamp(root)?;
    let initial_runtime = startup_runtime()?;
    if let Some(pid) = crate::link::resident_pid_at(root)
        && initial_runtime.block_on(crate::link::resident_ready_at(
            root,
            pid,
            Duration::from_secs(1),
        ))
    {
        eprintln!("{}", khor_catalog::cli::serve_already_here(pid));
        initial_runtime.shutdown_background();
        return Ok(());
    }
    if !foreground::is_private_detached()? {
        initial_runtime.shutdown_background();
        return foreground::serve(root);
    }
    let stop_request = khor_runtime::windows_foreground::StopRequest::from_environment()
        .map_err(|error| error.to_string())?;
    let watched = crate::installed_exe()?;
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(stop), 1);
    }
    let Some(mut selection) = admit(root, &initial_runtime, stop_request.as_ref())? else {
        initial_runtime.shutdown_background();
        return Ok(());
    };
    // Publish only while holding this store's lifetime supervisor lock. A
    // losing concurrent entry must leave the active keeper's receipt intact.
    if let Some(pid) = crate::serves::register_keeper(root)? {
        eprintln!("{}", khor_catalog::cli::serve_already_here(pid));
        initial_runtime.shutdown_background();
        return Ok(());
    }
    let bootstrap = std::env::var_os(legacy::SOURCE).map(PathBuf::from);
    let (mut active, mut previous) =
        selection.initial_with_legacy(&watched, bootstrap.as_deref())?;
    // MSI owns replacement of the installed files. Keep immutable fallback
    // images leased until the replacement node has actually answered.
    let mut rejected = selection.rejected();
    let mut backoff = 1;
    let mut pending_startup = Some(initial_runtime);
    loop {
        let runtime = match pending_startup.take() {
            Some(runtime) => runtime,
            None => startup_runtime()?,
        };
        let mut child = match active.spawn(root) {
            Ok(child) => child,
            Err(error) => {
                if let Some(fallback) = previous.take() {
                    if let Err(error) = selection.failed(&active.installation) {
                        eprintln!("resident fallback selection could not be recorded: {error}");
                    }
                    rejected = Some(active.installation.clone());
                    active = fallback;
                    pending_startup = Some(runtime);
                    eprintln!("resident start failed; restoring previous runtime: {error}");
                    continue;
                }
                return Err(error);
            }
        };
        let born = Instant::now();
        let mut readiness = Some(runtime);
        let mut ready = false;
        let mut startup_timed_out = false;
        let mut seen = None;
        let mut looked = Instant::now();
        let mut next = None;
        let status = loop {
            if stop_requested(stop_request.as_ref())? {
                retire(&mut child)?;
                if let Err(error) = selection.cancel() {
                    eprintln!("resident stop selection could not be recorded: {error}");
                }
                if let Some(runtime) = readiness.take() {
                    runtime.shutdown_background();
                }
                return Ok(());
            }
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                break status;
            }
            if !ready {
                let budget = STARTUP_LIMIT.saturating_sub(born.elapsed());
                if budget.is_zero() {
                    startup_timed_out = true;
                    break retire(&mut child)?;
                }
                let answered = readiness.as_ref().expect("startup runtime").block_on(
                    crate::link::resident_ready_at(
                        root,
                        child.id(),
                        budget.min(Duration::from_secs(1)),
                    ),
                );
                if answered {
                    if let Err(error) = selection.confirm() {
                        eprintln!("resident readiness selection could not be recorded: {error}");
                        break retire(&mut child)?;
                    }
                    ready = true;
                    drop(previous.take());
                    readiness
                        .take()
                        .expect("startup runtime")
                        .shutdown_background();
                    if let Err(error) = selection.collect() {
                        eprintln!("resident image collection deferred: {error}");
                    }
                } else if born.elapsed() >= STARTUP_LIMIT {
                    startup_timed_out = true;
                    break retire(&mut child)?;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
            if !ready || looked.elapsed() < Duration::from_secs(2) {
                continue;
            }
            looked = Instant::now();
            let current = fingerprint(&watched);
            if current.is_none()
                || current.as_ref() == Some(&active.installation)
                || current.as_ref() == rejected.as_ref()
            {
                seen = None;
                continue;
            }
            if current != seen {
                seen = current;
                continue;
            }
            match Prepared::at(&watched) {
                Ok(candidate) if candidate.cli.generation() != active.cli.generation() => {
                    // Prepare readiness supervision while the old node still
                    // serves. An OS resource failure must not retire it first.
                    let runtime = match startup_runtime() {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            eprintln!("resident update deferred: {error}");
                            continue;
                        }
                    };
                    let candidate = match selection.stage(candidate) {
                        Ok(candidate) => candidate,
                        Err(error) => {
                            eprintln!("resident update deferred: {error}");
                            continue;
                        }
                    };
                    // Only this owned node is retired; durable hosts and the
                    // previous immutable runtime leases remain independent.
                    let stopped = retire(&mut child)?;
                    if stopped.success() {
                        if let Err(error) = selection.cancel() {
                            eprintln!("resident clean stop could not be recorded: {error}");
                        }
                        // A clean quit that won the race with preparation
                        // must stay stopped instead of activating a new node.
                        break stopped;
                    }
                    next = Some((candidate, runtime));
                    break stopped;
                }
                Ok(candidate) => {
                    if let Err(error) = selection.refresh(&candidate.installation) {
                        eprintln!("resident installation identity update deferred: {error}");
                        continue;
                    }
                    active.installation = candidate.installation;
                    seen = None;
                }
                Err(error) => eprintln!("resident update deferred: {error}"),
            }
        };
        if let Some((candidate, runtime)) = next {
            previous = Some(std::mem::replace(&mut active, candidate));
            pending_startup = Some(runtime);
            backoff = 1;
            continue;
        }
        if !ready {
            let reason = if startup_timed_out {
                "resident did not become ready within 30 seconds".to_owned()
            } else {
                format!("resident exited before readiness: {status}")
            };
            if let Some(fallback) = previous.take() {
                if let Err(error) = selection.failed(&active.installation) {
                    eprintln!("resident fallback selection could not be recorded: {error}");
                }
                rejected = Some(active.installation.clone());
                active = fallback;
                // Reuse the already-created readiness runtime for recovery;
                // no second OS allocation is required after stopping the node.
                pending_startup = readiness.take();
                backoff = 1;
                eprintln!("{reason}; restoring previous runtime");
                continue;
            }
            if let Some(runtime) = readiness.take() {
                runtime.shutdown_background();
            }
            return Err(reason);
        }
        if status.success() {
            return Ok(());
        }
        if born.elapsed() >= Duration::from_secs(60) {
            backoff = 1;
        }
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
        let how = msg::died_with_code(status.code().unwrap_or(1));
        eprintln!("{}", msg::serve_died_restarting(&stamp, &how, backoff));
        std::thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(60);
    }
}
