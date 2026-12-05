//! Conversation reads reconcile durable local work; they must use its owner.
use crate::Node;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use tokio::sync::Semaphore;
use ts_rs::TS;

mod wire;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_machine_log_tests.rs"]
mod tests;

static WORK: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);
static METADATA: Semaphore = Semaphore::const_new(1);
static METADATA_WAITING: Semaphore = Semaphore::const_new(8);

fn timed_out() -> String {
    "conversation log did not finish before its deadline".into()
}

async fn admit(
    work: &'static Semaphore,
    waiting: &'static Semaphore,
    by: Option<tokio::time::Instant>,
) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    let waiting = waiting
        .try_acquire()
        .map_err(|_| "too many pending conversation log reads")?;
    let permit = crate::deadline::wait(by, work.acquire())
        .await
        .map_err(|_| timed_out())?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    Ok(permit)
}

async fn blocking<T: Send + 'static>(
    work: &'static Semaphore,
    waiting: &'static Semaphore,
    by: Option<tokio::time::Instant>,
    owner: crate::face_io::Owner,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let permit = admit(work, waiting, by).await?;
    let receive = owner.spawn(by, move || {
        // Owner::spawn keeps queued cancellation and the actual runtime generation.
        let result = run();
        drop(permit);
        result
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| timed_out())?
        .map_err(|e| e.to_string())?
}

pub(crate) async fn metadata<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let by = crate::deadline::earlier(Some(
        tokio::time::Instant::now() + crate::ipc::DEADLINE_LOCAL,
    ));
    blocking(
        &METADATA,
        &METADATA_WAITING,
        by,
        crate::face_io::Owner::caller(),
        read,
    )
    .await
}

/// Validate and select an owner before any constructor or receipt repair.
pub async fn read(root: &Path, node: Option<&Arc<Node>>, id: &str) -> Result<MachineLog, String> {
    crate::wide::board(id)?;
    if let Some(node) = node {
        return resident(node.clone(), id.to_owned()).await;
    }
    if let Some(log) = on_resident(root, id).await? {
        return Ok(log);
    }
    let root = root.to_path_buf();
    let id = id.to_owned();
    // Final close fences even a legacy constructor. The actual job owns
    // admission through its completion or its discard from the blocking pool.
    let call = crate::khor_agent::runtime::enter_observer(&root)?;
    // Absent and older owners keep the original cold constructor/reconcile
    // path, with no new five-second ceiling on an admitted disk operation.
    blocking(
        &WORK,
        &WAITING,
        crate::deadline::earlier(None),
        crate::face_io::Owner::caller(),
        move || {
            let _call = call;
            original(&Node::open(root)?, &id)
        },
    )
    .await
}

/// A managed external client never enters the cold reconcile/constructor path.
pub async fn on_resident(root: &Path, id: &str) -> Result<Option<MachineLog>, String> {
    crate::wide::board(id)?;
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_machine_log_on_resident(root, id).await? {
        Some(crate::ipc::Reply::FaceMachineLog { log }) => return Ok(Some(log)),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(_) => return Err("resident returned another conversation log reply".into()),
        None => {}
    }
    let _ = (root, id);
    Ok(None)
}

pub async fn resident(node: Arc<Node>, id: String) -> Result<MachineLog, String> {
    crate::wide::board(&id)?;
    let owner = crate::face_io::Owner::node(node.clone())?;
    let legacy = if !owner.is_serving() {
        Some(crate::khor_agent::runtime::enter_observer(node.root())?)
    } else {
        None
    };
    let by = crate::deadline::earlier(Some(
        tokio::time::Instant::now() + crate::ipc::DEADLINE_SLOW,
    ));
    blocking(&WORK, &WAITING, by, owner, move || {
        let _legacy = legacy;
        original(&node, &id)
    })
    .await
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    id: String,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    wire::serve(node, stream, id, authenticated, by).await
}

pub(crate) async fn receive_reply(
    stream: &mut tokio::net::TcpStream,
) -> Result<crate::ipc::Reply, String> {
    wire::receive(stream).await
}

