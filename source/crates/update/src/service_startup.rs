use crate::{CliInstallation, Platform};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const READY_FILE: &str = "KHOR_SERVE_READY_FILE";
const READY_PARENT: &str = "KHOR_SERVE_READY_PARENT";
const STARTUP_LIMIT: Duration = Duration::from_secs(30);

/// A pending installation that is committed only when its resident is ready.
pub struct ServiceStartup {
    installation: CliInstallation,
    program: std::path::PathBuf,
    directory: tempfile::TempDir,
    can_rollback: bool,
}

impl ServiceStartup {
    pub fn for_image(source: &Path, program: &Path) -> Result<Option<Self>, String> {
        let selected = CliInstallation::active_program_for(source)?;
        let Some(installation) = CliInstallation::detect(&selected, Platform::current()?)? else {
            return Ok(None);
        };
        if !installation.service_start_pending(program)? {
            return Ok(None);
        }
        let can_rollback = installation
            .receipt()?
            .is_some_and(|r| r.previous.is_some());
        let runtime = khor_runtime::local_directory().map_err(|e| e.to_string())?;
        let directory = tempfile::tempdir_in(runtime).map_err(|e| e.to_string())?;
        Ok(Some(Self {
            installation,
            program: program.into(),
            directory,
            can_rollback,
        }))
    }

    pub fn configure_child(pending: Option<&Self>, command: &mut Command) {
        command.env_remove(READY_FILE).env_remove(READY_PARENT);
        if let Some(pending) = pending {
            command
                .env(READY_FILE, pending.directory.path().join("ready"))
                .env(READY_PARENT, std::process::id().to_string());
        }
    }

    pub fn acknowledged(&self, child: u32) -> bool {
        fs::read_to_string(self.directory.path().join("ready"))
            .is_ok_and(|reply| reply == child.to_string())
    }

    pub fn expired(&self, born: Instant) -> bool {
        self.can_rollback && born.elapsed() >= STARTUP_LIMIT
    }

    pub fn confirm(&self) -> Result<(), String> {
        self.installation
            .finish_service_start(&self.program, true)
            .map(|_| ())
    }

    pub fn rollback(&self) -> Result<bool, String> {
        self.installation.finish_service_start(&self.program, false)
    }
}

/// Acknowledge service startup after the resident has initialized its listeners and services.
pub fn acknowledge_service_start(parent: u32) -> Result<(), String> {
    // Hosted tasks can inherit environment variables; only the keeper's direct child acknowledges it.
    if std::env::var(READY_PARENT)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        != Some(parent)
    {
        return Ok(());
    }
    if let Some(path) = std::env::var_os(READY_FILE) {
        fs::write(path, std::process::id().to_string()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
