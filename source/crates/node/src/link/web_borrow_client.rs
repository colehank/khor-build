//! Browsing leases stay in their existing Node; a client never hosts a proxy.
use std::{path::Path, sync::Arc};

use khor_catalog::msg;

use super::{EndpointFile, endpoint_file_async};
use crate::{Node, SessionId, ipc};

pub struct WebBorrowClient<'a> {
    owner: Owner<'a>,
}

enum Owner<'a> {
    Borrowed {
        node: &'a Node,
        endpoint: Arc<iroh::Endpoint>,
    },
    Published {
        root: &'a Path,
        file: EndpointFile,
    },
    Standalone(Box<Node>),
}

impl<'a> WebBorrowClient<'a> {
    pub fn borrowed(node: &'a Node) -> Result<Self, String> {
        let endpoint = node
            .current_ears()
            .filter(|ep| !ep.is_closed())
            .ok_or_else(|| msg::reach_needs_serve().to_owned())?;
        Ok(Self {
            owner: Owner::Borrowed { node, endpoint },
        })
    }

    pub async fn published(root: &'a Path) -> Result<Option<Self>, String> {
        let Some(file) = endpoint_file_async(root).await? else {
            return Ok(None);
        };
        Ok(Some(Self {
            owner: Owner::Published { root, file },
        }))
    }

    /// Explicit root-only callers retain the original no-owner behavior.
    pub async fn discover(root: &'a Path) -> Result<Self, String> {
        if let Some(owner) = Self::published(root).await? {
            return Ok(owner);
        }
        Ok(Self {
            owner: Owner::Standalone(Box::new(Node::open(root.to_path_buf())?)),
        })
    }

    pub async fn open(&self, machine: &str) -> Result<(String, String), String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                let (session, addr) = node
                    .run_resident_within(
                        "BorrowUnlisted",
                        ipc::DEADLINE_SLOW,
                        Box::pin(node.start_borrow(endpoint, machine, false)),
                    )
                    .await??;
                Ok((session.0, addr.to_string()))
            }
            Owner::Published { root, file } => {
                match send(
                    root,
                    file,
                    ipc::Op::BorrowUnlisted {
                        machine: machine.into(),
                    },
                )
                .await?
                {
                    ipc::Reply::Borrowing { session, addr } => Ok((session, addr)),
                    ipc::Reply::Refused { why } => Err(why),
                    other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                }
            }
            Owner::Standalone(node) => Box::pin(node.borrow_unlisted(machine)).await,
        }
    }

    pub async fn close(&self, session: &str) -> Result<(), String> {
        match &self.owner {
            Owner::Borrowed { node, .. } => {
                let id = SessionId(session.into());
                node.run_resident_within(
                    "DropBorrow",
                    ipc::DEADLINE_LOCAL,
                    Box::pin(node.drop_hosted_borrow(&id)),
                )
                .await
                .map(|_| ())
            }
            Owner::Published { root, file } => {
                match send(
                    root,
                    file,
                    ipc::Op::DropBorrow {
                        session: session.into(),
                    },
                )
                .await?
                {
                    ipc::Reply::Accepted { .. } => Ok(()),
                    ipc::Reply::Refused { why } => Err(why),
                    other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                }
            }
            Owner::Standalone(node) => Box::pin(node.drop_borrow(session)).await,
        }
    }
}

async fn send(root: &Path, file: &EndpointFile, op: ipc::Op) -> Result<ipc::Reply, String> {
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    ipc::call_target_async(file.ipc(), op, || async {
        endpoint_file_async(root)
            .await
            .ok()
            .flatten()
            .filter(|next| next.id == file.id)
            .map(|next| next.ipc())
    })
    .await
    .map_err(|error| msg::serve_handoff_failed(file.pid, error))
}
