//! 导入 (docs/SHELL.md 第八轮): what could be brought onto the session
//! list, and the bringing. Renames the node's answers for TS and decides
//! nothing — `Node::import_candidates` and `Node::import_terminal` do.

use std::path::Path;

use crate::session_reading::ImportBoundary;
pub use khor_core::session_import::{
    ImportAgent, ImportCatalog, ImportIntent, ImportRow, SessionImportAction, SessionImportReply,
};
use khor_node::Node;
use serde::Serialize;
use ts_rs::TS;

pub async fn session_import(
    root: &Path,
    home: &str,
    action: SessionImportAction,
) -> Result<SessionImportReply, String> {
    match action {
        SessionImportAction::Read
        | SessionImportAction::Inventory
        | SessionImportAction::Preview { .. } => {
            let root = root.to_path_buf();
            let reader = tokio::task::spawn_blocking(move || khor_node::read_service::open(&root))
                .await
                .map_err(|error| error.to_string())??;
            let result = reader.session_import_on(home, action).await;
            reader.check_async().await?;
            result
        }
        SessionImportAction::Apply { .. } | SessionImportAction::Follow { .. } => {
            // Each request keeps its own token and write admission. Do not
            // share, replay or turn a lost reply into another Apply.
            let node = Node::open_foreground_async(root.to_path_buf()).await?;
            let _boundary = ImportBoundary::enter(root)?;
            node.session_import_on(home, action).await
        }
        SessionImportAction::Refresh { .. } | SessionImportAction::Observe { .. } => {
            Node::open_async(root.to_path_buf())
                .await?
                .session_import_on(home, action)
                .await
        }
    }
}

/// The opaque read binding supplies source authority; a human-facing machine
/// label or a frontend-provided launch command is never an execution route.
pub async fn follow_observation(
    root: &Path,
    id: &str,
    binding: &str,
) -> Result<SessionImportReply, String> {
    let session = khor_node::SessionId(id.into());
    let binding = khor_node::session_content::ReadBinding::decode(binding, &session)?;
    session_import(
        root,
        &binding.home().hex(),
        SessionImportAction::Follow { id: id.into() },
    )
    .await
}

/// One candidate, as the import panel draws it.
#[derive(Debug, Clone, Serialize, TS)]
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

pub fn import_candidates(root: &Path) -> Result<Vec<CandidateRow>, String> {
    let n = Node::open(root.to_path_buf())?;
    let names: std::collections::HashMap<String, String> = n
        .devices()?
        .into_iter()
        .map(|d| (d.id.clone(), d.shown().to_owned()))
        .collect();
    Ok(n.import_candidates()?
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

/// Brings each onto the list, in order; answers the session ids. **Stops
/// at the first refusal** and says it: a panel that imported three of
/// five and reported success would leave two rows the person thinks are
/// on the list.
pub fn import_sessions(root: &Path, ids: &[String]) -> Result<Vec<String>, String> {
    let n = Node::open_foreground(root.to_path_buf())?;
    let _boundary = ImportBoundary::enter(root)?;
    ids.iter()
        .map(|id| n.import_terminal(id).map(|s| s.0))
        .collect()
}
