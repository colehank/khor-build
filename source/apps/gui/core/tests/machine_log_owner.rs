//! Preserve the original conversation readout and executor receipts while
//! transferring its side effects to the existing node, including large logs.
use khor_node::{CommandRecord, NetworkPolicy, Node, proto};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const BOARD: &str = "wide/all";
const STREAM: &[u8] = b"\xffKHORLOG1";
const CHUNK: usize = 64 * 1024;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-machine-log-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
            fs::set_permissions(root.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        Self(root)
    }
    fn untouched(&self) {
        for name in ["identity.key", "root.pub", "console", "agent/runs"] {
            assert!(
                !self.0.join(".khor").join(name).exists(),
                "client created {name}"
            );
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained machine_log fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node(root: &Scratch) -> Arc<Node> {
    Arc::new(Node::open_hosting(root.0.clone(), "machine-log-owner", false).unwrap())
}
fn fence(root: &Scratch) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    args: Value,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, "machine_log", args)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn read(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    id: &str,
) -> Result<Value, String> {
    api(rt, root, node, json!({"id":id}))
}
fn row() -> Value {
    json!({"id":"owner-original-message","at_ms":123456,"from":"historical-sender-name",
        "from_me":false,"text":null,"files":[{"name":"原文件.bin","size":87654}],
        "unknown":null,"retracted":false,"edited":true,"step":"failed","moved":123,
        "landed":["/original/local/file"],"why":"original-failure","got":2,"of":3,
        "via":"holder-today","to":[{"device":"device-original","name":"today-name",
        "path":"/chosen","step":"landed","why":null,"landed":["/chosen/file"]}],
        "note":"original-note","pushed":true,"command":null})
}
fn view(large: bool) -> Value {
    let mut first = row();
    if large {
        first["text"] = json!("界".repeat(3 * 1024 * 1024));
        first["files"] = Value::Null;
    }
    let mut unknown = row();
    unknown["id"] = json!("owner-unknown-message");
    unknown["files"] = Value::Null;
    unknown["unknown"] = json!("future-original-body");
    unknown["retracted"] = json!(true);
    json!({"messages":[first,unknown],"broken":7})
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Value,
}
#[derive(serde::Serialize, Deserialize)]
enum LogOperation {
    FaceMachineLog { id: String },
}
#[derive(Clone, Copy)]
enum Response {
    Original,
    Refused,
    Lost,
    Unexpected,
    TooLarge,
    Large,
    Truncated,
    InvalidChunk,
    Slow,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(Value, u64)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, capable: bool, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(
            root.0.join(".khor/endpoint.json"),
            serde_json::to_vec(&json!({
                "id":"fixture-machine-log-owner","addrs":[],"pid":std::process::id(),
                "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-log-cookie",
                "ipc_max_version":version,"face_machine_log_stream":capable
            }))
            .unwrap(),
        )
        .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let accepted = seen.clone();
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(e) => panic!("log listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let (bytes, remaining) = if first[0] == 0xff {
                    let mut header = [0; 21];
                    header[0] = first[0];
                    stream.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(count > 0 && count <= 64 * 1024);
                    let mut bytes = vec![0; count];
                    stream.read_exact(&mut bytes).unwrap();
                    (
                        bytes,
                        u64::from_be_bytes(header[13..21].try_into().unwrap()),
                    )
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    (bytes, 0)
                };
                let handoff: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(handoff.cookie, "fixture-log-cookie");
                let operation = proto::decode::<LogOperation>(&proto::encode(&handoff.op).unwrap())
                    .map(|v| serde_json::to_value(v).unwrap())
                    .unwrap_or(handoff.op);
                accepted.lock().unwrap().push((operation, remaining));
                if matches!(response, Response::Lost) {
                    continue;
                }
                if matches!(response, Response::Slow) {
                    thread::sleep(Duration::from_millis(6100));
                }
                let value = match response {
                    Response::Refused => json!({"Refused":{"why":"original-log-owner-refusal"}}),
                    Response::Unexpected => json!({"Hops":{"links":[]}}),
                    Response::TooLarge => json!("FaceReadTooLarge"),
                    _ => json!({"FaceMachineLog":{"log":view(matches!(response,Response::Large))}}),
                };
                let bytes = proto::encode(&value).unwrap();
                if stream.write_all(STREAM).is_err() {
                    continue;
                }
                if matches!(response, Response::InvalidChunk) {
                    let _ = stream.write_all(&((CHUNK + 1) as u32).to_be_bytes());
                    continue;
                }
                if matches!(response, Response::Truncated) {
                    let _ = stream.write_all(&100u32.to_be_bytes());
                    let _ = stream.write_all(&bytes[..20]);
                    continue;
                }
                // Deliberately split Unicode, MessagePack lengths and values.
                for chunk in bytes.chunks(32749) {
                    if stream
                        .write_all(&(chunk.len() as u32).to_be_bytes())
                        .is_err()
                        || stream.write_all(chunk).is_err()
                    {
                        break;
                    }
                }
                let _ = stream.write_all(&0u32.to_be_bytes());
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<(Value, u64)> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn original_owner(response: Response, id: &str) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, response);
    let before = Instant::now();
    let answer = read(&rt, &root.0, None, id);
    let elapsed = before.elapsed();
    root.untouched();
    assert_eq!(answer.unwrap(), view(matches!(response, Response::Large)));
    let requests = owner.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, json!({"FaceMachineLog":{"id":id}}));
    // V2's published remaining deadline is microseconds, not milliseconds.
    assert!(requests[0].1 > 5_000_000 && requests[0].1 <= 300_000_000);
    if matches!(response, Response::Slow) {
        assert!(elapsed >= Duration::from_secs(6));
    }
}
fn failed(response: Response, reason: Option<&str>) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, response);
    let answer = read(&rt, &root.0, None, BOARD);
    root.untouched();
    let why = answer.expect_err("a delivered read/reconcile cannot be replayed in the client");
    if let Some(reason) = reason {
        assert!(why.contains(reason), "{why}");
    }
    assert_eq!(owner.requests().len(), 1);
}
fn receipt(
    root: &Scratch,
    n: &Node,
    private: bool,
    foreign: bool,
    running: bool,
    current: bool,
) -> String {
    let id = "cmd-0123456789abcdef-machine-log-receipt".to_owned();
    let record = CommandRecord {
        id: id.clone(),
        line: "/original private-command".into(),
        owner: if foreign {
            "another-executing-device".into()
        } else {
            n.device_str().into()
        },
        owner_name: "original-executor".into(),
        status: if running {
            "running".into()
        } else {
            "done".into()
        },
        started_at_ms: 123,
        ended_at_ms: if running { None } else { Some(456) },
        stdout: "private-output-only-on-executor".into(),
        stderr: "private-stderr".into(),
        data_json: Some("{\"private\":true}".into()),
        error: Some("private-error".into()),
        ..Default::default()
    };
    let pid = if current {
        std::process::id()
    } else {
        u32::MAX
    };
    let process_started = if current {
        khor_node::adaptor::Procs::snapshot()
            .get(pid)
            .unwrap()
            .started_ms
    } else {
        0
    };
    fs::create_dir_all(root.0.join(".khor/console")).unwrap();
    fs::write(
        root.0.join(format!(".khor/console/{id}.json")),
        serde_json::to_vec(
            &json!({"board":BOARD,"fingerprint":"original-fixture","pid":pid,
        "process_started":process_started,"private":private,"record":record}),
        )
        .unwrap(),
    )
    .unwrap();
    let mut public = record;
    if private {
        public.stdout = khor_catalog::msg::console_private().into();
        public.stderr.clear();
        public.data_json = None;
        public.error = Some(khor_catalog::msg::console_private().into());
    }
    n.record_command_in(BOARD, &public).unwrap();
    id
}
fn command(view: &Value) -> &Value {
    &view["messages"][0]["command"]
}

