//! Legacy candidate lists and ordered imports share the resident's state.
use std::{path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use ts_rs::TS;

use crate::Node;

static IMPORTS: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);

/// One candidate, as the import panel draws it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CandidateRow {
    /// What goes back to `import_sessions`.
    pub id: String,
    /// `shell`, `tui` (watched) or `gui` (an ACP conversation).
    pub form: String,
    /// The machine, by name — and by id, for its face.
    pub machine: String,
    pub device: String,
    pub title: String,
    pub place: Option<String>,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub category: Option<String>,
    pub agent: Option<String>,
    /// What runs in it now (`Candidate::command`): the search reads it,
    /// and a terminal's row shows it.
    pub command: Option<String>,
}

fn candidate_rows(node: &Node) -> Result<Vec<CandidateRow>, String> {
    let names: std::collections::HashMap<String, String> = node
        .devices()?
        .into_iter()
        .map(|d| (d.id.clone(), d.shown().to_owned()))
        .collect();
    Ok(node
        .import_candidates()?
        .into_iter()
        .map(|c| CandidateRow {
            machine: names
                .get(&c.home)
                .cloned()
                .unwrap_or_else(|| c.home.clone()),
            device: c.home,
            id: c.id,
            form: c.form,
            title: c.title,
            place: c.place,
            at_ms: c.at_ms,
            category: c.category,
            agent: c.agent,
            command: c.command,
        })
        .collect())
}

pub async fn candidates(root: &Path) -> Result<Vec<CandidateRow>, String> {
    match candidate_reply(root).await? {
        Some(crate::ipc::Reply::FaceImportCandidates { rows }) => return Ok(rows),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        None | Some(crate::ipc::Reply::FaceReadTooLarge) => {}
        Some(_) => return Err("resident returned another import candidate reply".into()),
    }
    resident_candidates(Arc::new(Node::open_async(root.to_path_buf()).await?)).await
}

async fn candidate_reply(root: &Path) -> Result<Option<crate::ipc::Reply>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    return crate::link::face_import_on_resident(root, || crate::ipc::Op::FaceImportCandidates)
        .await;
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = root;
        Ok(None)
    }
}

/// External windows keep their resident even when its list exceeds one frame.
/// The explicit-root facade above retains the original compatibility fallback.
pub async fn candidates_on_resident(root: &Path) -> Result<Option<Vec<CandidateRow>>, String> {
    match candidate_reply(root).await? {
        Some(crate::ipc::Reply::FaceImportCandidates { rows }) => Ok(Some(rows)),
        Some(crate::ipc::Reply::Refused { why }) => Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            Err("import candidate list exceeds the response size limit".into())
        }
        None => Ok(None),
        Some(_) => Err("resident returned another import candidate reply".into()),
    }
}

pub async fn resident_candidates(node: Arc<Node>) -> Result<Vec<CandidateRow>, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    if owner.is_serving() {
        drop(owner);
        return crate::face_reads::node_query(
            node,
            Some(crate::ipc::DEADLINE_LOCAL),
            candidate_rows,
        )
        .await;
    }
    crate::face_reads::collect_on_runtime(&owner.runtime(), move || {
        owner.check()?;
        let _owner = owner;
        candidate_rows(&node)
    })
    .await
}

pub async fn import(root: &Path, ids: Vec<String>) -> Result<Vec<String>, String> {
    if let Some(ids) = import_on_resident(root, &ids).await? {
        return Ok(ids);
    }
    resident_import(Arc::new(Node::open_async(root.to_path_buf()).await?), ids).await
}

/// None is chosen before dispatch for an absent/older owner or an oversized
/// batch. It never authorizes a managed window to construct another Node.
pub async fn import_on_resident(
    root: &Path,
    ids: &[String],
) -> Result<Option<Vec<String>>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        // The old large-batch path remains possible only before dispatch.
        const ENVELOPE: usize = 256;
        if crate::proto::encode(&ids)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            match crate::link::face_import_on_resident(root, || {
                crate::ipc::Op::FaceImportSessions { ids: ids.to_vec() }
            })
            .await
            .map_err(khor_catalog::msg::import_edit_unconfirmed)?
            {
                Some(crate::ipc::Reply::FaceImported { ids }) => return Ok(Some(ids)),
                Some(crate::ipc::Reply::Refused { why }) => return Err(why),
                None => {}
                Some(_) => return Err(khor_catalog::msg::import_edit_unconfirmed("")),
            }
        }
    }
    let _ = (root, ids);
    Ok(None)
}

pub async fn resident_import(node: Arc<Node>, ids: Vec<String>) -> Result<Vec<String>, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    let serving = owner.is_serving();
    let by = serving
        .then(|| owner.deadline(crate::ipc::DEADLINE_SLOW))
        .flatten();
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::import_edit_busy())?;
    let permit = if serving {
        crate::deadline::wait(by, IMPORTS.acquire())
            .await
            .map_err(|_| khor_catalog::msg::import_edit_unconfirmed(""))?
            .map_err(|error| error.to_string())?
    } else {
        // Explicit cold imports retain their original admission wait.
        IMPORTS.acquire().await.map_err(|error| error.to_string())?
    };
    drop(waiting);
    owner.check()?;
    let task = owner.runtime().spawn_blocking(move || {
        let _owner = owner;
        // The actual ordered batch owns capacity after a timeout/cancel.
        let _permit = permit;
        ids.iter()
            .map(|id| {
                let imported = node.import(id)?;
                // A later refusal does not undo an earlier successful import.
                node.note_session_change();
                Ok(imported.0)
            })
            .collect()
    });
    // An accepted ordered batch is never cancelled or replayed by loss of its reader.
    if serving {
        crate::deadline::wait(by, task)
            .await
            .map_err(|_| khor_catalog::msg::import_edit_unconfirmed(""))?
            .map_err(|error| error.to_string())?
    } else {
        task.await.map_err(|error| error.to_string())?
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_import_runtime_tests.rs"]
mod runtime_tests;
