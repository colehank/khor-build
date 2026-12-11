//! Connection-report export belongs to the node whose journal it freezes.
//! Once an owner accepted this write, a missing reply never authorizes replay.
use crate::{Node, ipc};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Semaphore;

static WORK: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);

fn unconfirmed(why: impl std::fmt::Display) -> String {
    khor_catalog::msg::journal_report_unconfirmed(why)
}

pub async fn write(root: &Path, minutes: u64) -> Result<String, String> {
    if let Some(path) = on_resident(root, minutes).await? {
        return Ok(path);
    }
    disk(Owner::Legacy(root.to_owned()), minutes).await
}

/// Only the absence of a supported owner permits the caller's legacy writer.
/// CLI callers can preserve their original root-birth notice in that branch.
pub async fn on_resident(root: &Path, minutes: u64) -> Result<Option<String>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::journal_report_on_resident(root, minutes)
        .await
        .map_err(unconfirmed)?
    {
        Some(ipc::Reply::FaceJournalReport { path }) => return Ok(Some(path)),
        Some(ipc::Reply::Refused { why }) => return Err(why),
        // Even a read-overflow receipt is not permission to repeat a write.
        Some(_) => return Err(unconfirmed("")),
        None => {}
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = (root, minutes);
    Ok(None)
}

pub async fn resident(node: Arc<Node>, minutes: u64) -> Result<String, String> {
    disk(Owner::Existing(node), minutes).await
}

enum Owner {
    Existing(Arc<Node>),
    Legacy(PathBuf),
}
async fn disk(owner: Owner, minutes: u64) -> Result<String, String> {
    let io = match &owner {
        Owner::Existing(node) => crate::face_io::Owner::node(node.clone())?,
        Owner::Legacy(_) => crate::face_io::Owner::caller(),
    };
    let busy = || khor_catalog::msg::storage_io_busy().to_owned();
    let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + ipc::DEADLINE_LOCAL));
    if crate::deadline::expired(by) {
        return Err(busy());
    }
    let waiting = WAITING.try_acquire().map_err(|_| busy())?;
    let active = crate::deadline::wait(by, WORK.acquire())
        .await
        .map_err(|_| busy())?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    let task = io.runtime().spawn_blocking(move || {
        let _owner = io;
        // The actual filesystem owner retains this admission after caller loss.
        let _active = active;
        if crate::deadline::expired(by) {
            return Err(busy());
        }
        let node = match owner {
            Owner::Existing(node) => node,
            Owner::Legacy(root) => Arc::new(Node::open(root)?),
        };
        // A slow legacy constructor must not start an already expired export.
        if crate::deadline::expired(by) {
            return Err(busy());
        }
        // Preserve the original formatter, file name, scrub and write contract.
        node.journal_report(minutes)
            .map(|path| path.display().to_string())
    });
    crate::deadline::wait(by, task)
        .await
        .map_err(|_| unconfirmed(""))?
        .map_err(unconfirmed)?
}

#[cfg(test)]
#[path = "face_journal_report_tests.rs"]
mod tests;
