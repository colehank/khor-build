//! The lease for the single local process serving a device identity.

use std::{fs::File, fs::OpenOptions, io};

fn lease_file(name: &str) -> Result<File, String> {
    // Runtime images and process leases belong to this machine even
    // when the user store is on shared storage.
    let local = khor_runtime::Store::local().map_err(|error| error.to_string())?;
    let path = local.directory().join(name);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(io::Error::other("resident lease is not a file").to_string());
    }
    Ok(file)
}

pub(crate) fn claim(device: &str) -> Result<File, String> {
    let file = lease_file(&format!("resident-{device}.lock"))?;
    match khor_runtime::file_lock::try_lock(&file) {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(khor_catalog::msg::resident_already_claimed().into())
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error.to_string()),
    }
}

pub(crate) fn keeper_start(root: &std::path::Path) -> Result<File, String> {
    let key = blake3::hash(root.as_os_str().as_encoded_bytes());
    let file = lease_file(&format!("keeper-start-{key}.lock"))?;
    khor_runtime::file_lock::lock(&file).map_err(|error| error.to_string())?;
    Ok(file)
}
