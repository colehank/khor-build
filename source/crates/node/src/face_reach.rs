//! Reach observations and their display names come from the same owning Node.
//! This local IPC operation does not add a command to the Web surface.
use std::{path::Path, sync::Arc};

use khor_core::ReachView;
use serde::{Deserialize, Serialize};

use crate::{Node, deadline, ipc};

/// Keep the two existing callers' different name-read order and error policy.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum NamesAt {
    BeforeBestEffort,
    AfterRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceName {
    pub id: String,
    pub shown: String,
}
impl DeviceName {
    pub fn shown(&self) -> &str {
        &self.shown
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct View {
    pub view: ReachView,
    pub local: String,
    pub names: Vec<DeviceName>,
}

/// None means the advertised operation is absent and no probe was sent.
/// A lost, refused or oversized reply never authorizes another local Node.
pub async fn on_resident(
    root: &Path,
    host: &str,
    port: u16,
    names: NamesAt,
) -> Result<Option<View>, String> {
    if host.len() > crate::proto::MAX_FRAME - 512 {
        return Err("reach host exceeds the request size limit".into());
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        ipc::FACE_READ_REACH,
        ipc::Op::FaceReachProbe {
            host: host.to_owned(),
            port,
            names,
        },
    )
    .await?
    {
        Some(ipc::Reply::FaceReachProbe { view }) => return Ok(Some(view)),
        Some(ipc::Reply::Refused { why }) => return Err(why),
        Some(ipc::Reply::FaceReadTooLarge) => {
            return Err("reach observations exceed the response size limit".into());
        }
        Some(_) => return Err("resident returned another reach probe reply".into()),
        None => {}
    }
    let _ = (root, port, names);
    Ok(None)
}

async fn read_names(
    node: Arc<Node>,
    when: NamesAt,
    by: Option<tokio::time::Instant>,
) -> Result<Vec<DeviceName>, String> {
    fn names(node: &Node, when: NamesAt) -> Result<Vec<DeviceName>, String> {
        let devices = match when {
            NamesAt::BeforeBestEffort => node.devices().unwrap_or_default(),
            NamesAt::AfterRequired => node.devices()?,
        };
        Ok(devices
            .into_iter()
            .map(|device| {
                let shown = device.shown().to_owned();
                DeviceName {
                    id: device.id,
                    shown,
                }
            })
            .collect())
    }
    if node.resident_runtime.get().is_some() {
        let read = crate::face_reads::node_query(node, None, move |node| names(node, when));
        return match by {
            Some(by) => deadline::scope(by, read).await,
            None => read.await,
        };
    }
    crate::face_reads::bounded_query_until(by, move || names(&node, when)).await
}

/// Older residents retain the raw ReachProbe handoff; standalone callers
/// retain the original temporary endpoint and cold name-read wait.
pub async fn legacy(node: Arc<Node>, host: &str, port: u16, when: NamesAt) -> Result<View, String> {
    let by = deadline::earlier(None);
    let before = match when {
        NamesAt::BeforeBestEffort => Some(read_names(node.clone(), when, by).await?),
        NamesAt::AfterRequired => None,
    };
    let view = node.reach_probe(host, port).await?;
    let names = match before {
        Some(names) => names,
        None => read_names(node.clone(), when, by).await?,
    };
    Ok(View {
        view,
        local: node.device_str().to_owned(),
        names,
    })
}

/// Called by the existing authenticated handoff with its actual endpoint.
/// No self-IPC, temporary endpoint or new identity is created here.
pub(crate) async fn with_endpoint(
    node: Arc<Node>,
    endpoint: &iroh::Endpoint,
    host: &str,
    port: u16,
    when: NamesAt,
) -> Result<View, String> {
    // Reach keeps its own thirty seconds, clipped by the original handoff.
    // Do not apply the unrelated five-second read-model default.
    let by = deadline::earlier(Some(tokio::time::Instant::now() + ipc::DEADLINE_FAR));
    let before = match when {
        NamesAt::BeforeBestEffort => Some(read_names(node.clone(), when, by).await?),
        NamesAt::AfterRequired => None,
    };
    let view = node.reach_probe_with(endpoint, host, port).await?;
    let names = match before {
        Some(names) => names,
        None => read_names(node.clone(), when, by).await?,
    };
    Ok(View {
        view,
        local: node.device_str().to_owned(),
        names,
    })
}
