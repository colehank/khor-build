use khor_runtime::windows_foreground::{Output, StopRequest};
use std::{
    io,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn interrupt(event: u32) -> i32 {
    if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        INTERRUPTED.store(true, Ordering::SeqCst);
        1
    } else {
        // Closing the client's console (including MSI shutdown) is a detach.
        0
    }
}

struct ConsoleHandler;
impl Drop for ConsoleHandler {
    fn drop(&mut self) {
        unsafe {
            SetConsoleCtrlHandler(Some(interrupt), 0);
        }
    }
}

pub(super) fn is_private_detached() -> Result<bool, String> {
    let Some(image) = khor_runtime::current_image().map_err(|error| error.to_string())? else {
        return Ok(false);
    };
    if image.role() != khor_runtime::Role::Cli {
        return Err("keeper runtime is not a CLI".into());
    }
    // Reuse the entry-held lease while retaining the existing exact contract,
    // executable version and embedded-resource checks.
    let _verified = crate::runtime_image::keeper_host()?;
    khor_runtime::windows_foreground::has_console()
        .map(|present| !present)
        .map_err(|error| error.to_string())
}

/// Keep the ordinary serve command in the foreground while the durable keeper
/// uses its own verified image, console lifetime, working directory and output.
pub(super) fn serve(root: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let image = crate::runtime_image::running_host()?;
    let store = khor_runtime::Store::local().map_err(|error| error.to_string())?;
    let mut stdout = Output::new(store.directory()).map_err(|error| error.to_string())?;
    let mut stderr = Output::new(store.directory()).map_err(|error| error.to_string())?;
    let stop = StopRequest::new().map_err(|error| error.to_string())?;
    let mut command = Command::new(image.path());
    command
        .arg("serve")
        .env("KHOR_HOME", root)
        .env_remove(super::INNER_ENV)
        .current_dir(
            image
                .path()
                .parent()
                .ok_or("keeper runtime has no directory")?,
        )
        .stdout(stdout.stdio().map_err(|error| error.to_string())?)
        .stderr(stderr.stdio().map_err(|error| error.to_string())?)
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    stop.attach(&mut command);
    INTERRUPTED.store(false, Ordering::SeqCst);
    let handler = if unsafe { SetConsoleCtrlHandler(Some(interrupt), 1) } != 0 {
        Some(ConsoleHandler)
    } else {
        None
    };
    // HostImage::spawn retains the original installation source and stdin lease.
    let mut keeper = image
        .spawn(&mut command)
        .map_err(|error| error.to_string())?;
    let mut stopping = false;
    loop {
        if INTERRUPTED.load(Ordering::SeqCst) && !stopping {
            stop.signal().map_err(|error| error.to_string())?;
            stopping = true;
        }
        let status = keeper.try_wait().map_err(|error| error.to_string())?;
        stdout
            .forward(&mut io::stdout(), 65536)
            .map_err(|error| error.to_string())?;
        stderr
            .forward(&mut io::stderr(), 65536)
            .map_err(|error| error.to_string())?;
        if let Some(status) = status {
            // Snapshot each final length once, so a descendant cannot keep the
            // foreground command alive by continuing to append after exit.
            stdout
                .forward(&mut io::stdout(), usize::MAX)
                .map_err(|error| error.to_string())?;
            stderr
                .forward(&mut io::stderr(), usize::MAX)
                .map_err(|error| error.to_string())?;
            drop(handler);
            return if status.success() {
                Ok(())
            } else {
                Err(format!("resident supervisor exited: {status}"))
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
