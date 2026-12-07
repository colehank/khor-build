//! Full published services and an independent OS-process resident lease probe.
#![cfg(target_os = "linux")]
use khor_node::{CommandRecord, NetworkPolicy, Node, khor_agent::RuntimeClose};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CHILD: &str = "KHOR_MACHINE_LOG_RESIDENT_CHILD";
const PROBE: &str = "KHOR_MACHINE_LOG_RESIDENT_PROBE";
const BOARD: &str = "wide/all";

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        // Keep successful probe stdout as well as failures for the collector.
        eprintln!("retained published log fixture: {}", self.0.display());
    }
}
fn private_dir(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
fn birth() -> String {
    fs::read_to_string("/proc/self/stat")
        .unwrap()
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .nth(19)
        .unwrap()
        .into()
}
fn isolated(name: &str, body: impl FnOnce(&Path)) {
    if let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) {
        assert_eq!(
            PathBuf::from(std::env::var_os("HOME").unwrap()),
            root.join("home")
        );
        assert_eq!(
            PathBuf::from(std::env::var_os("KHOR_RUNTIME_DIR").unwrap()),
            root.join("runtime")
        );
        if let Ok(device) = std::env::var(PROBE) {
            assert_eq!(device.len(), 64);
            assert!(device.bytes().all(|c| c.is_ascii_hexdigit()));
            let store = khor_runtime::Store::local().unwrap();
            assert_eq!(store.directory(), root.join("runtime"));
            // Open the actual existing role file, without creating a substitute.
            let path = store.directory().join(format!("resident-{device}.lock"));
            let file = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            let released = match file.try_lock() {
                Ok(()) => true,
                Err(fs::TryLockError::WouldBlock) => false,
                Err(fs::TryLockError::Error(error)) => panic!("lease probe failed: {error}"),
            };
            println!(
                "MACHINE_LOG_LEASE_PROBE {}",
                json!({"released":released,"pid":std::process::id(),"birth":birth(),"path":path})
            );
            return;
        }
        body(&root);
        return;
    }
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "khor-published-log-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    )));
    private_dir(&scratch.0);
    private_dir(&scratch.0.join("home"));
    private_dir(&scratch.0.join("runtime"));
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env(CHILD, &scratch.0)
        .env_remove(PROBE)
        .env("HOME", scratch.0.join("home"))
        .env("KHOR_HOME", scratch.0.join("home/.khor"))
        .env("KHOR_RUNTIME_DIR", scratch.0.join("runtime"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("KHOR_VENDOR_HOME")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .unwrap();
    fs::write(scratch.0.join("child.stdout.log"), &out.stdout).unwrap();
    fs::write(scratch.0.join("child.stderr.log"), &out.stderr).unwrap();
    if let Ok(observed) = fs::read_to_string(scratch.0.join("observed.json")) {
        eprintln!("MACHINE_LOG_PUBLISHED {observed}");
    }
    assert!(
        out.status.success(),
        "published log child failed; raw output retained at {}",
        scratch.0.display()
    );
}
fn observed(root: &Path, value: Value) {
    fs::write(
        root.join("observed.json"),
        serde_json::to_vec(&value).unwrap(),
    )
    .unwrap();
}
fn probe(name: &str, node: &Node, phase: &str) -> Value {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env(PROBE, node.device_str())
        .output()
        .unwrap();
    let root = PathBuf::from(std::env::var_os(CHILD).unwrap());
    fs::write(root.join(format!("probe-{phase}.stdout.log")), &out.stdout).unwrap();
    fs::write(root.join(format!("probe-{phase}.stderr.log")), &out.stderr).unwrap();
    assert!(out.status.success(), "independent lease probe failed");
    let text = String::from_utf8(out.stdout).unwrap();
    let row: Value = serde_json::from_str(
        text.lines()
            .find_map(|line| line.strip_prefix("MACHINE_LOG_LEASE_PROBE "))
            .unwrap(),
    )
    .unwrap();
    assert_ne!(row["pid"].as_u64().unwrap(), u64::from(std::process::id()));
    row
}
fn until(by: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + by;
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "actual condition did not become ready"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
struct Resident {
    root: PathBuf,
    rt: tokio::runtime::Runtime,
    node: Arc<Node>,
    task: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Resident {
    fn new(root: &Path) -> Self {
        let store = root.join("store");
        private_dir(&store);
        private_dir(&store.join(".khor"));
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            store.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let node = Node::open_hosting(store.clone(), "real-published-log", false).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let task = rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        until(Duration::from_secs(8), || {
            fs::read(store.join(".khor/endpoint.json"))
                .ok()
                .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
                .is_some_and(|v| {
                    v["web"]["state"] == "disabled"
                        && v["pid"].as_u64() == Some(u64::from(std::process::id()))
                        && v["ipc_port"].as_u64().is_some_and(|n| n > 0)
                })
        });
        Self {
            root: store,
            rt,
            node,
            task: Some(task),
        }
    }
    fn published(&self) -> Vec<u8> {
        fs::read(self.root.join(".khor/endpoint.json")).unwrap()
    }
    fn fence(&self) -> fs::File {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.try_lock().unwrap();
        assert!(Node::try_open(self.root.clone()).is_err());
        file
    }
    fn close(&mut self) {
        assert_eq!(
            self.rt
                .block_on(khor_node::link::stop_serving(&self.root))
                .unwrap(),
            RuntimeClose::Closed
        );
        self.rt
            .block_on(self.task.take().unwrap())
            .unwrap()
            .unwrap();
    }
    fn serve_result(&mut self) -> Result<(), String> {
        self.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), self.task.take().unwrap())
                .await
                .unwrap()
                .unwrap()
        })
    }
}
impl Drop for Resident {
    fn drop(&mut self) {
        if self.task.is_some() {
            let _ = self.rt.block_on(khor_node::link::stop_serving(&self.root));
            let _ = self.serve_result();
        }
    }
}
fn api(s: &Resident, node: bool, root: &Path) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        s.rt.handle(),
        root,
        node.then_some(&s.node),
        "machine_log",
        json!({"id":BOARD}),
    )?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn large(node: &Node) {
    for i in 0..64 {
        node.record_command(&CommandRecord {
            id: format!("original-large-log-{i:016}"),
            owner: "original-peer-executor".into(),
            status: "done".into(),
            stdout: "界".repeat(44 * 1024),
            started_at_ms: i,
            ..Default::default()
        })
        .unwrap();
    }
}
fn receipt(s: &Resident, running: bool) -> (PathBuf, Vec<u8>) {
    let record = CommandRecord {
        id: "cmd-0123456789abcdef-published-log-receipt".into(),
        owner: s.node.device_str().into(),
        line: "/never-execute".into(),
        status: if running { "running" } else { "done" }.into(),
        started_at_ms: 123,
        stdout: "synthetic-private-log-output".into(),
        ..Default::default()
    };
    fs::create_dir_all(s.root.join(".khor/console")).unwrap();
    let stored = khor_node::console_receipts::Stored {
        origin: None,
        board: BOARD.into(),
        fingerprint: "original".into(),
        pid: u32::MAX,
        process_started: 0,
        private: true,
        record,
    };
    khor_node::console_receipts::save(&s.root, &stored).unwrap();
    s.node
        .record_command(&khor_node::console_receipts::public_record(&stored))
        .unwrap();
    let path = khor_node::console_receipts::path(&s.root, &stored.record.id);
    let bytes = fs::read(&path).unwrap();
    (path, bytes)
}
struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    payload: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
        fs::remove_file(&path).unwrap();
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        // Linux O_RDWR FIFO opens without a peer; no read occurs on this guardian.
        let guardian = fs::File::options()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        Self {
            path,
            guardian: Some(guardian),
            payload,
        }
    }
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|p| fs::read_link(p.path()).is_ok_and(|p| p == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.payload).unwrap();
            file.write_all(&self.payload).unwrap();
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}
fn start_read(s: &Resident) -> std::thread::JoinHandle<Result<Value, String>> {
    let rt = s.rt.handle().clone();
    let root = s.root.clone();
    std::thread::spawn(move || {
        let text =
            khor_gui_core::api::answer_on(&rt, &root, None, "machine_log", json!({"id":BOARD}))?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    })
}
fn repaired(path: &Path) {
    until(Duration::from_secs(8), || {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|r| r["record"]["status"] == "interrupted")
    });
}

