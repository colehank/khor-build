//! Real Node serve, real authenticated local TCP and the unchanged public API.
#![cfg(not(any(target_os = "ios", target_os = "android")))]

use khor_node::{NetworkPolicy, Node, ipc, journal};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const PEER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const HERE: &str = "fixture-journal-tcp-here";
const THERE: &str = "fixture-journal-tcp-peer";
const OTHER: &str = "fixture-journal-tcp-unselected";
const LARGE: &str = "fixture-journal-tcp-large";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-journal-resident-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Task(Option<tokio::task::JoinHandle<Result<(), String>>>);
impl Drop for Task {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}
struct Resident {
    task: Task,
    rt: tokio::runtime::Runtime,
    root: Scratch,
    endpoint: Value,
    ready_by: Instant,
}
impl Resident {
    fn new(large: bool) -> Self {
        let root = Scratch::new();
        fs::create_dir(root.path().join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [root.path().to_owned(), root.path().join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.path().join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .unwrap();
        let node = Node::open_hosting(root.path().to_owned(), "journal-tcp-owner", false).unwrap();
        seed(root.path(), large);
        let task = Task(Some(rt.spawn(async move { node.serve_resumable().await })));
        let until = Instant::now() + Duration::from_secs(90);
        let endpoint = loop {
            assert!(!task.0.as_ref().unwrap().is_finished(), "real serve exited");
            if let Ok(bytes) = fs::read(root.path().join(".khor/endpoint.json"))
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                && value["ipc_port"].as_u64().is_some_and(|p| p > 0)
            {
                break value;
            }
            assert!(
                Instant::now() < until,
                "real serve must publish its endpoint"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(endpoint["pid"], std::process::id());
        assert!(
            endpoint["face_read_version"]
                .as_u64()
                .is_some_and(|version| version >= 10)
        );
        Self {
            task,
            rt,
            root,
            endpoint,
            ready_by: until,
        }
    }
    fn port(&self) -> u16 {
        u16::try_from(self.endpoint["ipc_port"].as_u64().unwrap()).unwrap()
    }
    fn cookie(&self) -> &str {
        self.endpoint["ipc_cookie"].as_str().unwrap()
    }
    fn api(&self) -> Result<Value, String> {
        let text = khor_gui_core::api::answer_on(
            self.rt.handle(),
            self.root.path(),
            None,
            "journal",
            json!({"machine":PEER,"minutes":u64::MAX}),
        )?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
    fn request(&self, cookie: &str) -> Result<ipc::Reply, String> {
        self.rt.block_on(ipc::call(
            self.port(),
            cookie,
            ipc::Op::FaceJournal {
                machine: PEER.into(),
                minutes: u64::MAX,
            },
        ))
    }
    fn report(&self) -> Result<Value, String> {
        let text = khor_gui_core::api::answer_on(
            self.rt.handle(),
            self.root.path(),
            None,
            "journal_report",
            json!({"minutes":u64::MAX}),
        )?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
    fn report_request(&self, cookie: &str) -> Result<ipc::Reply, String> {
        self.rt.block_on(ipc::call(
            self.port(),
            cookie,
            ipc::Op::FaceJournalReport { minutes: u64::MAX },
        ))
    }
    fn unchanged_owner(&self) {
        assert!(!self.task.0.as_ref().unwrap().is_finished());
        let now: Value = serde_json::from_slice(
            &fs::read(self.root.path().join(".khor/endpoint.json")).unwrap(),
        )
        .unwrap();
        for field in ["id", "pid", "ipc_port", "ipc_cookie"] {
            assert!(now[field] == self.endpoint[field], "owner {field} changed");
        }
    }
    fn stop(&mut self) -> bool {
        let Some(mut task) = self.task.0.take() else {
            return true;
        };
        let stopped = self.rt.block_on(async {
            let shutdown = tokio::time::timeout(
                Duration::from_secs(20),
                khor_node::link::stop_serving(self.root.path()),
            )
            .await;
            let joined = tokio::time::timeout(Duration::from_secs(5), &mut task).await;
            if !matches!(joined, Ok(Ok(Ok(())))) {
                task.abort();
                let _ = task.await;
                return false;
            }
            matches!(
                shutdown,
                Ok(Ok(khor_node::khor_agent::RuntimeClose::Closed))
            )
        });
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port()));
        let closed = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err();
        stopped && closed
    }
}
impl Drop for Resident {
    fn drop(&mut self) {
        let stopped = self.stop();
        if stopped {
            eprintln!("JOURNAL_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true");
        } else if std::thread::panicking() {
            eprintln!("JOURNAL_RESIDENT_CLEANUP failed during test unwinding");
        } else {
            panic!("real journal serve and TCP listener must stop before scratch removal");
        }
    }
}
fn seed(root: &Path, large: bool) {
    if large {
        let dir = journal::dir(root);
        fs::create_dir_all(&dir).unwrap();
        let entry = journal::Entry {
            at: now_ms(),
            peer: Some(PEER.into()),
            what: journal::What::Sync {
                doc: LARGE.into(),
                error: "x".repeat(32 * 1024),
            },
        };
        let bytes = serde_json::to_vec(&entry).unwrap();
        let mut file = fs::File::create(dir.join(format!("{PEER}.jsonl"))).unwrap();
        for _ in 0..large_count() {
            file.write_all(&bytes).unwrap();
            file.write_all(b"\n").unwrap();
        }
        file.sync_all().unwrap();
    } else {
        let log = journal::Journal::open(root);
        for (peer, marker) in [(None, HERE), (Some(PEER), THERE), (Some("bbbbbbbb"), OTHER)] {
            log.note(
                peer,
                journal::What::Sync {
                    doc: marker.into(),
                    error: "fixture-only connection observation".into(),
                },
            );
        }
        assert!(log.flush(Duration::from_secs(2)));
    }
}
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}
fn large_count() -> usize {
    khor_node::proto::MAX_FRAME / (32 * 1024) + 4
}
fn keys(root: &Path) -> (Vec<u8>, Option<Vec<u8>>) {
    (
        fs::read(root.join(".khor/identity.key")).unwrap(),
        fs::read(root.join(".khor/root.pub")).ok(),
    )
}
fn fence(root: &Path, ready_by: Instant) -> fs::File {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    let began = Instant::now();
    let mut busy_observations = 0;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                busy_observations += 1;
                assert!(
                    Instant::now() < ready_by,
                    "real constructor fence must become available within the original resident readiness window"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("acquiring real constructor fence: {error}"),
        }
    }
    assert!(
        Node::try_open(root.to_owned()).is_err(),
        "real constructor fence required"
    );
    eprintln!(
        "JOURNAL_REAL_FENCE actual_os_lock_acquired=true constructor_refused=true readiness_busy_observations={busy_observations} readiness_wait_ms={}",
        began.elapsed().as_millis()
    );
    file
}
fn check_rows(rows: &Value) {
    let rows = rows.as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["text"].as_str().unwrap().contains(HERE))
    );
    assert!(
        rows.iter()
            .any(|r| r["text"].as_str().unwrap().contains(THERE))
    );
    assert!(
        !rows
            .iter()
            .any(|r| r["text"].as_str().unwrap().contains(OTHER))
    );
    for row in rows {
        let mut fields = row
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        fields.sort();
        assert_eq!(fields, ["at", "machine", "text", "trouble", "when"]);
    }
}

