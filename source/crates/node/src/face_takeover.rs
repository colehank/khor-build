//! The original local form conversion, owned through physical completion.
use crate::{Node, SessionId, face_io::Owner};
use std::sync::Arc;
use tokio::sync::oneshot;

static WAITING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

#[path = "face_takeover_transport.rs"]
pub(crate) mod transport;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub id: SessionId,
    pub terminal: bool,
}

/// The worker itself answers after its actual Node, generation and seat finish.
pub struct Completion(oneshot::Receiver<Result<(), String>>);
impl Completion {
    /// The CLI's existing synchronous execution thread, outside async workers.
    pub fn wait(self) -> Result<(), String> {
        self.0
            .blocking_recv()
            .unwrap_or_else(|_| Err(unconfirmed("takeover completion was lost")))
    }

    pub async fn finish(self) -> Result<(), String> {
        self.0
            .await
            .unwrap_or_else(|_| Err(unconfirmed("takeover completion was lost")))
    }
}

fn unconfirmed(why: impl std::fmt::Display) -> String {
    format!("{}: {why}", khor_catalog::msg::storage_io_write_pending())
}

impl Node {
    /// `None` retains the explicitly supplied cold Node's original algorithm.
    /// An admitted resident conversion keeps going if its observer leaves.
    pub fn submit_takeover(&self, request: Request) -> Result<Option<Completion>, String> {
        if self.resident_runtime.get().is_none() {
            return Ok(None);
        }
        self.require_serving()?;
        let node = self.me().ok_or("RuntimeShutDown")?;
        begin(node, move |node| execute(node, request)).map(Some)
    }
}

fn begin(
    node: Arc<Node>,
    operation: impl FnOnce(&Node) -> Result<(), String> + Send + 'static,
) -> Result<Completion, String> {
    let owner = Owner::node(node.clone())?;
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| "ResourceLimit".to_owned())?;
    let runtime = owner.runtime();
    let actual = runtime.clone();
    let (send, receive) = oneshot::channel();
    // The original off_main blocking command was detached after admission too.
    // No whole-conversion clock replaces the algorithm's individual waits.
    runtime.spawn(async move {
        let seat = match crate::agent_open::STARTS.acquire().await {
            Ok(seat) => seat,
            Err(error) => {
                let _ = send.send(Err(error.to_string()));
                return;
            }
        };
        drop(waiting);
        actual.spawn_blocking(move || {
            let result = owner.check().and_then(|()| operation(&node));
            drop(owner);
            drop(node);
            drop(seat);
            let _ = send.send(result);
        });
    });
    Ok(Completion(receive))
}

fn execute(node: &Node, request: Request) -> Result<(), String> {
    if request.terminal {
        node.takeover_term(&request.id)
    } else {
        node.takeover(&request.id)
    }
}

/// For an External face's existing blocking worker; no cold owner or replay.
pub fn on_published(root: &std::path::Path, request: Request) -> Result<(), String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        transport::on_published(root, request)
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, request);
        Err(khor_catalog::msg::app_node_stopped().into())
    }
}

/// Explicit CLI compatibility only, and only before any request was sent.
/// A failed or unconfirmed exchange never authorizes a cold fallback.
pub fn on_resident(root: &std::path::Path, request: Request) -> Result<Option<()>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        transport::on_resident(root, request, false)
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, request);
        Ok(None)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_takeover_tests.rs"]
mod tests;
