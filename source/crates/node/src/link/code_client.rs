//! Editor requests select their existing owner before opening local state.
use std::{path::Path, sync::Arc};

use khor_catalog::msg;

use super::{EndpointFile, endpoint_file_async};
use crate::{Node, code::Editor, ipc};

pub struct CodeClient<'a> {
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

impl<'a> CodeClient<'a> {
    /// The supplied foreground Node is authoritative even without metadata.
    /// Check admission before the face folds a probe refusal to no editor.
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

    /// Only an explicitly root-only caller with no owner retains cold setup.
    pub async fn discover(root: &'a Path) -> Result<Self, String> {
        if let Some(owner) = Self::published(root).await? {
            return Ok(owner);
        }
        Ok(Self {
            owner: Owner::Standalone(Box::new(Node::open(root.to_path_buf())?)),
        })
    }

    pub async fn here(&self, machine: &str) -> Result<Editor, String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                if machine.is_empty() || machine == node.name() {
                    return Ok(crate::code::probe());
                }
                node.run_resident_within(
                    "CodeHereOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(node.code_here_with(endpoint, machine)),
                )
                .await?
            }
            Owner::Published { root, file } => {
                // The original empty-machine probe is local configuration and
                // never required a data store or a remote machine resolution.
                if machine.is_empty() {
                    return Ok(crate::code::probe());
                }
                match send(
                    root,
                    file,
                    ipc::Op::CodeHereOn {
                        machine: machine.into(),
                    },
                )
                .await?
                {
                    ipc::Reply::CodeHere { version, ready } => Ok(Editor { version, ready }),
                    ipc::Reply::Refused { why } => Err(why),
                    other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                }
            }
            Owner::Standalone(node) => Box::pin(node.code_here(machine)).await,
        }
    }

    pub async fn open(&self, machine: &str) -> Result<(String, String), String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                let (addr, token) = node
                    .run_resident_within(
                        "CodeOpenOn",
                        ipc::DEADLINE_SLOW,
                        Box::pin(node.code_open_with(endpoint, machine)),
                    )
                    .await??;
                Ok((addr.to_string(), token))
            }
            Owner::Published { root, file } => {
                match send(
                    root,
                    file,
                    ipc::Op::CodeOpenOn {
                        machine: machine.into(),
                        root: String::new(),
                    },
                )
                .await?
                {
                    ipc::Reply::CodeAt { addr, token } => Ok((addr, token)),
                    ipc::Reply::Refused { why } => Err(why),
                    other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                }
            }
            Owner::Standalone(node) => Box::pin(node.code_open(machine)).await,
        }
    }

    pub async fn stop(&self, machine: &str) -> Result<(), String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                node.run_resident_within(
                    "CodeStopOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(node.code_stop_with(endpoint, machine)),
                )
                .await?
            }
            Owner::Published { root, file } => {
                match send(
                    root,
                    file,
                    ipc::Op::CodeStopOn {
                        machine: machine.into(),
                        root: String::new(),
                    },
                )
                .await?
                {
                    ipc::Reply::Accepted { .. } => Ok(()),
                    ipc::Reply::Refused { why } => Err(why),
                    other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                }
            }
            Owner::Standalone(node) => Box::pin(node.code_stop(machine)).await,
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
