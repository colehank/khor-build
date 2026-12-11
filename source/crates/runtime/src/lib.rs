//! Immutable, node-local execution resources. The store owns files, never sessions.
mod bundle;
pub mod file_lock;
mod lease;
#[cfg(target_os = "linux")]
pub mod linux_keeper;
mod local;
mod source_cache;
mod store;
#[cfg(test)]
mod tests;
#[cfg(unix)]
pub mod unix_supervisor;
#[cfg(windows)]
pub mod windows_foreground;

pub use lease::Lease;
pub use local::{
    available as available_space, local_directory, validate as validate_local_directory,
};
pub use source_cache::SourceCache;
pub use store::{Collection, Image, Limits, Source, Store, Usage};

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Keep large transient replies independently releasable on GNU/Linux.
///
/// A fixed 8 MiB mmap threshold keeps large transient document allocations
/// from being promoted into the resident's long-lived glibc arenas after
/// earlier large frees raise its dynamic threshold. Admission, deadlines,
/// and persistence do not depend on allocation placement.
/// See https://sourceware.org/glibc/manual/latest/html_node/Malloc-Tunable-Parameters.html.
///
/// # Safety
/// Call once at native process entry, before starting any other threads.
/// Never call from a library consumer's runtime or a resident request.
pub unsafe fn prepare_process_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: the caller guarantees glibc's single-threaded init phase.
        // Failure leaves the allocator's existing policy in place; actual
        // resource acceptance still measures the resulting process.
        let _ = unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 8 * 1024 * 1024) };
    }
}

use serde::{Deserialize, Serialize};

/// Enter before opening user stores. Unmanaged executables keep their ordinary installation path.
pub fn enter_current() -> std::io::Result<()> {
    current_image().map(|_| ())
}

/// The managed image verified and held by this process at entry.
pub fn current_image() -> std::io::Result<Option<&'static Image>> {
    static CURRENT: std::sync::OnceLock<Result<Option<Image>, String>> = std::sync::OnceLock::new();
    match CURRENT.get_or_init(|| {
        (|| {
            let image = Store::image_for_program(&std::env::current_exe()?)?;
            if let Some(image) = &image {
                image.lease().make_inherited_private()?;
            }
            Ok(image)
        })()
        .map_err(|error: std::io::Error| error.to_string())
    }) {
        Ok(image) => Ok(image.as_ref()),
        Err(error) => Err(std::io::Error::other(error.clone())),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    Cli,
    DesktopHost,
    Agent,
    SessionHost,
    NodeServer,
    Keeper,
}

impl Role {
    pub fn executable(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Self::Cli, false) => "khor",
            (Self::Cli, true) => "khor.exe",
            (Self::DesktopHost, false) => "khor-gui",
            (Self::DesktopHost, true) => "khor-gui.exe",
            (Self::Agent, false) => "khor-agent",
            (Self::Agent, true) => "khor-agent.exe",
            (Self::SessionHost, false) => "khor-session-host",
            (Self::SessionHost, true) => "khor-session-host.exe",
            (Self::NodeServer, false) => "khor-server",
            (Self::NodeServer, true) => "khor-server.exe",
            (Self::Keeper, false) => "khor-keeper",
            (Self::Keeper, true) => "khor-keeper.exe",
        }
    }
}

/// Independent compatibility identifiers; application SemVer is not a protocol.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub terminal: u32,
    pub gui: String,
    pub node: String,
    pub store: u32,
    pub journal: u8,
    pub agent: u32,
}

impl Contract {
    pub fn accepts(&self, other: &Self) -> bool {
        self == other
    }
}
