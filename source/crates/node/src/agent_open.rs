//! A create token fences ACP startup before the provider can assign an ID.

use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};

use khor_catalog::msg;
use serde::{Deserialize, Serialize};

use crate::{Node, SessionId, once};

pub(crate) static STARTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

#[cfg(all(test, target_os = "linux"))]
#[path = "agent_open_runtime_tests.rs"]
mod runtime_tests;

#[derive(Serialize)]
pub struct AgentStart {
    pub dir: String,
    pub title: String,
    pub form: String,
    pub agent: String,
}

pub(crate) async fn start_here(
    root: PathBuf,
    resident: Option<Arc<Node>>,
    start: AgentStart,
    token: Option<String>,
) -> Result<SessionId, String> {
    run_here(root, resident, token, move |node, token| {
        let Some(token) = token else {
            return node.start_session(&start.dir, &start.title, &start.form, &start.agent);
        };
        let fingerprint = blake3::hash(&crate::proto::encode(&start)?)
            .to_hex()
            .to_string();
        fenced(node.root(), token, fingerprint, |before_launch| {
            node.start_session_before_launch(
                &start.dir,
                &start.title,
                &start.form,
                &start.agent,
                before_launch,
            )
        })
    })
    .await
}

pub(crate) async fn run_here<T: Send + 'static>(
    root: PathBuf,
    resident: Option<Arc<Node>>,
    token: Option<String>,
    run: impl FnOnce(&Node, Option<&str>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let held = match &token {
        Some(token) if once::valid(token) => Some(once::lock(token).await),
        Some(_) => return Err(msg::create_token_bad().into()),
        None => None,
    };
    let owner = match &resident {
        Some(node) => crate::face_io::Owner::node(node.clone())?,
        None => crate::face_io::Owner::caller(),
    };
    let permit = STARTS.acquire().await.map_err(|error| error.to_string())?;
    owner.check()?;
    owner
        .runtime()
        .spawn_blocking(move || {
            // Caller timeouts must leave the operation in charge of both slots.
            let (_held, _permit) = (held, permit);
            let standalone;
            let node = match resident.as_deref() {
                Some(node) => node,
                None => {
                    standalone = Node::open(root)?;
                    &standalone
                }
            };
            // Accepted startup is not a cancellable read: even a queued launch
            // keeps its original token and seat after the caller stops waiting.
            let result = run(node, token.as_deref());
            drop(owner);
            result
        })
        .await
        .map_err(msg::session_open_unconfirmed)?
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    fingerprint: String,
    session: Option<SessionId>,
}

pub(crate) fn fenced(
    root: &Path,
    token: &str,
    fingerprint: String,
    launch: impl FnOnce(&mut dyn FnMut() -> Result<(), String>) -> Result<SessionId, String>,
) -> Result<SessionId, String> {
    let directory = root.join(".khor/agent-opened");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let _gate = crate::remote_cancel::gate(&directory.join(format!("{token}.lock")))
        .map_err(msg::session_open_unconfirmed)?;
    let path = directory.join(format!("{token}.json"));
    match fs::read(&path) {
        Ok(bytes) => {
            let mut receipt: Receipt =
                serde_json::from_slice(&bytes).map_err(msg::session_open_unconfirmed)?;
            if receipt.fingerprint != fingerprint {
                return Err(msg::create_token_reused().into());
            }
            if let Some(session) = receipt.session {
                return Ok(session);
            }
            let session =
                legacy_session(root, token)?.ok_or_else(|| msg::session_open_unconfirmed(""))?;
            receipt.session = Some(session.clone());
            once::publish(&path, &receipt).map_err(msg::session_open_unconfirmed)?;
            return Ok(session);
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(msg::session_open_unconfirmed(error)),
    }
    if let Some(session) = legacy_session(root, token)? {
        return Ok(session);
    }

    let mut receipt = Receipt {
        fingerprint,
        session: None,
    };
    let mut launch_admitted = false;
    let result = launch(&mut || {
        // Sync the new receipt directory's entry before it can gate a spawn.
        #[cfg(unix)]
        File::open(root.join(".khor"))
            .and_then(|parent| parent.sync_all())
            .map_err(|error| error.to_string())?;
        once::publish(&path, &receipt)?;
        launch_admitted = true;
        Ok(())
    });
    let session = match result {
        Ok(session) => session,
        Err(error) if launch_admitted => return Err(msg::session_open_unconfirmed(error)),
        Err(error) => return Err(error),
    };
    // Legacy successful receipts remain visible across a rollback.
    once::note(root, token, &session.0).map_err(msg::session_open_unconfirmed)?;
    receipt.session = Some(session.clone());
    once::publish(&path, &receipt).map_err(msg::session_open_unconfirmed)?;
    Ok(session)
}

fn legacy_session(root: &Path, token: &str) -> Result<Option<SessionId>, String> {
    match once::read_receipt(root, token).map_err(msg::session_open_unconfirmed)? {
        Some(session) if session.starts_with("tui/") && session.len() > "tui/".len() => {
            Ok(Some(SessionId(session)))
        }
        Some(_) => Err(msg::create_token_reused().into()),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preflight_refusal_does_not_consume_the_token() {
        let root = crate::testdir::TempTree::fresh("agent-open-preflight");
        let token = "agent-create-fixture-1";
        let no = fenced(&root, token, "original".into(), |_| {
            Err("invalid path".into())
        });
        assert_eq!(no.unwrap_err(), "invalid path");
        let id = fenced(&root, token, "changed".into(), |admit| {
            admit()?;
            Ok(SessionId("tui/confirmed".into()))
        })
        .unwrap();
        assert_eq!(once::made(&root, token), Some(id.0.clone()));
        assert_eq!(
            fenced(&root, token, "changed".into(), |_| panic!(
                "must not relaunch"
            ))
            .unwrap(),
            id
        );
        assert!(
            fenced(&root, token, "original".into(), |_| panic!(
                "must not rebind"
            ))
            .is_err()
        );
    }

    #[test]
    fn a_started_agent_with_no_receipt_is_fenced_across_another_attempt() {
        let root = crate::testdir::TempTree::fresh("agent-open-interrupted");
        let token = "agent-create-fixture-2";
        let lost = fenced(&root, token, "original".into(), |admit| {
            admit()?;
            Err("lost startup acknowledgement".into())
        });
        assert!(lost.unwrap_err().contains("lost startup acknowledgement"));
        assert_eq!(
            fenced(&root, token, "original".into(), |_| panic!(
                "must not relaunch"
            ))
            .unwrap_err(),
            msg::session_open_unconfirmed("")
        );

        // A crash between the legacy success and the new receipt is recoverable.
        once::note(&root, token, "tui/known").unwrap();
        assert_eq!(
            fenced(&root, token, "original".into(), |_| panic!(
                "must not relaunch"
            ))
            .unwrap(),
            SessionId("tui/known".into())
        );
        assert!(
            fenced(&root, token, "changed".into(), |_| panic!(
                "must not rebind"
            ))
            .is_err()
        );
    }
}
