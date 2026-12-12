//! The existing recognition operation must reach its owner before constructing another Node.
//! Full original reports and explicit targets/actions are preserved for reads and writes.
use khor_node::{NetworkPolicy, Node, proto};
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
    time::Duration,
};

const COOKIE: &str = "fixture-only-recognition-cookie";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-recognition-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&root, &root.join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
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
        assert!(
            !self.0.join(".khor/identity.key").exists(),
            "a query must not create another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained face choices fixture: {}", self.0.display());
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
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
    action: &str,
    agent: Option<&str>,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        rt.handle(),
        root,
        node,
        "agent_recognition",
        json!({"machine":machine,"action":action,"agent":agent}),
    )?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    RecognitionOn {
        machine: String,
        action: khor_node::recognition::Action,
    },
}
#[derive(Clone, Copy)]
enum Response {
    Rows,
    Lost,
    Refused,
    Unexpected,
    Large,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, ipc_version: u8, response: Response, view: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"fixture-recognition-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":ipc_version})).unwrap()).unwrap();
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
                    Err(e) => panic!("query listener: {e}"),
                };
                // The listener polls shutdown; accepted streams use the bounded read below.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let bytes = if first[0] == 0xff {
                    let mut header = [0; 21];
                    header[0] = first[0];
                    stream.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(count > 0 && count <= 64 * 1024);
                    assert!(u64::from_be_bytes(header[13..21].try_into().unwrap()) > 0);
                    let mut bytes = vec![0; count];
                    stream.read_exact(&mut bytes).unwrap();
                    bytes
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    bytes
                };
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, COOKIE);
                let Operation::RecognitionOn { machine, action } = request.op;
                accepted
                    .lock()
                    .unwrap()
                    .push((machine, serde_json::to_value(action).unwrap()));
                let reply = match response {
                    Response::Lost => continue,
                    Response::Rows => json!({"Recognition":{"report":view.clone()}}),
                    Response::Refused => {
                        json!({"Refused":{"why":"original-recognition-owner-refusal"}})
                    }
                    Response::Unexpected => json!({"FaceDevices":{"rows":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                };
                stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<(String, Value)> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

fn seed(root: &Scratch) -> Arc<Node> {
    fs::create_dir(root.0.join(".codex")).unwrap();
    fs::write(
        root.0.join(".codex/config.toml"),
        "model='private-fixture'\n[tui]\nterminal_title=['thread-id']\n",
    )
    .unwrap();
    Arc::new(Node::open_hosting(root.0.clone(), "recognition-owner", true).unwrap())
}
fn original(rt: &tokio::runtime::Runtime, root: &Scratch, node: &Node) -> (Value, Value) {
    let report = rt
        .block_on(node.recognition_on(node.device_str(), khor_node::recognition::Action::Read))
        .unwrap();
    let raw = serde_json::to_value(&report).unwrap();
    let view = api(rt, &root.0, None, node.device_str(), "read", None).unwrap();
    assert_eq!(view, raw["entries"]);
    let rows = view.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter()
            .map(|v| v["agent"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["claude", "codex"]
    );
    for row in rows {
        assert_eq!(row.as_object().unwrap().len(), 5);
        assert!(row["path"].is_string());
        assert!(row["state"].is_string());
        assert!(row["managed"].is_boolean());
    }
    (raw, view)
}
fn owner_report(version: u8) {
    let rt = runtime();
    let source = Scratch::new();
    let node = seed(&source);
    let (raw, view) = original(&rt, &source, &node);
    let root = Scratch::new();
    let owner = Owner::new(&root, version, Response::Rows, raw);
    let got = api(&rt, &root.0, None, node.device_str(), "read", None);
    root.untouched();
    assert_eq!(got.unwrap(), view);
    assert_eq!(
        owner.requests(),
        [(node.device_str().to_owned(), json!("read"))]
    );
}
#[test]
fn reads_reuse_the_existing_owner_before_initialization_and_keep_every_original_field() {
    owner_report(2);
}
#[test]
fn the_original_version_one_recognition_handoff_still_works_without_a_new_capability() {
    owner_report(1);
}
#[test]
fn enable_and_disable_keep_the_explicit_computer_and_agent_without_local_replay() {
    let rt = runtime();
    let source = Scratch::new();
    let node = seed(&source);
    let (raw, view) = original(&rt, &source, &node);
    for (action, agent) in [
        ("enable", "codex"),
        ("disable", "codex"),
        ("enable", "claude"),
        ("disable", "claude"),
    ] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 2, Response::Rows, raw.clone());
        let got = api(&rt, &root.0, None, node.device_str(), action, Some(agent));
        root.untouched();
        assert_eq!(got.unwrap(), view);
        assert_eq!(
            owner.requests(),
            [(
                node.device_str().to_owned(),
                if action == "enable" {
                    json!({"enable":agent})
                } else {
                    json!({"disable":agent})
                },
            )]
        );
        assert!(!root.0.join(".codex").exists());
        assert!(!root.0.join(".khor/codex-title.json").exists());
    }
}
#[test]
fn a_supplied_owner_keeps_its_identity_and_real_vendor_settings_under_a_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let (_, view) = original(&rt, &root, &node);
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    assert_eq!(
        api(&rt, &root.0, Some(&node), node.device_str(), "read", None).unwrap(),
        view
    );
    let unrelated = Scratch::new();
    assert_eq!(
        api(
            &rt,
            &unrelated.0,
            Some(&node),
            node.device_str(),
            "read",
            None
        )
        .unwrap(),
        view
    );
    unrelated.untouched();
}
#[test]
fn standalone_keeps_the_real_original_vendor_report_and_config() {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let before = fs::read(root.0.join(".codex/config.toml")).unwrap();
    let (_, view) = original(&rt, &root, &node);
    assert_eq!(
        api(&rt, &root.0, None, node.device_str(), "read", None).unwrap(),
        view
    );
    assert_eq!(fs::read(root.0.join(".codex/config.toml")).unwrap(), before);
}
#[test]
fn invalid_actions_and_agents_are_rejected_before_any_identity_or_request() {
    let rt = runtime();
    for (action, agent) in [
        ("other", None),
        ("enable", None),
        ("disable", Some("other")),
    ] {
        let root = Scratch::new();
        assert!(api(&rt, &root.0, None, "explicit", action, agent).is_err());
        root.untouched();
    }
}
#[test]
fn an_empty_computer_never_initializes_or_falls_back_to_this_machine() {
    let rt = runtime();
    for action in ["read", "enable", "disable"] {
        let root = Scratch::new();
        assert!(api(&rt, &root.0, None, " ", action, Some("codex")).is_err());
        root.untouched();
    }
}
fn failed_reply(response: Response) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, response, json!({"entries":[]}));
    assert!(
        api(
            &rt,
            &root.0,
            None,
            "explicit computer",
            "enable",
            Some("codex")
        )
        .is_err()
    );
    root.untouched();
    assert_eq!(
        owner.requests(),
        [("explicit computer".to_owned(), json!({"enable":"codex"}))]
    );
    assert!(!root.0.join(".codex").exists());
}
#[test]
fn a_lost_write_reply_never_replays_or_initializes_another_identity() {
    failed_reply(Response::Lost);
}
#[test]
fn an_explicit_refusal_keeps_its_reason_without_initialization() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, Response::Refused, json!({"entries":[]}));
    let why = api(
        &rt,
        &root.0,
        None,
        "explicit computer",
        "disable",
        Some("codex"),
    )
    .unwrap_err();
    root.untouched();
    assert!(why.contains("original-recognition-owner-refusal"));
    assert_eq!(owner.requests().len(), 1);
}
#[test]
fn an_unexpected_reply_never_replays_or_initializes_another_identity() {
    failed_reply(Response::Unexpected);
}
#[test]
fn an_oversized_reply_is_explicit_without_local_write_replay() {
    failed_reply(Response::Large);
}
#[test]
fn unreadable_and_malformed_owner_metadata_never_initialize_another_identity() {
    let rt = runtime();
    for directory in [true, false] {
        let root = Scratch::new();
        let p = root.0.join(".khor/endpoint.json");
        if directory {
            fs::create_dir(p).unwrap();
        } else {
            fs::write(p, b"{malformed").unwrap();
        }
        assert!(api(&rt, &root.0, None, "explicit", "read", None).is_err());
        root.untouched();
    }
}
#[test]
fn a_closed_advertised_owner_never_initializes_another_identity() {
    let rt = runtime();
    let root = Scratch::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"closed-owner","addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":COOKIE,"ipc_max_version":2})).unwrap()).unwrap();
    assert!(api(&rt, &root.0, None, "explicit", "read", None).is_err());
    root.untouched();
}
