//! Resolve terminal and ACP attachments on the node that owns the session index.

use std::{fmt, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::{Node, SessionId};

#[path = "face_terminal_attachment.rs"]
mod attachment;
pub use attachment::Resident as AttachmentResident;

static ROUTES: Semaphore = Semaphore::const_new(4);
static ACTIONS: Semaphore = Semaphore::const_new(4);
static ACTION_WAITING: Semaphore = Semaphore::const_new(8);

#[cfg(all(test, target_os = "linux"))]
#[path = "face_terminal_routing_tests.rs"]
mod routing_tests;

/// Session-index resolution and local terminal control belong to the Node.
/// Pane history retains its existing PaneHistoryOn operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Action {
    Ended { id: SessionId },
    Prompt { id: SessionId, up: bool },
    Wheel { id: SessionId, rows: i32 },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ActionReply {
    Ended { value: Option<crate::live::Ended> },
    Prompt,
    Wheel { moved: bool },
}

impl Action {
    pub(crate) fn budget(&self) -> std::time::Duration {
        match self {
            // ended_anywhere uses ExecutionOn's existing slow tier.
            Self::Ended { .. } => crate::ipc::DEADLINE_SLOW,
            _ => crate::ipc::DEADLINE_FAR,
        }
    }
}

pub async fn action_on_resident(
    root: &Path,
    action: Action,
) -> Result<Option<ActionReply>, String> {
    match crate::link::face_terminal_action_on_resident(root, action).await? {
        Some(crate::ipc::Reply::FaceTerminalAction { value }) => Ok(Some(value)),
        Some(crate::ipc::Reply::Refused { why }) => Err(why),
        Some(other) => Err(khor_catalog::msg::serve_non_answer(format_args!(
            "{other:?}"
        ))),
        None => Ok(None),
    }
}

/// A verified old endpoint permits its original cold compatibility path.
/// Absence, refusal and failed exchanges never authorize a new owner.
pub struct LegacyOwner(crate::link::LegacyTerminalOwner);

pub async fn legacy_owner(root: &Path) -> Result<LegacyOwner, String> {
    crate::link::legacy_terminal_owner(root)
        .await
        .map(LegacyOwner)
}

impl LegacyOwner {
    pub async fn check(&self, root: &Path) -> Result<(), String> {
        self.0.check(root).await
    }
}

pub async fn action(root: &Path, action: Action) -> Result<ActionReply, String> {
    if let Some(reply) = action_on_resident(root, action.clone()).await? {
        return Ok(reply);
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    // Older/absent owners retain their original cold path and budgets.
    legacy_action(node, action).await
}

pub async fn legacy_action(node: Arc<Node>, action: Action) -> Result<ActionReply, String> {
    run_action(node, action, crate::deadline::earlier(None)).await
}

pub async fn resident_action(node: Arc<Node>, action: Action) -> Result<ActionReply, String> {
    let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + action.budget()));
    run_action(node, action, by).await
}

async fn run_action(
    node: Arc<Node>,
    action: Action,
    by: Option<tokio::time::Instant>,
) -> Result<ActionReply, String> {
    let budget = action.budget();
    let late = || khor_catalog::msg::serve_op_timed_out("FaceTerminalAction", budget.as_secs());
    let waiting = ACTION_WAITING
        .try_acquire()
        .map_err(|_| "ResourceLimit".to_owned())?;
    let seat = crate::deadline::wait(by, ACTIONS.acquire())
        .await
        .map_err(|_| late())?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let call = crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
    let held = Arc::new((node, seat, call));
    let work = held.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        // Actual blocking work owns the Node, generation and seat. Cancelled
        // queued work must not start late; running IO retains them to completion.
        if send.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let result = prepare(&work.0, action, || {
            send.is_closed() || crate::deadline::expired(by)
        });
        let _ = send.send(result);
    });
    let prepared = crate::deadline::wait(by, receive)
        .await
        .map_err(|_| late())?
        .map_err(|error| error.to_string())??;
    let operation = finish(&held.0, prepared);
    match by {
        Some(by) => crate::deadline::wait(Some(by), crate::deadline::scope(by, operation))
            .await
            .map_err(|_| late())?,
        None => operation.await,
    }
}

enum Prepared {
    Done(ActionReply),
    Ended {
        machine: String,
        id: SessionId,
    },
    Prompt {
        machine: String,
        id: SessionId,
        up: bool,
    },
    Wheel {
        machine: String,
        id: SessionId,
        rows: i32,
    },
}

fn prepare(node: &Node, action: Action, cancelled: impl Fn() -> bool) -> Result<Prepared, String> {
    match action {
        Action::Ended { id } => {
            // Keep terminal_on's complete session index and stable home-ID
            // selection. No replacement index is reconstructed in the client.
            let sessions = node.every_session()?;
            let home = sessions
                .iter()
                .find(|v| v.session.id == id)
                .map(|v| v.session.home)
                .ok_or_else(|| format!("No such session: {}", id.0))?;
            if home != node.device() {
                return Ok(Prepared::Ended {
                    machine: home.hex(),
                    id,
                });
            }
            let request = crate::terminal_control::Request::Ended { session: id.0 };
            request.validate()?;
            node.refuse_unless_hosting()?;
            if cancelled() {
                return Err("terminal action cancelled before execution".into());
            }
            let id = SessionId(request.session().to_owned());
            if !sessions
                .iter()
                .any(|view| view.session.id == id && view.source.is_none())
            {
                return Err(format!("No terminal session on this machine: {}", id.0));
            }
            // terminal_control::handle(root, ..) constructs another Node.
            // Keep its original local-session gate and use this owner's ledger.
            Ok(Prepared::Done(ActionReply::Ended {
                value: node.ended(&id),
            }))
        }
        Action::Prompt { id, up } => {
            crate::session_content::refuse_control(&id)?;
            if let Some(machine) = node.far_machine(&id)? {
                return Ok(Prepared::Prompt { machine, id, up });
            }
            if cancelled() {
                return Err("terminal action cancelled before execution".into());
            }
            node.live
                .jump_prompt(&id, up)
                .map(|()| Prepared::Done(ActionReply::Prompt))
        }
        Action::Wheel { id, rows } => {
            crate::session_content::refuse_control(&id)?;
            if let Some(machine) = node.far_machine(&id)? {
                return Ok(Prepared::Wheel { machine, id, rows });
            }
            if cancelled() {
                return Err("terminal action cancelled before execution".into());
            }
            node.live
                .tmux_wheel(&id, rows)
                .map(|moved| Prepared::Done(ActionReply::Wheel { moved }))
        }
    }
}

