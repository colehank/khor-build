//! Metadata edits from local faces. The node owns writes and their events.

use std::{path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::{Node, SeenMessage, SessionId};

static SESSION_EDITS: Semaphore = Semaphore::const_new(1);
static SESSION_WAITING: Semaphore = Semaphore::const_new(8);
static DEVICE_EDITS: Semaphore = Semaphore::const_new(1);
static DEVICE_WAITING: Semaphore = Semaphore::const_new(8);
static PLACE_EDITS: Semaphore = Semaphore::const_new(1);
static PLACE_WAITING: Semaphore = Semaphore::const_new(8);

#[cfg(all(test, target_os = "linux"))]
#[path = "face_edits_owner_tests.rs"]
mod owner_tests;

/// Automatic legacy adoption is independent of the screen's local tabs. It
/// shares the existing place-write seat, uses the original migration body,
/// and runs at most once successfully for this actual Node generation.
pub fn start_place_pin_migration(node: Arc<Node>) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    node.require_serving()?;
    let runtime = node
        .resident_runtime
        .get()
        .cloned()
        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?;
    if node
        .legacy_place_pins
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    struct Migration {
        node: Arc<Node>,
        complete: bool,
    }
    impl Drop for Migration {
        fn drop(&mut self) {
            self.node
                .legacy_place_pins
                .store(if self.complete { 2 } else { 0 }, Ordering::Release);
        }
    }
    let migration = Migration {
        node,
        complete: false,
    };
    let waiting = PLACE_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::place_edit_busy())?;
    let by = crate::deadline::current();
    let worker = runtime.clone();
    runtime.spawn(async move {
        let mut migration = migration;
        let Ok(Ok(seat)) = crate::deadline::wait(by, PLACE_EDITS.acquire()).await else {
            return;
        };
        drop(waiting);
        let node = &migration.node;
        if node.require_serving().is_err() || crate::deadline::expired(by) {
            return;
        }
        let Ok(call) =
            crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)
        else {
            return;
        };
        worker.spawn_blocking(move || {
            // Even a cancelled outer task cannot release the physical write's
            // role, seat or once marker before the original operation returns.
            let _physical_owner = (seat, call);
            let node = &migration.node;
            if node.require_serving().is_err() || crate::deadline::expired(by) {
                return;
            }
            migration.complete = node.migrate_place_pins().is_ok();
        });
    });
    Ok(())
}

/// Older nodes keep their original local cache without being sent an unknown
/// write. No cold fallback and no replay onto a different published generation.
pub async fn migrate_place_pins_on_resident(root: &Path) -> Result<bool, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    return crate::link::migrate_place_pins_on_resident(root).await;
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = root;
        Ok(false)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PlaceEdit {
    WorkspaceAdd {
        machine: String,
        path: String,
    },
    WorkspaceRemove {
        device: String,
        path: String,
    },
    WorkspacePin {
        device: String,
        path: String,
        on: bool,
    },
    Visit {
        kind: String,
        machine: String,
        place: String,
        session: Option<String>,
    },
    Forget {
        kind: String,
        machine: String,
        place: String,
    },
    ForgetByDevice {
        kind: String,
        device: String,
        place: String,
    },
}

impl PlaceEdit {
    pub fn deadline(&self) -> std::time::Duration {
        match self {
            Self::WorkspaceAdd { .. } => crate::ipc::DEADLINE_FAR,
            _ => crate::ipc::DEADLINE_LOCAL,
        }
    }

    fn apply(&self, node: &Node, runtime: &tokio::runtime::Handle) -> Result<(), String> {
        let kind = |word: &str| {
            crate::PlaceKind::parse(word).ok_or_else(|| format!("no such place kind: {word}"))
        };
        match self {
            Self::WorkspaceAdd { machine, path } => runtime.block_on(node.ws_add(machine, path)),
            Self::WorkspaceRemove { device, path } => node.ws_rm(device, path),
            Self::WorkspacePin { device, path, on } => node.ws_pin(device, path, *on),
            Self::Visit {
                kind: word,
                machine,
                place,
                session,
            } => node.recent_visit_from(kind(word)?, machine, place, session.as_deref()),
            Self::Forget {
                kind: word,
                machine,
                place,
            } => node.forget_recent(kind(word)?, machine, place),
            Self::ForgetByDevice {
                kind: word,
                device,
                place,
            } => node.forget_recent_by_device(kind(word)?, device, place),
        }
    }
}

