//! One foreground or independent resident owns the whole Agent request.
use std::{path::Path, sync::Arc};

use crate::{Node, ipc, khor_agent::KhorAgentAccount};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct KhorAgentView {
    #[ts(type = "unknown")]
    pub data: Option<serde_json::Value>,
    pub config: Option<crate::AgentConfig>,
    pub accounts: Vec<KhorAgentAccount>,
    pub run: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub machine: String,
    pub action: String,
    pub payload: serde_json::Value,
}

impl Request {
    pub(crate) fn deadline(&self) -> std::time::Duration {
        match self.action.as_str() {
            "put_paths" => ipc::DEADLINE_TRANSFER,
            "catalog" => ipc::DEADLINE_LOCAL,
            _ => ipc::DEADLINE_FAR,
        }
    }
}

pub async fn on(
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
    action: &str,
    payload: &serde_json::Value,
) -> Result<KhorAgentView, String> {
    if node.is_none() {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(view) = external(root, machine, action, payload, false).await? {
            return Ok(view);
        }
    }
    Box::pin(execute(root, node, machine, action, payload)).await
}

/// A packaged client that has connected to its separate resident must
/// report disconnection before considering older protocol capabilities.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub async fn desktop(
    root: &Path,
    machine: &str,
    action: &str,
    payload: &serde_json::Value,
) -> Result<KhorAgentView, String> {
    if let Some(view) = external(root, machine, action, payload, true).await? {
        return Ok(view);
    }
    Box::pin(execute(root, None, machine, action, payload)).await
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
async fn external(
    root: &Path,
    machine: &str,
    action: &str,
    payload: &serde_json::Value,
    required: bool,
) -> Result<Option<KhorAgentView>, String> {
    let unconfirmed = |why: String| {
        if action == "manage" && payload["operation"] == "acp_open" {
            khor_catalog::msg::session_open_unconfirmed(why)
        } else if action == "put_paths" {
            khor_catalog::msg::file_edit_unconfirmed(why)
        } else {
            why
        }
    };
    let reply = crate::link::face_agent_view_on_resident(
        root,
        required,
        || Request {
            machine: machine.to_owned(),
            action: action.to_owned(),
            payload: payload.clone(),
        },
        &unconfirmed,
    )
    .await?;
    match reply {
        Some(ipc::Reply::FaceAgentView { view }) => Ok(Some(view)),
        Some(ipc::Reply::Refused { why }) => Err(why),
        Some(other) => Err(unconfirmed(khor_catalog::msg::serve_non_answer(
            format_args!("{other:?}"),
        ))),
        None => Ok(None),
    }
}

// File batches may outlive a control request. Keep their encoders and
// decoders separate so a slow landing cannot prevent Stop or Answer.
struct ReplySeats {
    files: tokio::sync::Semaphore,
    commands: tokio::sync::Semaphore,
    control: tokio::sync::Semaphore,
}
impl ReplySeats {
    const fn new() -> Self {
        Self {
            files: tokio::sync::Semaphore::const_new(2),
            commands: tokio::sync::Semaphore::const_new(4),
            control: tokio::sync::Semaphore::const_new(2),
        }
    }

    fn take(
        &'static self,
        request: &Request,
    ) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
        let seats = match request.action.as_str() {
            "put_paths" => &self.files,
            "stop" | "answer" | "cancel_retry" | "cancel_status" => &self.control,
            "manage" if request.payload["operation"] == "cancel" => &self.control,
            _ => &self.commands,
        };
        seats
            .try_acquire()
            .map_err(|_| khor_catalog::msg::storage_io_busy().to_owned())
    }
}

pub(crate) fn decode_seat(
    request: &Request,
) -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static SEATS: ReplySeats = ReplySeats::new();
    SEATS.take(request)
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    use ipc::reply_stream;
    static SEATS: ReplySeats = ReplySeats::new();
    let (mut reader, mut writer) = stream.into_split();
    ipc::lease::within(&mut reader, by, async {
        if !authenticated || by.is_none() {
            let why = if authenticated {
                "Agent request requires an IPC lease".to_owned()
            } else {
                khor_catalog::msg::handoff_wrong_cookie().to_owned()
            };
            return reply_stream::refuse(reply_stream::AGENT, &mut writer, why).await;
        }
        let seat = match SEATS.take(&request) {
            Ok(seat) => Arc::new(seat),
            Err(why) => return reply_stream::refuse(reply_stream::AGENT, &mut writer, why).await,
        };
        let call = match crate::khor_agent::runtime::enter_observer_for(
            node.root(),
            &node.agent_generation,
        ) {
            Ok(call) => Arc::new(call),
            Err(why) => return reply_stream::refuse(reply_stream::AGENT, &mut writer, why).await,
        };
        let reply = match resident(&node, request).await {
            Ok(view) => ipc::Reply::FaceAgentView { view },
            Err(why) => ipc::Reply::Refused { why },
        };
        reply_stream::send(
            &mut writer,
            reply_stream::AGENT,
            by,
            (node, seat.clone(), call.clone()),
            move |_| reply,
        )
        .await
    })
    .await
}

