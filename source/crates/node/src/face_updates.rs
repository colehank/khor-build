//! Updates keep the selected resident and the original update deadlines.
use crate::{Node, deadline, face_io::Owner, ipc, updates};
use khor_update::DownloadIo;
use std::{future::Future, path::Path, pin::Pin, sync::Arc};
use tokio::sync::{Semaphore, oneshot};

// Network streams keep their existing four-stream admission. These seats
// bound only physical update work, and remain held until that work returns.
static WORK: Semaphore = Semaphore::const_new(4);
static WAITING: Semaphore = Semaphore::const_new(8);
tokio::task_local! {
    static NODE: Arc<Node>;
}

fn expired() -> String {
    "machine update work exceeded its deadline; check the installed version before retrying".into()
}

#[derive(Clone)]
pub(crate) struct Io(Option<Arc<Node>>);
impl Io {
    pub(crate) fn current() -> Self {
        Self(NODE.try_with(Arc::clone).ok())
    }
}
impl DownloadIo for Io {
    fn stage_owner(&self) -> Result<Option<Box<dyn std::any::Any + Send>>, String> {
        self.0
            .as_ref()
            .map(|node| {
                Owner::node(node.clone())
                    .map(|owner| Box::new(owner) as Box<dyn std::any::Any + Send>)
            })
            .transpose()
    }

    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'static>> {
        let node = self.0.clone();
        Box::pin(async move {
            let Some(node) = node else {
                return tokio::task::spawn_blocking(work)
                    .await
                    .map_err(|error| error.to_string())?;
            };
            let owner = Owner::node(node)?;
            let by = deadline::current();
            let active = if owner.is_serving() {
                let waiting = WAITING
                    .try_acquire()
                    .map_err(|_| "too many pending machine update filesystem operations")?;
                let active = deadline::wait(by, WORK.acquire())
                    .await
                    .map_err(|_| expired())?
                    .map_err(|error| error.to_string())?;
                drop(waiting);
                Some(active)
            } else {
                // An explicit cold operation keeps its original uncapped wait.
                None
            };
            let (send, receive) = oneshot::channel();
            owner.runtime().spawn_blocking(move || {
                let held = owner;
                let _active = active;
                if send.is_closed() || deadline::expired(by) {
                    // Drop captured files/stages while their actual owner is held.
                    drop(work);
                    return;
                }
                let result = match held.check() {
                    Ok(()) => work(),
                    Err(error) => {
                        drop(work);
                        Err(error)
                    }
                };
                // A discarded result can close a file and remove its temporary
                // stage. Keep the Node and its generation through that cleanup.
                let _ = send.send(result);
                drop(held);
            });
            deadline::wait(by, receive)
                .await
                .map_err(|_| expired())?
                .map_err(|error| error.to_string())?
        })
    }
}

struct Pending<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// This moves polling to the actual Node runtime. It inherits an existing
/// deadline and never adds a new deadline around a complete local update.
pub(crate) async fn run<T: Send + 'static>(
    node: Arc<Node>,
    late: &'static str,
    operation: Pin<Box<impl Future<Output = Result<T, String>> + Send + 'static>>,
) -> Result<T, String> {
    let owner = Owner::node(node.clone())?;
    let by = deadline::current();
    let task = owner.runtime().spawn(Box::pin(async move {
        owner.check()?;
        let result = NODE
            .scope(node, async move {
                let waiting = deadline::wait(by, operation);
                match by {
                    Some(by) => deadline::scope(by, waiting).await,
                    None => waiting.await,
                }
            })
            .await;
        drop(owner);
        result.map_err(|_| late.to_owned())?
    }));
    let mut pending = Pending(task);
    deadline::wait(by, &mut pending.0)
        .await
        .map_err(|_| late.to_owned())?
        .map_err(|error| error.to_string())?
}

pub async fn installation(
    node: Arc<Node>,
    machine: &str,
) -> Result<updates::InstallationInfo, String> {
    if node.resident_runtime.get().is_some() {
        return node.installation_for_owner(machine.to_owned()).await;
    }
    let selected = node.clone();
    NODE.scope(node, selected.installation_on(machine)).await
}

pub async fn upgrade(
    node: Arc<Node>,
    machine: &str,
    request: updates::UpgradeRequest,
) -> Result<updates::UpgradeOutcome, String> {
    if node.resident_runtime.get().is_some() {
        return node.upgrade_for_owner(machine.to_owned(), request).await;
    }
    let selected = node.clone();
    NODE.scope(node, selected.upgrade_on(machine, request))
        .await
}

pub async fn installation_on_resident(
    root: &Path,
    machine: &str,
) -> Result<Option<updates::InstallationInfo>, String> {
    match crate::link::update_on_resident(
        root,
        ipc::Op::InspectMachineInstallation {
            machine: machine.to_owned(),
        },
    )
    .await?
    {
        Some(ipc::Reply::MachineInstallation { installation }) => Ok(Some(installation)),
        Some(ipc::Reply::Refused { why }) => Err(why),
        Some(_) => Err("resident returned an unexpected installation reply".into()),
        None => Ok(None),
    }
}

pub async fn upgrade_on_resident(
    root: &Path,
    machine: &str,
    request: updates::UpgradeRequest,
) -> Result<Option<updates::UpgradeOutcome>, String> {
    match crate::link::update_on_resident(
        root,
        ipc::Op::UpgradeMachine {
            machine: machine.to_owned(),
            request,
        },
    )
    .await?
    {
        Some(ipc::Reply::MachineUpgraded { outcome }) => Ok(Some(outcome)),
        Some(ipc::Reply::Refused { why }) => Err(why),
        Some(_) => Err("resident returned an unexpected update reply".into()),
        None => Ok(None),
    }
}

pub(crate) async fn serve(
    node: Arc<Node>,
    send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    paired: bool,
) -> Result<(), String> {
    if !paired {
        return crate::update_wire::serve(send, recv, false).await;
    }
    run(
        node,
        "machine update timed out; check its installed version before retrying",
        Box::pin(crate::update_wire::serve(send, recv, true)),
    )
    .await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_updates_tests.rs"]
mod tests;
