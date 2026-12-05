//! The existing Pull transfer, selected before a foreground caller opens a store.
use std::path::{Path, PathBuf};

use khor_catalog::msg;

use super::{EndpointFile, endpoint_file_async};
use crate::{Node, ipc};

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct FilePullInfo {
    pub(super) name: String,
    pub(super) hosts: bool,
    #[serde(default)]
    pub(super) progress: bool,
}

/// One selected local owner for the pre-stat, original road and post-stat.
pub(crate) struct FilePullTarget {
    file: EndpointFile,
    info: FilePullInfo,
    progress: bool,
}

impl FilePullTarget {
    fn capable(file: &EndpointFile) -> bool {
        file.file_pull.as_ref().is_some_and(|info| info.progress)
            && file.ipc_max_version >= ipc::lease::VERSION
            && file.face_read_version >= ipc::FACE_READ_FILES
    }

    pub(crate) async fn published(root: &Path) -> Result<Option<Self>, String> {
        let target = Self::select(root).await?;
        if let Some(target) = &target {
            if target.file.ipc_port == 0 {
                return Err(msg::serve_no_handoff_port(target.file.pid));
            }
        }
        Ok(target)
    }

    async fn select(root: &Path) -> Result<Option<Self>, String> {
        let Some(file) = endpoint_file_async(root).await? else {
            return Ok(None);
        };
        let info = match file.file_pull.clone() {
            Some(info) => info,
            None => legacy_info(root, &file.id).await?,
        };
        if info.name.is_empty() {
            return Err("published pull owner has no canonical device name".into());
        }
        let progress = Self::capable(&file);
        Ok(Some(Self {
            file,
            info,
            progress,
        }))
    }

    pub(crate) fn name(&self) -> &str {
        &self.info.name
    }

    async fn refresh(&self, root: &Path, needs_progress: bool) -> Option<ipc::Target> {
        Self::published(root)
            .await
            .ok()
            .flatten()
            .filter(|next| {
                next.file.id == self.file.id
                    && next.info.name == self.info.name
                    && next.info.hosts == self.info.hosts
                    && (!needs_progress || next.progress)
            })
            .map(|next| next.file.ipc())
    }

