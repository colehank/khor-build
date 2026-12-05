//! A raw upload's existing private staging copy, shared across local processes.
//! Closing a result observer must not remove a source still read by its Node.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};

const ACTIVE: &[u8; 7] = b"active\n";
const CLOSED: &[u8; 7] = b"closed\n";
const PREFIX: &str = ".khor-chat-lease-";

#[cfg(all(test, target_os = "linux"))]
#[path = "face_chat_files_stage_tests.rs"]
mod tests;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Token {
    directory: String,
    source: Option<String>,
    lease: String,
}

fn component(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
}

impl Token {
    fn paths(&self, root: &Path) -> Result<(Option<PathBuf>, PathBuf), String> {
        if !component(&self.directory)
            || self.source.as_deref().is_some_and(|name| !component(name))
            || !component(&self.lease)
            || self.source.as_deref() == Some(self.lease.as_str())
            || (self.source.is_none()
                && !self
                    .directory
                    .strip_prefix(".batch-")
                    .is_some_and(|suffix| {
                        suffix.len() == 32 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
                    }))
            || !self.lease.strip_prefix(PREFIX).is_some_and(|suffix| {
                suffix.len() >= 16 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err("invalid Chat upload source lease".into());
        }
        let directory = root.join(".khor/uploads/chat").join(&self.directory);
        Ok((
            self.source.as_ref().map(|name| directory.join(name)),
            directory.join(&self.lease),
        ))
    }
}

/// The GUI's cleanup keeps its original blocking lifetime. The Node can pin
/// the source independently, including after the IPC observer disappears.
pub struct Source {
    file: Option<File>,
    directory: PathBuf,
    token: Token,
}

impl Source {
    pub fn batch(root: &Path) -> Result<Self, String> {
        let base = root.join(".khor/uploads/chat");
        fs::create_dir_all(&base).map_err(|error| error.to_string())?;
        loop {
            let directory = base.join(format!(".batch-{}", crate::link::fresh_hex()?));
            match fs::create_dir(&directory) {
                Ok(()) => {
                    let result = Self::create(&directory, None);
                    if result.is_err() {
                        let _ = fs::remove_dir_all(directory);
                    }
                    return result;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    pub fn new(root: &Path, source: &Path) -> Result<Self, String> {
        let directory = source.parent().ok_or("missing Chat upload directory")?;
        let base = root.join(".khor/uploads/chat");
        if directory.parent().and_then(|p| p.canonicalize().ok())
            != Some(base.canonicalize().map_err(|error| error.to_string())?)
        {
            return Err("Chat upload is outside its private staging directory".into());
        }
        let name = |p: &Path| {
            p.file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
                .ok_or_else(|| "invalid Chat upload name".to_owned())
        };
        Self::create(directory, Some(name(source)?))
    }

    fn create(directory: &Path, source: Option<String>) -> Result<Self, String> {
        let mut token = Token {
            directory: directory
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("invalid Chat upload directory")?
                .to_owned(),
            source,
            lease: String::new(),
        };
        loop {
            token.lease = format!("{PREFIX}{}", crate::link::fresh_hex()?);
            let path = directory.join(&token.lease);
            match File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(mut file) => {
                    file.write_all(ACTIVE).map_err(|error| error.to_string())?;
                    return Ok(Self {
                        file: Some(file),
                        directory: directory.to_owned(),
                        token,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    pub fn token(&self) -> Token {
        self.token.clone()
    }
}

// Write the closed marker before releasing the exclusive lease. A late Node
// that opened the old descriptor must refuse it even if deletion is delayed.
fn close(mut file: File, directory: &Path) {
    if file.seek(SeekFrom::Start(0)).is_ok() && file.write_all(CLOSED).is_ok() {
        drop(file);
        // Match the original staging cleanup's best-effort removal. This is
        // ephemeral source ownership, not an additional durable-write receipt.
        let _ = fs::remove_dir_all(directory);
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(file) = self.file.take()
            && file.lock().is_ok()
        {
            close(file, &self.directory);
        }
    }
}

pub(super) struct Lease {
    file: Option<File>,
    directory: PathBuf,
}

pub(super) fn pin(root: &Path, token: &Token, paths: &[String]) -> Result<Lease, String> {
    let (source, lease) = token.paths(root)?;
    if let Some(source) = &source
        && (paths.len() != 1
            || Path::new(&paths[0])
                .canonicalize()
                .map_err(|error| error.to_string())?
                != source.canonicalize().map_err(|error| error.to_string())?)
    {
        return Err("Chat upload source does not match its lease".into());
    }
    let mut file = File::options()
        .read(true)
        .write(true)
        .open(&lease)
        .map_err(|error| error.to_string())?;
    file.try_lock_shared().map_err(|error| error.to_string())?;
    file.seek(SeekFrom::Start(0))
        .map_err(|error| error.to_string())?;
    let mut state = [0; 7];
    file.read_exact(&mut state)
        .map_err(|error| error.to_string())?;
    if &state != ACTIVE {
        return Err("Chat upload source lease has ended".into());
    }
    Ok(Lease {
        file: Some(file),
        directory: lease.parent().unwrap().to_owned(),
    })
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            // Never wait while upgrading: another real reader or the GUI owns
            // cleanup then. The last reader can also clean up an exited GUI.
            if file.unlock().is_ok() && file.try_lock().is_ok() {
                close(file, &self.directory);
            }
        }
    }
}
