//! Replicated unsent editor state; separate from execution and delivery state.
use super::*;
use khor_sync::drafts::{DraftDoc, DraftRevision, drafts_dir};

pub async fn list(root: &Path) -> Result<Vec<DraftRevision>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc::{Op, Reply};
        match crate::link::face_drafts_on_resident(root, || Op::FaceSessionDrafts).await? {
            Some(Reply::FaceSessionDrafts { revisions }) => return Ok(revisions),
            Some(Reply::Refused { why }) => return Err(why),
            None | Some(Reply::FaceReadTooLarge) => {}
            Some(_) => return Err("resident returned another draft reply".into()),
        }
    }
    list_direct(root).await
}

pub async fn edit(
    root: &Path,
    revision: DraftRevision,
    parents: Vec<String>,
) -> Result<Vec<DraftRevision>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc::{Op, Reply};

        // An unusually large request takes the legacy route before sending.
        // MessagePack string prefixes need at most five bytes per parent.
        let bytes = parents.iter().fold(
            256 + revision.id.len() + revision.key.len() + revision.text.len(),
            |size, parent| size.saturating_add(parent.len().saturating_add(5)),
        );
        if bytes <= crate::proto::MAX_FRAME {
            let reply = crate::link::face_drafts_on_resident(root, || Op::FaceSessionDraftEdit {
                revision: revision.clone(),
                parents: parents.clone(),
            })
            .await
            .map_err(khor_catalog::msg::session_edit_unconfirmed)?;
            match reply {
                Some(Reply::FaceSessionDrafts { revisions }) => return Ok(revisions),
                Some(Reply::Refused { why }) => return Err(why),
                // The edit committed. Only the full snapshot needs a direct read.
                Some(Reply::FaceReadTooLarge) => return list_direct(root).await,
                Some(_) => {
                    return Err(khor_catalog::msg::session_edit_unconfirmed(
                        "unexpected resident draft reply",
                    ));
                }
                None => {}
            }
        }
    }
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || Node::open(root)?.edit_session_draft(&revision, &parents))
        .await
        .map_err(|error| error.to_string())?
}

async fn list_direct(root: &Path) -> Result<Vec<DraftRevision>, String> {
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || Node::open(root)?.session_drafts())
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_list(node: &Arc<Node>) -> Result<Vec<DraftRevision>, String> {
    let serving = node.resident_runtime.get().is_some();
    if serving {
        node.require_serving()?;
    }
    let work = node.clone();
    node.storage_io
        .observations
        .read(move || {
            if serving {
                work.require_serving()?;
            }
            work.session_drafts()
        })
        .await
}

pub async fn resident_edit(
    node: &Arc<Node>,
    revision: DraftRevision,
    parents: Vec<String>,
) -> Result<Vec<DraftRevision>, String> {
    let serving = node.resident_runtime.get().is_some();
    if serving {
        node.require_serving()?;
    }
    let work = node.clone();
    node.storage_io
        .control
        .write(move || {
            if serving {
                work.require_serving()?;
            }
            work.edit_session_draft(&revision, &parents)
        })
        .await
}

impl Node {
    pub(crate) fn session_attention(
        &self,
    ) -> Result<(Vec<DraftRevision>, std::collections::BTreeMap<String, u8>), String> {
        let loaded = load_pile::<DraftDoc>(&drafts_dir(self.root()), self.peer)?;
        Ok((loaded.doc.all(), loaded.doc.child_priorities()))
    }
    pub(crate) fn record_child_attention(
        &self,
        report: &khor_sync::drafts::ChildAttention,
    ) -> Result<(), String> {
        let mut loaded = load_pile::<DraftDoc>(&drafts_dir(self.root()), self.peer)?;
        loaded.doc.record_child(report)?;
        loaded.store.flush(&loaded.doc)?;
        Ok(())
    }

    pub fn session_drafts(&self) -> Result<Vec<DraftRevision>, String> {
        Ok(load_pile::<DraftDoc>(&drafts_dir(self.root()), self.peer)?
            .doc
            .all())
    }

    pub fn edit_session_draft(
        &self,
        revision: &DraftRevision,
        parents: &[String],
    ) -> Result<Vec<DraftRevision>, String> {
        let mut loaded = load_pile::<DraftDoc>(&drafts_dir(self.root()), self.peer)?;
        loaded.doc.edit(revision, parents)?;
        if loaded.store.flush(&loaded.doc)?.is_some() {
            self.note_session_change();
        }
        Ok(loaded.doc.all())
    }
}