    pub(crate) async fn stat(
        &self,
        root: &Path,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        let reply = ipc::call_target_async(
            self.file.ipc(),
            ipc::Op::StatOn {
                machine: machine.into(),
                path: path.into(),
            },
            || self.refresh(root, self.progress),
        )
        .await?;
        match reply {
            ipc::Reply::Stat {
                total,
                at_ms,
                digest,
            } => Ok((total, at_ms, digest)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub(crate) async fn pull(
        &self,
        root: &Path,
        machine: &str,
        path: &str,
        dir: &Path,
        job: &crate::road::Job,
    ) -> Result<PathBuf, String> {
        if job.is_stopped() {
            return Err(crate::drops::cancelled());
        }
        let dir = std::path::absolute(dir).map_err(|error| error.to_string())?;
        if !self.progress {
            // Legacy Pull has no progress frames or per-job stop. Keep the
            // worker and its destination until the original unary reply ends;
            // cancellation must not free a slot or delete ongoing file I/O.
            let (moved, dest) = self.pull_whole(root, machine, path, &dir).await?;
            job.moved.store(moved, std::sync::atomic::Ordering::Relaxed);
            if job.total.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                job.total.store(moved, std::sync::atomic::Ordering::Relaxed);
            }
            if job.is_stopped() {
                return Err(crate::drops::cancelled());
            }
            return Ok(dest);
        }
        let reply = ipc::call_pull_progress(
            self.file.ipc(),
            ipc::Op::PullProgress {
                machine: machine.into(),
                path: path.into(),
                dir: dir.display().to_string(),
            },
            job,
            || self.refresh(root, true),
        )
        .await?;
        match reply {
            ipc::Reply::Pulled { dest, .. } => Ok(PathBuf::from(dest)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn pull_whole(
        &self,
        root: &Path,
        machine: &str,
        path: &str,
        dir: &Path,
    ) -> Result<(u64, PathBuf), String> {
        let reply = ipc::call_target_async(
            self.file.ipc(),
            ipc::Op::Pull {
                machine: machine.into(),
                path: path.into(),
                dir: dir.display().to_string(),
            },
            || self.refresh(root, false),
        )
        .await
        .map_err(|error| msg::serve_handoff_failed(self.file.pid, error))?;
        match reply {
            ipc::Reply::Pulled { moved, dest } => Ok((moved, PathBuf::from(dest))),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }
}

/// Older endpoint receipts omit these fields, but the published device table
/// already carries their canonical values. This reads no identity or trust,
/// takes no writer pen and never initializes or repairs the document.
async fn legacy_info(root: &Path, id: &str) -> Result<FilePullInfo, String> {
    let (root, id) = (root.to_path_buf(), id.to_owned());
    crate::local_metadata::read(move || {
        let doc = khor_sync::store::read_snapshot::<khor_sync::devices::DeviceDoc>(
            &khor_sync::devices::devices_dir(&root),
            0,
        )?;
        let device = doc
            .get(&id)
            .ok_or("published pull owner is missing from its device table")?;
        Ok(FilePullInfo {
            name: device.name,
            hosts: device.hosts,
            progress: false,
        })
    })
    .await
}

/// The destination belongs to the caller. Only an absent owner permits the
/// root-only facade to choose its original standalone implementation.
pub(crate) async fn pull_on_resident(
    root: &Path,
    machine: &str,
    path: &str,
    dir: &Path,
    temporary: bool,
) -> Result<Option<PathBuf>, String> {
    let Some(target) = FilePullTarget::select(root).await? else {
        return Ok(None);
    };
    let info = &target.info;
    if temporary && (machine.is_empty() || machine == info.name) {
        return Ok(Some(PathBuf::from(path)));
    }
    if !info.hosts {
        return Err(msg::pull_needs_a_computer().into());
    }
    if target.file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(target.file.pid));
    }
    let dir = std::path::absolute(dir).map_err(|error| error.to_string())?;
    if temporary {
        let directory = dir.clone();
        crate::local_metadata::read(move || {
            std::fs::create_dir_all(directory).map_err(|error| error.to_string())
        })
        .await?;
    }
    target
        .pull_whole(root, machine, path, &dir)
        .await
        .map(|(_, dest)| Some(dest))
}

impl Node {
    pub(crate) async fn stat_for_pull(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        if machine.is_empty() || machine == self.name() {
            return self.stat_here(path).await;
        }
        match self.current_ears().filter(|endpoint| !endpoint.is_closed()) {
            Some(endpoint) => {
                self.run_resident_within(
                    "StatOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(self.stat_with(&endpoint, machine, path)),
                )
                .await?
            }
            None if self.me.get().is_some() => Err(msg::reach_needs_serve().into()),
            None => self.stat_of(machine, path).await,
        }
    }

    /// A ready embedded caller uses this node's endpoint. Explicit nodes
    /// which have never served keep their original one-shot transfer path.
    pub async fn pull_resident(
        &self,
        machine: &str,
        path: &str,
        dir: &Path,
    ) -> Result<(u64, PathBuf), String> {
        let _call =
            crate::khor_agent::runtime::enter_observer_for(self.root(), &self.agent_generation)?;
        let dir = std::path::absolute(dir).map_err(|error| error.to_string())?;
        self.run_resident_within(
            "Pull",
            ipc::DEADLINE_TRANSFER,
            Box::pin(async {
                match self.current_ears().filter(|endpoint| !endpoint.is_closed()) {
                    Some(endpoint) => self.pull_path_with(&endpoint, machine, path, &dir).await,
                    None if self.me.get().is_some() => Err(msg::reach_needs_serve().into()),
                    None => self.pull_path(machine, path, &dir).await,
                }
            }),
        )
        .await?
    }
}
