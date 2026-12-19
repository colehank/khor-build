//! File locks that also work on Android.
//!
//! Rust's `File::lock`, `lock_shared` and `try_lock` report "not supported"
//! on Android, so every metadata gate, session row lock and handoff lease
//! that relied on them fails there. On Android these helpers use the
//! kernel's `flock(2)` through bionic; every other platform keeps the
//! standard library's implementation.

use std::fs::File;
use std::io;

/// Why a non-blocking lock was not taken.
#[derive(Debug)]
pub enum TryLockError {
    WouldBlock,
    Error(io::Error),
}

impl std::fmt::Display for TryLockError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WouldBlock => formatter.write_str("file is already locked"),
            Self::Error(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for TryLockError {}

pub trait FileLockExt {
    /// Exclusive lock, waiting if necessary.
    fn khor_lock(&self) -> io::Result<()>;
    /// Shared lock, waiting if necessary.
    fn khor_lock_shared(&self) -> io::Result<()>;
    /// Exclusive lock without waiting.
    fn khor_try_lock(&self) -> Result<(), TryLockError>;
    /// Shared lock without waiting.
    fn khor_try_lock_shared(&self) -> Result<(), TryLockError>;
    /// Release a lock held on this open file.
    fn khor_unlock(&self) -> io::Result<()>;
}

#[cfg(not(target_os = "android"))]
impl FileLockExt for File {
    fn khor_lock(&self) -> io::Result<()> {
        self.lock()
    }

    fn khor_lock_shared(&self) -> io::Result<()> {
        self.lock_shared()
    }

    fn khor_try_lock(&self) -> Result<(), TryLockError> {
        match self.try_lock() {
            Ok(()) => Ok(()),
            Err(std::fs::TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
            Err(std::fs::TryLockError::Error(error)) => Err(TryLockError::Error(error)),
        }
    }

    fn khor_try_lock_shared(&self) -> Result<(), TryLockError> {
        match self.try_lock_shared() {
            Ok(()) => Ok(()),
            Err(std::fs::TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
            Err(std::fs::TryLockError::Error(error)) => Err(TryLockError::Error(error)),
        }
    }

    fn khor_unlock(&self) -> io::Result<()> {
        self.unlock()
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;

    const LOCK_SH: i32 = 1;
    const LOCK_EX: i32 = 2;
    const LOCK_NB: i32 = 4;
    const LOCK_UN: i32 = 8;

    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }

    fn call(file: &File, operation: i32) -> io::Result<()> {
        // SAFETY: `file` owns a live descriptor for the duration of the call.
        let result = unsafe { flock(file.as_raw_fd(), operation) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub(super) fn lock(file: &File, operation: i32) -> io::Result<()> {
        call(file, operation)
    }

    pub(super) fn try_lock(file: &File, operation: i32) -> Result<(), super::TryLockError> {
        match call(file, operation | LOCK_NB) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                Err(super::TryLockError::WouldBlock)
            }
            Err(error) => Err(super::TryLockError::Error(error)),
        }
    }

    pub(super) const SHARED: i32 = LOCK_SH;
    pub(super) const EXCLUSIVE: i32 = LOCK_EX;
    pub(super) const UNLOCK: i32 = LOCK_UN;
}

#[cfg(target_os = "android")]
impl FileLockExt for File {
    fn khor_lock(&self) -> io::Result<()> {
        android::lock(self, android::EXCLUSIVE)
    }

    fn khor_lock_shared(&self) -> io::Result<()> {
        android::lock(self, android::SHARED)
    }

    fn khor_try_lock(&self) -> Result<(), TryLockError> {
        android::try_lock(self, android::EXCLUSIVE)
    }

    fn khor_try_lock_shared(&self) -> Result<(), TryLockError> {
        android::try_lock(self, android::SHARED)
    }

    fn khor_unlock(&self) -> io::Result<()> {
        android::lock(self, android::UNLOCK)
    }
}

/// Publish a copy of `source` at `destination`, atomically and without
/// replacing an existing destination. Android's SELinux policy forbids the
/// hard-link publication used elsewhere for cancellation markers.
#[cfg(target_os = "android")]
pub fn publish_copy_new(source: &std::path::Path, destination: &std::path::Path) -> io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "destination has no parent"))?;
    for _ in 0..1024 {
        let temp = parent.join(format!(
            ".khor-publish-{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(_) => {
                let copied = std::fs::copy(source, &temp);
                if let Err(error) = copied {
                    let _ = std::fs::remove_file(&temp);
                    return Err(error);
                }
                let result = rename_new(&temp, destination);
                let _ = std::fs::remove_file(&temp);
                return result;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no temporary publication name was free",
    ))
}

#[cfg(target_os = "android")]
fn rename_new(from: &std::path::Path, to: &std::path::Path) -> io::Result<()> {
    use std::ffi::{CString, c_long};
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let to = CString::new(to.as_os_str().as_bytes())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let number: c_long = if cfg!(all(target_arch = "aarch64", target_pointer_width = "64")) {
        276
    } else if cfg!(all(target_arch = "x86_64", target_pointer_width = "64")) {
        316
    } else if cfg!(all(
        target_arch = "arm",
        target_pointer_width = "32",
        target_abi = "eabi"
    )) {
        382
    } else if cfg!(all(target_arch = "x86", target_pointer_width = "32")) {
        353
    } else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "exclusive rename is unsupported on this Android ABI",
        ));
    };
    const AT_FDCWD: c_long = -100;
    const RENAME_NOREPLACE: c_long = 1;
    unsafe extern "C" {
        fn syscall(number: c_long, ...) -> c_long;
    }
    // SAFETY: both C strings outlive the call; RENAME_NOREPLACE never replaces.
    let result = unsafe {
        syscall(
            number,
            AT_FDCWD,
            from.as_ptr(),
            AT_FDCWD,
            to.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
