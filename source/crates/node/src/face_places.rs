//! Workspace and recent-place read models, owned by the resident node.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use crate::ipc;
use crate::{Node, PlaceKind, face_reads::collect_on_worker};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use ts_rs::TS;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_places_stream_tests.rs"]
mod stream_tests;

/// Full read models for current residents. The original framed operations
/// remain available to old clients and explicit cold facades.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Workspaces,
    Recents { kind: String, limit: usize },
}

pub(crate) async fn on_resident(
    root: &Path,
    request: Request,
) -> Result<Option<crate::ipc::Reply>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    return crate::link::face_places_on_resident(root, request).await;
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, request);
        Ok(None)
    }
}

async fn read(node: Arc<Node>, request: Request) -> Result<crate::ipc::Reply, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    owner
        .run(
            "FacePlacesRead",
            crate::ipc::DEADLINE_LOCAL,
            Box::pin(async move {
                match request {
                    Request::Workspaces => Ok(crate::ipc::Reply::FaceWorkspaces {
                        rows: resident_workspaces(node).await?,
                    }),
                    Request::Recents { kind, limit } => {
                        let kind = PlaceKind::parse(&kind)
                            .ok_or_else(|| format!("no such place kind: {kind}"))?;
                        Ok(crate::ipc::Reply::FaceRecents {
                            rows: resident_recents(node, kind, limit).await?,
                        })
                    }
                }
            }),
        )
        .await?
}

pub(crate) fn decode_seat() -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static SEATS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    SEATS
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    use crate::ipc::{lease, reply_stream};
    static SEATS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let (mut reader, mut writer) = stream.into_split();
    lease::within(&mut reader, by, async {
        if !authenticated || by.is_none() {
            let why = if authenticated {
                "place list request requires an IPC lease".to_owned()
            } else {
                khor_catalog::msg::handoff_wrong_cookie().to_owned()
            };
            return reply_stream::refuse(reply_stream::PLACES, &mut writer, why).await;
        }
        let seat = match SEATS.try_acquire() {
            Ok(seat) => Arc::new(seat),
            Err(_) => {
                return reply_stream::refuse(
                    reply_stream::PLACES,
                    &mut writer,
                    khor_catalog::msg::storage_io_busy().to_owned(),
                )
                .await;
            }
        };
        let call = match crate::khor_agent::runtime::enter_observer_for(
            node.root(),
            &node.agent_generation,
        ) {
            Ok(call) => Arc::new(call),
            Err(why) => {
                return reply_stream::refuse(reply_stream::PLACES, &mut writer, why).await;
            }
        };
        let reply = match read(node.clone(), request).await {
            Ok(reply) => reply,
            Err(why) => crate::ipc::Reply::Refused { why },
        };
        reply_stream::send(
            &mut writer,
            reply_stream::PLACES,
            by,
            (node, seat.clone(), call.clone()),
            move |_| reply,
        )
        .await
    })
    .await
}

/// One place, with the machine's current name looked up here — the
/// record is keyed by device id (`khor_sync::recents`). A machine that
/// left the table gets a short hex display name; dismissal uses the
/// full `device` identity, independently of that display name.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecentRow {
    pub device: String,
    pub name: String,
    /// The absolute path, or the URL.
    pub place: String,
    /// ms; `number` on the TS side, for `SessionRow::at_ms`'s reason.
    #[ts(type = "number")]
    pub at_ms: i64,
    /// The session it was last visited from, where one was said — the
    /// 附栏's slice (UX-37 §1); `null` when none was.
    pub session: Option<String>,
}

/// One workspace: a directory on a machine, and whether it leads the
/// list.
///
/// **No `shown` (the `~`-spelled path) and no session count.** The row
/// prints `machine:path` because that pair *is* the identity, and a
/// count of vendor records was a number from the derived list that
/// nothing here derives any more.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WorkspaceRow {
    /// The machine's id, hex.
    pub device: String,
    /// That machine's current display name, empty when the device table
    /// has no row for it — the row is still shown, and still removable
    /// (`khor_node::workspace::WorkspaceInfo`).
    pub machine: String,
    /// Absolute, on that machine.
    pub path: String,
    /// The path's last component.
    pub name: String,
    pub pinned: bool,
    /// **The row's facts** (round NET-8, UX-15), as the machine holding
    /// the files keeps them (`khor_core::WorkspaceFact`): its own
    /// resident's for this machine, the last round's for another. All
    /// absent when that machine has not said yet — an older khor never
    /// does — and the row leaves those slots empty.
    ///
    /// The branch; `None` for a plain folder (and a detached HEAD).
    pub branch: Option<String>,
    /// Files that differ from HEAD, untracked included; `None` for a
    /// plain folder.
    pub changed: Option<u32>,
    /// `changed` stopped at the status walk's cap: say 「N+」.
    pub changed_capped: bool,
    /// When the tree last changed, ms since the epoch.
    #[ts(type = "number | null")]
    pub changed_ms: Option<i64>,
    /// The checkout's git segment, HEAD's subject and how long it has
    /// held (UX-48, `khor_core::GitSegment`); `None` for a plain folder
    /// and before that machine has said.
    pub git: Option<khor_core::GitSegment>,
    /// A plain folder's most recently modified file and when it changed
    /// (UX-48, `khor_core::NewestFile`): the row's second line and its
    /// bottom-right. `None` for a checkout, a folder with no file, and
    /// before that machine has said.
    pub newest: Option<khor_core::NewestFile>,
}

