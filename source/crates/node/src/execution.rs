//! Explicit command-task and persistent-terminal intents at every entry point.
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

static EXECUTIONS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
static WAITING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    CommandTask(crate::command_task::Request),
    Terminal(crate::terminal_control::Request),
}

impl Action {
    pub fn is_reading(&self) -> bool {
        match self {
            Self::CommandTask(request) => request.is_reading(),
            Self::Terminal(request) => request.is_reading(),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::CommandTask(request) => request.validate(),
            Self::Terminal(request) => request.validate(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Reply {
    CommandTask(crate::command_task::Reply),
    Terminal(crate::terminal_control::Reply),
}

pub fn handle(root: &Path, action: Action) -> Result<Reply, String> {
    action.validate()?;
    match action {
        Action::CommandTask(request) => {
            crate::command_task::handle(root, request).map(Reply::CommandTask)
        }
        Action::Terminal(request) => {
            crate::terminal_control::handle(root, request).map(Reply::Terminal)
        }
    }
}

/// Retain the actual owner and admission until synchronous IO really returns,
/// including after a caller stops waiting. A queued cancelled call never runs.
pub(crate) async fn on_node(node: Arc<crate::Node>, action: Action) -> Result<Reply, String> {
    action.validate()?;
    let by = crate::deadline::current();
    let late = || {
        khor_catalog::msg::serve_op_timed_out("ExecutionOn", crate::ipc::DEADLINE_SLOW.as_secs())
    };
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| "ResourceLimit".to_owned())?;
    let seat = crate::deadline::wait(by, EXECUTIONS.acquire())
        .await
        .map_err(|_| late())?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let call = crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
    let (send, receive) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _held = (seat, call);
        if send.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let result = match action {
            Action::CommandTask(request) => {
                crate::command_task::handle(node.root(), request).map(Reply::CommandTask)
            }
            Action::Terminal(request) => crate::terminal_control::handle_on(&node, request, || {
                send.is_closed() || crate::deadline::expired(by)
            })
            .map(Reply::Terminal),
        };
        let _ = send.send(result);
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| late())?
        .map_err(|error| error.to_string())?
}
