//! Trust commands use the published owner before any client initialization.
//! Local fixture enums describe the proposed additive IPC without depending on
//! product support: this same file must compile and fail on the original899.
use khor_node::{NetworkPolicy, Node, PendingRow, RootState, link::Left, proto};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const COOKIE: &str = "fixture-only-trust-cookie";
const TICKET: &str = "fixture-only-trust-ticket";
const WORDS: &str = "fixture-only-explicit-recovery-view";
struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-trust-owner-{tag}-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for q in [&p, &p.join(".khor")] {
                fs::set_permissions(q, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(p.join(".khor/relays.json"),serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[],"revision":"trust-fixture-initial"})).unwrap()).unwrap();
        Self(p)
    }
    fn no_client_identity(&self) {
        assert!(
            !self.0.join(".khor/identity.key").exists(),
            "resident trust command must not initialize client identity"
        );
        assert!(
            !self.0.join(".khor/root.pub").exists(),
            "resident trust command must not initialize client trust"
        );
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained trust fixture: {}", self.0.display());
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
fn rows() -> Vec<PendingRow> {
    vec![PendingRow {
        id: "fixture-waiting".into(),
        name: "waiting-device".into(),
        kind: "device".into(),
        since_ms: Some(7),
    }]
}
fn state() -> RootState {
    RootState {
        root: Some("fixture-public-root".into()),
        holds: false,
        seq: Some(3),
        issued_ms: Some(7),
        age_days: Some(0),
        stale_days: None,
        standing: "pending".into(),
        unshown: false,
    }
}
#[derive(Debug, Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Debug, Deserialize)]
enum Operation {
    FaceTrust { action: Action },
    Pair { ticket: String },
}
#[derive(Debug, Deserialize)]
enum Action {
    Invite,
    Waiting,
    Approve { machine: String },
    RootWords { confirmation: Option<String> },
    Leave { name_typed: String },
    State,
    Pair { ticket: String },
}
#[derive(Serialize)]
enum Reply {
    FaceTrust { answer: Answer },
    Paired { name: String },
}
#[derive(Serialize)]
enum Answer {
    Invitation { ticket: String },
    Waiting { holds: bool, rows: Vec<PendingRow> },
    Approved { name: String, seq: u64 },
    Words { words: String },
    Left { left: Left, name: String },
    State { state: RootState },
    Paired { name: String, standing: String },
}
struct Owner {
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<String>>>,
    task: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, supported: bool, lose_reply: bool) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"fixture-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2,"face_trust":supported})).unwrap()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let task = thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                let (mut socket, _) = match listener.accept() {
                    Ok(x) => x,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                // v2 has a length/budget header and keeps the write half open.
                // Legacy uses EOF. The fixture describes these existing wire
                // boundaries without requiring product support for FaceTrust.
                let mut first = [0u8; 1];
                socket.read_exact(&mut first).unwrap();
                let mut bytes = Vec::new();
                if first[0] == 0xff {
                    let mut header = [0u8; 21];
                    header[0] = first[0];
                    socket.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let length = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(length > 0 && length <= 64 * 1024);
                    assert!(u64::from_be_bytes(header[13..].try_into().unwrap()) > 0);
                    bytes.resize(length, 0);
                    socket.read_exact(&mut bytes).unwrap();
                } else {
                    bytes.push(first[0]);
                    Read::by_ref(&mut socket)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                }
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, COOKIE);
                let (label, reply) = match request.op {
                    Operation::Pair { ticket } => {
                        assert_eq!(ticket, TICKET);
                        (
                            "LegacyPair",
                            Reply::Paired {
                                name: "resident-machine".into(),
                            },
                        )
                    }
                    Operation::FaceTrust { action } => match action {
                        Action::Invite => (
                            "Invite",
                            Reply::FaceTrust {
                                answer: Answer::Invitation {
                                    ticket: TICKET.into(),
                                },
                            },
                        ),
                        Action::Waiting => (
                            "Waiting",
                            Reply::FaceTrust {
                                answer: Answer::Waiting {
                                    holds: false,
                                    rows: rows(),
                                },
                            },
                        ),
                        Action::Approve { machine } => {
                            assert_eq!(machine, "waiting-device");
                            (
                                "Approve",
                                Reply::FaceTrust {
                                    answer: Answer::Approved {
                                        name: machine,
                                        seq: 4,
                                    },
                                },
                            )
                        }
                        Action::RootWords { confirmation } => {
                            assert_eq!(confirmation.as_deref(), Some("resident-machine"));
                            (
                                "RootWords",
                                Reply::FaceTrust {
                                    answer: Answer::Words {
                                        words: WORDS.into(),
                                    },
                                },
                            )
                        }
                        Action::Leave { name_typed } => {
                            assert_eq!(name_typed, "resident-machine");
                            (
                                "Leave",
                                Reply::FaceTrust {
                                    answer: Answer::Left {
                                        left: Left {
                                            told: vec!["heard".into()],
                                            untold: vec!["offline".into()],
                                        },
                                        name: name_typed,
                                    },
                                },
                            )
                        }
                        Action::State => (
                            "State",
                            Reply::FaceTrust {
                                answer: Answer::State { state: state() },
                            },
                        ),
                        Action::Pair { ticket } => {
                            assert_eq!(ticket, TICKET);
                            (
                                "Pair",
                                Reply::FaceTrust {
                                    answer: Answer::Paired {
                                        name: "resident-machine".into(),
                                        standing: "pending".into(),
                                    },
                                },
                            )
                        }
                    },
                };
                seen.lock().unwrap().push(label.into());
                if !lose_reply {
                    socket.write_all(&proto::encode(&reply).unwrap()).unwrap();
                }
            }
        });
        Self {
            stop,
            requests,
            task: Some(task),
        }
    }
    fn received(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
    args: Value,
) -> Result<String, String> {
    khor_gui_core::api::answer_on(rt.handle(), &root.0, node, command, args)
}
fn call_args(command: &str) -> Value {
    match command {
        "approve" => json!({"machine":"waiting-device"}),
        "leave" => json!({"machine":"resident-machine"}),
        _ => json!({}),
    }
}
fn routed(command: &str) {
    let rt = runtime();
    let root = Scratch::new(command);
    let owner = Owner::new(&root, true, false);
    let result = api(&rt, &root, None, command, call_args(command));
    root.no_client_identity();
    let value: Value =
        serde_json::from_str(&result.expect("published trust owner must answer")).unwrap();
    let expected = match command {
        "invite" => {
            assert_eq!(value["token"], TICKET);
            vec!["Invite"]
        }
        "pending_list" => {
            assert_eq!(value["holds"], false);
            assert_eq!(value["rows"][0]["id"], "fixture-waiting");
            vec!["Waiting"]
        }
        "approve" => {
            assert_eq!(value["rows"][0]["id"], "fixture-waiting");
            vec!["Approve", "Waiting"]
        }
        "leave" => {
            assert_eq!(value["told"], json!(["heard"]));
            assert_eq!(value["untold"], json!(["offline"]));
            vec!["Leave"]
        }
        _ => unreachable!(),
    };
    assert_eq!(owner.received(), expected);
    eprintln!(
        "TRUST_OWNER command={command} actual_authenticated_frame=true no_client_identity=true"
    );
}
fn lost(command: &str) {
    let rt = runtime();
    let root = Scratch::new("lost");
    let owner = Owner::new(&root, true, true);
    let result = api(&rt, &root, None, command, call_args(command));
    root.no_client_identity();
    assert!(result.is_err());
    assert_eq!(owner.received().len(), 1);
    eprintln!("TRUST_LOST_REPLY command={command} accepted_once=true no_client_identity=true");
}
#[test]
fn invite_reaches_the_owner_before_initialization() {
    routed("invite");
}
#[test]
fn waiting_reaches_the_owner_before_initialization() {
    routed("pending_list");
}
#[test]
fn approval_and_its_new_waiting_view_share_the_owner() {
    routed("approve");
}
#[test]
fn leave_returns_both_original_lists_from_the_owner() {
    routed("leave");
}
#[test]
fn lost_invite_reply_never_initializes_or_replays() {
    lost("invite");
}
#[test]
fn lost_approval_reply_never_initializes_or_replays() {
    lost("approve");
}
#[test]
fn lost_leave_reply_never_initializes_or_replays() {
    lost("leave");
}
#[test]
fn malformed_owner_does_not_authorize_any_new_trust_identity() {
    let rt = runtime();
    for command in ["invite", "pending_list", "approve", "leave"] {
        let root = Scratch::new("malformed");
        fs::write(root.0.join(".khor/endpoint.json"), b"{bad").unwrap();
        let result = api(&rt, &root, None, command, call_args(command));
        root.no_client_identity();
        assert!(result.is_err());
    }
}
#[test]
fn unreadable_owner_does_not_authorize_any_new_trust_identity() {
    let rt = runtime();
    for command in ["invite", "pending_list", "approve", "leave"] {
        let root = Scratch::new("unreadable");
        fs::create_dir(root.0.join(".khor/endpoint.json")).unwrap();
        let result = api(&rt, &root, None, command, call_args(command));
        root.no_client_identity();
        assert!(result.is_err());
    }
}
fn supplied(command: &str) {
    let rt = runtime();
    let root = Scratch::new("arc");
    let node = Arc::new(Node::open_hosting(root.0.clone(), "trust-arc", false).unwrap());
    let file = root.0.join("not-another-node-root");
    fs::write(&file, b"use the supplied Arc").unwrap();
    let expected = match command {
        "invite" => Some(node.invite().unwrap_err()),
        "approve" => Some(node.approve_here("waiting-device").unwrap_err()),
        "leave" => Some(rt.block_on(node.leave(&node.shown_name())).unwrap_err()),
        "pending_list" => None,
        _ => unreachable!(),
    };
    let result = khor_gui_core::api::answer_on(
        rt.handle(),
        &file,
        Some(&node),
        command,
        match command {
            "leave" => json!({"machine":node.shown_name()}),
            _ => call_args(command),
        },
    );
    match expected {
        Some(why) => assert_eq!(result.unwrap_err(), why),
        None => {
            let v: Value = serde_json::from_str(&result.unwrap()).unwrap();
            assert_eq!(v["holds"], node.holds_root());
            assert_eq!(v["rows"], json!([]));
        }
    }
    assert_eq!(fs::read(file).unwrap(), b"use the supplied Arc");
    eprintln!("TRUST_API command={command} supplied_arc=true no_alternate_root=true");
}
#[test]
fn in_process_invite_uses_the_supplied_node() {
    supplied("invite");
}
#[test]
fn in_process_waiting_uses_the_supplied_node() {
    supplied("pending_list");
}
#[test]
fn in_process_approval_uses_the_supplied_node() {
    supplied("approve");
}
#[test]
fn in_process_leave_uses_the_supplied_node() {
    supplied("leave");
}
#[test]
fn cli_pair_keeps_the_original_pending_hint_without_initializing() {
    let root = Scratch::new("cli-pair");
    let owner = Owner::new(&root, true, false);
    let result = khor_commands::execute(&root.0, &["pair".into(), "-".into()], Some(TICKET));
    eprintln!(
        "TRUST_PAIR_OBSERVED actual_exit={} authenticated_frames={} legacy_pair={} pending_hint={}",
        result.exit_code,
        owner.received().len(),
        owner.received().iter().any(|v| v == "LegacyPair"),
        result
            .stderr
            .contains(khor_catalog::cli::pair_pending_hint())
    );
    root.no_client_identity();
    assert_eq!(result.exit_code, 0);
    assert!(result.stdout.contains("resident-machine"));
    assert!(
        result
            .stderr
            .contains(khor_catalog::cli::pair_pending_hint())
    );
    assert_eq!(owner.received(), vec!["Pair"]);
    eprintln!(
        "TRUST_CLI_PAIR actual_stdin_ticket=true accepted_once=true pending_hint_kept=true no_client_identity=true"
    );
}
#[test]
fn cli_explicit_root_words_keep_the_typed_confirmation_at_the_owner() {
    let root = Scratch::new("cli-words");
    let owner = Owner::new(&root, true, false);
    let result = khor_commands::execute(
        &root.0,
        &["root".into(), "words".into(), "resident-machine".into()],
        None,
    );
    root.no_client_identity();
    assert_eq!(result.exit_code, 0);
    assert!(
        result.stdout.trim() == WORDS,
        "only fixture recovery view is expected"
    );
    assert_eq!(owner.received(), vec!["RootWords"]);
    eprintln!(
        "TRUST_WORDS actual_typed_confirmation=true no_client_identity=true private_view_only=true"
    );
}
#[test]
fn cli_pending_keeps_the_original_row_fields_from_the_owner() {
    let root = Scratch::new("cli-pending");
    let owner = Owner::new(&root, true, false);
    let result = khor_commands::execute(&root.0, &["pending".into(), "--json".into()], None);
    root.no_client_identity();
    assert_eq!(result.exit_code, 0);
    let v: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(v[0]["since_ms"], 7);
    assert_eq!(owner.received(), vec!["Waiting"]);
}
#[test]
fn cli_root_state_uses_the_original_standing_and_public_fields() {
    let root = Scratch::new("cli-state");
    let owner = Owner::new(&root, true, false);
    let result = khor_commands::execute(
        &root.0,
        &["root".into(), "show".into(), "--json".into()],
        None,
    );
    root.no_client_identity();
    assert_eq!(result.exit_code, 0);
    let v: Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(v["standing"], "pending");
    assert_eq!(v["root"], "fixture-public-root");
    assert_eq!(owner.received(), vec!["State"]);
}
#[test]
fn a_real_initialization_gate_cannot_block_the_owned_waiting_view() {
    let rt = runtime();
    let root = Scratch::new("gate");
    drop(Node::open_hosting(root.0.clone(), "trust-gate", false).unwrap());
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        match gate.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                assert!(Instant::now() < end);
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => panic!("actual initialization gate: {e}"),
        }
    }
    assert!(Node::try_open(root.0.clone()).is_err());
    let owner = Owner::new(&root, true, false);
    let result = api(&rt, &root, None, "pending_list", json!({}));
    drop(gate);
    let v: Value =
        serde_json::from_str(&result.expect("owned view bypasses client initialization gate"))
            .unwrap();
    assert_eq!(v["rows"][0]["id"], "fixture-waiting");
    assert_eq!(owner.received(), vec!["Waiting"]);
    eprintln!(
        "TRUST_GATE actual_initialization_fence=true authenticated_request=true client_initialization_bypassed=true"
    );
}
#[test]
fn an_older_owner_keeps_the_original_invite_compatibility_path() {
    let rt = runtime();
    let root = Scratch::new("legacy");
    let owner = Owner::new(&root, false, false);
    let result = api(&rt, &root, None, "invite", json!({})).unwrap();
    let v: Value = serde_json::from_str(&result).unwrap();
    assert!(v["token"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(owner.received().is_empty());
    eprintln!("TRUST_LEGACY old_capability=true original_invite_path=true");
}
#[test]
fn no_resident_keeps_the_original_waiting_standalone_path() {
    let rt = runtime();
    let root = Scratch::new("standalone");
    let v: Value =
        serde_json::from_str(&api(&rt, &root, None, "pending_list", json!({})).unwrap()).unwrap();
    assert_eq!(v["holds"], true);
    assert_eq!(v["rows"], json!([]));
    assert!(root.0.join(".khor/identity.key").is_file());
    eprintln!("TRUST_LEGACY no_resident=true original_waiting_path=true");
}
#[test]
fn the_web_api_never_exposes_recovery_words_or_constructs_a_node() {
    let rt = runtime();
    let root = Scratch::new("web-words");
    let owner = Owner::new(&root, true, false);
    assert!(api(&rt, &root, None, "root_words", json!({})).is_err());
    root.no_client_identity();
    assert!(owner.received().is_empty());
    eprintln!("TRUST_PRIVACY web_recovery_words_refused=true no_identity=true");
}