pub async fn workspaces(root: &Path) -> Result<Vec<WorkspaceRow>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(root, ipc::FACE_READ_PLACES, ipc::Op::FaceWorkspaces)
        .await?
    {
        Some(ipc::Reply::FaceWorkspaces { rows }) => return Ok(rows),
        Some(ipc::Reply::Refused { why }) => return Err(why),
        None | Some(ipc::Reply::FaceReadTooLarge) => {}
        Some(_) => return Err("resident returned another workspace list reply".into()),
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    resident_workspaces(node).await
}

pub async fn recents(root: &Path, kind: PlaceKind, limit: usize) -> Result<Vec<RecentRow>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        ipc::FACE_READ_PLACES,
        ipc::Op::FaceRecents {
            kind: kind.as_str().to_owned(),
            limit,
        },
    )
    .await?
    {
        Some(ipc::Reply::FaceRecents { rows }) => return Ok(rows),
        Some(ipc::Reply::Refused { why }) => return Err(why),
        None | Some(ipc::Reply::FaceReadTooLarge) => {}
        Some(_) => return Err("resident returned another recent list reply".into()),
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    resident_recents(node, kind, limit).await
}

pub async fn resident_workspaces(node: Arc<Node>) -> Result<Vec<WorkspaceRow>, String> {
    collect_for_node(node, workspace_rows).await
}

pub async fn resident_recents(
    node: Arc<Node>,
    kind: PlaceKind,
    limit: usize,
) -> Result<Vec<RecentRow>, String> {
    collect_for_node(node, move |node| recent_rows(node, kind, limit)).await
}

async fn collect_for_node<T: Send + 'static>(
    node: Arc<Node>,
    read: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    if node.resident_runtime.get().is_some() {
        // Share the resident's existing four physical/eight waiting read
        // positions and skip abandoned scans before they actually start.
        return crate::face_reads::node_query(node, None, read).await;
    }
    // Explicit cold readers keep their original standalone path.
    collect_on_worker(move || read(&node)).await
}

fn recent_rows(n: &Node, kind: PlaceKind, limit: usize) -> Result<Vec<RecentRow>, String> {
    let devices = n.devices()?;
    Ok(n.recents(kind, limit)?
        .into_iter()
        .map(|p| RecentRow {
            name: devices
                .iter()
                .find(|d| d.id == p.machine)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| p.machine.chars().take(8).collect()),
            device: p.machine,
            place: p.place,
            at_ms: p.at_ms,
            session: p.session,
        })
        .collect())
}

fn workspace_rows(n: &Node) -> Result<Vec<WorkspaceRow>, String> {
    // One facts file per machine, read once for all its rows.
    let mut facts: std::collections::HashMap<String, Vec<khor_core::WorkspaceFact>> =
        Default::default();
    Ok(n.workspaces()?
        .into_iter()
        .map(|w| {
            let known = facts
                .entry(w.device.clone())
                .or_insert_with(|| n.workspace_facts_of(&w.device))
                .iter()
                .find(|f| f.path == w.path)
                .cloned();
            WorkspaceRow {
                branch: known.as_ref().and_then(|f| f.branch.clone()),
                changed: known.as_ref().and_then(|f| f.changed),
                changed_capped: known.as_ref().is_some_and(|f| f.changed_capped),
                changed_ms: known.as_ref().map(|f| f.changed_ms).filter(|&t| t > 0),
                git: known.as_ref().and_then(|f| f.git.clone()),
                newest: known.as_ref().and_then(|f| f.newest.clone()),
                device: w.device,
                machine: w.machine,
                path: w.path,
                name: w.name,
                pinned: w.pinned,
            }
        })
        .collect())
}