pub(crate) async fn resident(node: &Arc<Node>, request: Request) -> Result<KhorAgentView, String> {
    Box::pin(execute(
        node.root(),
        Some(node),
        &request.machine,
        &request.action,
        &request.payload,
    ))
    .await
}

enum AgentNode<'a> {
    Foreground(&'a Arc<Node>),
    Standalone(Arc<Node>),
}

impl AgentNode<'_> {
    async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        match self {
            Self::Foreground(node) => node.read_agent_metadata(read).await,
            Self::Standalone(node) => read(node),
        }
    }

    async fn reconcile(&self) -> Result<(), String> {
        match self {
            Self::Foreground(node) if node.hosts() => node.reconcile_foreground_agent().await,
            Self::Standalone(node) if node.hosts() => node.reconcile_agent(),
            _ => Ok(()),
        }
    }

    async fn action(
        &self,
        machine: &str,
        action: crate::khor_agent::Action,
    ) -> Result<crate::khor_agent::Report, String> {
        match self {
            Self::Foreground(node) => Box::pin(node.khor_agent_resident(machine, action)).await,
            Self::Standalone(node) => Box::pin(node.khor_agent_on(machine, action)).await,
        }
    }

    async fn put_paths(
        &self,
        home: Option<String>,
        paths: Vec<String>,
        into: String,
    ) -> Result<Vec<String>, String> {
        let runtime = tokio::runtime::Handle::current();
        let deliver = move |node: &Node, resident: bool| {
            let Some(home) = home else {
                return node.land_local_paths(&paths, &into);
            };
            let into = (!into.is_empty()).then_some(into.as_str());
            runtime.block_on(async {
                let mut landed = Vec::with_capacity(paths.len());
                for path in &paths {
                    let dest = if resident {
                        Box::pin(node.drop_file_resident_until(
                            "",
                            path,
                            &home,
                            into,
                            |_| {},
                            || false,
                        ))
                        .await?
                    } else {
                        Box::pin(node.drop_file_until("", path, &home, into, |_| {}, || false))
                            .await?
                    };
                    landed.push(dest);
                }
                Ok(landed)
            })
        };
        match self {
            Self::Foreground(n) => n.land_agent_files(move |n| deliver(n, true)).await,
            Self::Standalone(n) => {
                let n = n.clone();
                tokio::task::spawn_blocking(move || deliver(&n, false))
                    .await
                    .map_err(|error| error.to_string())?
            }
        }
    }
}

