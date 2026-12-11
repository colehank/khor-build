//! Durable command receipts shared by submitters and the existing read owner.
//! The original disk format, locks, sync_all/rename and public redaction remain.
use crate::{CommandRecord, Node};
use khor_catalog::msg;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize)]
pub struct Stored {
    #[serde(default = "default_board")]
    pub board: String,
    pub fingerprint: String,
    pub pid: u32,
    pub process_started: i64,
    pub private: bool,
    pub record: CommandRecord,
    /// Local managed origin across identity changes; never sent in a record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

pub fn existing_origin(root: &Path) -> Result<Option<String>, String> {
    let file = match std::fs::File::open(root.join(".khor/console/origin")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::with_capacity(65);
    file.take(65)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err("Command receipt origin is invalid".into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| error.to_string())
}

/// The first local identity supplies the existing ID prefix. It remains fixed
/// across rekey, so a repeated token finds its original durable claim.
pub fn origin(root: &Path, device: &str) -> Result<String, String> {
    if device.len() != 64 || !device.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Command receipt origin is invalid".into());
    }
    let dir = root.join(".khor/console");
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let _lock = lock(root, "origin")?;
    if let Some(origin) = existing_origin(root)? {
        return Ok(origin);
    }
    let target = dir.join("origin");
    let tmp = dir.join("origin.tmp");
    crate::link::write_private(&tmp, device.as_bytes())?;
    std::fs::File::open(&tmp)
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())?;
    fs::rename(tmp, target).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(dir)
        .and_then(|file| file.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(device.to_owned())
}

fn default_board() -> String {
    crate::wide::BROADCAST.into()
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn process_started() -> i64 {
    static START: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *START.get_or_init(|| {
        crate::adaptor::Procs::snapshot()
            .get(std::process::id())
            .map_or(0, |p| p.started_ms)
    })
}

pub fn safe_id(id: &str) -> bool {
    (16..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn path(root: &Path, id: &str) -> PathBuf {
    root.join(".khor/console").join(format!("{id}.json"))
}

pub fn lock(root: &Path, id: &str) -> Result<std::fs::File, String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path(root, id).with_extension("lock"))
        .map_err(|e| e.to_string())?;
    file.lock().map_err(|e| e.to_string())?;
    Ok(file)
}

pub fn checkpoint(root: &Path, stored: &Stored) -> Result<(), String> {
    let _lock = lock(root, &stored.record.id)?;
    save(root, stored)?;
    publish(root, stored)
}

/// Accepted work keeps its actual owner through the physical checkpoint.
pub fn checkpoint_on(node: &Node, stored: &Stored) -> Result<(), String> {
    let root = node.root();
    let _lock = lock(root, &stored.record.id)?;
    save(root, stored)?;
    publish_on(node, stored)
}

pub fn read(root: &Path, id: &str) -> Result<Stored, String> {
    if !safe_id(id) {
        return Err(msg::console_token_invalid().to_owned());
    }
    serde_json::from_slice(&fs::read(path(root, id)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

pub fn save(root: &Path, stored: &Stored) -> Result<(), String> {
    let target = path(root, &stored.record.id);
    let tmp = target.with_extension("tmp");
    crate::link::write_private(
        &tmp,
        &serde_json::to_vec(stored).map_err(|e| e.to_string())?,
    )?;
    std::fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    fs::rename(tmp, &target).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::File::open(target.parent().expect("receipt directory"))
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn public_record(stored: &Stored) -> CommandRecord {
    let mut r = stored.record.clone();
    if stored.private {
        r.stdout = msg::console_private().to_owned();
        r.stderr.clear();
        r.data_json = None;
        // An error may echo an argument, such as a rejected credential.
        r.error = r.error.map(|_| msg::console_private().to_owned());
    }
    r
}

pub fn publish(root: &Path, stored: &Stored) -> Result<(), String> {
    publish_on(&Node::open(root.to_path_buf())?, stored)
}

pub fn publish_on(node: &Node, stored: &Stored) -> Result<(), String> {
    if stored.record.owner == node.device_str() {
        node.record_command_in(&stored.board, &public_record(stored))?;
    } else {
        let origin =
            existing_origin(node.root())?.ok_or("command receipt belongs to another executor")?;
        if !has_origin(stored, &origin) {
            return Err("command receipt belongs to another executor".into());
        }
        if stored.record.status == "running" {
            return Ok(());
        }
        node.complete_local_command_in(&stored.board, &public_record(stored))?;
    }
    Ok(())
}

fn has_origin(stored: &Stored, origin: &str) -> bool {
    if !(stored.origin.as_deref() == Some(origin)
        || (stored.origin.is_none() && stored.record.owner == origin))
    {
        return false;
    }
    let prefix = if stored.board == crate::wide::BROADCAST {
        origin[..16].to_owned()
    } else {
        blake3::hash(stored.board.as_bytes()).to_hex()[..16].to_owned()
    };
    stored
        .record
        .id
        .strip_prefix(&format!("cmd-{prefix}-"))
        .is_some_and(|token| (16..=64).contains(&token.len()) && safe_id(token))
}

/// Reconcile receipts owned by this node. Peers never retry them. A
/// restarted face reports an interrupted executor instead of an eternal
/// spinner; final receipts can heal a lost CRDT flush.
pub fn reconcile(root: &Path, node: &Node, messages: &mut [crate::Message]) {
    let mut procs = None;
    let mut origin = None;
    for m in messages {
        let Some(record) = m.command.as_ref() else {
            continue;
        };
        let changed_owner = record.owner != node.device_str();
        if !safe_id(&record.id) {
            continue;
        }
        let Ok(_lock) = lock(root, &record.id) else {
            continue;
        };
        let Ok(mut stored) = read(root, &record.id) else {
            continue;
        };
        let mut managed_origin = false;
        if changed_owner {
            let Some(origin) = origin
                .get_or_insert_with(|| existing_origin(root).ok().flatten())
                .as_ref()
            else {
                continue;
            };
            managed_origin = stored.origin.as_ref() == Some(origin);
            if stored.record.id != record.id
                || stored.record.owner != record.owner
                || !has_origin(&stored, origin)
            {
                continue;
            }
        }
        if stored.record.status == "running" {
            let same_process =
                stored.pid == std::process::id() && stored.process_started == process_started();
            let gone = if same_process {
                false
            } else {
                procs
                    .get_or_insert_with(crate::adaptor::Procs::snapshot)
                    .alive_since(stored.pid, stored.process_started)
                    .is_none()
            };
            // A new managed identity can only serve after old console workers
            // drained. While the lifecycle receipt still runs, leave it alone.
            let ended_generation = changed_owner
                && managed_origin
                && same_process
                && node.identity_owner().is_some()
                && node.require_serving().is_ok()
                && !crate::khor_agent::runtime::control_active(root);
            if gone || ended_generation {
                stored.record.status = "interrupted".to_owned();
                stored.record.error = Some(msg::console_interrupted().to_owned());
                stored.record.ended_at_ms = Some(now());
                let _ = save(root, &stored);
            }
        }
        if changed_owner
            && (stored.record.ended_at_ms.is_none()
                || !matches!(
                    stored.record.status.as_str(),
                    "done" | "failed" | "interrupted"
                ))
        {
            continue;
        }
        let public = public_record(&stored);
        if changed_owner && record.ended_at_ms.is_some() && public != *record {
            continue;
        }
        if public != *record {
            if changed_owner {
                let _ = node.complete_local_command_in(&stored.board, &public);
            } else {
                let _ = node.record_command_in(&stored.board, &public);
            }
        }
        m.at = stored
            .record
            .ended_at_ms
            .unwrap_or(stored.record.started_at_ms);
        // Private output is read only on its executing node. The wire
        // always receives the redacted public receipt above.
        m.command = Some(stored.record);
    }
}

#[cfg(test)]
#[path = "console_receipts_origin_tests.rs"]
mod origin_tests;
