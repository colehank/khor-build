//! Existing recovery routes, physical lanes and durable receipts stay with their Node.
use crate::{Node, SessionId, ipc};
use khor_core::{
    DeviceId, ObservationRef,
    recovery::{RecoveryResult, RecoveryToken, ShellRunResult},
};
use std::sync::Arc;

pub(crate) static CLOSES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub(crate) async fn submit(
    node: Arc<Node>,
    op: ipc::Op,
    name: &'static str,
) -> Result<ipc::Reply, String> {
    node.require_serving()?;
    let owner = crate::face_io::Owner::node(node.clone())?;
    let endpoint = node.resident_endpoint()?;
    let budget = ipc::DEADLINE_FAR;
    let by = owner.deadline(budget.saturating_sub(std::time::Duration::from_millis(500)));
    let clock_node = node.clone();
    let task = owner.runtime().spawn(Box::pin(async move {
        let run = async {
            node.require_serving()?;
            Ok(node.handoff_operation(&endpoint, op, None, None).await)
        };
        let result = match by {
            Some(by) => crate::deadline::scope(by, run).await,
            None => run.await,
        };
        drop(owner);
        result
    }));
    crate::deadline::wait(by, task)
        .await
        .map_err(|_| {
            clock_node.resident_timeout(
                name,
                budget,
                budget.saturating_sub(std::time::Duration::from_millis(500)),
            )
        })?
        .map_err(|e| e.to_string())?
}

#[derive(Debug)]
enum WorkError {
    Refused(String),
    Unconfirmed,
}
impl From<String> for WorkError {
    fn from(value: String) -> Self {
        Self::Refused(value)
    }
}

// The original agent-files workers are independent of the Tokio blocking pool.
// Original recovery/start helpers may still await that pool without consuming its seat here.
async fn physical<T: Send + 'static>(
    node: Arc<Node>,
    work: impl FnOnce(
        Arc<Node>,
        tokio::runtime::Handle,
        Option<tokio::time::Instant>,
    ) -> Result<T, String>
    + Send
    + 'static,
    unknown: impl Fn() -> T,
) -> Result<T, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    let runtime = owner.runtime();
    let worker_runtime = runtime.clone();
    let physical_node = node.clone();
    let by = crate::deadline::current();
    let task = runtime.spawn(Box::pin(async move {
        let operation = node.storage_io.agent_files.write_with_result(
            move || {
                owner.check().map_err(WorkError::Refused)?;
                let _owner = owner;
                work(physical_node, worker_runtime, by).map_err(WorkError::Refused)
            },
            || WorkError::Unconfirmed,
        );
        match by {
            Some(by) => crate::deadline::scope(by, operation).await,
            None => operation.await,
        }
    }));
    match crate::deadline::wait(by, task).await {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(Ok(Err(WorkError::Refused(why)))) => Err(why),
        Ok(Ok(Err(WorkError::Unconfirmed))) | Ok(Err(_)) | Err(_) => Ok(unknown()),
    }
}

pub(crate) async fn recover_here(
    node: Arc<Node>,
    home: DeviceId,
    id: SessionId,
    expected: Option<String>,
    token: RecoveryToken,
    hint: Option<ObservationRef>,
) -> Result<RecoveryResult, String> {
    let (lost_id, epoch) = (id.clone(), token.epoch.clone());
    physical(
        node,
        move |node, runtime, by| {
            runtime.block_on(Box::pin(async move {
                let operation = node.recover_session_here_original(
                    home,
                    &id,
                    expected.as_deref(),
                    token,
                    hint.as_ref(),
                );
                match by {
                    Some(by) => crate::deadline::scope(by, operation).await,
                    None => operation.await,
                }
            }))
        },
        move || RecoveryResult::Unknown {
            id: lost_id.clone(),
            attempt_epoch: epoch.clone(),
            reason: "resident-outcome-unknown: recovery worker result unavailable".into(),
        },
    )
    .await
}

pub(crate) async fn new_shell_here(
    node: Arc<Node>,
    home: DeviceId,
    id: SessionId,
    expected: Option<String>,
    token: RecoveryToken,
    cwd: Option<String>,
) -> Result<ShellRunResult, String> {
    let (lost_id, epoch) = (id.clone(), token.epoch.clone());
    physical(
        node,
        move |node, runtime, by| {
            runtime.block_on(Box::pin(async move {
                let operation = node.new_shell_run_here_original(
                    home,
                    &id,
                    expected.as_deref(),
                    token,
                    cwd.as_deref(),
                );
                match by {
                    Some(by) => crate::deadline::scope(by, operation).await,
                    None => operation.await,
                }
            }))
        },
        move || ShellRunResult::Unknown {
            id: lost_id.clone(),
            attempt_epoch: epoch.clone(),
            reason: "resident-outcome-unknown: new Shell worker result unavailable".into(),
        },
    )
    .await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_recovery_runtime_tests.rs"]
mod runtime_tests;
