//! Read an external session without opening it or taking its writer. Replay is
//! staged until the response succeeds; callers may then publish it atomically.
use super::{client_capabilities, session_catalog::raw_request, *};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const MAX_UPDATES: usize = 1_000_000;
const MAX_BYTES: usize = 512 * 1024 * 1024;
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

#[derive(Debug)]
pub struct ReadSession {
    /// Complete ACP notification parameters, including source metadata.
    pub updates: ReadReplay,
    /// None means the adapter supplied a full replay without cursor support.
    pub cursor: Option<String>,
    pub replace: bool,
    /// Optional configuration in an adapter's read response, kept separate
    /// from transcript cursors so a metadata-only change never duplicates history.
    pub configuration: Option<Value>,
}

/// An unpublished replay is spooled to an anonymous temporary file. Large
/// histories stay bounded by disk bytes rather than a Vec of parsed images.
#[derive(Debug)]
pub struct ReadReplay {
    file: std::fs::File,
    count: usize,
}
impl ReadReplay {
    fn empty() -> std::io::Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
            count: 0,
        })
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn iter(&mut self) -> Result<impl Iterator<Item = Result<Value, String>> + '_, String> {
        use std::io::{BufRead, Seek};
        self.file.rewind().map_err(|e| e.to_string())?;
        Ok(std::io::BufReader::new(&mut self.file).lines().map(|line| {
            let line = line.map_err(|e| e.to_string())?;
            serde_json::from_str(&line).map_err(|e| e.to_string())
        }))
    }
}

struct Staged {
    session: String,
    updates: ReadReplay,
    bytes: usize,
    failed: Option<String>,
}
impl Staged {
    fn note(&mut self, note: agent_client_protocol::UntypedMessage) -> Result<(), String> {
        let result = self.accept(note);
        if let Err(error) = &result {
            self.failed = Some(error.clone());
        }
        result
    }
    fn accept(&mut self, note: agent_client_protocol::UntypedMessage) -> Result<(), String> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        if note.method != "session/update" {
            return Ok(());
        }
        // No subagent capability is advertised until the reader can qualify
        // child identities. Foreign sessions must not contaminate this view.
        if note.params["sessionId"].as_str() != Some(self.session.as_str()) {
            return Err("Read replay belongs to a different session".into());
        }
        if self.updates.len() >= MAX_UPDATES {
            return Err("Read replay exceeds its notification budget".into());
        }
        use std::io::{Seek, Write};
        serde_json::to_writer(&mut self.updates.file, &note.params).map_err(|e| e.to_string())?;
        self.updates
            .file
            .write_all(b"\n")
            .map_err(|e| e.to_string())?;
        self.bytes = usize::try_from(
            self.updates
                .file
                .stream_position()
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if self.bytes > MAX_BYTES {
            return Err("Read replay exceeds its 512 MiB staging budget".into());
        }
        self.updates.count += 1;
        Ok(())
    }
    fn clear(&mut self) -> Result<(), String> {
        use std::io::Seek;
        self.updates.file.set_len(0).map_err(|e| e.to_string())?;
        self.updates.file.rewind().map_err(|e| e.to_string())?;
        self.updates.count = 0;
        self.bytes = 0;
        self.failed = None;
        Ok(())
    }
}

