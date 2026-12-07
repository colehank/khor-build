//! Read an external session without opening it or taking its writer. Replay is
//! staged until the response succeeds; callers may then publish it atomically.
use super::{client_capabilities, session_catalog::raw_request, *};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const MAX_UPDATES: usize = 100_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(28);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadCapabilities {
    pub supported: bool,
}
impl ReadCapabilities {
    pub fn from_initialize(hello: &Value) -> Result<Self, Refusal> {
        if hello["protocolVersion"].as_u64() != Some(1) {
            return Err(Refusal::Version(hello["protocolVersion"].to_string()));
        }
        Ok(Self {
            supported: hello["_meta"]["sessionRead"]["supported"].as_bool() == Some(true),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadSession {
    /// Complete ACP notification parameters, including source metadata.
    pub updates: Vec<Value>,
    /// None means the adapter supplied a full replay without cursor support.
    pub cursor: Option<String>,
    pub replace: bool,
}

struct Staged {
    session: String,
    updates: Vec<Value>,
    bytes: usize,
    failed: Option<String>,
}
impl Staged {
    fn note(&mut self, note: agent_client_protocol::UntypedMessage) -> Result<(), String> {
        let result = self.accept(note);
        if let Err(error) = &result { self.failed = Some(error.clone()); }
        result
    }
    fn accept(&mut self, note: agent_client_protocol::UntypedMessage) -> Result<(), String> {
        if let Some(error) = &self.failed { return Err(error.clone()); }
        if note.method != "session/update" {
            return Ok(());
        }
        // No subagent capability is advertised until the reader can qualify
        // child identities. Foreign sessions must not contaminate this view.
        if note.params["sessionId"].as_str() != Some(self.session.as_str()) {
            return Err("Read replay belongs to a different session".into());
        }
        let bytes = serde_json::to_vec(&note.params).map_err(|e| e.to_string())?.len();
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > MAX_BYTES || self.updates.len() >= MAX_UPDATES {
            return Err("Read replay exceeds its content budget".into());
        }
        self.updates.push(note.params);
        Ok(())
    }
    fn clear(&mut self) {
        self.updates.clear();
        self.bytes = 0;
        self.failed = None;
    }
}

/// Uses only initialize and the advertised _session/read extension. Cancelling
/// this future drops its connection owner; no detached read or agent remains.
pub async fn read_session(
    command: &str,
    session: &str,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
) -> Result<ReadSession, Refusal> {
    if session.is_empty() || session.len() > 4096 || session.chars().any(char::is_control)
        || cwd.as_ref().is_some_and(|path| !path.is_absolute())
        || cursor.as_ref().is_some_and(|id| id.is_empty() || id.len() > 16 * 1024)
    {
        return Err(Refusal::Wont("Invalid read-only session reference".into()));
    }
    let agent = AcpAgent::from_str(command).map_err(|e| Refusal::Wont(e.to_string()))?;
    read_on(agent, session.to_owned(), cwd, cursor).await
}

async fn read_on(
    agent: impl agent_client_protocol::ConnectTo<Client>,
    session: String,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
) -> Result<ReadSession, Refusal> {
    let stage = Arc::new(Mutex::new(Staged { session: session.clone(), updates: Vec::new(), bytes: 0, failed: None }));
    let notes = stage.clone();
    let (tx, rx) = oneshot::channel();
    let driver = Client.builder()
        .on_receive_notification(async move |note: agent_client_protocol::UntypedMessage, _cx| {
            notes.lock().map_err(|_| agent_client_protocol::util::internal_error("Read buffer poisoned"))?
                .note(note).map_err(agent_client_protocol::util::internal_error)
        }, agent_client_protocol::on_receive_notification!())
        .connect_with(agent, move |connection: ConnectionTo<Agent>| async move {
            let answer = read_connected(&connection, &stage, session, cwd, cursor).await;
            let _ = tx.send(answer);
            Ok(())
        });
    tokio::time::timeout(DEADLINE, driver).await
        .map_err(|_| Refusal::Wont("The agent did not finish reading within 28 seconds".into()))?
        .map_err(|e| Refusal::Wont(e.to_string()))?;
    rx.await.map_err(|_| Refusal::Wont("The agent ended before completing the read".into()))?
}

async fn read_connected(
    connection: &ConnectionTo<Agent>, stage: &Arc<Mutex<Staged>>,
    session: String, cwd: Option<PathBuf>, cursor: Option<String>,
) -> Result<ReadSession, Refusal> {
    let mut init = serde_json::to_value(InitializeRequest::new(ProtocolVersion::V1))
        .map_err(|e| Refusal::Wont(e.to_string()))?;
    init["clientCapabilities"] = serde_json::to_value(client_capabilities())
        .map_err(|e| Refusal::Wont(e.to_string()))?;
    init["clientCapabilities"]["session"]["cursors"] = json!({});
    let hello = raw_request(connection, "initialize", init).await?;
    if !ReadCapabilities::from_initialize(&hello)?.supported {
        return Err(Refusal::Wont("This agent does not advertise read-only session history".into()));
    }
    let mut replacing = cursor.is_none();
    let mut params = json!({"sessionId":session,"replayFrom":cursor.as_ref().map_or_else(
        || json!({"type":"start"}), |id| json!({"type":"cursor","cursorId":id}))});
    if let Some(cwd) = cwd { params["cwd"] = json!(cwd); }
    // Retain the structured error long enough to distinguish cursor invalidation
    // from authentication, transport or source errors. Only the former retries.
    let request = |params: Value| async {
        connection.send_request(agent_client_protocol::UntypedMessage::new("_session/read", params)?)
            .block_task().await
    };
    let answer = match request(params.clone()).await {
        Ok(answer) => answer,
        Err(error) => {
            let invalid = error.code == ErrorCode::InvalidParams
                && error.data.as_ref().is_some_and(|data| data["reason"].as_str() == Some("invalid_cursor"));
            if cursor.is_none() || !invalid { return Err(refusal(error)); }
            stage.lock().map_err(|_| Refusal::Wont("Read buffer poisoned".into()))?.clear();
            params["replayFrom"] = json!({"type":"start"});
            replacing = true;
            request(params).await.map_err(refusal)?
        }
    };
    let next = answer.get("cursorId").filter(|v| !v.is_null()).map(|v| {
        v.as_str().filter(|id| !id.is_empty() && id.len() <= 16 * 1024).map(str::to_owned)
            .ok_or_else(|| Refusal::Wont("Invalid session read cursor".into()))
    }).transpose()?;
    // Older adapters return {} for a full replay, even after a cursor request.
    let replace = replacing || next.is_none();
    let mut stage = stage.lock().map_err(|_| Refusal::Wont("Read buffer poisoned".into()))?;
    if let Some(error) = stage.failed.take() { return Err(Refusal::Wont(error)); }
    let updates = std::mem::take(&mut stage.updates);
    Ok(ReadSession { updates, cursor: next, replace })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_is_an_explicit_extension_not_load_or_list() {
        let base = json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{}}}});
        assert!(!ReadCapabilities::from_initialize(&base).unwrap().supported);
        let mut read = base;
        read["_meta"] = json!({"sessionRead":{"supported":true}});
        assert!(ReadCapabilities::from_initialize(&read).unwrap().supported);
    }
    #[test]
    fn replay_retains_rich_metadata_but_refuses_foreign_sessions() {
        let mut staged = Staged { session:"own".into(),updates:vec![],bytes:0,failed:None };
        let note = json!({"sessionId":"own","update":{"sessionUpdate":"tool_call","toolCallId":"a","kind":"read","_meta":{"provider":{"action":"read"}}}});
        staged.note(agent_client_protocol::UntypedMessage::new("session/update", &note).unwrap()).unwrap();
        assert_eq!(staged.updates, vec![note]);
        assert!(staged.note(agent_client_protocol::UntypedMessage::new("session/update", json!({"sessionId":"other"})).unwrap()).is_err());
    }
}
