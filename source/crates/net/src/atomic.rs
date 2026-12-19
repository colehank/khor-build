//! Atomic publication that Android's SELinux policy permits.

#[cfg(target_os = "android")]
use std::path::Path;

/// Publishes `from` at `to`, refusing to replace an existing name.
///
/// Android's `untrusted_app` domain denies hard links to app data files,
/// so the identity and root keys cannot use `std::fs::hard_link` there.
/// `renameat2(RENAME_NOREPLACE)` gives the same atomic, no-replace
/// publication through a rename the policy allows.
#[cfg(target_os = "android")]
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::{CString, c_long};
    use std::os::unix::ffi::OsStrExt;

    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    let to = CString::new(to.as_os_str().as_bytes())
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    // Bionic exposes renameat2 only from API 30 while khor's Android floor
    // is 24. A direct kernel syscall keeps RENAME_NOREPLACE on every
    // supported ABI; an unlisted ABI refuses instead of falling back to a
    // precheck-then-rename that could overwrite a winner.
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
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "exclusive rename is unsupported on this Android ABI",
        ));
    };
    const AT_FDCWD: c_long = -100;
    const RENAME_NOREPLACE: c_long = 1;
    unsafe extern "C" {
        fn syscall(number: c_long, ...) -> c_long;
    }
    // SAFETY: both C strings outlive the call, the kernel does not retain
    // their pointers, and RENAME_NOREPLACE refuses occupied names and
    // cross-filesystem moves without replacing anything.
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
        Err(std::io::Error::last_os_error())
    }
}