/// One message in a machine's conversation, shaped for painting. The
/// words and the order are the node's (`Node::log_faced`); this only
/// flattens the enum so a TS switch cannot invent a fourth arm.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChatMsgRow {
    pub id: String,
    #[ts(type = "number")]
    pub at_ms: i64,
    /// The sender's name at the time of writing — history must not
    /// rewrite itself on a later rename (`khor_sync::chat::Sender`).
    pub from: String,
    pub from_me: bool,
    pub text: Option<String>,
    pub files: Option<Vec<ChatFileRow>>,
    /// A body kind this build cannot read, by its kind name — said out
    /// loud rather than rendered as blank text (`MsgBody::Unknown`'s
    /// rule).
    pub unknown: Option<String>,
    pub retracted: bool,
    pub edited: bool,
    /// A file message's move as its receiver last wrote it
    /// (`khor_sync::chat::Fate`), the same on every device: `moving`,
    /// `landed`, `failed`, `stopped`; `None` until the receiver starts it.
    pub step: Option<String>,
    /// Bytes on the receiver so far.
    #[ts(type = "number")]
    pub moved: i64,
    /// Where each file landed on the receiver; empty until it has.
    pub landed: Vec<String>,
    /// Why the move failed, in the receiver's sentence.
    pub why: Option<String>,
    /// In the broadcast (`crate::wide`), the machines that have this
    /// file, out of `of` it was offered to; `None` elsewhere. In the
    /// broadcast `step`, `moved`, `landed` and `why` are **this
    /// machine's own** answer to the offer, and `None` in `step` on a
    /// machine that has not answered is 待接收.
    pub got: Option<u32>,
    pub of: Option<u32>,
    /// In the broadcast, the machine this one's copy was pulled from when
    /// that was not the sender but a machine that had it (BCAST-BRIEF's
    /// holder), by its shown name; `None` otherwise.
    pub via: Option<String>,
    /// The machines this message was pushed to (STORE-BRIEF phase 5), in
    /// the order named, each by **today's** name and with its own move.
    pub to: Vec<ChatTarget>,
    /// The words said with a files message; `None` otherwise.
    pub note: Option<String>,
    /// Whether this machine is one of `to`: its file comes by itself,
    /// nobody presses 接收.
    pub pushed: bool,
    pub command: Option<crate::CommandRecord>,
}

/// One machine a message was pushed to, as the bubble shows it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChatTarget {
    /// Its device id — what the `@机器` filter keys on.
    pub device: String,
    /// Its name as shown today (a rename shows the new name).
    pub name: String,
    /// The directory named there; `None` for its receive location.
    pub path: Option<String>,
    /// Its move of the files: `moving`, `landed`, `failed`, `stopped`;
    /// `None` before it has started (or for a line).
    pub step: Option<String>,
    pub why: Option<String>,
    pub landed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChatFileRow {
    pub name: String,
    #[ts(type = "number")]
    pub size: i64,
}

/// The whole conversation readout.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MachineLog {
    pub messages: Vec<ChatMsgRow>,
    /// Blocks that would not read — a missing slice of conversation
    /// the screen must be able to mention (`chat::ChannelLog`).
    #[ts(type = "number")]
    pub broken: u64,
}

/// Original read, reconciliation, ordering and presentation, with this Node.
pub(crate) fn original(n: &Node, id: &str) -> Result<MachineLog, String> {
    if n.hosts() {
        n.reconcile_agent()?;
    }
    let (mut log, faces) = n.wide_log(id)?;
    crate::console_receipts::reconcile(n.root(), n, &mut log.messages);
    let me = n.device_str().to_owned();
    let names: std::collections::HashMap<String, String> = n
        .devices()?
        .into_iter()
        .map(|d| (d.id.clone(), d.shown().to_owned()))
        .collect();
    let messages = log
        .messages
        .into_iter()
        .zip(faces)
        .map(|(m, face)| {
            let (text, files, unknown) = match m.body {
                crate::MsgBody::Text(t) => (Some(t), None, None),
                crate::MsgBody::Files(fs) => (
                    None,
                    Some(
                        fs.into_iter()
                            .map(|f| ChatFileRow {
                                name: f.name,
                                size: f.size,
                            })
                            .collect(),
                    ),
                    None,
                ),
                crate::MsgBody::Unknown(k) => (None, None, Some(k)),
            };
            let here = face.as_ref().and_then(|f| f.here.clone());
            let named = |id: &str| {
                names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.chars().take(8).collect())
            };
            let to: Vec<ChatTarget> =
                m.to.iter()
                    .map(|t| {
                        let fate = m.fates.get(&t.device);
                        ChatTarget {
                            device: t.device.clone(),
                            name: named(&t.device),
                            path: Some(t.path.clone()).filter(|p| !p.is_empty()),
                            step: fate.map(|f| f.step.key().to_owned()),
                            why: fate.map(|f| f.why.clone()).filter(|w| !w.is_empty()),
                            landed: fate.map(|f| f.landed.clone()).unwrap_or_default(),
                        }
                    })
                    .collect();
            let pushed = m.to.iter().any(|t| t.device == me);
            let via = here
                .as_ref()
                .filter(|f| !f.via.is_empty() && f.via != m.from.id)
                .map(|f| {
                    names
                        .get(&f.via)
                        .cloned()
                        .unwrap_or_else(|| f.via.chars().take(8).collect())
                });
            ChatMsgRow {
                at_ms: m.at,
                from_me: m.from.id == me,
                from: m.from.name,
                id: m.id,
                text,
                files,
                unknown,
                retracted: m.retracted,
                edited: m.edited,
                step: here.as_ref().map(|f| f.step.key().to_owned()),
                moved: here.as_ref().map_or(0, |f| f.moved),
                landed: here.as_ref().map(|f| f.landed.clone()).unwrap_or_default(),
                why: here
                    .as_ref()
                    .map(|f| f.why.clone())
                    .filter(|w| !w.is_empty()),
                got: face.as_ref().map(|f| f.got),
                of: face.as_ref().map(|f| f.of),
                via,
                to,
                note: Some(m.note).filter(|n| !n.is_empty()),
                pushed,
                command: m.command,
            }
        })
        .collect();
    Ok(MachineLog {
        messages,
        broken: log.broken as u64,
    })
}
