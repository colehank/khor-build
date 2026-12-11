//! Desktop SSH jobs belong to the selected node, independently of the window.
use crate::{Node, join, satellite::Dest};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;

/// Local authenticated IPC only. The existing add_on path still refuses a
/// password/passphrase before constructing a device-network request.
#[derive(Serialize, Deserialize)]
pub struct Add {
    pub host: String,
    pub port: Option<u16>,
    pub jump: Option<String>,
    pub on: Option<String>,
    pub identity: Option<String>,
    pub secret: Option<String>,
    pub install: bool,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Add {
        token: String,
        ask: Add,
    },
    Promote {
        token: String,
        machine: String,
    },
    Read {
        token: String,
    },
    CopyId {
        argv: Vec<String>,
        workdir: crate::console_submit::Workdir,
    },
}
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // IPC's Op/Handoff debug must never expose the form's secret.
        f.write_str("DesktopSshRequest")
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Run(join::Run),
    Opened(crate::SessionId),
}

pub(crate) struct State {
    runs: Mutex<VecDeque<(String, Arc<Mutex<join::Run>>)>>,
    work: Arc<Semaphore>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            runs: Mutex::new(VecDeque::new()),
            work: Arc::new(Semaphore::new(4)),
        }
    }
}

struct Completion(Arc<Mutex<join::Run>>);
impl Completion {
    fn finish(&self, result: Result<join::Added, String>) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).done = Some(result);
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        let mut run = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if run.done.is_none() {
            run.done = Some(Err(khor_catalog::msg::app_node_stopped().into()));
        }
    }
}

fn read(node: &Node, token: &str) -> Result<join::Run, String> {
    node.require_serving()?;
    let runs = node
        .desktop_join
        .runs
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let run = runs
        .iter()
        .find(|(key, _)| key == token)
        .ok_or_else(|| khor_catalog::msg::add_lost().to_owned())?;
    let value = run.1.lock().unwrap_or_else(|p| p.into_inner()).clone();
    Ok(value)
}

fn start(node: Arc<Node>, token: String, work: Work) -> Result<join::Run, String> {
    node.require_serving()?;
    let runtime = node
        .resident_runtime
        .get()
        .cloned()
        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?;
    let mut runs = node
        .desktop_join
        .runs
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    // Original token semantics: the first operation wins; another ask never
    // restarts it, including after its ACK was lost or the window quit.
    if let Some((_, run)) = runs.iter().find(|(key, _)| key == &token) {
        return Ok(run.lock().unwrap_or_else(|p| p.into_inner()).clone());
    }
    let seat = node
        .desktop_join
        .work
        .clone()
        .try_acquire_owned()
        .map_err(|_| "ResourceLimit".to_owned())?;
    let call = crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
    while runs
        .iter()
        .filter(|(_, run)| run.lock().unwrap_or_else(|p| p.into_inner()).done.is_some())
        .count()
        >= 8
    {
        let index = runs
            .iter()
            .position(|(_, run)| run.lock().unwrap_or_else(|p| p.into_inner()).done.is_some())
            .unwrap();
        runs.remove(index);
    }
    let run = Arc::new(Mutex::new(join::Run::default()));
    runs.push_back((token, run.clone()));
    drop(runs);
    let completion = Completion(run.clone());
    let owner = node.clone();
    let task_runtime = runtime.clone();
    runtime.spawn_blocking(move || {
        // These captures also drop if the runtime cancels the closure before
        // it starts. Once physical SSH work begins, it retains its role/seat.
        let _held = (seat, call);
        let result = (|| {
            owner.require_serving()?;
            let mut marks = |step, mark| {
                completion
                    .0
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .marks
                    .push((step, mark))
            };
            match work {
                Work::Add(ask) => {
                    let to = Dest::new(
                        ask.host,
                        ask.jump.as_deref().filter(|j| !j.trim().is_empty()),
                    )
                    .on_port(ask.port)
                    .with_identity(ask.identity.as_deref().filter(|k| !k.trim().is_empty()));
                    match ask
                        .on
                        .as_deref()
                        .filter(|m| !m.is_empty() && *m != owner.name())
                    {
                        Some(machine) => {
                            let to = match ask.secret {
                                Some(_) if to.identity.is_some() => to.with_passphrase(true),
                                Some(_) => to.with_password(true),
                                None => to,
                            };
                            task_runtime.block_on(Box::pin(owner.add_on_resident(
                                machine,
                                &to,
                                None,
                                !ask.install,
                                &mut marks,
                            )))
                        }
                        None => owner.add_over_ssh(
                            &to,
                            None,
                            !ask.install,
                            ask.secret.as_deref(),
                            &mut marks,
                        ),
                    }
                }
                Work::Promote(machine) => owner.promote(&machine, &mut marks),
            }
        })();
        completion.finish(result);
    });
    let value = run.lock().unwrap_or_else(|p| p.into_inner()).clone();
    Ok(value)
}

