//! Local trust commands use the existing identity owner. No device protocol is
//! changed, and an unconfirmed local reply never authorizes another mutation.
use std::{path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::{Node, PendingRow, RootState, link::Left};

static WRITES: Semaphore = Semaphore::const_new(1);
static WRITE_WAITING: Semaphore = Semaphore::const_new(8);
static READS: Semaphore = Semaphore::const_new(4);
static READ_WAITING: Semaphore = Semaphore::const_new(8);
type Seat = Arc<SemaphorePermit<'static>>;

#[derive(Clone, Serialize, Deserialize)]
pub enum Action {
    Invite,
    Waiting,
    Approve { machine: String },
    RootWords { confirmation: Option<String> },
    Leave { name_typed: String },
    State,
    Pair { ticket: String },
    Revoke { machine: String },
    Recover { words: String },
    Init,
}

// The enclosing IPC enums are Debug: tickets and recovery words must never
// appear in their diagnostics, including malformed/unexpected reply errors.
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invite => "TrustInvite",
            Self::Waiting => "TrustWaiting",
            Self::Approve { .. } => "TrustApprove(..)",
            Self::RootWords { .. } => "TrustRootWords(..)",
            Self::Leave { .. } => "TrustLeave(..)",
            Self::State => "TrustState",
            Self::Pair { .. } => "TrustPair(..)",
            Self::Revoke { .. } => "TrustRevoke(..)",
            Self::Recover { .. } => "TrustRecover(..)",
            Self::Init => "TrustInit",
        })
    }
}
impl Action {
    pub fn is_read(&self) -> bool {
        // Waiting also sweeps decided notes, using the original Node method.
        // It does not issue a certificate or change membership.
        matches!(self, Self::Waiting | Self::State)
    }
    pub fn deadline(&self) -> std::time::Duration {
        match self {
            Self::Approve { .. } | Self::Revoke { .. } | Self::Leave { .. } | Self::Pair { .. } => {
                crate::ipc::DEADLINE_SLOW
            }
            _ => crate::ipc::DEADLINE_LOCAL,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Answer {
    Invitation {
        ticket: String,
    },
    Waiting {
        holds: bool,
        rows: Vec<PendingRow>,
    },
    Approved {
        name: String,
        seq: u64,
    },
    Words {
        words: String,
    },
    Left {
        left: Left,
        name: String,
    },
    State {
        state: RootState,
    },
    Paired {
        name: String,
        standing: String,
    },
    Revoked {
        name: String,
        seq: u64,
    },
    Recovered {
        root: String,
    },
    Initialized {
        root: String,
        count: usize,
        name: String,
    },
}
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invitation { .. } => "TrustInvitation(..)",
            Self::Waiting { .. } => "TrustWaiting(..)",
            Self::Approved { .. } => "TrustApproved(..)",
            Self::Words { .. } => "TrustWords(..)",
            Self::Left { .. } => "TrustLeft(..)",
            Self::State { .. } => "TrustState(..)",
            Self::Paired { .. } => "TrustPaired(..)",
            Self::Revoked { .. } => "TrustRevoked(..)",
            Self::Recovered { .. } => "TrustRecovered(..)",
            Self::Initialized { .. } => "TrustInitialized(..)",
        })
    }
}
pub fn unconfirmed(why: impl std::fmt::Display) -> String {
    khor_catalog::msg::trust_edit_unconfirmed(why)
}

/// None is selected only before sending: absent/older capability, oversized
/// request, or a bounded read model too large for the old IPC frame.
pub async fn on_resident(root: &Path, action: &Action) -> Result<Option<Answer>, String> {
    if matches!(action, Action::Pair { .. }) && crate::pause::is_on(root) {
        return Err(khor_catalog::msg::paired_while_paused().to_owned());
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        const ENVELOPE: usize = 256;
        if crate::proto::encode(action)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            let read = action.is_read();
            let reply = crate::link::face_trust_on_resident(root, || crate::ipc::Op::FaceTrust {
                action: action.clone(),
            })
            .await
            .map_err(|why| if read { why } else { unconfirmed(why) })?;
            return match reply {
                Some(crate::ipc::Reply::FaceTrust { answer }) => Ok(Some(answer)),
                Some(crate::ipc::Reply::Refused { why }) => Err(why),
                None => Ok(None),
                Some(crate::ipc::Reply::FaceReadTooLarge) if read => Ok(None),
                Some(_) => Err(unconfirmed("")),
            };
        }
    }
    Ok(None)
}

