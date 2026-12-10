//! Existing Git reads through one foreground or published owner.
use std::{path::Path, sync::Arc};

use khor_catalog::msg;

use super::{EndpointFile, endpoint_file_async};
use crate::{Node, git, ipc};

pub struct GitClient<'a> {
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
impl<'a> GitClient<'a> {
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
        if file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(file.pid));
        }
        Ok(Some(Self {
            owner: Owner::Published { root, file },
        }))
    }
    pub async fn request(root: &'a Path, node: Option<&'a Node>) -> Result<Self, String> {
        if let Some(node) = node {
            return Self::borrowed(node);
        }
        if let Some(owner) = Self::published(root).await? {
            return Ok(owner);
        }
        Ok(Self {
            owner: Owner::Standalone(Box::new(Node::open(root.to_path_buf())?)),
        })
    }
    pub async fn status(&self, machine: &str, dir: &str) -> Result<git::Status, String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                node.run_resident_within(
                    "GitStatusOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async {
                        if machine.is_empty() || machine == node.name() {
                            Box::pin(node.git_status_on(machine, dir)).await
                        } else {
                            Box::pin(node.git_status_with(endpoint, machine, dir)).await
                        }
                    }),
                )
                .await?
            }
            Owner::Published { root, file } => match send(
                root,
                file,
                ipc::Op::GitStatusOn {
                    machine: machine_on(root, file, machine).await?,
                    root: dir.into(),
                },
            )
            .await?
            {
                ipc::Reply::GitStatus {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                } => Ok(git::Status {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                }),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            Owner::Standalone(node) => Box::pin(node.git_status_on(machine, dir)).await,
        }
    }
    pub async fn diff(&self, machine: &str, path: &str) -> Result<git::Diff, String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                node.run_resident_within(
                    "GitDiffOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async {
                        if machine.is_empty() || machine == node.name() {
                            Box::pin(node.git_diff_on(machine, path)).await
                        } else {
                            Box::pin(node.git_diff_with(endpoint, machine, path)).await
                        }
                    }),
                )
                .await?
            }
            Owner::Published { root, file } => match send(
                root,
                file,
                ipc::Op::GitDiffOn {
                    machine: machine_on(root, file, machine).await?,
                    path: path.into(),
                },
            )
            .await?
            {
                ipc::Reply::GitDiff { hunks, more } => Ok(git::Diff { hunks, more }),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            Owner::Standalone(node) => Box::pin(node.git_diff_on(machine, path)).await,
        }
    }
    pub async fn ask(&self, machine: &str, ask: &git::GitAsk) -> Result<git::GitAnswer, String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                node.run_resident_within(
                    "GitOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async {
                        if machine.is_empty() || machine == node.name() {
                            Box::pin(node.git_on(machine, ask)).await
                        } else {
                            Box::pin(node.git_with(endpoint, machine, ask)).await
                        }
                    }),
                )
                .await?
            }
            Owner::Published { root, file } => match send(
                root,
                file,
                ipc::Op::GitOn {
                    machine: machine_on(root, file, machine).await?,
                    ask: ask.clone(),
                },
            )
            .await?
            {
                ipc::Reply::Git { answer } => Ok(answer),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            Owner::Standalone(node) => Box::pin(node.git_on(machine, ask)).await,
        }
    }
    pub async fn checkout(&self, machine: &str, path: &str) -> Result<bool, String> {
        match &self.owner {
            Owner::Borrowed { node, endpoint } => {
                node.run_resident_within(
                    "CheckoutOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async {
                        if machine.is_empty() || machine == node.name() {
                            Box::pin(node.checkout_on(machine, path)).await
                        } else {
                            Box::pin(node.checkout_with(endpoint, machine, path)).await
                        }
                    }),
                )
                .await?
            }
            Owner::Published { root, file } => match send(
                root,
                file,
                ipc::Op::CheckoutOn {
                    machine: machine_on(root, file, machine).await?,
                    path: path.into(),
                },
            )
            .await?
            {
                ipc::Reply::Checkout { yes } => Ok(yes),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            Owner::Standalone(node) => Box::pin(node.checkout_on(machine, path)).await,
        }
    }
}

/// The old GitStatus/GitDiff/Git handlers resolve canonical names. Keep
/// empty meaning this owner without changing Node::resolve or opening a store.
async fn machine_on(root: &Path, file: &EndpointFile, machine: &str) -> Result<String, String> {
    if !machine.is_empty() {
        return Ok(machine.into());
    }
    if let Some(info) = &file.file_pull {
        if info.name.is_empty() {
            return Err("published Git owner has no canonical device name".into());
        }
        return Ok(info.name.clone());
    }
    let (root, id) = (root.to_path_buf(), file.id.clone());
    crate::local_metadata::read(move || {
        let doc = khor_sync::store::read_snapshot::<khor_sync::devices::DeviceDoc>(
            &khor_sync::devices::devices_dir(&root),
            0,
        )?;
        let device = doc
            .get(&id)
            .ok_or("published Git owner is missing from its device table")?;
        if device.name.is_empty() {
            return Err("published Git owner has no canonical device name".into());
        }
        Ok(device.name)
    })
    .await
}
async fn send(root: &Path, file: &EndpointFile, op: ipc::Op) -> Result<ipc::Reply, String> {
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
