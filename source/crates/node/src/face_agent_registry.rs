//! The original registered-provider verbs, owned by the selected Node.
//! Native provider session IDs remain opaque and are never import row IDs.
use crate::{AgentAnswer, Node, SessionId, ipc};
use khor_catalog::msg;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};

#[cfg(all(test, target_os = "linux"))]
#[path = "face_agent_registry_tests.rs"]
mod tests;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    RegisterKnown { id: String },
    Seen { name: String },
    Ask { name: String },
    Resume { agent: String, session: String },
}

impl Request {
    pub(crate) fn deadline(&self) -> std::time::Duration {
        match self {
            Self::RegisterKnown { .. } | Self::Seen { .. } => ipc::DEADLINE_LOCAL,
            Self::Ask { .. } | Self::Resume { .. } => ipc::DEADLINE_FAR,
        }
    }

    fn is_read(&self) -> bool {
        matches!(self, Self::Seen { .. })
    }

    fn unfinished(&self, why: impl std::fmt::Display) -> String {
        match self {
            Self::Seen { .. } => why.to_string(),
            Self::Resume { .. } => msg::session_open_unconfirmed(why),
            _ => format!("{}: {why}", msg::storage_io_write_pending()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Registered,
    Seen { answer: Option<AgentAnswer> },
    Asked { answer: AgentAnswer },
    Resumed { session: SessionId },
}

impl Reply {
    pub fn registered(self) -> Result<(), String> {
        match self {
            Self::Registered => Ok(()),
            _ => Err(format!(
                "{}: {}",
                msg::storage_io_write_pending(),
                unexpected()
            )),
        }
    }
    pub fn seen(self) -> Result<Option<AgentAnswer>, String> {
        match self {
            Self::Seen { answer } => Ok(answer),
            _ => Err(unexpected()),
        }
    }
    pub fn asked(self) -> Result<AgentAnswer, String> {
        match self {
            Self::Asked { answer } => Ok(answer),
            _ => Err(format!(
                "{}: {}",
                msg::storage_io_write_pending(),
                unexpected()
            )),
        }
    }
    pub fn resumed(self) -> Result<SessionId, String> {
        match self {
            Self::Resumed { session } => Ok(session),
            _ => Err(msg::session_open_unconfirmed(unexpected())),
        }
    }
}

fn unexpected() -> String {
    msg::serve_non_answer("registered Agent result kind")
}

/// Explicit root/Node callers retain the original cold wait. Managed clients
/// use resident/on_resident directly and cannot enter this compatibility path.
pub async fn on(root: &Path, node: Option<&Arc<Node>>, request: Request) -> Result<Reply, String> {
    if let Some(node) = node {
        if node.resident_runtime.get().is_some() {
            return resident(node.clone(), request).await;
        }
        let node = node.clone();
        return tokio::task::spawn_blocking(move || execute_here(&node, request))
            .await
            .map_err(|error| error.to_string())?;
    }
    if let Some(reply) = on_resident(root, request.clone()).await? {
        return Ok(reply);
    }
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || execute_here(&Node::open(root)?, request))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn on_resident(root: &Path, request: Request) -> Result<Option<Reply>, String> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = (root, request);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let failure = request.clone();
        return match crate::link::face_agent_registry_on_resident(root, request)
            .await
            .map_err(|why| failure.unfinished(why))?
        {
            Some(ipc::Reply::FaceAgentRegistry { reply }) => Ok(Some(reply)),
            Some(ipc::Reply::Refused { why }) => Err(why),
            Some(_) => Err(failure.unfinished(unexpected())),
            None => Ok(None),
        };
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    Ok(None)
}

pub async fn resident(node: Arc<Node>, request: Request) -> Result<Reply, String> {
    node.require_serving()?;
    let owner = crate::face_io::Owner::node(node.clone())?;
    let budget = request.deadline();
    let failure = request.clone();
    owner
        .run(
            "FaceAgentRegistry",
            budget,
            Box::pin(async move {
                if request.is_read() {
                    return crate::face_reads::node_query(node, None, move |node| {
                        execute_here(node, request)
                    })
                    .await;
                }
                mutate(node, request).await
            }),
        )
        .await
        .map_err(|why| failure.unfinished(why))?
}

fn execute_here(node: &Node, request: Request) -> Result<Reply, String> {
    match request {
        Request::RegisterKnown { id } => {
            node.register_known_agent(&id, &id)?;
            Ok(Reply::Registered)
        }
        Request::Seen { name } => Ok(Reply::Seen {
            answer: node.agent_seen(&name)?,
        }),
        Request::Ask { name } => Ok(Reply::Asked {
            answer: node.refresh_agent_sessions(&name)?,
        }),
        Request::Resume { agent, session } => Ok(Reply::Resumed {
            session: node.resume_agent_session(&agent, &session)?,
        }),
    }
}

#[derive(Debug)]
enum WriteError {
    Refused(String),
    Unconfirmed,
}
impl From<String> for WriteError {
    fn from(why: String) -> Self {
        Self::Refused(why)
    }
}

// Once admitted, the original synchronous operation owns its generation and
// agent-files seat through its actual return, even if the result reader leaves.
async fn mutate(node: Arc<Node>, request: Request) -> Result<Reply, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    let runtime = owner.runtime();
    let physical_node = node.clone();
    let by = crate::deadline::current();
    let failure = request.clone();
    let task = runtime.spawn(Box::pin(async move {
        let work = node.storage_io.agent_files.write_with_result(
            move || {
                owner.check().map_err(WriteError::Refused)?;
                let result = execute_here(&physical_node, request).map_err(WriteError::Refused);
                drop(owner);
                result
            },
            || WriteError::Unconfirmed,
        );
        match by {
            Some(by) => crate::deadline::scope(by, work).await,
            None => work.await,
        }
    }));
    match crate::deadline::wait(by, task).await {
        Ok(Ok(Ok(reply))) => Ok(reply),
        Ok(Ok(Err(WriteError::Refused(why)))) => Err(why),
        Ok(Ok(Err(WriteError::Unconfirmed))) | Ok(Err(_)) | Err(_) => {
            Err(failure.unfinished("registered Agent result unavailable"))
        }
    }
}

pub(crate) fn decode_seat() -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static SEATS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    SEATS
        .try_acquire()
        .map_err(|_| msg::storage_io_busy().to_owned())
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    use ipc::reply_stream;
    static SEATS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let (mut reader, mut writer) = stream.into_split();
    ipc::lease::within(&mut reader, by, async {
        if !authenticated || by.is_none() {
            let why = if authenticated {
                "registered Agent request requires an IPC lease".to_owned()
            } else {
                msg::handoff_wrong_cookie().to_owned()
            };
            return reply_stream::refuse(reply_stream::REGISTRY, &mut writer, why).await;
        }
        let seat = match SEATS.try_acquire() {
            Ok(seat) => Arc::new(seat),
            Err(_) => {
                return reply_stream::refuse(
                    reply_stream::REGISTRY,
                    &mut writer,
                    msg::storage_io_busy().to_owned(),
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
                return reply_stream::refuse(reply_stream::REGISTRY, &mut writer, why).await;
            }
        };
        let reply = match resident(node.clone(), request).await {
            Ok(reply) => ipc::Reply::FaceAgentRegistry { reply },
            Err(why) => ipc::Reply::Refused { why },
        };
        reply_stream::send(
            &mut writer,
            reply_stream::REGISTRY,
            by,
            (node, seat.clone(), call.clone()),
            move |_| reply,
        )
        .await
    })
    .await
}
