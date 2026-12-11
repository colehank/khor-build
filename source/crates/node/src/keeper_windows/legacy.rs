//! A pre-split keeper can hand its successful child over to a private owner.
use crate::win_process::ObservedProcess;
use std::{
    fs::OpenOptions,
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_SHARE_READ,
    System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS},
};

pub(super) const SOURCE: &str = "KHOR_LEGACY_RESIDENT_IMAGE";

fn private_ready(
    root: &Path,
    legacy: u32,
    runtime: &tokio::runtime::Runtime,
    budget: Duration,
) -> Result<bool, String> {
    let recorded = std::fs::read_to_string(root.join(".khor/serve.pid"))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok());
    let Some(owner) = recorded.filter(|pid| *pid != legacy && *pid != std::process::id()) else {
        return Ok(false);
    };
    let Ok(owner) = ObservedProcess::open(owner) else {
        return Ok(false);
    };
    let Some(owner_image) = khor_runtime::Store::image_for_program(owner.executable())
        .map_err(|error| error.to_string())?
    else {
        return Ok(false);
    };
    if owner_image.role() != khor_runtime::Role::Cli {
        return Ok(false);
    }
    let Some(pid) = crate::link::resident_pid_at(root) else {
        return Ok(false);
    };
    let Ok(node) = ObservedProcess::open(pid) else {
        return Ok(false);
    };
    if node.born() < owner.born() {
        return Ok(false);
    }
    let processes = crate::adaptor::Procs::snapshot();
    if processes.get(pid).and_then(|node| node.ppid) != Some(owner.pid()) {
        return Ok(false);
    }
    if !runtime.block_on(crate::link::resident_ready_at(
        root,
        pid,
        budget.min(Duration::from_secs(1)),
    )) {
        return Ok(false);
    }
    // IPC can appear before the supervisor durably confirms it. Both the
    // exact process objects and the committed image must still match.
    Ok(owner.alive()?
        && node.alive()?
        && std::fs::read_to_string(root.join(".khor/serve.pid"))
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            == Some(owner.pid())
        && super::selection::Selection::confirmed_program(root, node.executable())?)
}

/// A legacy keeper waits for this process. Returning success only after a
/// private, durably ready replacement lets that parent leave naturally.
pub fn handover(root: &Path) -> Result<(), String> {
    crate::claim_store_stamp(root)?;
    let expected = std::env::var(super::PARENT)
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .ok_or("legacy resident has no supervisor identity")?;
    if crate::win_process::parent_id() != Some(expected) {
        return Err("legacy supervisor is not this process's parent".into());
    }
    let parent = ObservedProcess::open(expected)?;
    let me = ObservedProcess::open(std::process::id())?;
    if parent.born() > me.born() || crate::win_process::parent_id() != Some(expected) {
        return Err("legacy supervisor identity changed".into());
    }
    let runtime = super::startup_runtime()?;
    let began = Instant::now();
    if private_ready(root, expected, &runtime, super::STARTUP_LIMIT)?
        && began.elapsed() < super::STARTUP_LIMIT
    {
        runtime.shutdown_background();
        return Ok(());
    }

    // MSI retains the mapped old executable under a different name before
    // replacing khor.exe. Never guess an older image from a cache directory.
    let _source = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(parent.executable())
        .map_err(|error| error.to_string())?;
    let before = super::fingerprint(parent.executable()).ok_or("legacy image is unavailable")?;
    let original = crate::runtime_image::host_at(parent.executable())?;
    let watched = crate::installed_exe()?;
    let fallback = crate::runtime_image::legacy_resident(original.path(), &watched)?;
    if super::fingerprint(parent.executable()).as_ref() != Some(&before) || !parent.alive()? {
        return Err("legacy image changed during handover".into());
    }
    let current = crate::runtime_image::keeper_host()?;
    let dot = root.join(".khor");
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dot.join("serve.log"))
        .map_err(|error| error.to_string())?;
    let mut command = Command::new(current.path());
    command
        .arg("serve")
        .env("KHOR_HOME", root)
        .env_remove(super::INNER_ENV)
        .env_remove(super::PARENT)
        .env_remove(khor_runtime::windows_foreground::STOP_ENV)
        .env(SOURCE, fallback.path())
        .current_dir(
            current
                .path()
                .parent()
                .ok_or("keeper image has no directory")?,
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    let mut keeper = current
        .spawn(&mut command)
        .map_err(|error| error.to_string())?;
    loop {
        let budget = super::STARTUP_LIMIT.saturating_sub(began.elapsed());
        if budget.is_zero() {
            break;
        }
        if private_ready(root, expected, &runtime, budget)?
            && began.elapsed() < super::STARTUP_LIMIT
        {
            runtime.shutdown_background();
            return Ok(());
        }
        if let Some(status) = keeper.try_wait().map_err(|error| error.to_string())? {
            runtime.shutdown_background();
            return Err(format!(
                "private supervisor exited before confirmed readiness: {status}"
            ));
        }
        if !parent.alive()? {
            runtime.shutdown_background();
            return Err("legacy supervisor exited during handover".into());
        }
        std::thread::sleep(
            Duration::from_millis(150).min(super::STARTUP_LIMIT.saturating_sub(began.elapsed())),
        );
    }
    runtime.shutdown_background();
    // This observer does not cancel or restart a private supervisor. It owns
    // the normal startup budget and rollback; a legacy retry can join it.
    Err("private supervisor did not confirm readiness within 30 seconds".into())
}