#[test]
fn missing_id_is_rejected_before_initialization() {
    let rt = runtime();
    let root = Scratch::new();
    assert!(api(&rt, &root.0, None, json!({})).is_err());
    root.untouched();
}
#[test]
fn absent_owner_keeps_original_empty_log_and_identity_birth() {
    let rt = runtime();
    let root = Scratch::new();
    assert_eq!(
        read(&rt, &root.0, None, BOARD).unwrap(),
        json!({"messages":[],"broken":0})
    );
    assert!(root.0.join(".khor/identity.key").is_file());
}
#[test]
fn old_capability_keeps_original_standalone_log_without_sending_an_operation() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, false, Response::Original);
    assert_eq!(
        read(&rt, &root.0, None, BOARD).unwrap(),
        json!({"messages":[],"broken":0})
    );
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(owner.requests().is_empty());
}
#[test]
fn version_one_cannot_authorize_the_new_stream_even_with_an_unknown_true_capability() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 1, true, Response::Original);
    assert_eq!(
        read(&rt, &root.0, None, BOARD).unwrap(),
        json!({"messages":[],"broken":0})
    );
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(owner.requests().is_empty());
}
#[test]
fn original_private_output_is_local_while_the_replicated_receipt_stays_redacted() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let id = receipt(&root, &n, true, false, false, false);
    let answer = read(&rt, &root.0, None, BOARD).unwrap();
    assert_eq!(
        command(&answer)["stdout"],
        "private-output-only-on-executor"
    );
    assert_eq!(command(&answer)["data_json"], "{\"private\":true}");
    let public = Node::open_hosting(root.0.clone(), "verify-public", false)
        .unwrap()
        .log(BOARD)
        .unwrap();
    let record = public
        .messages
        .iter()
        .find(|m| m.id == id)
        .unwrap()
        .command
        .as_ref()
        .unwrap();
    assert_eq!(record.stdout, khor_catalog::msg::console_private());
    assert!(record.stderr.is_empty() && record.data_json.is_none());
    assert_eq!(
        record.error.as_deref(),
        Some(khor_catalog::msg::console_private())
    );
}
#[test]
fn original_dead_executor_is_persisted_as_interrupted_without_reexecuting_a_command() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let id = receipt(&root, &n, false, false, true, false);
    let answer = read(&rt, &root.0, None, BOARD).unwrap();
    assert_eq!(command(&answer)["status"], "interrupted");
    assert!(command(&answer)["ended_at_ms"].as_i64().unwrap() > 123);
    let stored: Value =
        serde_json::from_slice(&fs::read(root.0.join(format!(".khor/console/{id}.json"))).unwrap())
            .unwrap();
    assert_eq!(stored["record"]["status"], "interrupted");
    assert!(!root.0.join("private-command").exists());
}
#[test]
fn original_foreign_receipt_never_reads_another_executors_private_local_file() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let id = receipt(&root, &n, true, true, true, false);
    let path = root.0.join(format!(".khor/console/{id}.json"));
    let before = fs::read(&path).unwrap();
    let answer = read(&rt, &root.0, None, BOARD).unwrap();
    assert_eq!(
        command(&answer)["stdout"],
        khor_catalog::msg::console_private()
    );
    assert_eq!(command(&answer)["status"], "running");
    assert_eq!(fs::read(path).unwrap(), before);
}
#[test]
fn original_pid_and_birth_match_keeps_a_live_executor_running() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    receipt(&root, &n, false, false, true, true);
    let answer = read(&rt, &root.0, None, BOARD).unwrap();
    assert_eq!(command(&answer)["status"], "running");
    assert!(command(&answer)["ended_at_ms"].is_null());
}
#[test]
fn owner_is_selected_before_any_constructor_and_preserves_every_readout_field() {
    original_owner(Response::Original, BOARD);
}
#[test]
fn agent_conversation_id_reaches_the_same_owner_without_a_broadcast_substitution() {
    original_owner(
        Response::Original,
        &format!("wide/agent-{}", "a".repeat(64)),
    );
}
#[test]
fn supplied_arc_repairs_its_receipt_under_a_real_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    receipt(&root, &n, false, false, true, false);
    let _gate = fence(&root);
    let answer = read(&rt, &root.0, Some(&n), BOARD).unwrap();
    assert_eq!(command(&answer)["status"], "interrupted");
}
#[test]
fn supplied_arc_uses_its_own_root_and_keeps_private_output_under_a_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    receipt(&root, &n, true, false, false, false);
    let _gate = fence(&root);
    let other = Scratch::new();
    let answer = read(&rt, &other.0, Some(&n), BOARD);
    other.untouched();
    assert_eq!(
        command(&answer.unwrap())["stdout"],
        "private-output-only-on-executor"
    );
}
#[test]
fn invalid_board_is_rejected_before_initialization_or_delivery() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, Response::Original);
    assert!(read(&rt, &root.0, None, "../../invalid-board").is_err());
    root.untouched();
    assert!(owner.requests().is_empty());
}
#[test]
fn malformed_endpoint_cannot_authorize_a_second_identity() {
    let rt = runtime();
    for bytes in [b"{".as_slice(), b"[]".as_slice()] {
        let root = Scratch::new();
        fs::write(root.0.join(".khor/endpoint.json"), bytes).unwrap();
        assert!(read(&rt, &root.0, None, BOARD).is_err());
        root.untouched();
    }
}
#[test]
fn refusal_keeps_its_reason_and_never_replays_reconciliation_in_the_client() {
    failed(Response::Refused, Some("original-log-owner-refusal"));
}
#[test]
fn lost_answer_never_replays_reconciliation_in_the_client() {
    failed(Response::Lost, None);
}
#[test]
fn unexpected_reply_never_replays_reconciliation_in_the_client() {
    failed(Response::Unexpected, None);
}
#[test]
fn a_too_large_reply_never_replays_side_effects_in_the_client() {
    failed(Response::TooLarge, None);
}
#[test]
fn full_log_larger_than_the_control_frame_keeps_all_original_unicode_and_fields() {
    original_owner(Response::Large, BOARD);
}
#[test]
fn truncated_stream_is_an_explicit_error_without_replay() {
    failed(Response::Truncated, None);
}
#[test]
fn an_oversized_chunk_is_rejected_before_allocating_its_declared_payload() {
    failed(Response::InvalidChunk, None);
}
#[test]
fn original_cold_reconciliation_can_finish_after_five_seconds() {
    original_owner(Response::Slow, BOARD);
}
