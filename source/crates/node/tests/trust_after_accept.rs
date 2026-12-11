//! Real local persistence/fence failures after the leave has been accepted.
//! This file is unchanged between the old owner and its minimal result fix.
#![cfg(target_os = "linux")]

use khor_node::{NetworkPolicy, Node, face_trust, ipc, proto};
use khor_sync::{
    devices::{DeviceDoc, devices_dir},
    store::load_pile,
};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const COOKIE: &str = "fixture-only-leave-after-accept";
const WRITER: u64 = 0xfacedead;

fn seed(network: bool) -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "leave-after-accept", false).unwrap());
    if network {
        let loaded = load_pile::<DeviceDoc>(&devices_dir(root.path()), WRITER).unwrap();
        loaded.doc.upsert(&"aa".repeat(32), "alpha", &[]).unwrap();
        loaded.doc.upsert(&"bb".repeat(32), "beta", &[]).unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
        assert_eq!(
            node.devices().unwrap().len(),
            3,
            "real three-row network required before leave"
        );
    }
    (root, node)
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

struct SyncOwner {
    seen: mpsc::Receiver<()>,
    release: Option<mpsc::Sender<()>>,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
    worker: Option<thread::JoinHandle<()>>,
}
impl SyncOwner {
    fn new(root: &Path, node: &Node) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.join(".khor/endpoint.json"), serde_json::to_vec(&serde_json::json!({"id":node.device_str(),"pid":std::process::id(),"addrs":[],"relays":[],"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2})).unwrap()).unwrap();
        let (entered, seen) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let stopping = stop.clone();
        let count = accepted.clone();
        let worker = thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(8);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if stopping.load(Ordering::SeqCst) || Instant::now() >= end {
                            return;
                        }
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("isolated sync listener: {e}"),
                }
            };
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
                let length = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                assert!(length > 0 && length <= proto::MAX_FRAME);
                assert!(u64::from_be_bytes(header[13..21].try_into().unwrap()) > 0);
                let mut bytes = vec![0; length];
                stream.read_exact(&mut bytes).unwrap();
                bytes
            } else {
                let mut bytes = first.to_vec();
                Read::by_ref(&mut stream)
                    .take(proto::MAX_FRAME as u64)
                    .read_to_end(&mut bytes)
                    .unwrap();
                bytes
            };
            let request: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, COOKIE);
            assert!(matches!(request.op, ipc::Op::SyncNow));
            count.fetch_add(1, Ordering::SeqCst);
            entered.send(()).unwrap();
            if released.recv_timeout(Duration::from_secs(8)).is_ok() {
                let reply = ipc::Reply::Synced {
                    outcomes: vec![
                        ("alpha".into(), Ok("fixture-received".into())),
                        ("beta".into(), Err("fixture-offline".into())),
                    ],
                };
                stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
            }
        });
        Self {
            seen,
            release: Some(release),
            stop,
            accepted,
            worker: Some(worker),
        }
    }
    fn release(&mut self) {
        self.release.take().unwrap().send(()).unwrap();
    }
}
impl Drop for SyncOwner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn assert_tombstone_only(root: &Path, node: &Node) {
    let loaded = load_pile::<DeviceDoc>(&devices_dir(root), WRITER).unwrap();
    assert!(
        loaded
            .doc
            .gone_ids()
            .contains(&node.device_str().to_owned()),
        "first durable leave phase required"
    );
    assert_eq!(
        loaded.doc.all().len(),
        2,
        "both other rows still persist before final clear"
    );
    assert_eq!(
        loaded.doc.name_of(node.device_str()).as_deref(),
        Some("leave-after-accept")
    );
}

#[test]
fn failure_after_the_durable_tombstone_is_reported_as_unconfirmed() {
    let (root, node) = seed(true);
    let rt = runtime();
    let mut owner = SyncOwner::new(root.path(), &node);
    let caller = rt.spawn(face_trust::resident(
        node.clone(),
        face_trust::Action::Leave {
            name_typed: node.shown_name(),
        },
    ));
    owner.seen.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_tombstone_only(root.path(), &node);
    // This is the actual OS trust fence, acquired only after phase one and
    // the authenticated network request. No helper injects a business error.
    let fence = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    let probe = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    assert!(matches!(
        probe.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    owner.release();
    let why = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), caller)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
    });
    assert_eq!(owner.accepted.load(Ordering::SeqCst), 1);
    drop(fence);
    assert_tombstone_only(root.path(), &node);
    let classified = why.starts_with(khor_catalog::msg::trust_edit_unconfirmed("").trim_end());
    eprintln!(
        "TRUST_AFTER_ACCEPT actual_durable_tombstone=true authenticated_sync_once=true actual_os_fence=true final_clear_not_persisted=true unconfirmed={classified}"
    );
    assert!(
        classified,
        "a failed final leave phase must not imply nothing was changed"
    );
}

#[test]
fn a_prewrite_business_refusal_keeps_its_original_reason() {
    let (_root, node) = seed(false);
    let rt = runtime();
    let why = rt
        .block_on(face_trust::resident(
            node.clone(),
            face_trust::Action::Leave {
                name_typed: node.shown_name(),
            },
        ))
        .unwrap_err();
    assert_eq!(why, khor_catalog::msg::leave_with_no_network());
    assert_eq!(node.devices().unwrap().len(), 1);
    eprintln!("TRUST_BEFORE_ACCEPT original_business_refusal=true no_network_change=true");
}

#[test]
fn successful_leave_keeps_the_original_told_and_untold_names() {
    let (root, node) = seed(true);
    let rt = runtime();
    let mut owner = SyncOwner::new(root.path(), &node);
    let caller = rt.spawn(face_trust::resident(
        node.clone(),
        face_trust::Action::Leave {
            name_typed: node.shown_name(),
        },
    ));
    owner.seen.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_tombstone_only(root.path(), &node);
    owner.release();
    let answer = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), caller)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    });
    assert!(
        matches!(answer, face_trust::Answer::Left {left, name} if left.told==["alpha"] && left.untold==["beta"] && name==node.shown_name())
    );
    assert_eq!(owner.accepted.load(Ordering::SeqCst), 1);
    assert_eq!(node.devices().unwrap().len(), 1);
    eprintln!(
        "TRUST_LEAVE_ORIGINAL actual_durable_phases=true told_alpha_untold_beta=true sync_once=true"
    );
}