#[test]
fn full_published_api_keeps_complete_private_log_and_normal_close_releases_identity() {
    const NAME: &str =
        "full_published_api_keeps_complete_private_log_and_normal_close_releases_identity";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        large(&s.node);
        let _receipt = receipt(&s, false);
        let expected = serde_json::to_vec(&api(&s, true, &s.root).unwrap()).unwrap();
        assert!(expected.len() > khor_node::proto::MAX_FRAME);
        assert!(String::from_utf8_lossy(&expected).contains("synthetic-private-log-output"));
        let bytes = s.published();
        let metadata: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(metadata["face_machine_log_stream"], true);
        let started = birth();
        let _gate = s.fence();
        let before = probe(NAME, &s.node, "before");
        let actual = serde_json::to_vec(&api(&s, false, &s.root).unwrap()).unwrap();
        let complete = blake3::hash(&actual) == blake3::hash(&expected);
        let public = serde_json::to_string(
            &s.node
                .wide_log(BOARD)
                .unwrap()
                .0
                .messages
                .into_iter()
                .filter_map(|message| message.command)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let wrong = r.join("wrong-cookie");
        private_dir(&wrong);
        private_dir(&wrong.join(".khor"));
        let mut wrong_metadata = metadata.clone();
        wrong_metadata["ipc_cookie"] = json!("unrelated-cookie");
        fs::write(
            wrong.join(".khor/endpoint.json"),
            serde_json::to_vec(&wrong_metadata).unwrap(),
        )
        .unwrap();
        let refused = api(&s, false, &wrong).is_err();
        let owner_usable = api(&s, false, &s.root).is_ok();
        let unchanged = s.published() == bytes && birth() == started;
        s.close();
        let after = probe(NAME, &s.node, "normal-close");
        observed(
            r,
            json!({"case":"full-api","completeOverControlFrame":complete,"encodedBytes":actual.len(),"privateLocalOutput":true,"publicOutputRedacted":!public.contains("synthetic-private-log-output"),"constructorFence":true,"wrongCookieRefused":refused,"wrongClientIdentityAbsent":!wrong.join(".khor/identity.key").exists(),"ownerStillUsable":owner_usable,"sameEndpointPidBirth":unchanged,"before":before,"afterNormalCloseWithRetainedNode":after}),
        );
        assert!(
            complete
                && refused
                && owner_usable
                && unchanged
                && !public.contains("synthetic-private-log-output")
        );
        assert_eq!(before["released"], false);
        assert_eq!(after["released"], true);
    });
}

