//! Report export is a write: an advertised owner's lost reply cannot be replayed.
//! Independent fixture types keep the stable API usable against the old product.
#![cfg(not(any(target_os = "ios", target_os = "android")))]
use khor_node::{NetworkPolicy, Node, journal, proto};
use serde::{Deserialize, Serialize};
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

const COOKIE: &str = "fixture-only-journal-report-cookie";
const EVENT: &str = "fixture-journal-report-event";
const MINUTES: u64 = 37;
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-journal-report-{}-{}",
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
            "report client created another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
        assert!(
            !self.0.join(".khor/reports").exists(),
            "report write was replayed in the client"
        );
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained report fixture: {}", self.0.display());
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
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        rt.handle(),
        root,
        node,
        "journal_report",
        json!({"minutes":MINUTES}),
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
    FaceJournalReport { minutes: u64 },
}
#[derive(Serialize)]
enum Reply {
    FaceJournalReport { path: String },
    FaceReadTooLarge,
    Refused { why: String },
    FaceDevices { rows: Vec<()> },
}
#[derive(Clone, Copy)]
enum Response {
    Path,
    Lost,
    Refused,
    Unexpected,
    Large,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<u64>>>,
    worker: Option<thread::JoinHandle<()>>,
    report: PathBuf,
}
impl Owner {
    fn new(root: &Scratch, supported: bool, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), serde_json::to_vec(&json!({"id":"fixture-report-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2,"face_journal_report":supported})).unwrap()).unwrap();
        // The existing owner writes outside the client's root, making a replay visible.
        let report = root.0.join("owner-existing-report.txt");
        let output = report.clone();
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
                    Err(e) => panic!("report listener: {e}"),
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
                let Operation::FaceJournalReport { minutes } = request.op;
                accepted.lock().unwrap().push(minutes);
                let reply = match response {
                    Response::Path | Response::Lost => {
                        fs::write(
                            &output,
                            "fixture report already written by existing owner\n",
                        )
                        .unwrap();
                        if matches!(response, Response::Lost) {
                            continue;
                        }
                        Reply::FaceJournalReport {
                            path: output.display().to_string(),
                        }
                    }
                    Response::Refused => Reply::Refused {
                        why: "original-report-owner-refusal".into(),
                    },
                    Response::Unexpected => Reply::FaceDevices { rows: vec![] },
                    Response::Large => Reply::FaceReadTooLarge,
                };
                stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
            report,
        }
    }
    fn requests(&self) -> Vec<u64> {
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
fn seed(root: &Path) {
    let log = journal::Journal::open(root);
    log.note(
        None,
        journal::What::Sync {
            doc: EVENT.into(),
            error: "fixture connection observation".into(),
        },
    );
    assert!(log.flush(Duration::from_secs(2)));
}
fn check_report(root: &Path, value: &Value) {
    let path = Path::new(value.as_str().expect("unchanged JSON path string"));
    assert_eq!(path.parent().unwrap(), root.join(".khor/reports"));
    assert!(
        path.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("connections-")
    );
    assert!(fs::read_to_string(path).unwrap().contains(EVENT));
}
#[test]
fn report_reaches_the_authenticated_owner_before_initialization() {
    let root = Scratch::new();
    let rt = runtime();
    let owner = Owner::new(&root, true, Response::Path);
    let value = api(&rt, &root.0, None).unwrap();
    assert_eq!(value.as_str().unwrap(), owner.report.to_str().unwrap());
    assert_eq!(owner.requests(), [MINUTES]);
    assert!(owner.report.is_file());
    root.untouched();
    eprintln!(
        "JOURNAL_REPORT_OWNER authenticated_once=true original_minutes=true original_json_path=true no_client_identity_or_report=true"
    );
}
#[test]
fn lost_report_reply_does_not_replay_an_already_written_report() {
    let root = Scratch::new();
    let rt = runtime();
    let owner = Owner::new(&root, true, Response::Lost);
    let result = api(&rt, &root.0, None);
    eprintln!(
        "JOURNAL_REPORT_LOST_OBSERVED error={} accepted={} owner_file={} client_identity={}",
        result.is_err(),
        owner.requests().len(),
        owner.report.is_file(),
        root.0.join(".khor/identity.key").exists()
    );
    assert!(result.is_err());
    assert_eq!(owner.requests(), [MINUTES]);
    assert!(owner.report.is_file());
    root.untouched();
    eprintln!(
        "JOURNAL_REPORT_LOST authenticated_once=true owner_file_written=true no_replay_or_client_identity=true"
    );
}
fn refused(response: Response) -> String {
    let root = Scratch::new();
    let rt = runtime();
    let owner = Owner::new(&root, true, response);
    let error = api(&rt, &root.0, None).unwrap_err();
    assert_eq!(owner.requests(), [MINUTES]);
    root.untouched();
    error
}
#[test]
fn report_refusal_preserves_the_owner_reason_without_local_write() {
    assert!(refused(Response::Refused).contains("original-report-owner-refusal"));
}
#[test]
fn unexpected_report_reply_never_replays_the_write() {
    assert!(!refused(Response::Unexpected).is_empty());
}
#[test]
fn read_too_large_is_not_permission_to_replay_a_report_write() {
    assert!(!refused(Response::Large).is_empty());
}
#[test]
fn malformed_owner_metadata_never_creates_an_identity_or_report() {
    let root = Scratch::new();
    let rt = runtime();
    fs::write(root.0.join(".khor/endpoint.json"), b"{").unwrap();
    assert!(api(&rt, &root.0, None).is_err());
    root.untouched();
}
#[test]
fn supplied_arc_writes_the_report_under_its_own_root_while_constructor_is_os_fenced() {
    let owner_root = Scratch::new();
    let unrelated = Scratch::new();
    let rt = runtime();
    let node = Arc::new(Node::open(owner_root.0.clone()).unwrap());
    seed(&owner_root.0);
    let key = fs::read(owner_root.0.join(".khor/identity.key")).unwrap();
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(owner_root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(owner_root.0.clone()).is_err());
    let result = api(&rt, &unrelated.0, Some(&node)).unwrap();
    check_report(&owner_root.0, &result);
    unrelated.untouched();
    assert!(fs::read(owner_root.0.join(".khor/identity.key")).unwrap() == key);
    eprintln!(
        "JOURNAL_REPORT_ARC actual_os_constructor_fence=true actual_report_file=true supplied_owner_root=true original_identity=true unrelated_root_untouched=true"
    );
}
#[test]
fn standalone_report_preserves_the_original_file_and_json_path() {
    let root = Scratch::new();
    let rt = runtime();
    seed(&root.0);
    check_report(&root.0, &api(&rt, &root.0, None).unwrap());
    eprintln!("JOURNAL_REPORT_STANDALONE original_report_file=true original_json_path=true");
}
#[test]
fn old_capability_report_preserves_the_original_path_without_sending_an_unknown_operation() {
    let root = Scratch::new();
    let rt = runtime();
    seed(&root.0);
    let owner = Owner::new(&root, false, Response::Path);
    check_report(&root.0, &api(&rt, &root.0, None).unwrap());
    assert!(owner.requests().is_empty());
    eprintln!(
        "JOURNAL_REPORT_LEGACY original_report_file=true unsupported_operation_not_sent=true"
    );
}

fn cli_report(root: &Scratch) -> khor_commands::CommandOutcome {
    khor_commands::execute(
        &root.0,
        &[
            "journal".into(),
            "--report".into(),
            "--minutes".into(),
            MINUTES.to_string(),
        ],
        None,
    )
}

#[test]
fn cli_report_reaches_the_owner_before_creating_an_identity() {
    let root = Scratch::new();
    let owner = Owner::new(&root, true, Response::Path);
    let result = cli_report(&root);
    eprintln!(
        "JOURNAL_REPORT_CLI_OBSERVED exit={} frames={} identity={}",
        result.exit_code,
        owner.requests().len(),
        root.0.join(".khor/identity.key").exists()
    );
    assert_eq!(result.exit_code, 0);
    assert!(
        result
            .stdout
            .contains(&khor_catalog::msg::journal_report_saved(
                owner.report.display()
            ))
    );
    assert_eq!(owner.requests(), [MINUTES]);
    assert!(owner.report.is_file());
    root.untouched();
    eprintln!(
        "JOURNAL_REPORT_CLI authenticated_once=true original_minutes_and_saved_hint=true no_client_identity_or_report=true"
    );
}

#[test]
fn cli_report_lost_reply_never_replays_or_announces_a_new_identity() {
    let root = Scratch::new();
    let owner = Owner::new(&root, true, Response::Lost);
    let result = cli_report(&root);
    assert_ne!(result.exit_code, 0);
    assert_eq!(owner.requests(), [MINUTES]);
    assert!(owner.report.is_file());
    root.untouched();
    eprintln!(
        "JOURNAL_REPORT_CLI_LOST authenticated_once=true actual_owner_file=true no_replay_or_birth=true"
    );
}

#[test]
fn cli_report_refusal_preserves_the_reason_without_a_second_writer() {
    let root = Scratch::new();
    let owner = Owner::new(&root, true, Response::Refused);
    let result = cli_report(&root);
    assert_ne!(result.exit_code, 0);
    assert_eq!(
        result.error.as_deref(),
        Some("original-report-owner-refusal")
    );
    assert_eq!(owner.requests(), [MINUTES]);
    root.untouched();
    eprintln!(
        "JOURNAL_REPORT_CLI_REFUSAL original_structured_error=true authenticated_once=true no_second_writer_or_birth=true"
    );
}

fn cli_legacy(supported_owner: bool) {
    let root = Scratch::new();
    seed(&root.0);
    let owner = supported_owner.then(|| Owner::new(&root, false, Response::Path));
    let result = cli_report(&root);
    assert_eq!(result.exit_code, 0);
    let paths = fs::read_dir(root.0.join(".khor/reports"))
        .unwrap()
        .map(|v| v.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 1);
    assert!(fs::read_to_string(&paths[0]).unwrap().contains(EVENT));
    assert!(
        result
            .stdout
            .contains(&khor_catalog::msg::journal_report_saved(paths[0].display()))
    );
    let node = Node::open(root.0.clone()).unwrap();
    assert!(
        result
            .stderr
            .contains(&khor_catalog::cli::root_born_hint(node.shown_name()))
    );
    if let Some(owner) = owner {
        assert!(owner.requests().is_empty());
    }
    eprintln!(
        "JOURNAL_REPORT_CLI_LEGACY actual_file=true original_saved_and_birth_hints=true unsupported_operation_not_sent=true"
    );
}

#[test]
fn standalone_cli_report_keeps_its_file_and_original_birth_hint() {
    cli_legacy(false);
}
#[test]
fn old_capability_cli_report_keeps_its_file_and_original_birth_hint() {
    cli_legacy(true);
}

#[test]
fn invalid_cli_report_arguments_do_not_initialize_or_write() {
    let root = Scratch::new();
    let owner = Owner::new(&root, true, Response::Path);
    let result = khor_commands::execute(
        &root.0,
        &[
            "journal".into(),
            "--report".into(),
            "--on".into(),
            "peer".into(),
        ],
        None,
    );
    assert_ne!(result.exit_code, 0);
    assert!(owner.requests().is_empty());
    root.untouched();
}
