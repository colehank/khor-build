//! A resident owns admission and physical console work. The command crate
//! installs its executor without making the node depend on a CLI or GUI.
use crate::{Node, deadline, ipc};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::{Semaphore, oneshot};

static WORK: Semaphore = Semaphore::const_new(4);
static WAITING: Semaphore = Semaphore::const_new(8);
// Keep at most the original four workers plus eight waiters' acknowledgments
// outside the retiring service JoinSet. This adds no physical work capacity.
static REPLIES: Semaphore = Semaphore::const_new(12);

pub(crate) fn reply_permit() -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    REPLIES
        .try_acquire()
        .map_err(|_| "ResourceLimit".to_owned())
}

pub(crate) async fn serve_reply(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    by: Option<tokio::time::Instant>,
    _permit: tokio::sync::SemaphorePermit<'static>,
) -> Result<(), String> {
    reply(stream, by, async move {
        match resident(node, request).await {
            Ok(id) => ipc::Reply::ConsoleSubmitted { id },
            Err(why) => ipc::Reply::Refused { why },
        }
    })
    .await
}
pub(crate) async fn refuse(
    stream: tokio::net::TcpStream,
    by: Option<tokio::time::Instant>,
    why: String,
) -> Result<(), String> {
    reply(stream, by, async { ipc::Reply::Refused { why } }).await
}
async fn reply(
    stream: tokio::net::TcpStream,
    by: Option<tokio::time::Instant>,
    operation: impl std::future::Future<Output = ipc::Reply>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    // The same half-second reply margin as run_handoff_within, including V1.
    let mine = tokio::time::Instant::now()
        + ipc::DEADLINE_LOCAL.saturating_sub(std::time::Duration::from_millis(500));
    let (mut reader, mut writer) = stream.into_split();
    let operation = async {
        let reply = operation.await;
        let frame = ipc::encode_reply(&reply)?;
        ipc::validate_reply(&reply, frame.len())?;
        writer
            .write_all(&frame)
            .await
            .map_err(khor_catalog::msg::cant_reply)?;
        writer
            .shutdown()
            .await
            .map_err(khor_catalog::msg::cant_close_stream)?;
        Ok(())
    };
    match by {
        Some(by) => ipc::lease::within(&mut reader, Some(by.min(mine)), operation).await,
        // V1's half-close is its request boundary, not cancellation.
        None => {
            crate::deadline::scope(mine, async {
                tokio::time::timeout_at(mine, operation)
                    .await
                    .map_err(|_| {
                        khor_catalog::msg::serve_op_timed_out(
                            "ConsoleSubmit",
                            ipc::DEADLINE_LOCAL.as_secs(),
                        )
                    })?
            })
            .await
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workdir {
    pub process: Option<PathBuf>,
    pub standing: Option<PathBuf>,
}
impl Workdir {
    pub fn capture() -> Self {
        Self {
            process: std::env::current_dir().ok(),
            standing: crate::cwd::standing(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub line: String,
    pub token: String,
    pub input: Option<String>,
    pub board: String,
    pub workdir: Workdir,
}
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConsoleSubmission")
    }
}
impl Request {
    pub fn validate(&self) -> Result<(), String> {
        if !(16..=64).contains(&self.token.len()) || !crate::console_receipts::safe_id(&self.token)
        {
            return Err(khor_catalog::msg::console_token_invalid().into());
        }
        if [&self.workdir.process, &self.workdir.standing]
            .into_iter()
            .flatten()
            .any(|p| !p.is_absolute())
        {
            return Err(khor_catalog::msg::no_standing_dir().into());
        }
        Ok(())
    }
}

/// Reply once after the durable claim and its original public publication.
/// Cancellation is checked before claiming; accepted work must still finish.
pub struct Submission {
    reply: Option<oneshot::Sender<Result<String, String>>>,
    by: Option<tokio::time::Instant>,
    node: std::sync::Weak<Node>,
}
impl Submission {
    pub fn cancelled_before_claim(&self) -> bool {
        self.reply.as_ref().is_some_and(oneshot::Sender::is_closed)
            || deadline::expired(self.by)
            || self
                .node
                .upgrade()
                .is_none_or(|node| node.require_serving().is_err())
    }
    pub fn respond(&mut self, reply: Result<String, String>) {
        if let Some(send) = self.reply.take() {
            let _ = send.send(reply);
        }
    }
}
pub type Executor = fn(Arc<Node>, Request, &mut Submission) -> Result<(), String>;

impl Node {
    pub fn install_console_executor(&self, executor: Executor) {
        let _ = self.console_executor.set(executor);
    }
    pub fn open_console_stream(
        &self,
        workdir: &Workdir,
        kind: &str,
        title: &str,
        command: &[String],
        size: (u16, u16),
    ) -> Result<crate::SessionId, String> {
        let launch = workdir
            .process
            .as_deref()
            .ok_or_else(|| khor_catalog::msg::no_standing_dir().to_owned())?;
        self.open_persistent_in(
            kind,
            title,
            command,
            size,
            workdir.standing.as_deref(),
            Some(launch),
        )
    }
}

pub async fn resident(node: Arc<Node>, request: Request) -> Result<String, String> {
    request.validate()?;
    node.require_serving()?;
    let executor = *node
        .console_executor
        .get()
        .ok_or("The resident does not support command submissions")?;
    let runtime = node
        .resident_runtime
        .get()
        .cloned()
        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?;
    let by = deadline::earlier(Some(tokio::time::Instant::now() + ipc::DEADLINE_LOCAL));
    let late =
        || khor_catalog::msg::serve_op_timed_out("ConsoleSubmit", ipc::DEADLINE_LOCAL.as_secs());
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| "ResourceLimit".to_owned())?;
    let seat = deadline::wait(by, WORK.acquire())
        .await
        .map_err(|_| late())?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    node.require_serving()?;
    let call = crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
    let (send, receive) = oneshot::channel();
    runtime.spawn_blocking(move || {
        let _physical_owner = (seat, call);
        let mut submission = Submission {
            reply: Some(send),
            by,
            node: Arc::downgrade(&node),
        };
        if submission.cancelled_before_claim() {
            return;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            executor(node, request, &mut submission)
        }));
        match result {
            Ok(Ok(())) => {}
            Ok(Err(why)) => submission.respond(Err(why)),
            Err(_) => submission.respond(Err(khor_catalog::msg::console_interrupted().into())),
        }
    });
    deadline::wait(by, receive)
        .await
        .map_err(|_| late())?
        .map_err(|e| e.to_string())?
}
