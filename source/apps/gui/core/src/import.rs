//! 导入 (docs/SHELL.md 第八轮): what could be brought onto the session
//! list, and the bringing. Renames the node's answers for TS and decides
//! nothing — `Node::import_candidates` and `Node::import` do.

use std::path::Path;

pub use khor_core::session_import::{
    ImportAgent, ImportCatalog, ImportIntent, ImportRow, SessionImportAction, SessionImportReply,
};
use khor_node::Node;

pub async fn session_import(
    root: &Path,
    home: &str,
    action: SessionImportAction,
) -> Result<SessionImportReply, String> {
    if let Some(value) = khor_node::NodeClient::new(root)
        .session_import_on_resident(home, action.clone())
        .await?
    {
        return Ok(value);
    }
    Node::open_async(root.to_path_buf())
        .await?
        .session_import_on(home, action)
        .await
}

pub use khor_node::face_import::CandidateRow;

pub async fn import_candidates(root: &Path) -> Result<Vec<CandidateRow>, String> {
    khor_node::face_import::candidates(root).await
}

/// Brings each onto the list, in order; answers the session ids. **Stops
/// at the first refusal** and says it: a panel that imported three of
/// five and reported success would leave two rows the person thinks are
/// on the list.
pub async fn import_sessions(root: &Path, ids: &[String]) -> Result<Vec<String>, String> {
    khor_node::face_import::import(root, ids.to_vec()).await
}