// Accepted trust work belongs to this node and endpoint through propagation
// and mandatory final persistence, independently of its caller's runtime.
struct Accepted {
    io: crate::face_io::Owner,
    node: Arc<Node>,
    endpoint: Option<Arc<iroh::Endpoint>>,
}
impl Accepted {
    fn new(node: Arc<Node>) -> Result<Self, String> {
        let io = crate::face_io::Owner::node(node.clone())?;
        let endpoint = if node.resident_runtime.get().is_some() {
            Some(node.resident_endpoint()?)
        } else {
            None
        };
        Ok(Self { io, node, endpoint })
    }
    async fn sync(&self) -> Result<Vec<(String, Result<String, String>)>, String> {
        let Some(endpoint) = &self.endpoint else {
            return Box::pin(self.node.sync_now()).await;
        };
        match self
            .node
            .handoff_operation(endpoint, crate::ipc::Op::SyncNow, None, None)
            .await
        {
            crate::ipc::Reply::Synced { outcomes } => Ok(outcomes),
            crate::ipc::Reply::Refused { why } => Err(why),
            _ => Err(khor_catalog::msg::serve_non_answer("resident sync reply")),
        }
    }
    async fn pair(self: &Arc<Self>, ticket: String) -> Result<String, String> {
        let Some(endpoint) = &self.endpoint else {
            return Box::pin(self.node.pair(&ticket)).await;
        };
        // Keep the existing paused refusal before decoding or sending a ticket.
        let physical = self.clone();
        let paused =
            crate::face_reads::bounded_query_until(crate::deadline::current(), move || {
                Ok(crate::pause::is_on(physical.node.root()))
            })
            .await?;
        if paused {
            return Err(khor_catalog::msg::paired_while_paused().to_owned());
        }
        match self
            .node
            .handoff_operation(endpoint, crate::ipc::Op::Pair { ticket }, None, None)
            .await
        {
            crate::ipc::Reply::Paired { name } => Ok(name),
            crate::ipc::Reply::Refused { why } => Err(why),
            _ => Err(unconfirmed("resident pair reply")),
        }
    }
}
async fn run<T: Send + 'static>(
    owner: Arc<Accepted>,
    by: Option<tokio::time::Instant>,
    read: bool,
    timed_out: String,
    job: std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send>>,
) -> Result<T, String> {
    let runtime = owner.io.runtime();
    let bounded = owner.endpoint.is_some();
    let task = runtime.spawn(Box::pin(async move {
        let result = match by {
            Some(by) => crate::deadline::scope(by, job).await,
            None => job.await,
        };
        drop(owner);
        result
    }));
    // Dropping this join handle stops only waiting. The accepted task and
    // every disk closure keep their own owner and physical admission.
    let joined = if bounded {
        crate::deadline::wait(by, task).await
    } else {
        Ok(task.await)
    };
    joined
        .map_err(|_| timed_out)?
        .map_err(|e| if read { e.to_string() } else { unconfirmed(e) })?
}

/// Explicit selected-owner sync uses the original boxed handoff operation,
/// without rediscovery, self-IPC, a temporary endpoint or another Node.
pub async fn sync_owned(node: Arc<Node>) -> Result<Vec<(String, Result<String, String>)>, String> {
    node.require_serving()?;
    let owner = Arc::new(Accepted::new(node)?);
    let by = owner.io.deadline(crate::ipc::DEADLINE_SLOW);
    let work = owner.clone();
    run(
        owner,
        by,
        true,
        khor_catalog::msg::serve_op_timed_out("SyncNow", crate::ipc::DEADLINE_SLOW.as_secs()),
        Box::pin(async move { work.sync().await }),
    )
    .await
}

pub async fn pair_owned(node: Arc<Node>, ticket: String) -> Result<String, String> {
    node.require_serving()?;
    let owner = Arc::new(Accepted::new(node)?);
    let by = owner.io.deadline(crate::ipc::DEADLINE_SLOW);
    let work = owner.clone();
    run(
        owner,
        by,
        false,
        unconfirmed(khor_catalog::msg::serve_op_timed_out(
            "Pair",
            crate::ipc::DEADLINE_SLOW.as_secs(),
        )),
        Box::pin(async move { work.pair(ticket).await }),
    )
    .await
}

async fn disk<T: Send + 'static>(
    node: Arc<Node>,
    seat: Seat,
    owner: Arc<Accepted>,
    work: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    owner
        .io
        .runtime()
        .spawn_blocking(move || {
            let _physical_owner = owner;
            // A cancelled receiver cannot release the actual filesystem work's
            // admission, or its Node. The accepted task also owns this same seat.
            let _seat = seat;
            work(&node)
        })
        .await
        .map_err(unconfirmed)?
}