pub async fn place(root: &Path, edit: PlaceEdit) -> Result<(), String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        // Preserve large legacy requests before any bytes are sent. An
        // unanswered dispatched write never becomes another local write.
        const ENVELOPE: usize = 256;
        if crate::proto::encode(&edit)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            let reply = crate::link::face_place_edit_on_resident(root, || {
                crate::ipc::Op::FacePlaceEdit { edit: edit.clone() }
            })
            .await
            .map_err(khor_catalog::msg::place_edit_unconfirmed)?;
            match reply {
                Some(crate::ipc::Reply::FacePlaceEdited) => return Ok(()),
                Some(crate::ipc::Reply::Refused { why }) => return Err(why),
                Some(_) => return Err(khor_catalog::msg::place_edit_unconfirmed("")),
                None => {}
            }
        }
    }
    let root = root.to_path_buf();
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || edit.apply(&Node::open(root)?, &runtime))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_place(node: Arc<Node>, edit: PlaceEdit) -> Result<(), String> {
    let worker = crate::face_io::Owner::node(node.clone())?;
    let by = worker.deadline(edit.deadline());
    let waiting = PLACE_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::place_edit_busy())?;
    let permit = crate::deadline::wait(by, PLACE_EDITS.acquire())
        .await
        .map_err(|_| khor_catalog::msg::place_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let work_runtime = worker.runtime();
    let receive = worker.spawn(by, move || {
        // Admission and this generation follow the actual write after cancellation.
        let _physical_owner = permit;
        edit.apply(&node, &work_runtime)?;
        node.note_session_change();
        Ok(())
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| khor_catalog::msg::place_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DeviceEdit {
    Pin { machine: String, on: bool },
    Watch { machine: String, paths: Vec<String> },
    ReceiveDir { machine: String, dir: String },
    Forget { machine: String },
    Rename { id: String, name: String },
    Pause { machine: String, on: bool },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum DeviceEdited {
    Changed,
    Text(String),
    Paths(Vec<String>),
}

impl DeviceEdited {
    pub fn into_changed(self) -> Result<(), String> {
        match self {
            Self::Changed => Ok(()),
            _ => Err(khor_catalog::msg::device_edit_unconfirmed("")),
        }
    }
    pub fn into_text(self) -> Result<String, String> {
        match self {
            Self::Text(name) => Ok(name),
            _ => Err(khor_catalog::msg::device_edit_unconfirmed("")),
        }
    }
    pub fn into_paths(self) -> Result<Vec<String>, String> {
        match self {
            Self::Paths(paths) => Ok(paths),
            _ => Err(khor_catalog::msg::device_edit_unconfirmed("")),
        }
    }
}

impl DeviceEdit {
    fn apply(&self, node: &Node) -> Result<DeviceEdited, String> {
        match self {
            Self::Pin { machine, on } => node
                .pin_device(machine, *on)
                .map(|()| DeviceEdited::Changed),
            Self::Watch { machine, paths } => {
                node.set_watch(machine, paths).map(DeviceEdited::Paths)
            }
            Self::ReceiveDir { machine, dir } => {
                node.set_receive_dir(machine, dir).map(DeviceEdited::Text)
            }
            Self::Forget { machine } => node.forget_device(machine).map(DeviceEdited::Text),
            Self::Rename { id, name } => node.rename_machine(id, name).map(DeviceEdited::Text),
            Self::Pause { machine, on } => node
                .set_machine_paused(machine, *on)
                .map(DeviceEdited::Text),
        }
    }
}

pub async fn device(root: &Path, edit: DeviceEdit) -> Result<DeviceEdited, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        // Preserve the existing large-list compatibility path before sending
        // any bytes. A dispatched write never falls back after a lost reply.
        const ENVELOPE: usize = 256;
        if crate::proto::encode(&edit)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            let reply = crate::link::face_device_edit_on_resident(root, || {
                crate::ipc::Op::FaceDeviceEdit { edit: edit.clone() }
            })
            .await
            .map_err(khor_catalog::msg::device_edit_unconfirmed)?;
            match reply {
                Some(crate::ipc::Reply::FaceDeviceEdited { result }) => return Ok(result),
                Some(crate::ipc::Reply::Refused { why }) => return Err(why),
                Some(_) => return Err(khor_catalog::msg::device_edit_unconfirmed("")),
                None => {}
            }
        }
    }
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || edit.apply(&Node::open(root)?))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_device(node: Arc<Node>, edit: DeviceEdit) -> Result<DeviceEdited, String> {
    let worker = crate::face_io::Owner::node(node.clone())?;
    let by = worker.deadline(crate::ipc::DEADLINE_LOCAL);
    let waiting = DEVICE_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::device_edit_busy())?;
    let permit = crate::deadline::wait(by, DEVICE_EDITS.acquire())
        .await
        .map_err(|_| khor_catalog::msg::device_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let receive = worker.spawn(by, move || {
        // A timed-out client cannot release the slot of a still-running write.
        let _permit = permit;
        let result = edit.apply(&node)?;
        node.note_session_change();
        Ok(result)
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| khor_catalog::msg::device_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SessionEdit {
    Pin(bool),
    Rename(String),
    Seen(Option<i64>),
    SeenSnapshot(Vec<SeenMessage>),
}

impl SessionEdit {
    fn apply(&self, node: &Node, session: &SessionId) -> Result<(), String> {
        match self {
            Self::Pin(on) => node.pin_session(session, *on),
            Self::Rename(title) => node.rename_session(session, title),
            Self::Seen(Some(at)) => node.seen_through(session, *at),
            Self::Seen(None) => node.seen(session),
            Self::SeenSnapshot(messages) => node.seen_snapshot(session, messages),
        }
    }
}

pub async fn session(root: &Path, id: SessionId, edit: SessionEdit) -> Result<(), String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::{ipc, proto};

        // Older installs accepted lists of any size in-process. Keep that
        // path when the request cannot fit, before sending any bytes.
        const ENVELOPE: usize = 256;
        let payload = id.0.len().saturating_add(proto::encode(&edit)?.len());
        if payload <= proto::MAX_FRAME - ENVELOPE {
            let reply = crate::link::face_edit_on_resident(root, || ipc::Op::FaceSessionEdit {
                id: id.clone(),
                edit: edit.clone(),
            })
            .await
            .map_err(khor_catalog::msg::session_edit_unconfirmed)?;
            match reply {
                Some(ipc::Reply::FaceSessionEdited) => return Ok(()),
                Some(ipc::Reply::Refused { why }) => return Err(why),
                Some(_) => {
                    return Err(khor_catalog::msg::session_edit_unconfirmed(
                        "unexpected resident reply",
                    ));
                }
                None => {}
            }
        }
    }
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || edit.apply(&Node::open(root)?, &id))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_session(
    node: Arc<Node>,
    id: SessionId,
    edit: SessionEdit,
) -> Result<(), String> {
    let worker = crate::face_io::Owner::node(node.clone())?;
    let by = worker.deadline(crate::ipc::DEADLINE_LOCAL);
    let waiting = SESSION_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())?;
    let permit = crate::deadline::wait(by, SESSION_EDITS.acquire())
        .await
        .map_err(|_| khor_catalog::msg::session_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let receive = worker.spawn(by, move || {
        // Once work starts, it owns the write slot even if the caller leaves.
        let _permit = permit;
        edit.apply(&node, &id)
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| khor_catalog::msg::session_edit_unconfirmed(""))?
        .map_err(|error| error.to_string())?
}
