//! Packaged foreground operations belong to their published resident.
//! The existing explicit-root APIs keep their standalone compatibility paths.
use crate::{Node, ipc};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::AsyncWriteExt;

#[derive(Serialize, Deserialize)]
pub enum Request {
    Devices,
    Sessions {
        mode: crate::list::Arrange,
    },
    Drafts,
    DraftEdit {
        revision: crate::DraftRevision,
        parents: Vec<String>,
    },
    SessionEdit {
        id: crate::SessionId,
        edit: crate::face_edits::SessionEdit,
    },
    DeviceEdit {
        edit: crate::face_edits::DeviceEdit,
    },
    AccountEdit {
        edit: crate::face_accounts::AccountEdit,
    },
    Network {
        action: crate::face_network::Action,
    },
    Trust {
        action: crate::face_trust::Action,
    },
    Journal {
        machine: String,
        minutes: u64,
    },
    Usage,
    Agents,
    Choices {
        machine: String,
    },
    Reach {
        host: String,
        port: u16,
        names: crate::face_reach::NamesAt,
    },
    Find {
        word: String,
    },
    DayStrips {
        cells: u32,
    },
    Load {
        machine: String,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    },
    Pair {
        ticket: String,
    },
    Sync,
}
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            self.kind()
                .map(|kind| kind.name())
                .unwrap_or("PublishedFace"),
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Family {
    Devices,
    Sessions,
    Drafts,
    DraftEdit,
    SessionEdit,
    DeviceEdit,
    AccountEdit,
    Network,
    Trust,
    Journal,
    Usage,
    Agents,
    Choices,
    Reach,
    Find,
    DayStrips,
    Load,
    Pair,
    Sync,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Budget {
    Local,
    Far,
    Slow,
}
/// The small authenticated header contains no user payload or credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kind {
    family: Family,
    budget: Budget,
}
impl Kind {
    pub(crate) fn minimum_version(self) -> u8 {
        1
    }
    pub(crate) fn name(self) -> &'static str {
        match self.family {
            Family::Devices => "FaceDevices",
            Family::Sessions => "FaceSessions",
            Family::Drafts => "FaceSessionDrafts",
            Family::DraftEdit => "FaceSessionDraftEdit",
            Family::SessionEdit => "FaceSessionEdit",
            Family::DeviceEdit => "FaceDeviceEdit",
            Family::AccountEdit => "FaceAccountEdit",
            Family::Network => "FaceNetwork",
            Family::Trust => "FaceTrust",
            Family::Journal => "FaceJournal",
            Family::Usage => "FaceUsage",
            Family::Agents => "FaceAgents",
            Family::Choices => "FaceChoices",
            Family::Reach => "FaceReachProbe",
            Family::Find => "FaceFind",
            Family::DayStrips => "FaceDayStrips",
            Family::Load => "LoadOn",
            Family::Pair => "Pair",
            Family::Sync => "SyncNow",
        }
    }
    pub(crate) fn deadline(self) -> Duration {
        match self.budget {
            Budget::Local => ipc::DEADLINE_LOCAL,
            Budget::Far => ipc::DEADLINE_FAR,
            Budget::Slow => ipc::DEADLINE_SLOW,
        }
    }
}
impl Request {
    pub(crate) fn kind(&self) -> Result<Kind, String> {
        let family = match self {
            Self::Devices => Family::Devices,
            Self::Sessions { .. } => Family::Sessions,
            Self::Drafts => Family::Drafts,
            Self::DraftEdit { .. } => Family::DraftEdit,
            Self::SessionEdit { .. } => Family::SessionEdit,
            Self::DeviceEdit { .. } => Family::DeviceEdit,
            Self::AccountEdit { .. } => Family::AccountEdit,
            Self::Network { .. } => Family::Network,
            Self::Trust { .. } => Family::Trust,
            Self::Journal { .. } => Family::Journal,
            Self::Usage => Family::Usage,
            Self::Agents => Family::Agents,
            Self::Choices { .. } => Family::Choices,
            Self::Reach { .. } => Family::Reach,
            Self::Find { .. } => Family::Find,
            Self::DayStrips { .. } => Family::DayStrips,
            Self::Load { .. } => Family::Load,
            Self::Pair { .. } => Family::Pair,
            Self::Sync => Family::Sync,
        };
        let deadline = match self {
            Self::Network { action } => action.deadline(),
            Self::Trust { action } => action.deadline(),
            Self::Load { .. } | Self::Reach { .. } => ipc::DEADLINE_FAR,
            Self::Pair { .. } | Self::Sync => ipc::DEADLINE_SLOW,
            _ => ipc::DEADLINE_LOCAL,
        };
        let budget = if deadline == ipc::DEADLINE_LOCAL {
            Budget::Local
        } else if deadline == ipc::DEADLINE_FAR {
            Budget::Far
        } else if deadline == ipc::DEADLINE_SLOW {
            Budget::Slow
        } else {
            return Err("unsupported published operation budget".into());
        };
        Ok(Kind { family, budget })
    }
    pub(crate) fn into_op(self) -> ipc::Op {
        match self {
            Self::Devices => ipc::Op::FaceDevices,
            Self::Sessions { mode } => ipc::Op::FaceSessions { mode },
            Self::Drafts => ipc::Op::FaceSessionDrafts,
            Self::DraftEdit { revision, parents } => {
                ipc::Op::FaceSessionDraftEdit { revision, parents }
            }
            Self::SessionEdit { id, edit } => ipc::Op::FaceSessionEdit { id, edit },
            Self::DeviceEdit { edit } => ipc::Op::FaceDeviceEdit { edit },
            Self::AccountEdit { edit } => ipc::Op::FaceAccountEdit { edit },
            Self::Network { action } => ipc::Op::FaceNetwork { action },
            Self::Trust { action } => ipc::Op::FaceTrust { action },
            Self::Journal { machine, minutes } => ipc::Op::FaceJournal { machine, minutes },
            Self::Usage => ipc::Op::FaceUsage,
            Self::Agents => ipc::Op::FaceAgents,
            Self::Choices { machine } => ipc::Op::FaceChoices { machine },
            Self::Reach { host, port, names } => ipc::Op::FaceReachProbe { host, port, names },
            Self::Find { word } => ipc::Op::FaceFind { word },
            Self::DayStrips { cells } => ipc::Op::FaceDayStrips { cells },
            Self::Load {
                machine,
                top,
                by,
                desc,
            } => ipc::Op::LoadOn {
                machine,
                top,
                by,
                desc,
            },
            Self::Pair { ticket } => ipc::Op::Pair { ticket },
            Self::Sync => ipc::Op::SyncNow,
        }
    }
}

