//! A blocking face adapter to one actual resident, without owning its lifetime.
use super::{Route, resident_chat_route, resident_route};
use crate::{Node, SessionId, link::Rejoin};
use std::sync::{Arc, Weak, mpsc};

#[cfg(all(test, target_os = "linux"))]
#[path = "face_terminal_attachment_tests.rs"]
mod tests;

/// Retains the actual runtime handle and a weak Node, never a replacement owner.
pub struct Resident {
    node: Weak<Node>,
    runtime: tokio::runtime::Handle,
}
impl Resident {
    pub fn new(node: &Arc<Node>) -> Result<Self, String> {
        node.require_serving()?;
        let runtime = node
            .resident_runtime
            .get()
            .cloned()
            .ok_or("RuntimeShutDown")?;
        Ok(Self {
            node: Arc::downgrade(node),
            runtime,
        })
    }

    /// Called only from an existing face blocking worker, not a runtime worker.
    fn request<T: Send + 'static, F>(
        &self,
        name: &'static str,
        work: impl FnOnce(Arc<Node>) -> std::pin::Pin<Box<F>> + Send + 'static,
    ) -> Result<T, Rejoin>
    where
        F: std::future::Future<Output = Result<T, Rejoin>> + Send + 'static,
    {
        let gone = || Rejoin::Gone(khor_catalog::msg::app_node_stopped().into());
        let node = self.node.upgrade().ok_or_else(gone)?;
        let owner = crate::face_io::Owner::node(node.clone()).map_err(Rejoin::Gone)?;
        let budget = crate::ipc::DEADLINE_FAR;
        let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + budget))
            .expect("an attachment operation supplies its deadline");
        let (send, receive) = mpsc::channel();
        self.runtime.spawn(async move {
            // The actual runtime polls network work. Route's separately admitted
            // physical selector keeps its own four-seat permit and generation.
            let result = if crate::deadline::expired(Some(by)) {
                Err(Rejoin::Unreached(khor_catalog::msg::serve_op_timed_out(
                    name,
                    budget.as_secs(),
                )))
            } else {
                match owner.check() {
                    Err(why) => Err(Rejoin::Gone(why)),
                    Ok(()) => {
                        crate::deadline::scope(by, async {
                            crate::deadline::wait(Some(by), work(node))
                                .await
                                .map_err(|_| {
                                    Rejoin::Unreached(khor_catalog::msg::serve_op_timed_out(
                                        name,
                                        budget.as_secs(),
                                    ))
                                })?
                        })
                        .await
                    }
                }
            };
            drop(owner);
            let _ = send.send(result);
        });
        // A runtime that drops an unpolled task drops its sender as well.
        // No fresh runtime, timer or whole-attachment budget is created here.
        receive
            .recv_timeout(
                by.into_std()
                    .saturating_duration_since(std::time::Instant::now()),
            )
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => Rejoin::Unreached(
                    khor_catalog::msg::serve_op_timed_out(name, budget.as_secs()),
                ),
                mpsc::RecvTimeoutError::Disconnected => gone(),
            })?
    }

    pub fn route(&self, id: &SessionId, chat: bool) -> Result<Route, String> {
        let id = id.clone();
        self.request(
            if chat {
                "FaceChatRoute"
            } else {
                "FaceTerminalRoute"
            },
            move |node| {
                Box::pin(async move {
                    (if chat {
                        Box::pin(resident_chat_route(node, id)).await
                    } else {
                        Box::pin(resident_route(node, id)).await
                    })
                    .map_err(Rejoin::Gone)
                })
            },
        )
        .map_err(|error| match error {
            Rejoin::Gone(why) | Rejoin::Unreached(why) => why,
        })
    }

    pub fn reach(
        &self,
        machine: &str,
        id: &SessionId,
        rejoin: bool,
    ) -> Result<(String, String), Rejoin> {
        let (machine, id) = (machine.to_owned(), id.clone());
        self.request(if rejoin { "Rejoin" } else { "Reach" }, move |node| {
            Box::pin(async move {
                let result = if rejoin {
                    Box::pin(node.rejoin_resident(&machine, &id)).await
                } else {
                    Box::pin(node.reach_resident(&machine, &id)).await
                };
                result.map(|(address, cookie)| (address.to_string(), cookie))
            })
        })
    }
}