#[test]
fn full_published_shutdown_waits_for_actual_receipt_io_after_client_disconnect() {
    isolated(
        "full_published_shutdown_waits_for_actual_receipt_io_after_client_disconnect",
        |r| {
            let mut s = Resident::new(r);
            let (path, payload) = receipt(&s, true);
            let mut stall = ReadStall::new(path.clone(), payload);
            let caller = start_read(&s);
            until(Duration::from_secs(8), || stall.reading());
            let root = s.root.clone();
            let mut closing =
                s.rt.spawn(async move { khor_node::link::shutdown(&root).await });
            until(Duration::from_secs(8), || caller.is_finished());
            let caller_failed = caller.join().unwrap().is_err();
            let early =
                s.rt.block_on(async {
                    tokio::time::timeout(Duration::from_millis(500), &mut closing).await
                })
                .ok();
            let premature = early.is_some();
            let still_blocked = stall.reading();
            stall.release();
            let outcome = match early {
                Some(v) => v,
                None => s.rt.block_on(closing),
            }
            .unwrap()
            .unwrap();
            let service = s.serve_result();
            repaired(&path);
            observed(
                r,
                json!({"case":"short-shutdown","actualReceiptIoStillBlockedAfterCallerDisconnect":still_blocked,"callerFailed":caller_failed,"closeCompletedBeforeActualIo":premature,"closedAfterRelease":outcome==RuntimeClose::Closed,"serveNormal":service.is_ok(),"interruptedRepairDurable":true}),
            );
            assert!(
                still_blocked
                    && caller_failed
                    && !premature
                    && outcome == RuntimeClose::Closed
                    && service.is_ok()
            );
        },
    );
}

