//! A foreground client can stop its detached supervisor without owning its life.
//! The runtime-image lease keeps stdin; cancellation uses a separate event.
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::{
        fs::{FileExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_INVALID_HANDLE, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE,
    System::{
        Console::GetConsoleProcessList,
        Threading::{
            CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
        },
    },
};

pub const STOP_ENV: &str = "KHOR_FOREGROUND_KEEPER_STOP";
const PREFIX: &str = "Local\\khor-keeper-stop-";

/// A console can notify every attached process during installer shutdown.
pub fn has_console() -> io::Result<bool> {
    let mut pid = 0;
    if unsafe { GetConsoleProcessList(&mut pid, 1) } != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_INVALID_HANDLE as i32) {
        Ok(false)
    } else {
        Err(error)
    }
}

pub struct StopRequest {
    handle: OwnedHandle,
    name: String,
}

impl StopRequest {
    pub fn new() -> io::Result<Self> {
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(|error| io::Error::other(error.to_string()))?;
        let name = format!(
            "{PREFIX}{}",
            nonce
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        // The creating account supplies the default DACL. No handle is inherited.
        let raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide.as_ptr()) };
        let error = unsafe { GetLastError() };
        if raw.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        if error == ERROR_ALREADY_EXISTS {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        Ok(Self { handle, name })
    }

    fn open(name: String) -> io::Result<Self> {
        if !name
            .strip_prefix(PREFIX)
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(io::Error::other("invalid foreground stop event"));
        }
        let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
        let raw = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            handle: unsafe { OwnedHandle::from_raw_handle(raw) },
            name,
        })
    }

    fn open_optional(name: String) -> io::Result<Option<Self>> {
        match Self::open(name) {
            Ok(event) => Ok(Some(event)),
            // The client can disappear before the detached process enters.
            // Closing its final handle is a detach, never a stop request.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn from_environment() -> io::Result<Option<Self>> {
        match std::env::var_os(STOP_ENV) {
            Some(name) => Self::open_optional(
                name.into_string()
                    .map_err(|_| io::Error::other("invalid foreground stop event"))?,
            ),
            None => Ok(None),
        }
    }

    pub fn attach(&self, command: &mut Command) {
        command.env(STOP_ENV, &self.name);
    }

    pub fn signal(&self) -> io::Result<()> {
        if unsafe { SetEvent(self.handle.as_raw_handle()) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn signalled(&self) -> io::Result<bool> {
        match unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// Appending writers never follow the reader's cursor. A detached process can
/// retain the files after its client disappears; the OS removes them at last close.
pub struct Output {
    file: tempfile::NamedTempFile<File>,
    offset: u64,
}

impl Output {
    pub fn new(directory: &Path) -> io::Result<Self> {
        crate::validate_local_directory(directory)?;
        let file = tempfile::Builder::new()
            .prefix(".foreground-")
            .make_in(directory, |path| {
                OpenOptions::new()
                    .create_new(true)
                    .read(true)
                    .append(true)
                    .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                    .open(path)
            })?;
        Ok(Self { file, offset: 0 })
    }

    pub fn stdio(&self) -> io::Result<Stdio> {
        self.file.as_file().try_clone().map(Stdio::from)
    }

    /// Forward a bounded portion of one observed file length, preserving bytes.
    pub fn forward(&mut self, destination: &mut impl Write, limit: usize) -> io::Result<bool> {
        let end = self.file.as_file().metadata()?.len();
        let mut remaining = limit;
        let mut buffer = [0; 16384];
        while self.offset < end && remaining > 0 {
            let length = buffer
                .len()
                .min(remaining)
                .min((end - self.offset) as usize);
            let n = self
                .file
                .as_file()
                .seek_read(&mut buffer[..length], self.offset)?;
            if n == 0 {
                break;
            }
            destination.write_all(&buffer[..n])?;
            self.offset += n as u64;
            remaining -= n;
        }
        if remaining < limit {
            destination.flush()?;
        }
        Ok(self.offset < end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_foreground_stop_is_explicit_and_survives_client_handle_close() {
        let client = StopRequest::new().unwrap();
        let keeper = StopRequest::open(client.name.clone()).unwrap();
        assert!(!keeper.signalled().unwrap());
        drop(client);
        assert!(
            !keeper.signalled().unwrap(),
            "client death is not a stop request"
        );
    }

    #[test]
    fn windows_foreground_stop_reaches_only_its_event_and_remains_signalled() {
        let first = StopRequest::new().unwrap();
        let keeper = StopRequest::open(first.name.clone()).unwrap();
        let other = StopRequest::new().unwrap();
        first.signal().unwrap();
        assert!(keeper.signalled().unwrap());
        assert!(keeper.signalled().unwrap());
        assert!(!other.signalled().unwrap());
    }

    #[test]
    fn windows_foreground_client_can_disappear_before_keeper_opens_event() {
        let client = StopRequest::new().unwrap();
        let name = client.name.clone();
        drop(client);
        assert!(StopRequest::open_optional(name).unwrap().is_none());
    }

    #[test]
    fn windows_foreground_output_appends_after_partial_reads_and_closes_cleanly() {
        let root = tempfile::tempdir().unwrap();
        let mut output = Output::new(root.path()).unwrap();
        let mut writer = output.file.as_file().try_clone().unwrap();
        writer.write_all(b"first").unwrap();
        let mut seen = Vec::new();
        assert!(output.forward(&mut seen, 2).unwrap());
        writer.write_all(b"-second").unwrap();
        assert!(!output.forward(&mut seen, 64).unwrap());
        assert_eq!(seen, b"first-second");
        drop(output);
        writer.write_all(b"-after-client-close").unwrap();
        drop(writer);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
}