pub(crate) type CallSeat = Arc<tokio::sync::SemaphorePermit<'static>>;

fn client_seats(kind: Kind) -> &'static tokio::sync::Semaphore {
    static LOCAL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    static LONG: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    if kind.deadline() == ipc::DEADLINE_LOCAL {
        &LOCAL
    } else {
        &LONG
    }
}
fn client_waiting(kind: Kind) -> &'static tokio::sync::Semaphore {
    static LOCAL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
    static LONG: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
    if kind.deadline() == ipc::DEADLINE_LOCAL {
        &LOCAL
    } else {
        &LONG
    }
}

pub async fn call(root: &Path, request: Request) -> Result<ipc::Reply, String> {
    let kind = request.kind()?;
    let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + kind.deadline()))
        .expect("a foreground operation has a deadline");
    let waiting = client_waiting(kind)
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())?;
    let seat = crate::deadline::wait(Some(by), client_seats(kind).acquire())
        .await
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let seat = Arc::new(seat);
    let work = crate::deadline::scope(
        by,
        crate::link::published_face_request(root, request, seat.clone()),
    );
    crate::deadline::wait(Some(by), Box::pin(work))
        .await
        .map_err(|_| {
            khor_catalog::msg::serve_op_timed_out(kind.name(), kind.deadline().as_secs())
        })?
}

pub(crate) async fn encode(request: Request, seat: CallSeat) -> Result<Vec<u8>, String> {
    let by = crate::deadline::current();
    let work = tokio::task::spawn_blocking(move || {
        let _physical_seat = seat;
        rmp_serde::to_vec_named(&request).map_err(|error| error.to_string())
    });
    crate::deadline::wait(by, work)
        .await
        .map_err(|_| "published request encoding deadline expired".to_owned())?
        .map_err(|error| error.to_string())?
}

