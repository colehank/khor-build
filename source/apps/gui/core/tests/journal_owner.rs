//! The stable API must read the existing owner's journal before opening Node.
//! This fixture describes additive local IPC without needing product support.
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

const COOKIE: &str = "fixture-only-journal-cookie";
const PEER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-journal-owner-{}-{}",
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
            "a journal reader must not create another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained journal fixture: {}", self.0.display());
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
    minutes: u64,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        rt.handle(),
        root,
        node,
        "journal",
        json!({"machine":PEER,"minutes":minutes}),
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
    FaceJournal { machine: String, minutes: u64 },
}
#[derive(Serialize)]
struct Line {
    at: u64,
    when: String,
    peer: Option<String>,
    machine: String,
    text: String,
    trouble: bool,
}
#[derive(Serialize)]
enum Reply {
    FaceJournal { rows: Vec<Line> },
    FaceReadTooLarge,
    Refused { why: String },
    FaceDevices { rows: Vec<()> },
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
    seen: Arc<Mutex<Vec<(String, u64)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, read_version: u8, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"fixture-journal-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2,"face_read_version":read_version})).unwrap()).unwrap();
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
                    Err(e) => panic!("journal listener: {e}"),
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
                let Operation::FaceJournal { machine, minutes } = request.op;
                assert_eq!(machine, PEER);
                accepted.lock().unwrap().push((machine, minutes));
                let reply = match response {
                    Response::Lost => continue,
                    Response::Rows => Reply::FaceJournal {
                        rows: vec![Line {
                            at: 123,
                            when: "12:34:56".into(),
                            peer: Some(PEER.into()),
                            machine: "resident-alias".into(),
                            text: "resident connection event".into(),
                            trouble: true,
                        }],
                    },
                    Response::Refused => Reply::Refused {
                        why: "original-owner-refusal".into(),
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
        }
    }
    fn requests(&self) -> Vec<(String, u64)> {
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
fn notes(root: &Path) {
    let log = journal::Journal::open(root);
    log.note(None, journal::What::Started);
    log.note(Some(PEER), journal::What::Departed);
    log.note(Some("bbbbbbbb"), journal::What::Departed);
    assert!(log.flush(Duration::from_secs(2)));
}
fn expected(node: &Node) -> Value {
    Value::Array(
        node.journal(Some(PEER), u64::MAX)
            .into_iter()
            .map(|line| json!({"at":line.at,"when":line.when,"machine":line.machine,"text":line.text,"trouble":line.trouble}))
            .collect(),
    )
}

#[test]
fn journal_reaches_authenticated_owner_before_initialization() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 7, Response::Rows);
    let answer = api(&rt, &root.0, None, u64::MAX);
    root.untouched();
    assert_eq!(
        answer.unwrap(),
        json!([{"at":123,"when":"12:34:56","machine":"resident-alias","text":"resident connection event","trouble":true}])
    );
    assert_eq!(owner.requests(), vec![(PEER.into(), u64::MAX)]);
    eprintln!(
        "JOURNAL_OWNER authenticated_once=true original_arguments=true no_client_identity=true original_json_shape=true"
    );
}
#[test]
fn lost_journal_reply_does_not_construct_a_fallback_node() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 7, Response::Lost);
    let result = api(&rt, &root.0, None, 7);
    root.untouched();
    assert!(result.is_err());
    assert_eq!(owner.requests(), vec![(PEER.into(), 7)]);
    eprintln!("JOURNAL_LOST authenticated_once=true no_client_identity=true");
}
#[test]
fn refused_journal_preserves_owner_reason() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 7, Response::Refused);
    let result = api(&rt, &root.0, None, 7);
    root.untouched();
    assert_eq!(result.unwrap_err(), "original-owner-refusal");
    assert_eq!(owner.requests().len(), 1);
}
#[test]
fn unexpected_journal_reply_does_not_construct_a_fallback_node() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 7, Response::Unexpected);
    let result = api(&rt, &root.0, None, 7);
    root.untouched();
    assert!(result.is_err());
    assert_eq!(owner.requests().len(), 1);
}
#[test]
fn malformed_owner_metadata_is_not_an_absent_owner() {
    let rt = runtime();
    for directory in [false, true] {
        let root = Scratch::new();
        let endpoint = root.0.join(".khor/endpoint.json");
        if directory {
            fs::create_dir(endpoint).unwrap();
        } else {
            fs::write(endpoint, b"{broken").unwrap();
        }
        let result = api(&rt, &root.0, None, 7);
        root.untouched();
        assert!(result.is_err());
    }
}
#[test]
fn supplied_arc_reads_its_existing_journal_even_with_an_unrelated_root() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Arc::new(Node::open_hosting(root.0.clone(), "journal-arc", false).unwrap());
    notes(&root.0);
    let original = expected(&node);
    assert_eq!(original.as_array().unwrap().len(), 2);
    let unrelated = root.0.join("not-another-node");
    fs::write(&unrelated, b"only the supplied Arc owns the journal").unwrap();
    assert_eq!(
        api(&rt, &unrelated, Some(&node), u64::MAX).unwrap(),
        original
    );
    eprintln!("JOURNAL_ARC actual_files=true original_filter_and_shape=true supplied_owner=true");
}
#[test]
fn legacy_owner_retains_local_file_compatibility() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Node::open_hosting(root.0.clone(), "journal-legacy", false).unwrap();
    notes(&root.0);
    let original = expected(&node);
    let owner = Owner::new(&root, 6, Response::Rows);
    assert_eq!(api(&rt, &root.0, None, u64::MAX).unwrap(), original);
    assert!(owner.requests().is_empty());
    eprintln!("JOURNAL_LEGACY original_files=true unsupported_operation_not_sent=true");
}
#[test]
fn standalone_journal_retains_original_format_filter_and_torn_tail_handling() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Node::open_hosting(root.0.clone(), "journal-standalone", false).unwrap();
    notes(&root.0);
    fs::OpenOptions::new()
        .append(true)
        .open(journal::dir(&root.0).join("here.jsonl"))
        .unwrap()
        .write_all(b"{torn")
        .unwrap();
    let original = expected(&node);
    assert_eq!(original.as_array().unwrap().len(), 2);
    assert_eq!(api(&rt, &root.0, None, u64::MAX).unwrap(), original);
    eprintln!(
        "JOURNAL_STANDALONE actual_files=true torn_tail_skipped=true original_filter_and_shape=true"
    );
}
#[test]
fn oversized_reply_retains_explicit_read_compatibility() {
    let rt = runtime();
    let root = Scratch::new();
    let node = Node::open_hosting(root.0.clone(), "journal-large", false).unwrap();
    notes(&root.0);
    let original = expected(&node);
    let owner = Owner::new(&root, 7, Response::Large);
    assert_eq!(api(&rt, &root.0, None, u64::MAX).unwrap(), original);
    assert_eq!(owner.requests(), vec![(PEER.into(), u64::MAX)]);
    eprintln!(
        "JOURNAL_LARGE explicit_read_compatibility=true actual_files=true authenticated_once=true"
    );
}
