//! A whole-file handoff selects its owner before touching identity or storage.
use std::path::{Path, PathBuf};

use crate::{Node, link::FilePullTarget, road::Job};

pub struct FilePullClient<'a> {
    access: Access<'a>,
}

enum Access<'a> {
    Borrowed(&'a Node),
    Standalone(Box<Node>),
    Published {
        root: &'a Path,
        target: FilePullTarget,
    },
}

impl<'a> FilePullClient<'a> {
    pub async fn open(root: &'a Path, node: Option<&'a Node>) -> Result<Self, String> {
        if let Some(node) = node {
            return Ok(Self {
                access: Access::Borrowed(node),
            });
        }
        let access = match FilePullTarget::published(root).await? {
            Some(target) => Access::Published { root, target },
            None => Access::Standalone(Box::new(Node::open_async(root.to_path_buf()).await?)),
        };
        Ok(Self { access })
    }

    pub async fn published(root: &'a Path) -> Result<Self, String> {
        let target = FilePullTarget::published(root)
            .await?
            .ok_or_else(khor_catalog::msg::app_node_stopped)?;
        Ok(Self {
            access: Access::Published { root, target },
        })
    }

    pub fn name(&self) -> &str {
        match &self.access {
            Access::Borrowed(node) => node.name(),
            Access::Standalone(node) => node.name(),
            Access::Published { target, .. } => target.name(),
        }
    }

    pub async fn stat(&self, machine: &str, path: &str) -> Result<(u64, u64, String), String> {
        match &self.access {
            Access::Borrowed(node) => node.stat_for_pull(machine, path).await,
            Access::Standalone(node) => node.stat_of(machine, path).await,
            Access::Published { root, target } => target.stat(root, machine, path).await,
        }
    }

    pub async fn pull(
        &self,
        machine: &str,
        path: &str,
        dir: &Path,
        job: &Job,
    ) -> Result<PathBuf, String> {
        match &self.access {
            Access::Borrowed(node) => node.pull_path_progress(machine, path, dir, job).await,
            Access::Standalone(node) => node.pull_path_progress(machine, path, dir, job).await,
            Access::Published { root, target } => target.pull(root, machine, path, dir, job).await,
        }
    }
}
