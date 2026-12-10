//! Usage and agent queries belong to the existing owner before Node initialization.
//! This fixture describes additive local IPC without needing product support.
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

const COOKIE: &str = "fixture-only-usage-agents-cookie";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-usage-agents-owner-{}-{}",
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
            eprintln!("retained usage/agents fixture: {}", self.0.display());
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
    command: &str,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, command, json!({}))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn usage_rows() -> Value {
    json!({"days":[{"day":"1999-01-02","category":"vendor-old","tokens":{"input":1,"cached_input":2,"cache_write":3,"output":4}},{"day":"2039-12-31","category":"vendor-new","tokens":{"input":11,"cached_input":12,"cache_write":13,"output":14}}],"models":[{"day":"1999-01-02","category":"vendor-old","model":null,"tokens":{"input":1,"cached_input":2,"cache_write":3,"output":4}},{"day":"2039-12-31","category":"vendor-new","model":"owner-model","tokens":{"input":11,"cached_input":12,"cache_write":13,"output":14}}],"unreadable":37,"today":"2040-01-01"})
}
fn agent_rows() -> Value {
    json!([{"name":"dsh","command":"/owner/dsh --profile work"},{"name":"z-custom","command":"'/program with space' --arg 'two words'"}])
}
fn expected(command: &str) -> Value {
    if command == "usage" {
        usage_rows()
    } else {
        agent_rows()
    }
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    FaceUsage,
    FaceAgents,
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
    seen: Arc<Mutex<Vec<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, read_version: u8, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"fixture-usage-agents-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2,"face_read_version":read_version})).unwrap()).unwrap();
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
                let command = match request.op {
                    Operation::FaceUsage => "usage",
                    Operation::FaceAgents => "agents",
                };
                accepted.lock().unwrap().push(command.to_owned());
                let reply = match response {
                    Response::Lost => continue,
                    Response::Rows => {
                        if command == "usage" {
                            json!({"FaceUsage":{"view":usage_rows()}})
                        } else {
                            json!({"FaceAgents":{"rows":agent_rows()}})
                        }
                    }
                    Response::Refused => json!({"Refused":{"why":"original-query-owner-refusal"}}),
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
    fn requests(&self) -> Vec<String> {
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
    let node = Arc::new(Node::open_hosting(root.0.clone(), "usage-agents-owner", false).unwrap());
    node.register_agent(
        "dsh",
        &["/original/dsh".into(), "--profile".into(), "work".into()],
    )
    .unwrap();
    node.register_agent(
        "z-custom",
        &[
            "/program with space".into(),
            "--arg".into(),
            "two words".into(),
        ],
    )
    .unwrap();
    node
}
fn original(node: &Node, command: &str) -> Value {
    if command == "usage" {
        serde_json::to_value(node.usage_everywhere().unwrap()).unwrap()
    } else {
        Value::Array(
            node.agents()
                .unwrap()
                .into_iter()
                .map(|(name, spec)| json!({"name":name,"command":spec.typed()}))
                .collect(),
        )
    }
}
fn owned(command: &str) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 9, Response::Rows);
    let result = api(&rt, &root.0, None, command);
    root.untouched();
    assert_eq!(result.unwrap(), expected(command));
    assert_eq!(owner.requests(), [command]);
    eprintln!(
        "USAGE_AGENTS_OWNER command={command} authenticated_once=true all_original_fields=true no_client_identity=true"
    );
}
#[test]
fn usage_reaches_owner_with_full_history_models_unreadable_and_owner_day() {
    owned("usage");
}
#[test]
fn agents_reach_owner_with_original_typed_commands_and_order() {
    owned("agents");
}
fn rejected(response: Response, why: Option<&str>) {
    let rt = runtime();
    for command in ["usage", "agents"] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 9, response);
        let result = api(&rt, &root.0, None, command);
        root.untouched();
        assert!(result.is_err(), "{command}");
        if let Some(why) = why {
            assert_eq!(result.unwrap_err(), why);
        }
        assert_eq!(owner.requests(), [command]);
    }
}
#[test]
fn refused_queries_preserve_the_original_owner_reason() {
    rejected(Response::Refused, Some("original-query-owner-refusal"));
}
#[test]
fn accepted_queries_with_lost_replies_never_construct_or_replay() {
    rejected(Response::Lost, None);
    eprintln!(
        "USAGE_AGENTS_LOST two_actual_authenticated_once=true no_replay_or_client_identity=true"
    );
}
#[test]
fn unexpected_query_replies_never_construct_another_node() {
    rejected(Response::Unexpected, None);
}
#[test]
fn an_advertised_owners_oversized_query_is_not_permission_for_another_node() {
    rejected(Response::Large, None);
    eprintln!(
        "USAGE_AGENTS_LARGE explicit_failure=true no_other_node_or_silent_partial_result=true"
    );
}
#[test]
fn malformed_query_owner_metadata_never_initializes_an_identity() {
    let rt = runtime();
    for command in ["usage", "agents"] {
        for directory in [false, true] {
            let root = Scratch::new();
            let p = root.0.join(".khor/endpoint.json");
            if directory {
                fs::create_dir(p).unwrap();
            } else {
                fs::write(p, b"{broken").unwrap();
            }
            let result = api(&rt, &root.0, None, command);
            root.untouched();
            assert!(result.is_err());
        }
    }
}
#[test]
fn supplied_arc_owns_both_queries_with_a_real_constructor_fence_and_unrelated_root() {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let fence = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(
        Node::try_open(root.0.clone()).is_err(),
        "actual constructor fence required"
    );
    let unrelated = root.0.join("not-another-node");
    fs::write(&unrelated, b"the supplied owner must answer both queries").unwrap();
    for command in ["usage", "agents"] {
        assert_eq!(
            api(&rt, &unrelated, Some(&node), command).unwrap(),
            original(&node, command)
        );
    }
    eprintln!(
        "USAGE_AGENTS_ARC actual_os_fence=true constructor_refused=true original_defaults_overrides_and_fields=true supplied_owner=true"
    );
}
fn legacy(owner_present: bool) {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let owner = owner_present.then(|| Owner::new(&root, 7, Response::Rows));
    for command in ["usage", "agents"] {
        assert_eq!(
            api(&rt, &root.0, None, command).unwrap(),
            original(&node, command)
        );
    }
    if let Some(owner) = owner {
        assert!(owner.requests().is_empty());
    }
    let rows = original(&node, "agents");
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.iter().filter(|v| v["name"] == "dsh").count(), 1);
    assert_eq!(
        rows.iter().find(|v| v["name"] == "dsh").unwrap()["command"],
        "/original/dsh --profile work"
    );
    assert!(
        rows.windows(2)
            .all(|v| v[0]["name"].as_str().unwrap() < v[1]["name"].as_str().unwrap())
    );
    eprintln!(
        "USAGE_AGENTS_LEGACY owner_present={owner_present} actual_node_fields_and_default_override=true unsupported_operations_not_sent=true"
    );
}
#[test]
fn older_owner_preserves_the_original_usage_and_registry_path() {
    legacy(true);
}
#[test]
fn standalone_preserves_the_original_usage_and_registry_path() {
    legacy(false);
}
#[test]
fn version_eight_routes_usage_but_keeps_agents_on_its_original_path() {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let owner = Owner::new(&root, 8, Response::Rows);
    assert_eq!(api(&rt, &root.0, None, "usage").unwrap(), usage_rows());
    assert_eq!(
        api(&rt, &root.0, None, "agents").unwrap(),
        original(&node, "agents")
    );
    assert_eq!(owner.requests(), ["usage"]);
    eprintln!(
        "USAGE_AGENTS_VERSION usage8=true agents9_not_sent_to8=true original_compatibility=true"
    );
}
#[test]
fn a_closed_advertised_query_endpoint_never_initializes_another_node() {
    let rt = runtime();
    for command in ["usage", "agents"] {
        let root = Scratch::new();
        drop(Owner::new(&root, 9, Response::Rows));
        let result = api(&rt, &root.0, None, command);
        root.untouched();
        assert!(result.is_err());
    }
}