pub(crate) fn decode_seat(kind: Kind) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static LOCAL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    static LONG: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let seats = if kind.deadline() == ipc::DEADLINE_LOCAL {
        &LOCAL
    } else {
        &LONG
    };
    seats
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())
}
fn response_seat(kind: Kind) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static LOCAL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    static LONG: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let seats = if kind.deadline() == ipc::DEADLINE_LOCAL {
        &LOCAL
    } else {
        &LONG
    };
    seats
        .try_acquire()
        .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())
}

pub(crate) async fn serve(
    node: Arc<Node>,
    ep: &iroh::Endpoint,
    stream: tokio::net::TcpStream,
    kind: Kind,
    bytes: u64,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    use ipc::{lease, reply_stream};
    let (mut reader, mut writer) = stream.into_split();
    let work = async {
        let admitted = if !authenticated {
            Err(khor_catalog::msg::handoff_wrong_cookie().to_owned())
        } else if by.is_none() || bytes == 0 {
            Err("published request requires a nonempty leased body".to_owned())
        } else {
            response_seat(kind).map(Arc::new).and_then(|seat| {
                node.require_serving()?;
                let call = crate::khor_agent::runtime::enter_observer_for(
                    node.root(),
                    &node.agent_generation,
                )?;
                Ok(Arc::new((node.clone(), seat, call)))
            })
        };
        let held = match admitted {
            Ok(held) => held,
            Err(why) => {
                writer
                    .write_u8(ipc::SAVE_BODY_REFUSED)
                    .await
                    .map_err(|error| error.to_string())?;
                return reply_stream::refuse(reply_stream::PUBLISHED, &mut writer, why).await;
            }
        };
        writer
            .write_u8(ipc::SAVE_BODY_READY)
            .await
            .map_err(|error| error.to_string())?;
        let decoded =
            reply_stream::receive_body::<Request, _>(&mut reader, bytes, by, held.clone()).await;
        let request = match decoded {
            Ok(request) if request.kind()? == kind => request,
            Ok(_) => {
                return reply_stream::refuse(
                    reply_stream::PUBLISHED,
                    &mut writer,
                    "published body does not match its operation budget".into(),
                )
                .await;
            }
            Err(why) => {
                return reply_stream::refuse(reply_stream::PUBLISHED, &mut writer, why).await;
            }
        };
        lease::within(&mut reader, by, async {
            // Reuse the existing dispatcher, domain admission, write completion
            // and timeout classification. No legacy constructor or second owner.
            let reply = match node.require_serving() {
                Ok(()) => {
                    Box::pin(node.run_handoff_within(ep, request.into_op(), None, None)).await
                }
                Err(why) => ipc::Reply::Refused { why },
            };
            reply_stream::send(
                &mut writer,
                reply_stream::PUBLISHED,
                by,
                held.clone(),
                move |_| reply,
            )
            .await
        })
        .await
    };
    crate::deadline::wait(by, Box::pin(work))
        .await
        .map_err(|_| "published request deadline expired".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc as blocking,
    };
    use tokio::io::AsyncWriteExt;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn a_complete_request_body_does_not_need_the_callers_half_close() {
        let rt = runtime();
        rt.block_on(async {
            let bytes = rmp_serde::to_vec_named(&Request::Drafts).unwrap();
            let (mut sender, mut reader) = tokio::io::duplex(128);
            sender.write_all(&bytes).await.unwrap();
            let decoded = tokio::time::timeout(
                Duration::from_secs(5),
                ipc::reply_stream::receive_body::<Request, _>(
                    &mut reader,
                    bytes.len() as u64,
                    None,
                    (),
                ),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(matches!(decoded, Request::Drafts));
            // Sender remains open while the server begins producing its reply.
            drop(sender);
        });
    }

    #[test]
    fn trailing_request_bytes_cannot_execute_a_decoded_prefix() {
        let rt = runtime();
        rt.block_on(async {
            let mut bytes = rmp_serde::to_vec_named(&Request::Drafts).unwrap();
            bytes.push(0xc0);
            let (mut sender, mut reader) = tokio::io::duplex(128);
            sender.write_all(&bytes).await.unwrap();
            let result = ipc::reply_stream::receive_body::<Request, _>(
                &mut reader,
                bytes.len() as u64,
                None,
                (),
            )
            .await;
            assert!(result.is_err());
        });
    }

    #[test]
    fn truncated_request_bodies_cannot_return_a_partial_operation() {
        let rt = runtime();
        rt.block_on(async {
            let bytes = rmp_serde::to_vec_named(&Request::Pair {
                ticket: "private-fixture-ticket".into(),
            })
            .unwrap();
            let (mut sender, mut reader) = tokio::io::duplex(128);
            sender.write_all(&bytes[..bytes.len() - 1]).await.unwrap();
            sender.shutdown().await.unwrap();
            let result = ipc::reply_stream::receive_body::<Request, _>(
                &mut reader,
                bytes.len() as u64,
                None,
                (),
            )
            .await;
            assert!(result.is_err());
        });
    }

    struct DecodeGate {
        entered: blocking::Sender<()>,
        release: blocking::Receiver<()>,
    }
    fn decode_gate() -> &'static Mutex<Option<DecodeGate>> {
        static GATE: OnceLock<Mutex<Option<DecodeGate>>> = OnceLock::new();
        GATE.get_or_init(|| Mutex::new(None))
    }
    struct BlockedDecode;
    impl<'de> Deserialize<'de> for BlockedDecode {
        fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
            let _ = serde::de::IgnoredAny::deserialize(de)?;
            let gate = decode_gate().lock().unwrap().take().unwrap();
            gate.entered.send(()).unwrap();
            gate.release
                .recv_timeout(Duration::from_secs(5))
                .map_err(serde::de::Error::custom)?;
            Ok(Self)
        }
    }
    struct PhysicalOwner {
        released: Arc<AtomicBool>,
        ended: blocking::Sender<()>,
    }
    impl Drop for PhysicalOwner {
        fn drop(&mut self) {
            self.released.store(true, Ordering::SeqCst);
            let _ = self.ended.send(());
        }
    }
    struct ReleaseDecode(Option<blocking::Sender<()>>);
    impl Drop for ReleaseDecode {
        fn drop(&mut self) {
            if let Some(send) = self.0.take() {
                let _ = send.send(());
            }
        }
    }

    #[test]
    fn cancelling_the_wait_does_not_release_a_physically_blocked_decoder_owner() {
        let rt = runtime();
        let (entered, did_enter) = blocking::channel();
        let (release, wait) = blocking::channel();
        *decode_gate().lock().unwrap() = Some(DecodeGate {
            entered,
            release: wait,
        });
        let release = ReleaseDecode(Some(release));
        let released = Arc::new(AtomicBool::new(false));
        let (ended, did_end) = blocking::channel();
        let owner = PhysicalOwner {
            released: released.clone(),
            ended,
        };
        let (mut sender, mut reader) = tokio::io::duplex(16);
        rt.block_on(sender.write_all(&[0xc0])).unwrap();
        let work = rt.spawn(async move {
            ipc::reply_stream::receive_body::<BlockedDecode, _>(&mut reader, 1, None, owner).await
        });
        did_enter.recv_timeout(Duration::from_secs(5)).unwrap();
        work.abort();
        assert!(rt.block_on(work).err().unwrap().is_cancelled());
        assert!(!released.load(Ordering::SeqCst));
        drop(release);
        did_end.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn request_diagnostics_omit_tickets_keys_and_draft_text() {
        let secret = "private-not-for-diagnostics";
        let requests = [
            Request::Pair {
                ticket: secret.into(),
            },
            Request::DraftEdit {
                revision: crate::DraftRevision {
                    id: "fixture".into(),
                    key: "gui:fixture".into(),
                    text: secret.into(),
                    at_ms: 1,
                },
                parents: Vec::new(),
            },
        ];
        for request in requests {
            assert!(!format!("{request:?}").contains(secret));
        }
    }
}
