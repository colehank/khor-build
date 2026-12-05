//! Stable old/new controls: real original data, independent owner framing,
//! no second identity after an advertised query has been sent.
use khor_node::{NetworkPolicy, Node, SessionId, proto};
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
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const COOKIE: &str = "fixture-only-find-day-cookie";
const WORD: &str = "  SpHiNx  ";
const CELLS: u32 = 1440;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-find-day-owner-{}-{}",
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
        fs::write(
            p.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        Self(p)
    }
    fn untouched(&self) {
        assert!(
            !self.0.join(".khor/identity.key").exists(),
            "query created another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
        assert!(!self.0.join(".khor/roster-upgraded").exists());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained find/day fixture: {}", self.0.display());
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
fn args(command: &str) -> Value {
    if command == "find" {
        json!({"word":WORD})
    } else {
        json!({"cells":CELLS})
    }
}
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    command: &str,
    args: Value,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, command, args)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn cli(root: &Path, word: &str) -> khor_commands::CommandOutcome {
    khor_commands::execute(root, &["find".into(), word.into()], None)
}

struct Dataset {
    root: Scratch,
    node: Arc<Node>,
    session: SessionId,
}
impl Dataset {
    fn new() -> Self {
        let rt = runtime();
        let root = Scratch::new();
        let node = Arc::new(Node::open_hosting(root.0.clone(), "find-day-owner", true).unwrap());
        node.rename_machine(node.device_str(), "sphinx device / 原属主")
            .unwrap();
        let session = node.open_ephemeral("shell", "sphinx session").unwrap();
        let workspace = root.0.join("sphinx-workspace");
        fs::create_dir(&workspace).unwrap();
        rt.block_on(node.ws_add("", workspace.to_str().unwrap()))
            .unwrap();
        khor_node::tabs::adopt_pinned(
            &root.0,
            "page",
            node.device_str(),
            "https://fixture.invalid/sphinx",
        )
        .unwrap();
        khor_node::tabs::open(&root.0, "term", node.device_str(), "sphinx-wrong-kind").unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let mut day = khor_node::day::Day::empty(now);
        day.observe(
            now - 12 * 60_000,
            [(session.0.clone(), khor_core::State::Busy)],
        );
        day.observe(now - 10 * 60_000, Vec::<(String, khor_core::State)>::new());
        day.observe(
            now - 5 * 60_000,
            [(session.0.clone(), khor_core::State::Idle)],
        );
        day.save(&root.0).unwrap();
        Self {
            root,
            node,
            session,
        }
    }
    fn original(&self, rt: &tokio::runtime::Runtime, command: &str) -> Value {
        let value = api(rt, &self.root.0, None, command, args(command)).unwrap();
        if command == "find" {
            assert_eq!(
                value,
                serde_json::to_value(self.node.find(WORD).unwrap()).unwrap()
            );
            let rows = value.as_array().unwrap();
            for kind in ["session", "machine", "workspace", "tab"] {
                assert!(
                    rows.iter().any(|r| r["kind"] == kind),
                    "missing original kind {kind}: {value}"
                );
            }
            assert!(rows.iter().all(|r| r.as_object().unwrap().len() == 4));
            assert_eq!(rows[0]["kind"], "session");
            assert!(!rows.iter().any(|r| r["label"] == "sphinx-wrong-kind"));
        } else {
            let runs = value[&self.session.0].as_array().unwrap();
            assert_eq!(
                runs.iter()
                    .map(|r| r["cells"].as_u64().unwrap())
                    .sum::<u64>(),
                CELLS as u64
            );
            assert!(runs.iter().any(|r| r["mark"] == json!({"word":"busy"})));
            assert!(runs.iter().any(|r| r["mark"] == json!({"word":"idle"})));
            assert!(runs.iter().any(|r| r["mark"] == "absent"));
            assert!(runs.iter().any(|r| r["mark"] == "unwatched"));
            assert!(runs.iter().all(|r| r.as_object().unwrap().len() == 2));
        }
        value
    }
}

#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    FaceFind { word: String },
    FaceDayStrips { cells: u32 },
}
#[derive(Debug, Clone)]
struct Asked {
    command: String,
    word: Option<String>,
    cells: Option<u32>,
    remaining_us: Option<u64>,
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
    seen: Arc<Mutex<Vec<Asked>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, response: Response, rows: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(
            root.0.join(".khor/endpoint.json"),
            serde_json::to_vec(&json!({
                "id":"fixture-find-day-owner","addrs":[],"pid":std::process::id(),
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
                    Err(e) => panic!("owner accept: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let (bytes, remaining_us) = if first[0] == 0xff {
                    let mut header = [0; 21];
                    header[0] = 0xff;
                    stream.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let n = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(n > 0 && n <= 64 * 1024);
                    let mut bytes = vec![0; n];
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
                let (command, word, cells, reply) = match request.op {
                    Operation::FaceFind { word } => {
                        ("find", Some(word), None, json!({"FaceFind":{"rows":rows}}))
                    }
                    Operation::FaceDayStrips { cells } => (
                        "day_strips",
                        None,
                        Some(cells),
                        json!({"FaceDayStrips":{"rows":rows}}),
                    ),
                };
                accepted.lock().unwrap().push(Asked {
                    command: command.into(),
                    word,
                    cells,
                    remaining_us,
                });
                let reply = match response {
                    Response::Rows => reply,
                    Response::Lost => continue,
                    Response::Refused => {
                        json!({"Refused":{"why":"original-find-day-owner-refusal"}})
                    }
                    Response::Unexpected => json!({"Hops":{"links":[]}}),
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
fn check_request(owner: &Owner, command: &str) {
    let seen = owner.requests();
    assert_eq!(seen.len(), 1);
    let request = &seen[0];
    assert_eq!(request.command, command);
    assert_eq!(
        request.word,
        if command == "find" {
            Some(WORD.to_owned())
        } else {
            None
        }
    );
    assert_eq!(
        request.cells,
        if command == "day_strips" {
            Some(CELLS)
        } else {
            None
        }
    );
    assert!(
        request
            .remaining_us
            .is_some_and(|n| n > 0 && n <= 5_000_000),
        "original local IPC deadline in microseconds"
    );
}
fn owned(command: &str) {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt, command);
    let root = Scratch::new();
    let owner = Owner::new(&root, 12, Response::Rows, expected.clone());
    let actual = api(&rt, &root.0, None, command, args(command));
    root.untouched();
    assert_eq!(actual.unwrap(), expected);
    check_request(&owner, command);
    eprintln!(
        "FIND_DAY_OWNER command={command} actual_original_json=true authenticated_once=true no_client_identity_or_roster=true original_argument_and_budget=true"
    );
}
#[test]
fn find_uses_its_owner_before_initialization_with_original_order_and_all_fields() {
    owned("find");
}
#[test]
fn day_strips_uses_its_owner_with_original_words_gaps_absence_and_resolution() {
    owned("day_strips");
}

#[test]
fn cli_find_reuses_the_owner_with_original_stdout_json_data_and_argument() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt, "find");
    let original = cli(&data.root.0, WORD);
    assert_eq!(original.exit_code, 0, "{:?}", original.error);
    assert_eq!(original.data.as_ref(), Some(&expected));
    let root = Scratch::new();
    let owner = Owner::new(&root, 12, Response::Rows, expected.clone());
    let actual = cli(&root.0, WORD);
    root.untouched();
    assert_eq!(actual.exit_code, 0, "{:?}", actual.error);
    assert_eq!(actual.stdout, original.stdout);
    assert_eq!(actual.data, Some(expected));
    check_request(&owner, "find");
}
fn rejected(response: Response, reason: Option<&str>) {
    let rt = runtime();
    for command in ["find", "day_strips"] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 12, response, json!([]));
        let result = api(&rt, &root.0, None, command, args(command));
        root.untouched();
        let why = result.unwrap_err();
        if let Some(expected) = reason {
            assert_eq!(why, expected);
        }
        check_request(&owner, command);
    }
}
#[test]
fn lost_query_replies_never_replay_or_initialize_another_identity() {
    rejected(Response::Lost, None);
}
#[test]
fn refused_queries_keep_the_original_reason_without_initialization() {
    rejected(Response::Refused, Some("original-find-day-owner-refusal"));
}
#[test]
fn unexpected_replies_never_initialize_another_identity() {
    rejected(Response::Unexpected, None);
}
#[test]
fn oversized_replies_fail_explicitly_without_partial_rows_or_another_node() {
    rejected(Response::Large, None);
}
#[test]
fn cli_find_lost_and_refused_replies_are_not_replayed_or_reinitialized() {
    for response in [Response::Lost, Response::Refused, Response::Large] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 12, response, json!([]));
        let result = cli(&root.0, WORD);
        root.untouched();
        assert_ne!(result.exit_code, 0);
        assert!(result.error.is_some());
        check_request(&owner, "find");
    }
}
#[test]
fn supplied_owner_keeps_both_original_queries_and_the_one_time_roster_upgrade() {
    let rt = runtime();
    let data = Dataset::new();
    let originals = [data.original(&rt, "find"), data.original(&rt, "day_strips")];
    let fence = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(data.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(Node::try_open(data.root.0.clone()).is_err());
    let unrelated = data.root.0.join("not-another-root");
    fs::write(&unrelated, b"supplied owner").unwrap();
    for (index, command) in ["find", "day_strips"].into_iter().enumerate() {
        fs::remove_file(data.root.0.join(".khor/roster-upgraded")).unwrap();
        assert_eq!(
            api(&rt, &unrelated, Some(&data.node), command, args(command)).unwrap(),
            originals[index]
        );
        assert!(
            data.root.0.join(".khor/roster-upgraded").exists(),
            "original once-per-store upgrade retained"
        );
    }
    eprintln!(
        "FIND_DAY_ARC actual_constructor_os_fence=true unrelated_root_unused=true original_queries_and_roster_upgrade=true"
    );
}
fn legacy(owner_present: bool) {
    let rt = runtime();
    let data = Dataset::new();
    let originals = [data.original(&rt, "find"), data.original(&rt, "day_strips")];
    let owner = owner_present.then(|| Owner::new(&data.root, 11, Response::Rows, json!([])));
    for (index, command) in ["find", "day_strips"].into_iter().enumerate() {
        assert_eq!(
            api(&rt, &data.root.0, None, command, args(command)).unwrap(),
            originals[index]
        );
    }
    if let Some(owner) = owner {
        assert!(owner.requests().is_empty());
    }
}
#[test]
fn an_older_owner_keeps_original_data_without_an_unsupported_request() {
    legacy(true);
}
#[test]
fn standalone_keeps_original_search_and_historical_day_behavior() {
    legacy(false);
}
#[test]
fn original_blank_search_catalog_pages_and_day_resolution_extremes_are_preserved() {
    let rt = runtime();
    let data = Dataset::new();
    fs::remove_file(data.root.0.join(".khor/roster-upgraded")).ok();
    assert_eq!(
        api(&rt, &data.root.0, None, "find", json!({"word":"   "})).unwrap(),
        json!([])
    );
    assert!(!data.root.0.join(".khor/roster-upgraded").exists());
    let doctor = khor_catalog::gui::doctor();
    let rows = api(&rt, &data.root.0, None, "find", json!({"word":doctor})).unwrap();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "page" && r["id"] == "doctor")
    );
    for (asked, want) in [
        (0u64, 1u64),
        (7, 7),
        (u32::MAX as u64, 1440),
        (u32::MAX as u64 + 1, 1),
    ] {
        let rows = api(
            &rt,
            &data.root.0,
            None,
            "day_strips",
            json!({"cells":asked}),
        )
        .unwrap();
        assert_eq!(
            rows[&data.session.0]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["cells"].as_u64().unwrap())
                .sum::<u64>(),
            want
        );
    }
}
#[test]
fn malformed_owner_metadata_never_creates_an_identity() {
    let rt = runtime();
    for command in ["find", "day_strips"] {
        for directory in [false, true] {
            let root = Scratch::new();
            let p = root.0.join(".khor/endpoint.json");
            if directory {
                fs::create_dir(p).unwrap();
            } else {
                fs::write(p, b"{broken").unwrap();
            }
            let result = api(&rt, &root.0, None, command, args(command));
            root.untouched();
            assert!(result.is_err());
        }
    }
}
#[test]
fn a_closed_advertised_owner_never_creates_an_identity() {
    let rt = runtime();
    for command in ["find", "day_strips"] {
        let root = Scratch::new();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"closed-find-day-owner","addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":COOKIE,"ipc_max_version":2,"face_read_version":12})).unwrap()).unwrap();
        let result = api(&rt, &root.0, None, command, args(command));
        root.untouched();
        assert!(result.is_err());
    }
}
#[test]
fn invalid_arguments_do_not_reach_the_owner_or_initialize() {
    let rt = runtime();
    for (command, arguments) in [
        ("find", json!({})),
        ("find", json!({"word":7})),
        ("day_strips", json!({})),
        ("day_strips", json!({"cells":-1})),
        ("day_strips", json!({"cells":"seven"})),
    ] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 12, Response::Rows, json!([]));
        assert!(api(&rt, &root.0, None, command, arguments).is_err());
        root.untouched();
        assert!(owner.requests().is_empty());
    }
    let root = Scratch::new();
    let owner = Owner::new(&root, 12, Response::Rows, json!([]));
    assert_ne!(cli(&root.0, "  ").exit_code, 0);
    root.untouched();
    assert!(owner.requests().is_empty());
}
#[test]
fn unframeable_find_arguments_do_not_initialize_another_node() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 12, Response::Rows, json!([]));
    assert!(
        api(
            &rt,
            &root.0,
            None,
            "find",
            json!({"word":"x".repeat(proto::MAX_FRAME)})
        )
        .is_err()
    );
    root.untouched();
    assert!(owner.requests().is_empty());
}
