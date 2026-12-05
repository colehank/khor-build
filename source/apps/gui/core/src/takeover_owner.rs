use khor_node::{Node, SessionId, face_takeover::Request};
use std::{path::Path, sync::Arc};

pub(crate) async fn supplied(node: Arc<Node>, request: Request) -> Result<(), String> {
    if let Some(completion) = node.submit_takeover(request.clone())? {
        return completion.finish().await;
    }
    // An explicitly supplied cold Node remains that same Node, not a new owner.
    tokio::task::spawn_blocking(move || {
        if request.terminal {
            node.takeover_term(&request.id)
        } else {
            node.takeover(&request.id)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) async fn on(
    root: &Path,
    node: Option<&Arc<Node>>,
    id: &str,
    terminal: bool,
) -> Result<(), String> {
    if let Some(node) = node {
        return supplied(
            node.clone(),
            Request {
                id: SessionId(id.to_owned()),
                terminal,
            },
        )
        .await;
    }
    let (root, id) = (root.to_owned(), id.to_owned());
    // The explicit Root/None facade keeps its original intentional cold path.
    tokio::task::spawn_blocking(move || {
        if terminal {
            crate::takeover_term(&root, &id)
        } else {
            crate::takeover(&root, &id)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