async fn execute(
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
    action: &str,
    payload: &serde_json::Value,
) -> Result<KhorAgentView, String> {
    let board = payload["session"]
        .as_str()
        .unwrap_or(crate::wide::BROADCAST);
    let local_read = action == "read" && machine.is_empty() && board == crate::wide::BROADCAST;
    if let Some(node) = node
        && (action == "catalog" || local_read)
    {
        let (config, accounts) = node.khor_agent_local_view(board, local_read).await?;
        return Ok(KhorAgentView {
            data: (action == "catalog").then(crate::khor_agent::providers),
            config,
            accounts,
            run: None,
        });
    }
    if action == "manage" && payload["operation"] == "acp_open" {
        let opened = match node {
            Some(node) => Some(
                node.open_acp_context_resident(machine, payload.clone())
                    .await?,
            ),
            None => {
                crate::face_control::open_acp_context_on_resident(root, machine, payload).await?
            }
        };
        if let Some((report, accounts)) = opened {
            return Ok(KhorAgentView {
                data: report.data,
                config: report.config,
                accounts,
                run: report.run,
            });
        }
    }
    let n = if let Some(node) = node {
        AgentNode::Foreground(node)
    } else {
        let opened = if matches!(action, "stop" | "answer" | "cancel_status" | "cancel_retry") {
            Node::try_open(root.to_owned())?
        } else if matches!(action, "configure" | "create")
            || (action == "manage" && payload["operation"].as_str() != Some("cancel"))
        {
            Node::open_foreground_async(root.to_path_buf()).await?
        } else {
            Node::open_async(root.to_owned()).await?
        };
        AgentNode::Standalone(Arc::new(opened))
    };
    let string = |key: &str| {
        payload[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| khor_catalog::msg::agent_arguments().to_owned())
    };
    let session = board.to_owned();
    let mut config = n
        .read(move |node| node.khor_agent_config_in(&session))
        .await?;
    let mut run = None;
    let mut data = None;
    if action == "catalog" {
        data = Some(crate::khor_agent::providers());
    } else if action == "read" {
        if board == crate::wide::BROADCAST {
            n.reconcile().await?;
            if !machine.is_empty() {
                let report = n.action(machine, crate::khor_agent::Action::Read).await?;
                config = report.config;
                data = report.data;
            }
        } else {
            let session = board.to_owned();
            let conversation = n.read(move |node| node.khor_conversation(&session)).await?;
            let home = conversation.home.clone();
            let report = n
                .action(
                    &home,
                    crate::khor_agent::Action::Conversation {
                        session: board.into(),
                        action: Box::new(crate::khor_agent::Action::Read),
                    },
                )
                .await?;
            config = report.config;
            let commands = report
                .data
                .map(|data| data["commands"].clone())
                .unwrap_or_default();
            data = Some(serde_json::json!({"conversation":conversation,"commands":commands}));
        }
    } else if action == "put_paths" {
        let paths: Vec<String> = serde_json::from_value(payload["paths"].clone())
            .map_err(|_| khor_catalog::msg::agent_arguments().to_owned())?;
        let into: Option<String> = serde_json::from_value(payload["into"].clone())
            .map_err(|_| khor_catalog::msg::agent_arguments().to_owned())?;
        // A caller cannot redirect a conversation's files by supplying another
        // machine. The conversation, just like its prompt, owns execution home.
        let home = if board == crate::wide::BROADCAST {
            None
        } else {
            let session = board.to_owned();
            n.read(move |node| {
                let home = node.khor_conversation(&session)?.home;
                Ok((home != node.device_str()).then_some(home))
            })
            .await?
        };
        let paths = n.put_paths(home, paths, into.unwrap_or_default()).await?;
        data = Some(serde_json::json!(paths));
    } else {
        let action = match action {
            "create" => crate::khor_agent::Action::CreateConversation {
                token: string("token")?,
                title: string("title")?,
                cwd: string("cwd")?,
                selection: serde_json::from_value(payload["selection"].clone())
                    .map_err(|_| khor_catalog::msg::agent_arguments().to_owned())?,
            },
            "history" => crate::khor_agent::Action::Manage {
                request: serde_json::json!({"operation":"history","run":string("run")?,"session":board}),
            },
            "manage" => crate::khor_agent::Action::Manage {
                request: payload.clone(),
            },
            "configure" => crate::khor_agent::Action::Configure {
                account: string("account")?,
                model: string("model")?,
            },
            "prompt" => crate::khor_agent::Action::Prompt {
                token: string("token")?,
                text: string("text")?,
            },
            "answer" => crate::khor_agent::Action::Answer {
                run: string("run")?,
                ask: string("ask")?,
                allow: payload["allow"]
                    .as_bool()
                    .ok_or_else(|| khor_catalog::msg::agent_arguments().to_owned())?,
            },
            "cancel_status" => crate::khor_agent::Action::CancellationStatus {
                run: string("run")?,
            },
            "cancel_retry" => crate::khor_agent::Action::RetryCancellation {
                run: string("run")?,
            },
            "stop" => crate::khor_agent::Action::Stop {
                run: string("run")?,
            },
            _ => return Err(khor_catalog::msg::unknown_action(action)),
        };
        // Every action names its execution home; empty must never mean here.
        if machine.is_empty() {
            return Err(khor_catalog::msg::agent_not_configured().into());
        }
        let action = if board == crate::wide::BROADCAST
            || matches!(
                action,
                crate::khor_agent::Action::CreateConversation { .. }
                    | crate::khor_agent::Action::Manage { .. }
            ) {
            action
        } else {
            crate::khor_agent::Action::Conversation {
                session: board.into(),
                action: Box::new(action),
            }
        };
        let report = n.action(machine, action).await?;
        config = report.config;
        run = report.run;
        data = report.data;
    }
    let accounts = n.read(Node::khor_agent_accounts_view).await?;
    Ok(KhorAgentView {
        data,
        config,
        accounts,
        run,
    })
}

impl Node {
    /// Keep the exact file-copy, receipt and retry rules for both Agent faces.
    pub fn land_local_paths(&self, paths: &[String], into: &str) -> Result<Vec<String>, String> {
        let root = self.root();
        let into = crate::road::tidy_setting(into)?;
        let dir = if into.is_empty() {
            self.receive_dir()?
        } else {
            crate::drops::named_dir(&crate::road::expand(root, &into).display().to_string())?
        };
        let mut out = Vec::with_capacity(paths.len());
        for p in paths {
            let src = Path::new(p);
            let (digest, size) = crate::transfer::digest_file(src)?;
            // The same bytes are the same file: kept, not copied again.
            if let Some(r) = crate::road::receipt(root, &digest)
                .filter(|r| r.path.parent() == Some(dir.as_path()))
            {
                out.push(r.path.display().to_string());
                continue;
            }
            let name = crate::transfer::safe_name(
                src.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
            );
            let at = crate::drops::landing(&dir, &name)?;
            let copied = std::fs::copy(src, &at.part)
                .map_err(|e| khor_catalog::msg::cant_read(src.display(), e))
                .and_then(|_| std::fs::rename(&at.part, &at.dest).map_err(|e| e.to_string()));
            if let Err(why) = copied {
                let _ = std::fs::remove_file(&at.part);
                return Err(why);
            }
            crate::road::record(
                root,
                &crate::road::Receipt {
                    digest,
                    name: name.clone(),
                    path: at.dest.clone(),
                    size,
                    from: self.device_str().to_owned(),
                    at_ms: crate::road::now_ms(),
                    mode: crate::road::Mode::Direct,
                },
            )?;
            out.push(at.dest.display().to_string());
        }
        Ok(out)
    }
}