#[test]
fn actual_core_api_reads_the_real_resident_while_initialization_is_os_fenced() {
    let resident = Resident::new(false);
    let before = keys(resident.root.path());
    let gate = fence(resident.root.path(), resident.ready_by);
    check_rows(&resident.api().unwrap());
    assert!(
        keys(resident.root.path()) == before,
        "identity must stay unchanged"
    );
    resident.unchanged_owner();
    drop(gate);
    eprintln!(
        "JOURNAL_REAL_TCP actual_capability7=true actual_os_constructor_fence=true actual_api_rows=true original_fields_and_filter=true same_owner_and_identity=true"
    );
}

#[test]
fn actual_tcp_rejects_a_wrong_cookie_and_the_same_owner_still_answers() {
    let resident = Resident::new(false);
    assert!(matches!(
        resident.request("fixture-only-wrong-cookie").unwrap(),
        ipc::Reply::Refused { .. }
    ));
    check_rows(&resident.api().unwrap());
    resident.unchanged_owner();
    eprintln!(
        "JOURNAL_REAL_AUTH actual_tcp_wrong_cookie_refused=true actual_api_after_refusal=true same_owner=true"
    );
}

#[test]
fn actual_resident_frame_overflow_preserves_the_explicit_local_read_fallback() {
    let resident = Resident::new(true);
    let before = keys(resident.root.path());
    let gate = fence(resident.root.path(), resident.ready_by);
    assert!(matches!(
        resident.request(resident.cookie()).unwrap(),
        ipc::Reply::FaceReadTooLarge
    ));
    resident.unchanged_owner();
    drop(gate);
    let rows = resident.api().unwrap();
    assert_eq!(
        rows.as_array()
            .unwrap()
            .iter()
            .filter(|r| r["text"].as_str().unwrap().contains(LARGE))
            .count(),
        large_count()
    );
    assert!(
        keys(resident.root.path()) == before,
        "compatibility must keep identity"
    );
    resident.unchanged_owner();
    eprintln!(
        "JOURNAL_REAL_LARGE actual_resident_frame_overflow=true original_frame_limit=true explicit_local_read_fallback=true all_original_rows=true same_owner_and_identity=true"
    );
}

fn check_report(resident: &Resident, value: &Value) {
    let path = Path::new(value.as_str().expect("original report JSON path string"));
    assert_eq!(
        path.parent().unwrap(),
        resident.root.path().join(".khor/reports")
    );
    assert!(
        path.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("connections-")
    );
    let text = fs::read_to_string(path).unwrap();
    for marker in [HERE, THERE, OTHER] {
        assert!(
            text.contains(marker),
            "report must include every machine's original journal"
        );
    }
}

#[test]
fn actual_core_api_exports_through_the_real_resident_with_a_constructor_fence() {
    let resident = Resident::new(false);
    assert_eq!(resident.endpoint["face_journal_report"], true);
    let before = keys(resident.root.path());
    let gate = fence(resident.root.path(), resident.ready_by);
    check_report(&resident, &resident.report().unwrap());
    assert!(keys(resident.root.path()) == before);
    resident.unchanged_owner();
    drop(gate);
    eprintln!(
        "JOURNAL_REPORT_REAL_TCP actual_capability=true actual_os_constructor_fence=true actual_api_file=true original_all_machine_rows_and_path=true same_owner_and_identity=true"
    );
}

#[test]
fn actual_report_auth_refusal_writes_nothing_then_the_same_owner_exports() {
    let resident = Resident::new(false);
    let before = keys(resident.root.path());
    assert!(matches!(
        resident
            .report_request("fixture-wrong-report-cookie")
            .unwrap(),
        ipc::Reply::Refused { .. }
    ));
    assert!(!resident.root.path().join(".khor/reports").exists());
    check_report(&resident, &resident.report().unwrap());
    assert!(keys(resident.root.path()) == before);
    resident.unchanged_owner();
    eprintln!(
        "JOURNAL_REPORT_REAL_AUTH actual_tcp_bad_cookie_refused=true no_file_before_good_request=true actual_api_export_after_refusal=true same_owner_and_identity=true"
    );
}
