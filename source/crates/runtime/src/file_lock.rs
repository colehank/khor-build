//! Advisory locks on an open file description. Closing its last handle releases the lock.
//!
//! Rust 1.95 leaves these methods unsupported on Android, whose libc provides flock.
//! Other platforms keep the standard library's implementation and error contract.

use std::{fs::File, fs::TryLockError, io};

pub fn lock(file: &File) -> io::Result<()> {
    #[cfg(target_os = "android")]
    return android_lock(file, libc::LOCK_EX);
    #[cfg(not(target_os = "android"))]
    file.lock()
}

pub fn lock_shared(file: &File) -> io::Result<()> {
    #[cfg(target_os = "android")]
    return android_lock(file, libc::LOCK_SH);
    #[cfg(not(target_os = "android"))]
    file.lock_shared()
}

pub fn try_lock(file: &File) -> Result<(), TryLockError> {
    #[cfg(target_os = "android")]
    return android_try_lock(file, libc::LOCK_EX);
    #[cfg(not(target_os = "android"))]
    file.try_lock()
}

pub fn try_lock_shared(file: &File) -> Result<(), TryLockError> {
    #[cfg(target_os = "android")]
    return android_try_lock(file, libc::LOCK_SH);
    #[cfg(not(target_os = "android"))]
    file.try_lock_shared()
}

pub fn unlock(file: &File) -> io::Result<()> {
    #[cfg(target_os = "android")]
    return android_lock(file, libc::LOCK_UN);
    #[cfg(not(target_os = "android"))]
    file.unlock()
}

#[cfg(target_os = "android")]
fn android_lock(file: &File, operation: libc::c_int) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        // SAFETY: File keeps its descriptor open throughout the call; flock borrows it.
        if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(target_os = "android")]
fn android_try_lock(file: &File, operation: libc::c_int) -> Result<(), TryLockError> {
    android_lock(file, operation | libc::LOCK_NB).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            TryLockError::WouldBlock
        } else {
            TryLockError::Error(error)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command, time::Duration};

    fn reopen(path: &Path) -> File {
        File::options().read(true).write(true).open(path).unwrap()
    }

    fn child(path: &Path, mode: &str) {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "file_lock::tests::subprocess_probe",
                "--nocapture",
            ])
            .env("KHOR_FILE_LOCK_PROBE", path)
            .env("KHOR_FILE_LOCK_MODE", mode)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "lock probe {mode}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn subprocess_probe() {
        let Some(path) = std::env::var_os("KHOR_FILE_LOCK_PROBE") else {
            return;
        };
        let file = reopen(Path::new(&path));
        match std::env::var("KHOR_FILE_LOCK_MODE").unwrap().as_str() {
            "exclusive-blocked" => {
                assert!(matches!(try_lock(&file), Err(TryLockError::WouldBlock)))
            }
            "shared-blocked" => {
                assert!(matches!(
                    try_lock_shared(&file),
                    Err(TryLockError::WouldBlock)
                ))
            }
            "exclusive-free" => try_lock(&file).unwrap(),
            "shared-free" => try_lock_shared(&file).unwrap(),
            other => panic!("unknown lock probe {other}"),
        }
    }

    #[test]
    fn exclusive_lock_excludes_reopened_handles_and_other_processes_until_release() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let other = reopen(file.path());
        lock(file.as_file()).unwrap();
        assert!(matches!(try_lock(&other), Err(TryLockError::WouldBlock)));
        child(file.path(), "exclusive-blocked");
        child(file.path(), "shared-blocked");
        unlock(file.as_file()).unwrap();
        child(file.path(), "exclusive-free");
        try_lock(&other).unwrap();
        drop(other);
        child(file.path(), "exclusive-free");
    }

    #[test]
    fn shared_locks_admit_readers_and_exclude_writers_until_last_reader_drops() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let first = reopen(file.path());
        let second = reopen(file.path());
        lock_shared(&first).unwrap();
        try_lock_shared(&second).unwrap();
        child(file.path(), "shared-free");
        child(file.path(), "exclusive-blocked");
        drop(first);
        child(file.path(), "exclusive-blocked");
        drop(second);
        child(file.path(), "exclusive-free");
    }

    #[test]
    fn blocking_lock_waits_for_the_current_owner() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let other = reopen(file.path());
        lock(file.as_file()).unwrap();
        let (started_tx, started) = std::sync::mpsc::channel();
        let (taken_tx, taken) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            lock(&other).unwrap();
            taken_tx.send(()).unwrap();
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            taken.recv_timeout(Duration::from_millis(50)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        unlock(file.as_file()).unwrap();
        taken.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.join().unwrap();
    }
}