/// One read-only adapter connection. It is shared across cursor polls and
/// closes after 20 idle seconds or when its last owner is dropped. No session
/// execution is opened, and an abandoned request closes the transport.
#[derive(Clone)]
pub struct Reader(Arc<ReaderOwner>);
struct ReaderOwner {
    requests: tokio::sync::mpsc::Sender<ReadRequest>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for ReaderOwner {
    fn drop(&mut self) {
        self.task.abort();
    }
}
struct ReadRequest {
    session: String,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
    reply: oneshot::Sender<Result<ReadSession, Refusal>>,
}
impl Reader {
    pub async fn connect(command: &str) -> Result<Self, Refusal> {
        let agent = AcpAgent::from_str(command).map_err(|e| Refusal::Wont(e.to_string()))?;
        let (requests, mut receive) = tokio::sync::mpsc::channel::<ReadRequest>(1);
        let (ready, initialized) = oneshot::channel();
        let stage = Arc::new(Mutex::new(Staged {
            session: String::new(),
            updates: ReadReplay::empty().map_err(|e| Refusal::Wont(e.to_string()))?,
            bytes: 0,
            failed: None,
        }));
        let notes = stage.clone();
        let task = tokio::spawn(async move {
            let driver = Client.builder()
                .on_receive_notification(async move |note: agent_client_protocol::UntypedMessage, _cx| {
                    notes.lock().map_err(|_| agent_client_protocol::util::internal_error("Read buffer poisoned"))?
                        .note(note).map_err(agent_client_protocol::util::internal_error)
                }, agent_client_protocol::on_receive_notification!())
                .connect_with(agent, move |connection: ConnectionTo<Agent>| async move {
                    let hello = tokio::time::timeout(DEADLINE, initialize_reader(&connection)).await
                        .unwrap_or_else(|_| Err(Refusal::Wont("The agent did not initialize within 28 seconds".into())));
                    let initialized = hello.is_ok();
                    if ready.send(hello).is_err() || !initialized { return Ok(()); }
                    while let Ok(Some(mut request)) = tokio::time::timeout(std::time::Duration::from_secs(20), receive.recv()).await {
                        {
                            let mut buffer = stage.lock().map_err(|_| agent_client_protocol::util::internal_error("Read buffer poisoned"))?;
                            buffer.clear().map_err(agent_client_protocol::util::internal_error)?; buffer.session = request.session.clone();
                        }
                        let answer = tokio::select! {
                            _ = request.reply.closed() => break,
                            answer = tokio::time::timeout(DEADLINE, read_connected(&connection, &stage, request.session, request.cwd, request.cursor)) => {
                                answer.unwrap_or_else(|_| Err(Refusal::Wont("The agent did not finish reading within 28 seconds".into())))
                            }
                        };
                        let failed = answer.is_err();
                        if request.reply.send(answer).is_err() || failed { break; }
                    }
                    Ok(())
                });
            let _ = driver.await;
        });
        let reader = Self(Arc::new(ReaderOwner { requests, task }));
        tokio::time::timeout(DEADLINE, initialized)
            .await
            .map_err(|_| Refusal::Wont("The agent did not initialize within 28 seconds".into()))?
            .map_err(|_| Refusal::Wont("The agent ended before initialization".into()))??;
        Ok(reader)
    }
    pub fn is_closed(&self) -> bool {
        self.0.requests.is_closed()
    }
    pub async fn read(
        &self,
        session: &str,
        cwd: Option<PathBuf>,
        cursor: Option<String>,
    ) -> Result<ReadSession, Refusal> {
        if session.is_empty()
            || session.len() > 4096
            || session.chars().any(char::is_control)
            || cwd.as_ref().is_some_and(|path| !path.is_absolute())
            || cursor
                .as_ref()
                .is_some_and(|id| id.is_empty() || id.len() > 16 * 1024)
        {
            return Err(Refusal::Wont("Invalid read-only session reference".into()));
        }
        tokio::time::timeout(DEADLINE, async {
            let (reply, answer) = oneshot::channel();
            self.0
                .requests
                .send(ReadRequest {
                    session: session.into(),
                    cwd,
                    cursor,
                    reply,
                })
                .await
                .map_err(|_| {
                    Refusal::Wont("Read connection closed; retry the observation".into())
                })?;
            answer
                .await
                .map_err(|_| Refusal::Wont("The agent ended before completing the read".into()))?
        })
        .await
        .map_err(|_| {
            Refusal::Wont("Read connection exceeded its 28 second request budget".into())
        })?
    }
}

pub async fn read_session(
    command: &str,
    session: &str,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
) -> Result<ReadSession, Refusal> {
    Reader::connect(command)
        .await?
        .read(session, cwd, cursor)
        .await
}
async fn initialize_reader(connection: &ConnectionTo<Agent>) -> Result<(), Refusal> {
    let mut init = serde_json::to_value(InitializeRequest::new(ProtocolVersion::V1))
        .map_err(|e| Refusal::Wont(e.to_string()))?;
    init["clientCapabilities"] =
        serde_json::to_value(client_capabilities()).map_err(|e| Refusal::Wont(e.to_string()))?;
    init["clientCapabilities"]["session"]["cursors"] = json!({});
    let hello = raw_request(connection, "initialize", init).await?;
    if !ReadCapabilities::from_initialize(&hello)?.supported {
        return Err(Refusal::Wont(
            "This agent does not advertise read-only session history".into(),
        ));
    }
    Ok(())
}
async fn read_connected(
    connection: &ConnectionTo<Agent>,
    stage: &Arc<Mutex<Staged>>,
    session: String,
    cwd: Option<PathBuf>,
    cursor: Option<String>,
) -> Result<ReadSession, Refusal> {
    let mut replacing = cursor.is_none();
    let mut params = json!({"sessionId":session,"replayFrom":cursor.as_ref().map_or_else(
        || json!({"type":"start"}), |id| json!({"type":"cursor","cursorId":id}))});
    if let Some(cwd) = cwd {
        params["cwd"] = json!(cwd);
    }
    // Retain the structured error long enough to distinguish cursor invalidation
    // from authentication, transport or source errors. Only the former retries.
    let request = |params: Value| async {
        connection
            .send_request(agent_client_protocol::UntypedMessage::new(
                "_session/read",
                params,
            )?)
            .block_task()
            .await
    };
    let answer = match request(params.clone()).await {
        Ok(answer) => answer,
        Err(error) => {
            let invalid = error.code == ErrorCode::InvalidParams
                && error
                    .data
                    .as_ref()
                    .is_some_and(|data| data["reason"].as_str() == Some("invalid_cursor"));
            if cursor.is_none() || !invalid {
                return Err(refusal(error));
            }
            stage
                .lock()
                .map_err(|_| Refusal::Wont("Read buffer poisoned".into()))?
                .clear()
                .map_err(Refusal::Wont)?;
            params["replayFrom"] = json!({"type":"start"});
            replacing = true;
            request(params).await.map_err(refusal)?
        }
    };
    let next = answer
        .get("cursorId")
        .filter(|v| !v.is_null())
        .map(|v| {
            v.as_str()
                .filter(|id| !id.is_empty() && id.len() <= 16 * 1024)
                .map(str::to_owned)
                .ok_or_else(|| Refusal::Wont("Invalid session read cursor".into()))
        })
        .transpose()?;
    // Older adapters return {} for a full replay, even after a cursor request.
    let replace = replacing || next.is_none();
    let mut configuration = serde_json::Map::new();
    for key in ["configOptions", "modes", "models"] {
        if let Some(value) = answer.get(key) {
            configuration.insert(key.into(), value.clone());
        }
    }
    if let Some(value) = answer.get("_meta").and_then(|meta| meta.get(MODEL_META)) {
        configuration.insert("_meta".into(), json!({"modelId":value}));
    }
    let configuration = (!configuration.is_empty()).then_some(Value::Object(configuration));
    if let Some(value) = &configuration {
        if serde_json::to_vec(value)
            .map_err(|e| Refusal::Wont(e.to_string()))?
            .len()
            > 32 * 1024
        {
            return Err(Refusal::Wont(
                "Read configuration exceeds its byte budget".into(),
            ));
        }
        Settings::from_response(value)?;
    }
    let mut stage = stage
        .lock()
        .map_err(|_| Refusal::Wont("Read buffer poisoned".into()))?;
    if let Some(error) = stage.failed.take() {
        return Err(Refusal::Wont(error));
    }
    let updates = std::mem::replace(
        &mut stage.updates,
        ReadReplay::empty().map_err(|e| Refusal::Wont(e.to_string()))?,
    );
    Ok(ReadSession {
        updates,
        cursor: next,
        replace,
        configuration,
    })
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
        let mut staged = Staged {
            session: "own".into(),
            updates: ReadReplay::empty().unwrap(),
            bytes: 0,
            failed: None,
        };
        let note = json!({"sessionId":"own","update":{"sessionUpdate":"tool_call","toolCallId":"a","kind":"read","_meta":{"provider":{"action":"read"}}}});
        staged
            .note(agent_client_protocol::UntypedMessage::new("session/update", &note).unwrap())
            .unwrap();
        assert_eq!(
            staged
                .updates
                .iter()
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap(),
            vec![note]
        );
        assert!(staged
            .note(
                agent_client_protocol::UntypedMessage::new(
                    "session/update",
                    json!({"sessionId":"other"})
                )
                .unwrap()
            )
            .is_err());
    }
}
