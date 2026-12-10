//! Execution context for existing face I/O lanes, without another seat or budget.
use crate::Node;
use std::sync::Arc;
use tokio::{runtime::Handle, sync::oneshot, time::Instant};

pub(crate) struct Owner {
    node: Option<Arc<Node>>,
    _call: Option<crate::khor_agent::runtime::Call>,
    runtime: Handle,
    serving: bool,
}

// Cancel the async request on its actual runtime when its caller leaves.
// Separately admitted physical I/O and startup retain their existing owners.
struct Pending<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Owner {
    pub(crate) fn caller() -> Self {
        Self {
            node: None,
            _call: None,
            runtime: Handle::current(),
            serving: false,
        }
    }

    pub(crate) fn node(node: Arc<Node>) -> Result<Self, String> {
        let runtime = node.resident_runtime.get().cloned();
        let serving = runtime.is_some();
        let call = if serving {
            node.require_serving()?;
            Some(crate::khor_agent::runtime::enter_observer_for(
                node.root(),
                &node.agent_generation,
            )?)
        } else {
            // An explicit cold operation must not claim its later serve generation.
            None
        };
        Ok(Self {
            node: Some(node),
            _call: call,
            runtime: runtime.unwrap_or_else(Handle::current),
            serving,
        })
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.serving {
            self.node.as_ref().expect("serving owner").require_serving()
        } else {
            Ok(())
        }
    }

    pub(crate) fn is_serving(&self) -> bool {
        self.serving
    }

    pub(crate) fn runtime(&self) -> Handle {
        self.runtime.clone()
    }

    pub(crate) fn deadline(&self, budget: std::time::Duration) -> Option<Instant> {
        crate::deadline::earlier(self.serving.then(|| Instant::now() + budget))
    }

    /// Poll an existing operation on this resident, preserving its immutable
    /// budget and normal async cancellation. This does not add a physical seat.
    pub(crate) async fn run<T: Send + 'static>(
        self,
        name: &'static str,
        budget: std::time::Duration,
        operation: std::pin::Pin<Box<impl std::future::Future<Output = T> + Send + 'static>>,
    ) -> Result<T, String> {
        if !self.serving {
            return Err("RuntimeShutDown".into());
        }
        let node = self.node.as_ref().ok_or("RuntimeShutDown")?.clone();
        node.require_serving()?;
        let mine = budget.saturating_sub(std::time::Duration::from_millis(500));
        let by = self.deadline(mine);
        let task = self.runtime.clone().spawn(Box::pin(async move {
            self.check()?;
            let run = crate::deadline::wait(by, operation);
            let result = match by {
                Some(by) => crate::deadline::scope(by, run).await,
                None => run.await,
            };
            drop(self);
            Ok::<_, String>(result)
        }));
        let mut pending = Pending(task);
        let late = || node.resident_timeout(name, budget, mine);
        let result = crate::deadline::wait(by, &mut pending.0)
            .await
            .map_err(|_| late())?
            .map_err(|error| error.to_string())??;
        result.map_err(|_| late())
    }

    pub(crate) fn spawn<T: Send + 'static>(
        self,
        by: Option<Instant>,
        io: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> oneshot::Receiver<Result<T, String>> {
        let (send, receive) = oneshot::channel();
        self.runtime.clone().spawn_blocking(move || {
            // The closure carries its lane's physical permit. Cancellation
            // discards queued work, while started I/O retains this actual owner.
            if send.is_closed() || crate::deadline::expired(by) {
                return;
            }
            let result = if self.serving {
                self.node
                    .as_ref()
                    .expect("serving owner")
                    .require_serving()
                    .and_then(|()| io())
            } else {
                io()
            };
            // Publish after the real I/O and its generation reservation finish.
            drop(self);
            let _ = send.send(result);
        });
        receive
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_io_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_agent_request_tests.rs"]
mod agent_request_tests;
