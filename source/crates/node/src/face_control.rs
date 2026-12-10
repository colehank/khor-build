//! Local client controls select their existing node before construction.

use std::path::Path;

use crate::{Node, SessionId, shell_start::ShellStart};

pub use crate::agent_open::AgentStart;

/// Literal composer prose and explicitly selected local file offers.
/// `Post` has an addressing grammar; this entry retains the `Note` contract.
pub async fn note(root: &Path, text: &str, files: &[std::path::PathBuf]) -> Result<String, String> {
    if let Some(id) = note_on_resident(root, text, files).await? {
        return Ok(id);
    }
    Node::open_async(root.to_path_buf())
        .await?
        .note(text, files)
        .await
}

pub async fn note_on_resident(
    root: &Path,
    text: &str,
    files: &[std::path::PathBuf],
) -> Result<Option<String>, String> {
    let Some(reply) = crate::link::via_serve_at(
        root,
        crate::ipc::Op::Note {
            text: text.to_owned(),
            files: files.iter().map(|p| p.display().to_string()).collect(),
        },
    )
    .await
    else {
        return Ok(None);
    };
    match reply? {
        crate::ipc::Reply::Posted { id } => Ok(Some(id)),
        crate::ipc::Reply::Refused { why } => Err(why),
        other => Err(khor_catalog::msg::serve_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

pub async fn take(root: &Path, id: &SessionId) -> Result<(u64, Vec<String>), String> {
    if let Some(reply) = take_on_resident(root, id).await? {
        return Ok(reply);
    }
    Node::open_async(root.to_path_buf()).await?.take(id).await
}

pub async fn stop_take(root: &Path, id: &SessionId) -> Result<(), String> {
    if stop_take_on_resident(root, id).await?.is_some() {
        return Ok(());
    }
    // Keep the original nonwaiting control admission in the legacy path.
    Node::try_open(root.to_path_buf())?.stop_take(id).await
}

pub async fn take_on_resident(
    root: &Path,
    id: &SessionId,
) -> Result<Option<(u64, Vec<String>)>, String> {
    transfer_on_resident(root, id, "take").await
}

pub async fn stop_take_on_resident(root: &Path, id: &SessionId) -> Result<Option<()>, String> {
    transfer_on_resident(root, id, "stop")
        .await
        .map(|answer| answer.map(|_| ()))
}

async fn transfer_on_resident(
    root: &Path,
    id: &SessionId,
    action: &str,
) -> Result<Option<(u64, Vec<String>)>, String> {
    let Some(reply) = crate::link::via_serve_at(
        root,
        crate::ipc::Op::Take {
            session: id.0.clone(),
            action: action.to_owned(),
        },
    )
    .await
    else {
        return Ok(None);
    };
    match reply? {
        crate::ipc::Reply::Accepted { moved, landed } => Ok(Some((moved, landed))),
        crate::ipc::Reply::Refused { why } => Err(why),
        other => Err(khor_catalog::msg::serve_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

pub async fn close(root: &Path, id: &SessionId) -> Result<(), String> {
    if close_on_resident(root, id).await?.is_some() {
        return Ok(());
    }
    let (root, id) = (root.to_path_buf(), id.clone());
    let (node, id, machine) = tokio::task::spawn_blocking(move || {
        let node = Node::open(root)?;
        let machine = node.close_or_route(&id)?;
        Ok::<_, String>((node, id, machine))
    })
    .await
    .map_err(|error| error.to_string())??;
    if let Some(machine) = machine {
        node.close_on(&machine, &id).await?;
    }
    Ok(())
}

/// An absent capability permits the caller to use its existing local path.
pub async fn close_on_resident(root: &Path, id: &SessionId) -> Result<Option<()>, String> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = (root, id);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc;
        use khor_catalog::msg;

        let reply = crate::link::face_control_on_resident(root, || ipc::Op::FaceSessionClose {
            id: id.clone(),
        })
        .await
        .map_err(msg::session_edit_unconfirmed)?;
        match reply {
            Some(ipc::Reply::FaceSessionClosed) => return Ok(Some(())),
            Some(ipc::Reply::Refused { why }) => return Err(why),
            Some(_) => return Err(msg::session_edit_unconfirmed("unexpected resident reply")),
            None => {}
        }
    }
    Ok(None)
}

/// The desktop window has already selected its independent node. Both
/// published protocols use the existing OpenTerminalOn request. The node
/// validates the target before opening it.
pub async fn desktop_open_shell(
    root: &Path,
    machine: &str,
    start: ShellStart,
) -> Result<SessionId, String> {
    start.validate()?;
    let reply = crate::link::via_serve_at(
        root,
        crate::ipc::Op::OpenTerminalOn {
            machine: machine.to_owned(),
            start,
        },
    )
    .await
    .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_string())??;
    opened_session(reply)
}

fn opened_session(reply: crate::ipc::Reply) -> Result<SessionId, String> {
    match reply {
        crate::ipc::Reply::OpenedOn { session } => Ok(SessionId(session)),
        crate::ipc::Reply::Refused { why } => Err(why),
        other => Err(khor_catalog::msg::serve_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

pub async fn open_shell(
    root: &Path,
    machine: &str,
    start: ShellStart,
) -> Result<SessionId, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc;

        start.validate()?;
        match crate::link::face_control_on_resident(root, || ipc::Op::OpenTerminalOn {
            machine: machine.to_owned(),
            start: start.clone(),
        })
        .await?
        {
            Some(reply) => return opened_session(reply),
            None => {}
        }
    }
    Node::open_async(root.to_path_buf())
        .await?
        .open_shell_on(machine, start)
        .await
}

/// Keep the legacy machine-card OpenOn request, without constructing another
/// Node before contacting a published remote owner. Local shell preparation
/// stays with the original caller's SHELL, home and standing directory.
pub async fn open_legacy_remote_on_resident(
    root: &Path,
    machine: &str,
    title: &str,
    cwd: &str,
    size: (u16, u16),
    token: Option<&str>,
) -> Result<Option<SessionId>, String> {
    if legacy_local_row(root, machine).await? {
        return Ok(None);
    }
    let Some(reply) =
        crate::link::via_serve_at(root, remote_machine_card(machine, title, cwd, size, token))
            .await
    else {
        return Ok(None);
    };
    opened_session(reply?).map(Some)
}

async fn legacy_local_row(root: &Path, machine: &str) -> Result<bool, String> {
    if machine.is_empty() {
        return Ok(true);
    }
    let path = root.join(".khor/channel");
    // Match settled_channel's existing read and fallback, without its write or
    // identity initialization. Physical I/O owns the metadata seat after caller
    // cancellation; a cold caller retains the original uncapped name read.
    let local = crate::local_metadata::read_until(None, move || {
        let computed = Node::opening_name();
        let computed = khor_sync::chat::channel_of_machine(&computed)
            .ok_or_else(|| khor_catalog::msg::name_not_pathable(format_args!("{computed:?}")))?;
        if let Ok(text) = std::fs::read_to_string(path) {
            let kept = text.trim();
            if let Some(name) = khor_sync::chat::channel_of_machine(kept)
                && name == kept
            {
                return Ok(name);
            }
        }
        Ok(computed)
    })
    .await?;
    Ok(machine == local)
}

fn remote_machine_card(
    machine: &str,
    title: &str,
    cwd: &str,
    size: (u16, u16),
    token: Option<&str>,
) -> crate::ipc::Op {
    crate::ipc::Op::OpenOn {
        machine: machine.to_owned(),
        kind: crate::kind::SHELL.to_owned(),
        title: if title.trim().is_empty() {
            "shell"
        } else {
            title.trim()
        }
        .to_owned(),
        cwd: cwd.trim().to_owned(),
        cmd: Vec::new(),
        cols: size.0,
        rows: size.1,
        token: token.map(str::to_owned),
    }
}

/// Inputs owned by the window when a local shell starts on its independent
/// resident. Native directory names are carried without a UTF-8 conversion.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct LocalTerminal {
    title: String,
    shell: String,
    place: Option<std::ffi::OsString>,
    launch_dir: std::ffi::OsString,
    size: (u16, u16),
}

impl LocalTerminal {
    fn from_window(title: &str, cwd: &str, size: (u16, u16)) -> Result<Self, String> {
        use std::path::PathBuf;
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let title = if title.trim().is_empty() {
            Path::new(&shell)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| shell.clone())
        } else {
            title.trim().to_owned()
        };
        let cwd = cwd.trim();
        let (place, launch_dir) = if cwd.is_empty() {
            (
                crate::cwd::standing(),
                std::env::current_dir().map_err(|e| e.to_string())?,
            )
        } else {
            let dir = match cwd {
                "~" => std::env::home_dir().ok_or_else(|| khor_catalog::msg::no_such_dir("~"))?,
                d if d.starts_with("~/") => std::env::home_dir()
                    .ok_or_else(|| khor_catalog::msg::no_such_dir(d))?
                    .join(&d[2..]),
                d => PathBuf::from(d),
            };
            if !dir.is_dir() {
                return Err(khor_catalog::msg::no_such_dir(dir.display().to_string()));
            }
            let launch_dir = if dir.is_absolute() {
                dir.clone()
            } else {
                std::env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(&dir)
            };
            (Some(dir), launch_dir)
        };
        Ok(Self {
            title,
            shell,
            place: place.map(PathBuf::into_os_string),
            launch_dir: launch_dir.into_os_string(),
            size,
        })
    }

    fn open(self, node: &Node) -> Result<SessionId, String> {
        let dir = Path::new(&self.launch_dir);
        if !dir.is_absolute() {
            return Err(khor_catalog::msg::no_such_dir(dir.display().to_string()));
        }
        node.open_persistent_in(
            crate::kind::SHELL,
            &self.title,
            &[self.shell],
            (self.size.0.clamp(20, 500), self.size.1.clamp(5, 200)),
            self.place.as_deref().map(Path::new),
            Some(dir),
        )
    }

    pub(crate) async fn start_on(self, node: std::sync::Arc<Node>) -> Result<SessionId, String> {
        static STARTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
        let seat = STARTS
            .try_acquire()
            .map_err(|_| "ResourceLimit".to_owned())?;
        let call =
            crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
        let by = crate::deadline::current();
        tokio::task::spawn_blocking(move || {
            let _held = (seat, call);
            if crate::deadline::expired(by) {
                return Err(khor_catalog::msg::session_open_unconfirmed(
                    "local terminal deadline",
                ));
            }
            self.open(&node)
        })
        .await
        .map_err(|e| khor_catalog::msg::session_open_unconfirmed(e.to_string()))?
    }
}

/// Prepare the same shell, title and directories when the caller already owns the node.
pub fn open_local_machine_terminal(
    node: &Node,
    title: &str,
    cwd: &str,
    size: (u16, u16),
) -> Result<SessionId, String> {
    LocalTerminal::from_window(title, cwd, size)?.open(node)
}

pub async fn desktop_machine_terminal(
    root: &Path,
    machine: &str,
    title: &str,
    cwd: &str,
    size: (u16, u16),
    token: Option<&str>,
) -> Result<SessionId, String> {
    let target = crate::link::MachineCardTarget::published(root).await?;
    let local = match target.local_channel() {
        Some(channel) => machine.is_empty() || machine == channel,
        None => legacy_local_row(root, machine).await?,
    };
    if !local {
        return opened_session(
            target
                .send(root, remote_machine_card(machine, title, cwd, size, token))
                .await?,
        );
    }
    let legacy = target.local_channel().is_none();
    if legacy {
        target.confirm_legacy_owner().await?;
    }
    let (title, cwd) = (title.to_owned(), cwd.to_owned());
    let terminal =
        crate::local_metadata::read(move || LocalTerminal::from_window(&title, &cwd, size)).await?;
    if legacy {
        // Older published residents have no local machine-card request.
        // Preserve their local path before submitting any IPC mutation.
        let node = Node::open_async(root.to_owned()).await?;
        return terminal.open(&node);
    }
    opened_session(
        target
            .send(root, crate::ipc::Op::OpenLocalTerminal { terminal })
            .await?,
    )
}

pub async fn open_agent(
    root: &Path,
    machine: &str,
    start: AgentStart,
    token: Option<&str>,
) -> Result<SessionId, String> {
    if let Some(session) = open_agent_on_resident(root, machine, &start, token).await? {
        return Ok(session);
    }
    let node = Node::open_async(root.to_path_buf()).await?;
    if machine.is_empty() || machine == node.name() {
        return crate::agent_open::start_here(
            root.to_path_buf(),
            Some(std::sync::Arc::new(node)),
            start,
            token.map(str::to_owned),
        )
        .await;
    }
    node.open_agent_on(
        machine,
        &start.dir,
        &start.title,
        &start.form,
        &start.agent,
        token,
    )
    .await
}

/// Managed windows require a published agent owner; the explicit root facade
/// above alone retains its original cold path when this returns None.
pub async fn open_agent_on_resident(
    root: &Path,
    machine: &str,
    start: &AgentStart,
    token: Option<&str>,
) -> Result<Option<SessionId>, String> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = (root, machine, start, token);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc;
        use khor_catalog::msg;

        let reply = crate::link::face_agent_on_resident(root, || ipc::Op::OpenAgentOn {
            machine: machine.to_owned(),
            dir: start.dir.clone(),
            title: start.title.clone(),
            form: start.form.clone(),
            agent: start.agent.clone(),
            token: token.map(str::to_owned),
        })
        .await
        .map_err(msg::session_open_unconfirmed)?;
        match reply {
            Some(ipc::Reply::OpenedOn { session }) => return Ok(Some(SessionId(session))),
            Some(ipc::Reply::Refused { why }) => return Err(why),
            Some(_) => return Err(msg::session_open_unconfirmed("unexpected resident reply")),
            None => {}
        }
    }
    Ok(None)
}

pub async fn open_acp_context_on_resident(
    root: &Path,
    machine: &str,
    request: &serde_json::Value,
) -> Result<
    Option<(
        crate::khor_agent::Report,
        Vec<crate::khor_agent::KhorAgentAccount>,
    )>,
    String,
> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let _ = (root, machine, request);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc;
        use khor_catalog::msg;

        let reply =
            crate::link::face_acp_context_on_resident(root, || ipc::Op::FaceAcpContextOpen {
                machine: machine.to_owned(),
                request: request.clone(),
            })
            .await
            .map_err(msg::session_open_unconfirmed)?;
        match reply {
            Some(ipc::Reply::FaceAcpContextOpened { report, accounts }) => {
                return Ok(Some((report, accounts)));
            }
            Some(ipc::Reply::Refused { why }) => return Err(why),
            Some(_) => return Err(msg::session_open_unconfirmed("unexpected resident reply")),
            None => {}
        }
    }
    Ok(None)
}