/// One accepted mutation, including its best-effort propagation, has one owner.
/// Cancelling an admission waiter never starts a job; after admission the job survives a
/// lost caller until its original persistence sequence has actually finished.
pub async fn resident(node: Arc<Node>, action: Action) -> Result<Answer, String> {
    let owner = Arc::new(Accepted::new(node.clone())?);
    let by = owner.io.deadline(action.deadline());
    let read = action.is_read();
    let (work, queue) = if read {
        (&READS, &READ_WAITING)
    } else {
        (&WRITES, &WRITE_WAITING)
    };
    let waiting = queue
        .try_acquire()
        .map_err(|_| khor_catalog::msg::trust_edit_busy())?;
    let seat = crate::deadline::wait(by, work.acquire())
        .await
        .map_err(|_| khor_catalog::msg::trust_edit_busy())?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    let seat = Arc::new(seat);
    if owner.endpoint.is_some() {
        node.require_serving()?;
    }
    let work = owner.clone();
    let timed_out = if read {
        khor_catalog::msg::trust_edit_busy().to_owned()
    } else {
        unconfirmed("")
    };
    run(
        owner,
        by,
        read,
        timed_out,
        Box::pin(async move { execute(node, action, seat, work).await }),
    )
    .await
}

async fn execute(
    node: Arc<Node>,
    action: Action,
    seat: Seat,
    owner: Arc<Accepted>,
) -> Result<Answer, String> {
    let changed = !action.is_read();
    let answer = match action {
        Action::Approve { machine } => {
            let (name, seq) = disk(node.clone(), seat.clone(), owner.clone(), move |n| {
                n.approve_here(&machine)
            })
            .await?;
            let _ = Box::pin(owner.sync()).await;
            Answer::Approved { name, seq }
        }
        Action::Revoke { machine } => {
            let (name, seq) = disk(node.clone(), seat.clone(), owner.clone(), move |n| {
                n.revoke_here(&machine)
            })
            .await?;
            let _ = Box::pin(owner.sync()).await;
            Answer::Revoked { name, seq }
        }
        Action::Leave { name_typed } => {
            let others = disk(node.clone(), seat.clone(), owner.clone(), move |n| {
                n.leave_begin(&name_typed)
            })
            .await?;
            let outcomes = Box::pin(owner.sync()).await.unwrap_or_default();
            // Even if the caller's deadline expired during propagation, finish
            // the already accepted leave's mandatory local persistence.
            disk(node.clone(), seat.clone(), owner.clone(), move |n| {
                // The tombstone was already flushed. A final-phase refusal
                // cannot say that this request left the network unchanged.
                let left = n.leave_finish(others, outcomes).map_err(unconfirmed)?;
                Ok(Answer::Left {
                    left,
                    name: n.shown_name(),
                })
            })
            .await?
        }
        Action::Pair { ticket } => {
            // Reuse the existing resident Pair operation and its endpoint;
            // there is no second endpoint or second pairing implementation.
            let name = Box::pin(owner.pair(ticket)).await?;
            disk(node.clone(), seat.clone(), owner.clone(), move |n| {
                Ok(Answer::Paired {
                    name,
                    standing: n.standing_of(n.device_str()).key().to_owned(),
                })
            })
            .await?
        }
        action => {
            let endpoint = owner.endpoint.clone();
            disk(
                node.clone(),
                seat.clone(),
                owner.clone(),
                move |n| match action {
                    Action::Invite => match endpoint {
                        Some(endpoint) => n.invite_from_endpoint(&endpoint),
                        None => n.invite(),
                    }
                    .map(|ticket| Answer::Invitation { ticket }),
                    Action::Waiting => Ok(Answer::Waiting {
                        holds: n.holds_root(),
                        rows: n.pending()?,
                    }),
                    Action::State => Ok(Answer::State {
                        state: n.root_state(),
                    }),
                    Action::RootWords { confirmation } => {
                        let words = match confirmation {
                            Some(typed) => n.root_words_confirmed(&typed),
                            None => n.root_words(),
                        }?;
                        Ok(Answer::Words { words })
                    }
                    Action::Recover { words } => n
                        .root_recover(&words)
                        .map(|root| Answer::Recovered { root }),
                    Action::Init => {
                        let (root, count) = n.root_init()?;
                        Ok(Answer::Initialized {
                            root,
                            count,
                            name: n.shown_name(),
                        })
                    }
                    _ => unreachable!(),
                },
            )
            .await?
        }
    };
    if changed {
        node.note_session_change();
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "face_trust_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_trust_owner_tests.rs"]
mod owner_tests;