#[test]
fn long_busy_shutdown_keeps_the_cross_process_identity_lease_until_actual_io_ends() {
    const NAME: &str =
        "long_busy_shutdown_keeps_the_cross_process_identity_lease_until_actual_io_ends";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let before = probe(NAME, &s.node, "before");
        let (path, payload) = receipt(&s, true);
        let mut stall = ReadStall::new(path.clone(), payload);
        let caller = start_read(&s);
        until(Duration::from_secs(8), || stall.reading());
        let root = s.root.clone();
        let began = Instant::now();
        let closing =
            s.rt.spawn(async move { khor_node::link::shutdown(&root).await });
        let outcome = s.rt.block_on(closing).unwrap().unwrap();
        let elapsed = began.elapsed().as_millis();
        let service = s.serve_result();
        let blocked = stall.reading();
        let while_busy = probe(NAME, &s.node, "busy-before-io-release");
        stall.release();
        let caller_failed = caller.join().unwrap().is_err();
        repaired(&path);
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let after = probe(NAME, &s.node, "after-actual-io-and-close");
        observed(
            r,
            json!({"case":"long-busy-lease","before":before,"actualReceiptIoStillBlockedAfterServeEnded":blocked,"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"serveReturnedError":service.is_err(),"whileBusyBeforeActualIoRelease":while_busy,"callerFailed":caller_failed,"finalClosed":final_close==RuntimeClose::Closed,"after":after,"interruptedRepairDurable":true}),
        );
        assert!(
            blocked
                && outcome == RuntimeClose::Busy
                && service.is_err()
                && elapsed >= 10000
                && caller_failed
                && final_close == RuntimeClose::Closed
        );
        assert_eq!(before["released"], false);
        assert_eq!(after["released"], true);
        assert_eq!(
            while_busy["released"], false,
            "old accepted I/O must retain the actual resident identity lease across Busy"
        );
    });
}

fn pending_tcp(server: u16, client: u16) -> u64 {
    fs::read_to_string("/proc/net/tcp")
        .unwrap()
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<_> = line.split_whitespace().collect();
            let local = u16::from_str_radix(f.get(1)?.split(':').nth(1)?, 16).ok()?;
            let peer = u16::from_str_radix(f.get(2)?.split(':').nth(1)?, 16).ok()?;
            (local == server && peer == client)
                .then(|| u64::from_str_radix(f[4].split(':').next().unwrap(), 16).unwrap())
        })
        .sum()
}
#[test]
fn slow_published_reader_keeps_reply_admission_and_recovers_after_disconnect() {
    isolated(
        "slow_published_reader_keeps_reply_admission_and_recovers_after_disconnect",
        |r| {
            let mut s = Resident::new(r);
            large(&s.node);
            let bytes = s.published();
            let started = birth();
            let _gate = s.fence();
            let endpoint: Value = serde_json::from_slice(&bytes).unwrap();
            let port = endpoint["ipc_port"].as_u64().unwrap() as u16;
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(15)))
                .unwrap();
            let payload = khor_node::proto::encode(&khor_node::ipc::Handoff {
                cookie: endpoint["ipc_cookie"].as_str().unwrap().into(),
                op: khor_node::ipc::Op::FaceMachineLog { id: BOARD.into() },
            })
            .unwrap();
            let mut header = Vec::from(&b"\xffKHORIPC2"[..]);
            header.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            header.extend_from_slice(&120_000_000u64.to_be_bytes());
            stream.write_all(&header).unwrap();
            stream.write_all(&payload).unwrap();
            let mut magic = [0; 9];
            stream.read_exact(&mut magic).unwrap();
            assert_eq!(&magic, b"\xffKHORLOG1");
            let client = stream.local_addr().unwrap().port();
            let mut pending = 0;
            until(Duration::from_secs(8), || {
                pending = pending_tcp(port, client);
                pending > 0
            });
            let empty = format!("wide/agent-{}", "a".repeat(64));
            let second_blocked =
                s.rt.block_on(async {
                    tokio::time::timeout(
                        Duration::from_millis(500),
                        khor_gui_core::machine_log(&s.root, &empty),
                    )
                    .await
                })
                .is_err();
            drop(stream);
            let recovered =
                s.rt.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(8),
                        khor_gui_core::machine_log(&s.root, &empty),
                    )
                    .await
                })
                .unwrap()
                .unwrap();
            let unchanged = s.published() == bytes && birth() == started;
            s.close();
            observed(
                r,
                json!({"case":"slow-reader","actualStreamMagic":true,"actualTcpPendingBytes":pending,"secondSmallReadBlocked":second_blocked,"recoveredEmptyBoard":recovered.messages.is_empty(),"sameEndpointPidBirth":unchanged,"normalClose":true}),
            );
            assert!(pending > 0 && second_blocked && recovered.messages.is_empty() && unchanged);
        },
    );
}
