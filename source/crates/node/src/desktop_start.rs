//! Native desktop startup using the same keeper entry point as the CLI.

use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use khor_catalog::msg;
use khor_runtime::Role;

use crate::{ipc, updates};

/// Development windows without packaged helpers can name their matching CLI.
/// Released apps always use their packaged assets.
pub fn bundled_launcher() -> Result<Option<PathBuf>, String> {
    let program = crate::self_exe()?;
    let node = program.with_file_name(Role::NodeServer.executable());
    if !node.try_exists().map_err(|error| error.to_string())?
        && updates::program_info()?.build.release.is_none()
    {
        return match std::env::var_os("KHOR_DESKTOP_CLI") {
            Some(cli) => {
                let cli = PathBuf::from(cli);
                if !cli.is_absolute() || !cli.is_file() {
                    return Err(msg::desktop_node_assets_missing().into());
                }
                Ok(Some(cli))
            }
            None => Ok(None),
        };
    }
    let cli = program.with_file_name(Role::Cli.executable());
    let host = program.with_file_name(Role::SessionHost.executable());
    if !cli.is_file() || !node.is_file() || !host.is_file() {
        return Err(msg::desktop_node_assets_missing().into());
    }
    Ok(Some(cli))
}

/// Every desktop window is a client, including a development window. A
/// selected launcher uses the original detached keeper and image checks;
/// without one, only an already published or registered resident can serve.
pub async fn connect_desktop(root: &Path, launcher: Option<&Path>) -> Result<(), String> {
    match launcher {
        Some(launcher) => connect_or_launch(root, launcher).await,
        None if connect_development_resident(root).await? => Ok(()),
        None => Err(msg::desktop_node_assets_missing().into()),
    }
}

async fn ready(root: &Path) -> bool {
    matches!(
        tokio::time::timeout(
            Duration::from_secs(1),
            crate::link::via_serve_at(root, ipc::Op::Hops),
        )
        .await,
        Ok(Some(Ok(ipc::Reply::Hops { .. })))
    )
}

/// A development window without packaged helpers can share an existing
/// resident. A keeper may have registered before its node opened IPC.
pub async fn connect_development_resident(root: &Path) -> Result<bool, String> {
    if ready(root).await {
        return Ok(true);
    }
    let path = root.to_owned();
    let registered =
        crate::local_metadata::read(move || crate::link::desktop_resident_registered_at(&path))
            .await?;
    if registered {
        wait_for_resident(root).await?;
    }
    Ok(registered)
}

/// Wait for the selected resident to answer an authenticated local request.
pub async fn wait_for_resident(root: &Path) -> Result<(), String> {
    let by = tokio::time::Instant::now() + Duration::from_secs(30);
    let running = async {
        loop {
            if ready(root).await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    };
    tokio::time::timeout_at(by, running)
        .await
        .map_err(|_| msg::desktop_node_not_ready(root.join(".khor/serve.log").display()))
}

/// Called only for a desktop launch. Once the keeper starts, closing this
/// client leaves the keeper alive. An existing, compatible older resident
/// can also serve the desktop without a process transition.
pub async fn connect_or_launch(root: &Path, launcher: &Path) -> Result<(), String> {
    if ready(root).await {
        return Ok(());
    }
    let app = updates::program_info()?;
    let cli = updates::inspect(launcher)?;
    if cli.component != updates::Component::Cli
        || app.build != cli.build
        || app.platform != cli.platform
        || app.contract != cli.contract
    {
        return Err(msg::desktop_cli_mismatch().into());
    }

    #[cfg(windows)]
    let runtime_launcher = {
        // Keep the supervisor off the files MSI replaces. Its inherited image
        // lease and installation source outlive this desktop connection.
        let source = launcher.to_owned();
        crate::local_metadata::read_until(None, move || {
            let image = crate::runtime_image::host_at(&source)?;
            let prepared = updates::inspect(image.path())?;
            if prepared.component != updates::Component::Cli
                || prepared.build != cli.build
                || prepared.platform != cli.platform
                || prepared.contract != cli.contract
            {
                return Err(msg::desktop_cli_mismatch().into());
            }
            Ok(image)
        })
        .await?
    };

    let dot = root.join(".khor");
    fs::create_dir_all(&dot).map_err(|error| error.to_string())?;
    let log_path = dot.join("serve.log");
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let log = options.open(&log_path).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let mut command = Command::new(runtime_launcher.path());
    #[cfg(not(windows))]
    let mut command = Command::new(launcher);
    command
        .arg("serve")
        .env("KHOR_HOME", root)
        .env_remove(crate::runtime_image::INSTALL_SOURCE)
        .env_remove("KHOR_INSTALL_SOURCE")
        .env_remove("KHOR_SHIELD_FROM")
        .env_remove(crate::keeper::INNER_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe after fork.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(windows)]
    let mut keeper = runtime_launcher
        .spawn(&mut command)
        .map_err(msg::gui_wont_start)?;
    #[cfg(not(windows))]
    let mut keeper = command.spawn().map_err(msg::gui_wont_start)?;
    // A std thread does not make the node part of the app's Tokio shutdown.
    std::thread::Builder::new()
        .name("keeper-reaper".into())
        .spawn(move || {
            let _ = keeper.wait();
        })
        .map_err(|error| error.to_string())?;

    wait_for_resident(root).await
}