enum Work {
    Add(Add),
    Promote(String),
}

pub async fn resident(node: Arc<Node>, request: Request) -> Result<Reply, String> {
    node.require_serving()?;
    match request {
        Request::Read { token } => read(&node, &token).map(Reply::Run),
        Request::Add { token, mut ask } => {
            ask.host = ask.host.trim().to_owned();
            if ask.host.is_empty() {
                return Err(khor_catalog::msg::add_need_host().into());
            }
            start(node, token, Work::Add(ask)).map(Reply::Run)
        }
        Request::Promote { token, machine } => {
            start(node, token, Work::Promote(machine)).map(Reply::Run)
        }
        Request::CopyId { argv, workdir } => {
            // Preserve the caller's original launch directory and independently
            // recorded standing directory, not the resident's own cwd.
            let runtime = node
                .resident_runtime
                .get()
                .cloned()
                .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?;
            let seat = node
                .desktop_join
                .work
                .clone()
                .try_acquire_owned()
                .map_err(|_| "ResourceLimit".to_owned())?;
            let call = crate::khor_agent::runtime::enter_observer_for(
                node.root(),
                &node.agent_generation,
            )?;
            let by = crate::deadline::current();
            let (send, receive) = tokio::sync::oneshot::channel();
            runtime.spawn_blocking(move || {
                let _held = (seat, call);
                if send.is_closed() || crate::deadline::expired(by) {
                    return;
                }
                let result = node.require_serving().and_then(|()| {
                    node.open_console_stream(
                        &workdir,
                        crate::kind::SHELL,
                        "ssh-copy-id",
                        &argv,
                        (80, 24),
                    )
                });
                let _ = send.send(result);
            });
            receive
                .await
                .map_err(|error| error.to_string())?
                .map(Reply::Opened)
        }
    }
}

pub async fn published(root: &Path, request: Request) -> Result<Reply, String> {
    crate::link::desktop_join_published(root, request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_ssh_request_keeps_wire_fields_but_never_debugs_the_secret() {
        let secret = "fixture-only-local-ssh-secret";
        let request = Request::Add {
            token: "original-token".into(),
            ask: Add {
                host: "original-host".into(),
                port: Some(2202),
                jump: Some("original-jump".into()),
                on: None,
                identity: Some("key path 中".into()),
                secret: Some(secret.into()),
                install: false,
            },
        };
        let handoff = crate::ipc::Handoff {
            cookie: "fixture-only-cookie".into(),
            op: crate::ipc::Op::FaceJoin { request },
        };
        assert!(!format!("{handoff:?}").contains(secret));
        let bytes = crate::proto::encode(&handoff).unwrap();
        let decoded: crate::ipc::Handoff = crate::proto::decode(&bytes).unwrap();
        assert_eq!(decoded.cookie, "fixture-only-cookie");
        assert_eq!(decoded.op.name(), "FaceJoin");
        assert_eq!(decoded.op.deadline(), crate::ipc::DEADLINE_LOCAL);
        let crate::ipc::Op::FaceJoin {
            request: Request::Add { token, ask },
        } = decoded.op
        else {
            panic!("another local request")
        };
        assert_eq!(token, "original-token");
        assert_eq!(ask.host, "original-host");
        assert_eq!(ask.port, Some(2202));
        assert_eq!(ask.jump.as_deref(), Some("original-jump"));
        assert_eq!(ask.identity.as_deref(), Some("key path 中"));
        assert_eq!(ask.secret.as_deref(), Some(secret));
        assert!(!ask.install);
    }

    #[test]
    fn a_dropped_physical_closure_cannot_leave_its_accepted_progress_live() {
        let run = Arc::new(Mutex::new(join::Run::default()));
        drop(Completion(run.clone()));
        assert_eq!(
            run.lock()
                .unwrap()
                .done
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap_err(),
            khor_catalog::msg::app_node_stopped()
        );
        let completed = Arc::new(Mutex::new(join::Run::default()));
        let completion = Completion(completed.clone());
        completion.finish(Err("original SSH refusal".into()));
        drop(completion);
        assert_eq!(
            completed
                .lock()
                .unwrap()
                .done
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap_err(),
            "original SSH refusal"
        );
    }
}