async fn finish(node: &Node, prepared: Prepared) -> Result<ActionReply, String> {
    match prepared {
        Prepared::Done(reply) => Ok(reply),
        Prepared::Ended { machine, id } => {
            match Box::pin(node.terminal_on(
                &machine,
                crate::terminal_control::Request::Ended { session: id.0 },
            ))
            .await?
            {
                crate::terminal_control::Reply::Ended { value } => Ok(ActionReply::Ended { value }),
                _ => Err("Unexpected ended terminal response".into()),
            }
        }
        Prepared::Prompt { machine, id, up } => {
            Box::pin(node.jump_prompt_on_machine(&machine, &id, up))
                .await
                .map(|()| ActionReply::Prompt)
        }
        Prepared::Wheel { machine, id, rows } => {
            Box::pin(node.tmux_wheel_on_machine(&machine, &id, rows))
                .await
                .map(|moved| ActionReply::Wheel { moved })
        }
    }
}

/// A local seat uses the session host's existing byte protocol. A remote
/// seat is reached on the resident's paired connection.
#[derive(Serialize, Deserialize)]
pub enum Route {
    Local { port: u16, cookie: String },
    Remote { machine: String },
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local { port, .. } => f
                .debug_struct("Local")
                .field("port", port)
                .finish_non_exhaustive(),
            Self::Remote { machine } => f.debug_struct("Remote").field("machine", machine).finish(),
        }
    }
}

pub async fn route(root: &Path, id: &SessionId) -> Result<Route, String> {
    crate::session_content::refuse_control(id)?;
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_terminal_on_resident(root, id.clone()).await? {
        Some(crate::ipc::Reply::FaceTerminalRoute { route }) => return Ok(route),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(_) => return Err(khor_catalog::msg::serve_non_answer("terminal route")),
        None => {}
    }

    let (root, id) = (root.to_path_buf(), id.clone());
    tokio::task::spawn_blocking(move || select(&Node::open(root)?, &id))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_route(node: Arc<Node>, id: SessionId) -> Result<Route, String> {
    resident_route_with(node, id, "FaceTerminalRoute", select).await
}

pub async fn chat_route(root: &Path, id: &SessionId) -> Result<Route, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_chat_on_resident(root, id.clone()).await? {
        Some(crate::ipc::Reply::FaceChatRoute { route }) => return Ok(route),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(_) => return Err(khor_catalog::msg::serve_non_answer("chat route")),
        None => {}
    }

    let (root, id) = (root.to_path_buf(), id.clone());
    tokio::task::spawn_blocking(move || select_chat(&Node::open(root)?, &id))
        .await
        .map_err(|error| error.to_string())?
}

pub async fn resident_chat_route(node: Arc<Node>, id: SessionId) -> Result<Route, String> {
    resident_route_with(node, id, "FaceChatRoute", select_chat).await
}

async fn resident_route_with(
    node: Arc<Node>,
    id: SessionId,
    operation: &str,
    select: fn(&Node, &SessionId) -> Result<Route, String>,
) -> Result<Route, String> {
    let budget = crate::ipc::DEADLINE_FAR;
    let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + budget));
    let owner = crate::face_io::Owner::node(node.clone())?;
    crate::deadline::wait(by, async {
        let permit = ROUTES.acquire().await.map_err(|error| error.to_string())?;
        owner
            .spawn(by, move || {
                // Resolving a tmux viewer can start a host. Keep its admission
                // slot and actual Node generation until physical work returns.
                let _permit = permit;
                select(&node, &id)
            })
            .await
            .map_err(|error| error.to_string())?
    })
    .await
    .map_err(|_| khor_catalog::msg::serve_op_timed_out(operation, budget.as_secs()))?
}

fn select(node: &Node, id: &SessionId) -> Result<Route, String> {
    crate::session_content::refuse_control(id)?;
    if let Some(machine) = node.far_machine(id)? {
        return Ok(Route::Remote { machine });
    }
    let host = node.terminal_address(id)?;
    Ok(Route::Local {
        port: host.port,
        cookie: host.cookie,
    })
}

fn select_chat(node: &Node, id: &SessionId) -> Result<Route, String> {
    use khor_catalog::msg;

    if let Some(view) = node
        .sessions()?
        .into_iter()
        .find(|view| view.session.id == *id)
    {
        if view
            .session
            .state
            .is_some_and(|stamp| stamp.state == khor_core::State::Failed)
        {
            return Err(msg::chat_ended().into());
        }
        if view.session.home != node.device()
            && let Some((machine, _)) = view.source
        {
            return Ok(Route::Remote { machine });
        }
    }
    node.require_interactive_owner(id)?;
    let dir = node
        .session_dir(id)
        .ok_or_else(|| msg::no_such_session(&id.0))?;
    let host = crate::host::read_host_file(&dir)?;
    Ok(Route::Local {
        port: host.port,
        cookie: host.cookie,
    })
}
