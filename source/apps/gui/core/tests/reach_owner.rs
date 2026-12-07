//! The app-only reach command and CLI select the owner before opening a Node.
//! Independent wire fixtures also answer the old raw ReachProbe operation.
#![cfg(not(any(target_os = "ios", target_os = "android")))]
use khor_core::{ReachOutcome, ReachSeen, ReachView};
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
    time::{Duration, Instant},
};

const HOST: &str = "127.0.0.1";
const PORT: u16 = 22222;
const LABEL: &str = "实验室 / 原属主";
const COOKIE: &str = "fixture-only-reach-owner-cookie";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-reach-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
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
            "a reach client must not create another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained reach fixture: {}", self.0.display());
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum NamesAt {
    BeforeBestEffort,
    AfterRequired,
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    FaceReachProbe {
        host: String,
        port: u16,
        names: NamesAt,
    },
    ReachProbe {
        host: String,
        port: u16,
    },
}
#[derive(Debug, Clone)]
struct Asked {
    host: String,
    port: u16,
    names: Option<NamesAt>,
    remaining_us: Option<u64>,
}
#[derive(Clone, Copy)]
enum Response {
    View,
    Lost,
    Refused,
    Unexpected,
    Large,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<Asked>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, response: Response, data: Value, delay: Duration) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(
            root.0.join(".khor/endpoint.json"),
            serde_json::to_vec(&json!({
                "id":data["local"],"addrs":[],"pid":std::process::id(),
                "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,
                "ipc_max_version":2,"face_read_version":version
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
                    Err(e) => panic!("reach listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let (bytes, remaining_us) = if first[0] == 0xff {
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
                        Some(u64::from_be_bytes(header[13..21].try_into().unwrap())),
                    )
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    (bytes, None)
                };
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, COOKIE);
                let (host, port, names) = match request.op {
                    Operation::FaceReachProbe { host, port, names } => (host, port, Some(names)),
                    Operation::ReachProbe { host, port } => (host, port, None),
                };
                accepted.lock().unwrap().push(Asked {
                    host,
                    port,
                    names,
                    remaining_us,
                });
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
                let reply = match response {
                    Response::Lost => continue,
                    Response::View if names.is_some() => json!({"FaceReachProbe":{"view":data}}),
                    Response::View => json!({"ReachProbe":{"view":data["view"]}}),
                    Response::Refused => json!({"Refused":{"why":"original-reach-owner-refusal"}}),
                    Response::Unexpected => json!({"FaceDevices":{"rows":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                };
                // An old five-second caller may have left while this original
                // thirty-second operation is still valid; record that failure.
                let _ = stream.write_all(&proto::encode(&reply).unwrap());
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<Asked> {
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
struct Dataset {
    root: Scratch,
    node: Arc<Node>,
    wire: Value,
}
impl Dataset {
    fn new() -> Self {
        let root = Scratch::new();
        let node = Arc::new(Node::open_hosting(root.0.clone(), "reach-owner", false).unwrap());
        node.rename_machine(node.device_str(), LABEL).unwrap();
        let local = node.device_str().to_owned();
        let outcomes = [
            ReachOutcome::Reached,
            ReachOutcome::Silent,
            ReachOutcome::Refused,
            ReachOutcome::Timeout,
            ReachOutcome::NoName,
            ReachOutcome::Unasked,
            ReachOutcome::Predates,
        ];
        let rows = outcomes
            .into_iter()
            .enumerate()
            .map(|(i, outcome)| {
                let id = if i == 0 {
                    local.clone()
                } else {
                    format!("{i:064x}")
                };
                let seen = ReachSeen {
                    outcome,
                    ms: (i < 2).then_some(3 + i as u32),
                    addr: (i != 4).then(|| format!("127.0.0.1:{}", 22000 + i)),
                    banner: (i == 0).then(|| "SSH-2.0-original-reach-fixture".to_owned()),
                    host_key: (i < 2).then(|| {
                        if i == 0 {
                            local.clone()
                        } else {
                            "a1".repeat(32)
                        }
                    }),
                    why: (i != 0).then(|| format!("original-observation-{i}")),
                };
                (id, seen)
            })
            .collect();
        let view = ReachView {
            host: HOST.into(),
            port: PORT,
            rows,
            entrance: Some(local.clone()),
            disagree: true,
        };
        let names: Vec<_> = node
            .devices()
            .unwrap()
            .into_iter()
            .map(|d| json!({"id":d.id,"shown":d.shown()}))
            .collect();
        let wire = json!({"view":view,"local":local,"names":names});
        Self { root, node, wire }
    }
    fn app_original(&self, rt: &tokio::runtime::Runtime) -> String {
        let owner = Owner::new(
            &self.root,
            10,
            Response::View,
            self.wire.clone(),
            Duration::ZERO,
        );
        let answer = app(rt, &self.root.0).unwrap();
        assert_eq!(owner.requests().len(), 1);
        assert!(owner.requests()[0].names.is_none());
        let value: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 6);
        assert_eq!(value["rows"].as_array().unwrap().len(), 7);
        assert_eq!(value["rows"][0]["shown"], LABEL);
        assert_eq!(value["rows"][0]["here"], true);
        assert_eq!(value["known_as"], LABEL);
        assert_eq!(value["rows"][1]["shown"], "00000000");
        assert_eq!(value["rows"][0].as_object().unwrap().len(), 9);
        answer
    }
    fn cli_original(&self) -> String {
        let owner = Owner::new(
            &self.root,
            10,
            Response::View,
            self.wire.clone(),
            Duration::ZERO,
        );
        let outcome = cli(&self.root);
        assert_eq!(outcome.exit_code, 0, "{:?}", outcome.error);
        assert_eq!(owner.requests().len(), 1);
        assert!(owner.requests()[0].names.is_none());
        assert!(outcome.stdout.contains(LABEL));
        outcome.stdout
    }
}
fn app(rt: &tokio::runtime::Runtime, root: &Path) -> Result<String, String> {
    rt.block_on(khor_gui_core::reach_probe(
        root,
        HOST.to_owned(),
        Some(PORT),
    ))
    .map(|view| serde_json::to_string(&view).unwrap())
}
fn cli(root: &Scratch) -> khor_commands::CommandOutcome {
    khor_commands::execute(
        &root.0,
        &[
            "reach".into(),
            HOST.into(),
            "--port".into(),
            PORT.to_string(),
        ],
        None,
    )
}
fn check_owner(owner: &Owner, names: NamesAt) {
    let requests = owner.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].host, HOST);
    assert_eq!(requests[0].port, PORT);
    assert_eq!(requests[0].names, Some(names));
    assert!(
        requests[0]
            .remaining_us
            .is_some_and(|ms| (25_000_000..=30_000_000).contains(&ms)),
        "reach keeps its original thirty-second wire deadline"
    );
}
#[test]
fn app_uses_the_owner_before_initialization_and_preserves_every_original_field() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.app_original(&rt);
    let root = Scratch::new();
    let owner = Owner::new(&root, 11, Response::View, data.wire.clone(), Duration::ZERO);
    let actual = app(&rt, &root.0);
    root.untouched();
    assert_eq!(actual.unwrap(), expected);
    check_owner(&owner, NamesAt::BeforeBestEffort);
    eprintln!(
        "REACH_APP_OWNER actual_authenticated_once=true original_all_outcomes_names_keys_order_and_json_bytes=true original_thirty_second_header=true no_client_identity=true"
    );
}
#[test]
fn cli_uses_the_owner_before_initialization_with_original_output_and_host_key_hints() {
    let data = Dataset::new();
    let expected = data.cli_original();
    let root = Scratch::new();
    let owner = Owner::new(&root, 11, Response::View, data.wire.clone(), Duration::ZERO);
    let actual = cli(&root);
    root.untouched();
    assert_eq!(actual.exit_code, 0, "{:?}", actual.error);
    assert_eq!(actual.stdout, expected);
    assert!(
        !actual
            .stderr
            .contains(&khor_catalog::cli::root_born_hint(LABEL))
    );
    check_owner(&owner, NamesAt::AfterRequired);
    eprintln!(
        "REACH_CLI_OWNER actual_authenticated_once=true original_stdout_and_key_hints=true names_after_required=true no_client_identity=true"
    );
}
#[test]
fn an_owner_reply_after_five_seconds_keeps_the_original_thirty_second_budget() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.app_original(&rt);
    let root = Scratch::new();
    let owner = Owner::new(
        &root,
        11,
        Response::View,
        data.wire.clone(),
        Duration::from_millis(6100),
    );
    let began = Instant::now();
    let actual = app(&rt, &root.0);
    root.untouched();
    assert_eq!(actual.unwrap(), expected);
    assert!(began.elapsed() >= Duration::from_secs(6));
    check_owner(&owner, NamesAt::BeforeBestEffort);
    eprintln!(
        "REACH_ORIGINAL_BUDGET actual_delayed_reply_beyond_five_seconds=true original_thirty_second_header=true no_client_identity=true"
    );
}
fn rejected(response: Response, cli_entry: bool, why: Option<&str>) {
    let rt = runtime();
    let data = Dataset::new();
    let root = Scratch::new();
    let owner = Owner::new(&root, 11, response, data.wire, Duration::ZERO);
    let error = if cli_entry {
        let result = cli(&root);
        assert_ne!(result.exit_code, 0);
        result.error.unwrap()
    } else {
        app(&rt, &root.0).unwrap_err()
    };
    root.untouched();
    if let Some(why) = why {
        assert_eq!(error, why);
    }
    check_owner(
        &owner,
        if cli_entry {
            NamesAt::AfterRequired
        } else {
            NamesAt::BeforeBestEffort
        },
    );
}
#[test]
fn a_lost_app_reply_is_never_replayed_or_used_to_construct_another_identity() {
    rejected(Response::Lost, false, None);
}
#[test]
fn a_refused_app_probe_keeps_the_original_reason_without_initialization() {
    rejected(
        Response::Refused,
        false,
        Some("original-reach-owner-refusal"),
    );
}
#[test]
fn an_unexpected_app_reply_does_not_construct_a_client_node() {
    rejected(Response::Unexpected, false, None);
}
#[test]
fn an_oversized_app_reply_does_not_construct_a_client_node() {
    rejected(Response::Large, false, None);
}
#[test]
fn a_lost_cli_reply_is_never_replayed_or_used_to_construct_another_identity() {
    rejected(Response::Lost, true, None);
}
#[test]
fn a_refused_cli_probe_keeps_the_original_reason_without_initialization() {
    rejected(
        Response::Refused,
        true,
        Some("original-reach-owner-refusal"),
    );
}
#[test]
fn an_oversized_cli_reply_does_not_construct_a_client_node() {
    rejected(Response::Large, true, None);
}
#[test]
fn malformed_owner_metadata_does_not_initialize_the_app_client() {
    let rt = runtime();
    for directory in [false, true] {
        let root = Scratch::new();
        let path = root.0.join(".khor/endpoint.json");
        if directory {
            fs::create_dir(path).unwrap();
        } else {
            fs::write(path, b"{broken").unwrap();
        }
        assert!(app(&rt, &root.0).is_err());
        root.untouched();
    }
}
#[test]
fn a_closed_advertised_endpoint_never_constructs_another_identity() {
    let rt = runtime();
    let data = Dataset::new();
    let root = Scratch::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    fs::write(
        root.0.join(".khor/endpoint.json"),
        serde_json::to_vec(&json!({
            "id":data.node.device_str(),"addrs":[],"pid":std::process::id(),
            "ipc_port":port,"ipc_cookie":COOKIE,"ipc_max_version":2,"face_read_version":11
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(app(&rt, &root.0).is_err());
    root.untouched();
}
#[test]
fn an_old_owner_keeps_the_original_raw_probe_protocol_and_app_report() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.app_original(&rt);
    let owner = Owner::new(
        &data.root,
        10,
        Response::View,
        data.wire.clone(),
        Duration::ZERO,
    );
    assert_eq!(app(&rt, &data.root.0).unwrap(), expected);
    assert_eq!(owner.requests().len(), 1);
    assert!(owner.requests()[0].names.is_none());
}
#[test]
fn an_old_owner_keeps_the_original_cli_stdout_and_raw_probe_protocol() {
    let data = Dataset::new();
    let expected = data.cli_original();
    let owner = Owner::new(
        &data.root,
        10,
        Response::View,
        data.wire.clone(),
        Duration::ZERO,
    );
    let actual = cli(&data.root);
    assert_eq!(actual.exit_code, 0, "{:?}", actual.error);
    assert_eq!(actual.stdout, expected);
    assert_eq!(owner.requests().len(), 1);
    assert!(owner.requests()[0].names.is_none());
}
#[test]
fn web_reach_remains_unavailable_even_with_a_supplied_owner() {
    let rt = runtime();
    let data = Dataset::new();
    let unrelated = Scratch::new();
    for node in [None, Some(&data.node)] {
        assert!(
            khor_gui_core::api::answer_on(
                rt.handle(),
                &unrelated.0,
                node,
                "reach_probe",
                json!({"host":HOST,"port":PORT})
            )
            .is_err()
        );
    }
    unrelated.untouched();
    eprintln!(
        "REACH_WEB_BOUNDARY existing_app_only_command=true supplied_arc_does_not_expose_probe=true"
    );
}
#[test]
fn invalid_cli_arguments_do_not_reach_the_owner_or_initialize() {
    let data = Dataset::new();
    let root = Scratch::new();
    let owner = Owner::new(&root, 11, Response::View, data.wire, Duration::ZERO);
    let result = khor_commands::execute(
        &root.0,
        &[
            "reach".into(),
            HOST.into(),
            "--port".into(),
            "not-a-port".into(),
        ],
        None,
    );
    assert_ne!(result.exit_code, 0);
    assert!(owner.requests().is_empty());
    root.untouched();
}

struct Banner {
    port: u16,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Banner {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .write_all(b"SSH-2.0-private-reach-banner\r\n")
                            .unwrap();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("private banner: {e}"),
                }
            }
        });
        Self {
            port,
            stop,
            worker: Some(worker),
        }
    }
}
impl Drop for Banner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
#[test]
fn standalone_app_keeps_the_actual_local_probe_and_original_display_name() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Node::open_hosting(root.0.clone(), "standalone-reach", false).unwrap();
    node.rename_machine(node.device_str(), LABEL).unwrap();
    let banner = Banner::new();
    let report = rt
        .block_on(khor_gui_core::reach_probe(
            &root.0,
            HOST.into(),
            Some(banner.port),
        ))
        .unwrap();
    let value = serde_json::to_value(report).unwrap();
    assert_eq!(value["host"], HOST);
    assert_eq!(value["port"], banner.port);
    assert_eq!(value["rows"].as_array().unwrap().len(), 1);
    assert_eq!(value["rows"][0]["id"], node.device_str());
    assert_eq!(value["rows"][0]["shown"], LABEL);
    assert_eq!(value["rows"][0]["here"], true);
    assert_eq!(value["rows"][0]["outcome"], "reached");
    assert_eq!(value["rows"][0]["banner"], "SSH-2.0-private-reach-banner");
    assert_eq!(value["entrance"], node.device_str());
    eprintln!(
        "REACH_STANDALONE_APP actual_private_tcp_banner=true original_local_identity_name_and_result=true"
    );
}
#[test]
fn standalone_cli_keeps_the_actual_probe_output_and_original_root_birth_notice() {
    let root = Scratch::new();
    let banner = Banner::new();
    let result = khor_commands::execute(
        &root.0,
        &[
            "reach".into(),
            HOST.into(),
            "--port".into(),
            banner.port.to_string(),
        ],
        None,
    );
    assert_eq!(result.exit_code, 0, "{:?}", result.error);
    assert!(result.stdout.contains("SSH-2.0-private-reach-banner"));
    assert!(
        result
            .stdout
            .contains(&khor_catalog::cli::reach_head(HOST, banner.port))
    );
    let node = Node::open(root.0.clone()).unwrap();
    assert!(
        result
            .stderr
            .contains(&khor_catalog::cli::root_born_hint(node.shown_name()))
    );
    eprintln!(
        "REACH_STANDALONE_CLI actual_private_tcp_banner=true original_stdout_and_root_birth_hint=true"
    );
}
