//! The original subscription operations must use the selected machine's owner.
use khor_node::{NetworkPolicy, Node, proto, subscriptions::Action};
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

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-subscription-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&root, &root.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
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
        for name in ["identity.key", "root.pub", "subs-adopted.json", "keys"] {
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
            eprintln!("retained subscription fixture: {}", self.0.display());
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
    import: bool,
) -> Result<Value, String> {
    let (command, args) = if import {
        (
            "import_subscription",
            json!({"machine":machine,"provider":"codex"}),
        )
    } else {
        ("subscription_candidates", json!({"machine":machine}))
    };
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, command, args)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn seed(root: &Scratch) -> Arc<Node> {
    Arc::new(Node::open_hosting(root.0.clone(), "subscription-owner", true).unwrap())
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
fn candidates() -> Value {
    json!([
        {"provider":"codex","vendor":"Codex","account":"original-registered-account"},
        {"provider":"claude","vendor":"Claude Code","account":null}
    ])
}
fn account() -> Value {
    json!({"id":"original-imported-id","name":"original subscription","provider":"codex",
        "home":"ab".repeat(32),"kind":"sub","pinned":false,"budget":null,
        "unit":null,"base_url":null,"inference":null})
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    SubscriptionsOn { machine: String, action: Action },
}
#[derive(Clone, Copy)]
enum Response {
    Original,
    Refused,
    Lost,
    Unexpected,
    Large,
    WrongKind,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(String, Value, u64)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({
            "id":"fixture-subscription-owner","addrs":[],"pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-subscription-cookie",
            "ipc_max_version":version
        })).unwrap()).unwrap();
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
                    Err(e) => panic!("subscription listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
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
                    let remaining = u64::from_be_bytes(header[13..21].try_into().unwrap());
                    let mut bytes = vec![0; count];
                    stream.read_exact(&mut bytes).unwrap();
                    (bytes, remaining)
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    (bytes, 0)
                };
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, "fixture-only-subscription-cookie");
                let Operation::SubscriptionsOn { machine, action } = request.op;
                accepted.lock().unwrap().push((
                    machine,
                    serde_json::to_value(&action).unwrap(),
                    remaining,
                ));
                let answer = match (&action, response) {
                    (_, Response::WrongKind) => json!({"Candidates":{"candidates":[]}}),
                    (Action::Discover, _) => json!({"Candidates":{"candidates":candidates()}}),
                    (Action::Import { .. }, _) => json!({"Imported":{"account":account()}}),
                };
                let reply = match response {
                    Response::Lost => continue,
                    Response::Refused => {
                        json!({"Refused":{"why":"original-subscription-owner-refusal"}})
                    }
                    Response::Unexpected => json!({"Hops":{"links":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                    _ => json!({"Subscriptions":{"answer":answer}}),
                };
                let _ = stream.write_all(&proto::encode(&reply).unwrap());
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<(String, Value, u64)> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn original_owner(version: u8, import: bool) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, version, Response::Original);
    let target = "ab".repeat(32);
    let reply = api(&rt, &root.0, None, &target, import);
    root.untouched();
    assert_eq!(
        reply.unwrap(),
        if import {
            json!("original-imported-id")
        } else {
            candidates()
        }
    );
    let asked = owner.requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, target);
    assert_eq!(
        asked[0].1,
        if import {
            json!({"Import":{"provider":"codex"}})
        } else {
            json!("Discover")
        }
    );
    if version == 2 {
        assert!(asked[0].2 > 5_000_000 && asked[0].2 <= 30_000_000);
    }
}
#[test]
fn discovery_reaches_the_owner_before_initialization_with_all_original_candidate_fields() {
    original_owner(2, false);
}
#[test]
fn import_keeps_the_explicit_target_provider_and_original_id_without_client_registration() {
    original_owner(2, true);
}
#[test]
fn original_version_one_framing_supports_both_existing_operations_without_new_capability() {
    original_owner(1, false);
    original_owner(1, true);
}
#[test]
fn standalone_discovery_keeps_the_original_empty_private_login_result() {
    let rt = runtime();
    let root = Scratch::new();
    let n = seed(&root);
    assert_eq!(
        api(&rt, &root.0, None, n.device_str(), false).unwrap(),
        json!([])
    );
    assert!(n.accounts().unwrap().is_empty());
}
#[test]
fn standalone_import_keeps_the_original_no_login_refusal_without_registration() {
    let rt = runtime();
    let root = Scratch::new();
    let n = seed(&root);
    assert!(api(&rt, &root.0, None, n.device_str(), true).is_err());
    assert!(n.accounts().unwrap().is_empty());
    assert!(!root.0.join(".khor/subs-adopted.json").exists());
}
#[test]
fn supplied_arc_keeps_discovery_under_the_actual_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let n = seed(&root);
    let _gate = fence(&root);
    assert_eq!(
        api(&rt, &root.0, Some(&n), n.device_str(), false).unwrap(),
        json!([])
    );
}
#[test]
fn supplied_arc_keeps_the_original_no_login_refusal_under_the_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let n = seed(&root);
    let expected = api(&rt, &root.0, None, n.device_str(), true).unwrap_err();
    let _gate = fence(&root);
    assert_eq!(
        api(&rt, &root.0, Some(&n), n.device_str(), true).unwrap_err(),
        expected
    );
}
#[test]
fn supplied_arc_ignores_an_unrelated_client_root() {
    let rt = runtime();
    let root = Scratch::new();
    let n = seed(&root);
    let other = Scratch::new();
    let reply = api(&rt, &other.0, Some(&n), n.device_str(), false);
    other.untouched();
    assert_eq!(reply.unwrap(), json!([]));
}
#[test]
fn blank_computer_is_rejected_before_any_identity_or_operation() {
    let rt = runtime();
    for import in [false, true] {
        let root = Scratch::new();
        let result = api(&rt, &root.0, None, "  ", import);
        root.untouched();
        assert!(result.is_err());
    }
}
#[test]
fn malformed_owner_metadata_never_authorizes_a_second_identity() {
    let rt = runtime();
    for bytes in [b"{".as_slice(), b"[]".as_slice()] {
        let root = Scratch::new();
        fs::write(root.0.join(".khor/endpoint.json"), bytes).unwrap();
        let reply = api(&rt, &root.0, None, &"ab".repeat(32), false);
        root.untouched();
        assert!(reply.is_err());
    }
}
#[test]
fn a_closed_advertised_owner_never_authorizes_local_login_discovery() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, Response::Original);
    drop(owner);
    let reply = api(&rt, &root.0, None, &"ab".repeat(32), false);
    root.untouched();
    assert!(reply.is_err());
}
fn failed(response: Response, reason: Option<&str>) {
    let rt = runtime();
    for import in [false, true] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 2, response);
        let reply = api(&rt, &root.0, None, &"ab".repeat(32), import);
        root.untouched();
        let why =
            reply.expect_err("delivered operations must not be replayed through another Node");
        if let Some(reason) = reason {
            assert!(why.contains(reason), "{why}");
        }
        assert_eq!(owner.requests().len(), 1);
    }
}
#[test]
fn a_refused_operation_keeps_its_original_reason_without_local_login_or_registration() {
    failed(
        Response::Refused,
        Some("original-subscription-owner-refusal"),
    );
}
#[test]
fn a_lost_reply_never_replays_discovery_or_import_locally() {
    failed(Response::Lost, None);
}
#[test]
fn an_unexpected_reply_never_replays_discovery_or_import_locally() {
    failed(Response::Unexpected, None);
}
#[test]
fn an_oversized_reply_is_explicit_without_local_discovery_or_import_replay() {
    failed(Response::Large, None);
}
#[test]
fn an_import_cannot_turn_an_unexpected_candidate_answer_into_success_or_local_replay() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, Response::WrongKind);
    let reply = api(&rt, &root.0, None, &"ab".repeat(32), true);
    root.untouched();
    assert!(reply.is_err());
    assert_eq!(owner.requests().len(), 1);
}
