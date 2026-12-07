//! Real published file saves retain ownership through actual hash I/O and exit.
#![cfg(target_os = "linux")]
use khor_node::{NetworkPolicy, Node, khor_agent::RuntimeClose};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
const CHILD: &str = "KHOR_FILE_SAVE_RESIDENT_CHILD";
const PROBE: &str = "KHOR_FILE_SAVE_RESIDENT_PROBE";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        // Keep successful probe stdout as well as failures for the collector.
        eprintln!("retained published file-save fixture: {}", self.0.display());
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
                "FILE_SAVE_LEASE_PROBE {}",
                json!({"released":released,"pid":std::process::id(),"birth":birth(),"path":path})
            );
            return;
        }
        body(&root);
        return;
    }
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "khor-published-save-{}-{}",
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
        eprintln!("FILE_SAVE_PUBLISHED {observed}");
    }
    assert!(
        out.status.success(),
        "published file-save child failed; raw output retained at {}",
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
            .find_map(|line| line.strip_prefix("FILE_SAVE_LEASE_PROBE "))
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
        let node = Node::open_hosting(store.clone(), "real-published-save", false).unwrap();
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

const BEFORE: &[u8] = b"before-file-save";
const AFTER: &[u8] = b"after-file-save";
fn start_save(
    s: &Resident,
    path: &Path,
) -> tokio::task::JoinHandle<Result<Option<(u64, String)>, khor_node::files::SaveError>> {
    let root = s.root.clone();
    let path = path.to_owned();
    let was = khor_node::files::digest(BEFORE);
    s.rt.spawn(async move {
        khor_node::FileClient::save_to_resident(&root, "", path.to_str().unwrap(), &was, AFTER)
            .await
    })
}
fn actual_file_written(path: &Path) {
    until(Duration::from_secs(8), || {
        fs::read(path).is_ok_and(|v| v == AFTER)
    });
}

#[test]
fn published_file_save_keeps_actual_io_owned_after_disconnect_and_full_shutdown() {
    const NAME: &str =
        "published_file_save_keeps_actual_io_owned_after_disconnect_and_full_shutdown";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let original = s.published();
        let started = birth();
        let _fence = s.fence();
        let before = probe(NAME, &s.node, "before");
        let path = s.root.join("actual-file-save.txt");
        fs::write(&path, BEFORE).unwrap();
        let mut stall = ReadStall::new(path.clone(), BEFORE.to_vec());
        let caller = start_save(&s, &path);
        until(Duration::from_secs(8), || stall.reading());
        let same_owner = s.published() == original && birth() == started;
        caller.abort();
        let cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
        let root = s.root.clone();
        let mut closing =
            s.rt.spawn(async move { khor_node::link::shutdown(&root).await });
        let early =
            s.rt.block_on(async {
                tokio::time::timeout(Duration::from_millis(500), &mut closing).await
            })
            .ok();
        let premature = early.is_some();
        let still_reading = stall.reading();
        let during = probe(NAME, &s.node, "after-disconnect-before-io-release");
        stall.release();
        actual_file_written(&path);
        let outcome = match early {
            Some(v) => v,
            None => s.rt.block_on(closing),
        }
        .unwrap()
        .unwrap();
        let service = s.serve_result();
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let after = probe(NAME, &s.node, "after-actual-io-and-close");
        observed(
            r,
            json!({"case":"file-save-short-shutdown","before":before,"actualBodyAcceptedAndOriginalHashIoBlocked":still_reading,"callerCancelledAfterActualIoStarted":cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"constructorFence":true,"closeCompletedBeforeActualIo":premature,"duringActualIo":during,"initialCloseClosed":outcome==RuntimeClose::Closed,"serveNormal":service.is_ok(),"originalWriteCompletedAfterRelease":true,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after}),
        );
        assert!(
            cancelled
                && same_owner
                && still_reading
                && !premature
                && outcome == RuntimeClose::Closed
                && service.is_ok()
                && final_close == RuntimeClose::Closed
        );
        assert_eq!(before["released"], false);
        assert_eq!(
            during["released"], false,
            "actual file-body I/O still owns the resident identity"
        );
        assert_eq!(after["released"], true);
    });
}

fn long_held_save(r: &Path, name: &str, terminal: bool) {
    let mut s = Resident::new(r);
    let original = s.published();
    let started = birth();
    let _fence = s.fence();
    let before = probe(name, &s.node, "before");
    let path = s.root.join("actual-file-save.txt");
    fs::write(&path, BEFORE).unwrap();
    let mut stall = ReadStall::new(path.clone(), BEFORE.to_vec());
    let caller = start_save(&s, &path);
    until(Duration::from_secs(8), || stall.reading());
    let same_owner = s.published() == original && birth() == started;
    caller.abort();
    let cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
    let root = s.root.clone();
    let began = Instant::now();
    let closing = s.rt.spawn(async move {
        if terminal {
            khor_node::link::shutdown(&root).await
        } else {
            khor_node::link::stop_serving(&root).await
        }
    });
    let outcome = s.rt.block_on(closing).unwrap().unwrap();
    let elapsed = began.elapsed().as_millis();
    let service = s.serve_result();
    // Both versions keep the same actual native read blocked beyond the
    // original10s drain window, even if one returns incorrectly before it.
    if let Some(remaining) = Duration::from_secs(11).checked_sub(began.elapsed()) {
        std::thread::sleep(remaining);
    }
    let still_reading = stall.reading();
    let during = probe(name, &s.node, "past-drain-before-io-release");
    let held_ms = began.elapsed().as_millis();
    stall.release();
    actual_file_written(&path);
    let final_close =
        s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
            .unwrap();
    let after = probe(name, &s.node, "after-actual-io-and-close");
    observed(
        r,
        json!({"case":if terminal {"file-save-terminal-busy"} else {"file-save-nonterminal-busy"},"before":before,"actualBodyAcceptedAndOriginalHashIoBlocked":still_reading,"actualIoHeldMs":held_ms,"callerCancelledAfterActualIoStarted":cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"constructorFence":true,"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"serveReturnedError":service.is_err(),"duringActualIo":during,"originalWriteCompletedAfterRelease":true,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after}),
    );
    assert!(
        still_reading
            && cancelled
            && same_owner
            && outcome == RuntimeClose::Busy
            && elapsed >= 10000
            && service.is_err()
            && final_close == RuntimeClose::Closed
    );
    assert_eq!(before["released"], false);
    assert_eq!(
        during["released"], false,
        "old actual file-body I/O retains the cross-process lease across Busy"
    );
    assert_eq!(after["released"], true);
}
#[test]
fn terminal_busy_file_save_keeps_identity_until_actual_io_and_final_close() {
    const NAME: &str = "terminal_busy_file_save_keeps_identity_until_actual_io_and_final_close";
    isolated(NAME, |r| long_held_save(r, NAME, true));
}
#[test]
fn nonterminal_busy_file_save_keeps_identity_until_actual_io_and_final_close() {
    const NAME: &str = "nonterminal_busy_file_save_keeps_identity_until_actual_io_and_final_close";
    isolated(NAME, |r| long_held_save(r, NAME, false));
}

impl Resident {
    fn restart_same_store(&mut self, old_endpoint: &[u8]) {
        assert!(self.task.is_none());
        let node = Node::open_hosting(self.root.clone(), "real-published-save", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        self.task = Some(self.rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        })));
        self.node = self.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        until(Duration::from_secs(8), || {
            fs::read(self.root.join(".khor/endpoint.json"))
                .ok()
                .filter(|bytes| bytes.as_slice() != old_endpoint)
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|value| {
                    value["web"]["state"] == "disabled"
                        && value["pid"].as_u64() == Some(u64::from(std::process::id()))
                        && value["ipc_port"].as_u64().is_some_and(|port| port > 0)
                })
        });
    }
}

#[test]
fn cancelled_serve_keeps_actual_file_save_owned_until_io_and_explicit_final_close() {
    const NAME: &str =
        "cancelled_serve_keeps_actual_file_save_owned_until_io_and_explicit_final_close";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let original = s.published();
        let started = birth();
        let _fence = s.fence();
        let before = probe(NAME, &s.node, "before");
        let path = s.root.join("actual-file-save.txt");
        fs::write(&path, BEFORE).unwrap();
        let mut stall = ReadStall::new(path.clone(), BEFORE.to_vec());
        let caller = start_save(&s, &path);
        until(Duration::from_secs(8), || stall.reading());
        let same_owner = s.published() == original && birth() == started;
        caller.abort();
        let caller_cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
        let mut service = s.task.take().unwrap();
        service.abort();
        let early_service = s
            .rt
            .block_on(async { tokio::time::timeout(Duration::from_secs(2), &mut service).await })
            .ok();
        let actual_serve_cancelled_before_io = early_service
            .as_ref()
            .is_some_and(|result| result.as_ref().is_err_and(|error| error.is_cancelled()));
        let after_cancel = probe(NAME, &s.node, "after-serve-cancel-before-io-release");
        let began = Instant::now();
        let outcome =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let elapsed = began.elapsed().as_millis();
        if let Some(remaining) = Duration::from_secs(11).checked_sub(began.elapsed()) {
            std::thread::sleep(remaining);
        }
        let still_reading = stall.reading();
        let during = probe(NAME, &s.node, "past-drain-before-io-release");
        let held_ms = began.elapsed().as_millis();
        stall.release();
        actual_file_written(&path);
        let final_service = match early_service {
            Some(value) => value,
            None => s.rt.block_on(service),
        };
        let serve_cancelled = final_service.is_err_and(|error| error.is_cancelled());
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let after = probe(NAME, &s.node, "after-actual-io-and-close");
        observed(
            r,
            json!({"case":"file-save-cancelled-serve","before":before,"actualBodyAcceptedAndOriginalHashIoBlocked":still_reading,"callerCancelledAfterActualIoStarted":caller_cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"constructorFence":true,"actualServeFutureCancelledBeforeIoRelease":actual_serve_cancelled_before_io,"afterServeCancelled":after_cancel,"serveCancelled":serve_cancelled,"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"actualIoHeldMs":held_ms,"duringActualIo":during,"originalWriteCompletedAfterRelease":true,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after}),
        );
        assert!(
            still_reading
                && caller_cancelled
                && same_owner
                && actual_serve_cancelled_before_io
                && serve_cancelled
                && outcome == RuntimeClose::Busy
                && elapsed >= 10000
                && final_close == RuntimeClose::Closed
        );
        assert_eq!(before["released"], false);
        assert_eq!(after_cancel["released"], false);
        assert_eq!(during["released"], false);
        assert_eq!(after["released"], true);
    });
}

#[test]
fn retained_old_node_cannot_save_after_a_new_actual_resident_takes_the_same_identity() {
    const NAME: &str =
        "retained_old_node_cannot_save_after_a_new_actual_resident_takes_the_same_identity";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let started = birth();
        let original = s.published();
        let old_node = s.node.clone();
        let device = old_node.device_str().to_owned();
        let before = probe(NAME, &old_node, "before");
        s.close();
        let stopped = probe(NAME, &old_node, "old-resident-stopped");
        s.restart_same_store(&original);
        let replacement = s.published();
        let distinct_arc = !Arc::ptr_eq(&old_node, &s.node);
        let same_identity = device == s.node.device_str();
        let same_pid_birth = birth() == started;
        let fence = s.fence();
        let current_owner = probe(NAME, &s.node, "new-resident-active");
        let old_path = s.root.join("old-arc-write.txt");
        fs::write(&old_path, BEFORE).unwrap();
        let old_result = s.rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(3),
                old_node.save_resident(
                    "",
                    old_path.to_str().unwrap(),
                    &khor_node::files::digest(BEFORE),
                    AFTER.to_vec(),
                ),
            )
            .await
        });
        let (old_refused, old_timed_out, old_answer) = match old_result {
            Ok(Err(khor_node::files::SaveError::Refused(why))) => (true, false, why),
            Ok(Err(error)) => (false, false, format!("{error:?}")),
            Ok(Ok(_)) => (false, false, "old node accepted the write".into()),
            Err(error) => (false, true, error.to_string()),
        };
        let direct_path = s.root.join("old-arc-direct-write.txt");
        fs::write(&direct_path, BEFORE).unwrap();
        let old_direct = s.rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(3),
                old_node.write_path(
                    "",
                    direct_path.to_str().unwrap(),
                    &khor_node::files::digest(BEFORE),
                    AFTER,
                ),
            )
            .await
        });
        let old_direct_refused = matches!(&old_direct, Ok(Err(_)));
        let old_direct_answer = format!("{old_direct:?}");
        let new_path = s.root.join("new-owner-write.txt");
        fs::write(&new_path, BEFORE).unwrap();
        let late_path = s.root.join("closed-current-node-write.txt");
        fs::write(&late_path, BEFORE).unwrap();
        let confirmed =
            s.rt.block_on(khor_node::FileClient::save_to_resident(
                &s.root,
                "",
                new_path.to_str().unwrap(),
                &khor_node::files::digest(BEFORE),
                AFTER,
            ))
            .unwrap();
        let new_confirmed = confirmed
            .is_some_and(|(at, digest)| at > 0 && digest == khor_node::files::digest(AFTER));
        let endpoint_unchanged = s.published() == replacement;
        let during = probe(NAME, &s.node, "new-resident-after-old-call");
        s.close();
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let old_file_unchanged = fs::read(&old_path).unwrap() == BEFORE;
        let old_direct_unchanged = fs::read(&direct_path).unwrap() == BEFORE;
        let new_file_written = fs::read(&new_path).unwrap() == AFTER;
        let late = s.rt.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(3),
                s.node.write_path(
                    "",
                    late_path.to_str().unwrap(),
                    &khor_node::files::digest(BEFORE),
                    AFTER,
                ),
            )
            .await
        });
        let late_refused = matches!(&late, Ok(Err(_)));
        let late_answer = format!("{late:?}");
        let late_unchanged = fs::read(&late_path).unwrap() == BEFORE;
        let after = probe(NAME, &s.node, "after-new-resident-and-final-close");
        drop(fence);
        observed(
            r,
            json!({"case":"file-save-old-arc-new-owner","before":before,"oldResidentStopped":stopped,"distinctActualNodeArc":distinct_arc,"sameActualDeviceIdentity":same_identity,"samePidBirth":same_pid_birth,"newPublishedEndpoint":original!=replacement,"constructorFence":true,"newOwnerBeforeOldCall":current_owner,"oldSaveDefinitivelyRefused":old_refused,"oldSaveTimedOut":old_timed_out,"oldAnswer":old_answer,"oldFileBytesUnchangedAfterFinalClose":old_file_unchanged,"oldDirectWriteRefused":old_direct_refused,"oldDirectAnswer":old_direct_answer,"oldDirectFileBytesUnchanged":old_direct_unchanged,"newOwnerActualSaveConfirmed":new_confirmed,"newFileBytesWritten":new_file_written,"newEndpointUnchangedAfterOldCall":endpoint_unchanged,"newOwnerAfterOldCall":during,"finalClosed":final_close==RuntimeClose::Closed,"closedCurrentNodeRefusedLateWrite":late_refused,"closedCurrentNodeAnswer":late_answer,"lateFileBytesUnchanged":late_unchanged,"after":after}),
        );
        assert!(
            distinct_arc
                && same_identity
                && same_pid_birth
                && original != replacement
                && old_refused
                && !old_timed_out
                && old_file_unchanged
                && old_direct_refused
                && old_direct_unchanged
                && new_confirmed
                && new_file_written
                && endpoint_unchanged
                && final_close == RuntimeClose::Closed
                && late_refused
                && late_unchanged
        );
        assert_eq!(before["released"], false);
        assert_eq!(stopped["released"], true);
        assert_eq!(current_owner["released"], false);
        assert_eq!(during["released"], false);
        assert_eq!(after["released"], true);
    });
}

struct KernelReadLease {
    child: std::process::Child,
    events: std::sync::mpsc::Receiver<String>,
    reader: Option<std::thread::JoinHandle<()>>,
    initial: Value,
    path: PathBuf,
    released: bool,
    clean: bool,
}
impl KernelReadLease {
    fn new(root: &Path, path: &Path) -> Self {
        const GUARDIAN: &str = r#"import fcntl,json,os,signal,sys
from pathlib import Path
fd=os.open(sys.argv[1],os.O_RDWR)
def report(*_):print('LEASE_BREAK',flush=True)
signal.signal(signal.SIGIO,report)
fcntl.fcntl(fd,fcntl.F_SETOWN,os.getpid())
fcntl.fcntl(fd,fcntl.F_SETLEASE,fcntl.F_WRLCK)
birth=Path('/proc/self/stat').read_text().rsplit(')',1)[1].split()[19]
print('LEASE_READY '+json.dumps({'pid':os.getpid(),'birth':birth,'leaseBreakSeconds':int(Path('/proc/sys/fs/lease-break-time').read_text())}),flush=True)
assert sys.stdin.readline().strip()=='release'
fcntl.fcntl(fd,fcntl.F_SETLEASE,fcntl.F_UNLCK)
os.close(fd)
"#;
        use std::io::BufRead;
        let script = root.join("lease-guardian.py");
        fs::write(&script, GUARDIAN).unwrap();
        let stderr = fs::File::create(root.join("lease-guardian.stderr.log")).unwrap();
        let mut child = std::process::Command::new("python3")
            .args(["-u", "-B", "-S"])
            .arg(&script)
            .arg(path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(stderr)
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, events) = std::sync::mpsc::channel();
        let log = root.join("lease-guardian.stdout.log");
        let reader = std::thread::spawn(move || {
            let mut log = fs::File::create(log).unwrap();
            for line in std::io::BufReader::new(stdout).lines() {
                let line = line.unwrap();
                writeln!(log, "{line}").unwrap();
                let _ = send.send(line);
            }
        });
        let mut lease = Self {
            child,
            events,
            reader: Some(reader),
            initial: Value::Null,
            path: path.to_owned(),
            released: false,
            clean: false,
        };
        let ready = lease.events.recv_timeout(Duration::from_secs(5)).unwrap();
        lease.initial = serde_json::from_str(ready.strip_prefix("LEASE_READY ").unwrap()).unwrap();
        assert!(lease.initial["leaseBreakSeconds"].as_u64().unwrap() >= 30);
        assert_ne!(lease.child.id(), std::process::id());
        lease
    }
    fn wait_for_actual_open(&self) {
        assert_eq!(
            self.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            "LEASE_BREAK"
        );
    }
    fn still_blocks_regular_read(&self, root: &Path) -> Value {
        let out = std::process::Command::new("python3")
            .args(["-B", "-S", "-c"])
            .arg(
                "import errno,json,os,sys\nfrom pathlib import Path\nblocked=False;number=None\ntry:\n fd=os.open(sys.argv[1],os.O_RDONLY|os.O_NONBLOCK);os.close(fd)\nexcept OSError as e:\n blocked=e.errno in [errno.EAGAIN,errno.EWOULDBLOCK];number=e.errno\nbirth=Path('/proc/self/stat').read_text().rsplit(')',1)[1].split()[19]\nprint(json.dumps({'pid':os.getpid(),'birth':birth,'blocked':blocked,'errno':number}))\n",
            )
            .arg(&self.path)
            .output()
            .unwrap();
        fs::write(root.join("lease-read-probe.stdout.log"), &out.stdout).unwrap();
        fs::write(root.join("lease-read-probe.stderr.log"), &out.stderr).unwrap();
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn release(&mut self) -> bool {
        if self.released {
            return self.clean;
        }
        let sent = self
            .child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"release\n")
            .is_ok();
        let by = Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break Some(status);
            }
            if Instant::now() >= by {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        self.released = true;
        self.clean = sent && status.is_some_and(|status| status.success());
        if let Some(reader) = self.reader.take() {
            self.clean &= reader.join().is_ok();
        }
        self.clean
    }
}
impl Drop for KernelReadLease {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
fn blocked_storage_readers() -> Vec<Value> {
    fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let comm = fs::read_to_string(path.join("comm")).ok()?;
            let wchan = fs::read_to_string(path.join("wchan")).ok()?;
            (comm.starts_with("khor-storage-") && wchan.contains("lease"))
                .then(|| json!({"tid":entry.file_name().to_string_lossy(),"comm":comm.trim(),"wchan":wchan.trim()}))
        })
        .collect()
}

#[test]
fn actual_regular_file_read_stays_owned_after_disconnect_and_full_close() {
    const NAME: &str = "actual_regular_file_read_stays_owned_after_disconnect_and_full_close";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let original = s.published();
        let started = birth();
        let _fence = s.fence();
        let before = probe(NAME, &s.node, "before");
        let path = s.root.join("actual-regular-file-read.txt");
        fs::write(&path, BEFORE).unwrap();
        assert!(path.is_file());
        let mut lease = KernelReadLease::new(r, &path);
        let root = s.root.clone();
        let reading_path = path.clone();
        let caller = s.rt.spawn(async move {
            khor_node::FileClient::open(&root)
                .await?
                .read_at("", reading_path.to_str().unwrap(), 0)
                .await
        });
        lease.wait_for_actual_open();
        until(Duration::from_secs(3), || {
            !blocked_storage_readers().is_empty()
        });
        let initial_workers = blocked_storage_readers();
        let caller_pending = !caller.is_finished();
        let same_owner = s.published() == original && birth() == started;
        caller.abort();
        let caller_cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
        let began = Instant::now();
        let outcome = s.rt.block_on(khor_node::link::shutdown(&s.root)).unwrap();
        let elapsed = began.elapsed().as_millis();
        let service = s.serve_result();
        if let Some(remaining) = Duration::from_secs(11).checked_sub(began.elapsed()) {
            std::thread::sleep(remaining);
        }
        let still_workers = blocked_storage_readers();
        let read_probe = lease.still_blocks_regular_read(r);
        let during = probe(NAME, &s.node, "past-drain-before-io-release");
        let held_ms = began.elapsed().as_millis();
        let guardian_clean = lease.release();
        until(Duration::from_secs(5), || {
            initial_workers.iter().all(|row| {
                fs::read_to_string(format!(
                    "/proc/self/task/{}/wchan",
                    row["tid"].as_str().unwrap()
                ))
                .is_ok_and(|wchan| wchan.contains("futex"))
            })
        });
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let bytes_unchanged = fs::read(&path).unwrap() == BEFORE;
        let after = probe(NAME, &s.node, "after-actual-io-and-close");
        observed(
            r,
            json!({"case":"regular-file-read-close","before":before,"actualRegularFile":true,"actualKernelLeaseGuardian":lease.initial,"actualLeaseBreakNotification":true,"actualInitialBlockedStorageWorkers":initial_workers,"callerPendingWhenActualOpenBlocked":caller_pending,"callerCancelledAfterActualIoStarted":caller_cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"constructorFence":true,"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"serveReturnedError":service.is_err(),"actualIoHeldMs":held_ms,"actualStillBlockedStorageWorkers":still_workers,"actualIndependentReadProbe":read_probe,"duringActualIo":during,"guardianExitedCleanlyAndReaderThreadJoined":guardian_clean,"actualOriginalStorageWorkersReturnedToIdle":true,"originalFileBytesUnchanged":bytes_unchanged,"callerReadResultObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after}),
        );
        assert!(
            caller_pending
                && caller_cancelled
                && same_owner
                && !initial_workers.is_empty()
                && initial_workers == still_workers
                && read_probe["blocked"] == true
                && outcome == RuntimeClose::Busy
                && elapsed >= 10000
                && service.is_err()
                && guardian_clean
                && bytes_unchanged
                && final_close == RuntimeClose::Closed
        );
        assert_eq!(before["released"], false);
        assert_eq!(during["released"], false);
        assert_eq!(after["released"], true);
    });
}

#[test]
fn retained_closed_node_cannot_post_literal_prose_after_final_shutdown() {
    const NAME: &str = "retained_closed_node_cannot_post_literal_prose_after_final_shutdown";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let initial_birth = birth();
        let identity = fs::read(s.root.join(".khor/identity.key")).unwrap();
        let device = s.node.device_str().to_owned();
        let before = probe(NAME, &s.node, "note-before-close");
        s.close();
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let closed = probe(NAME, &s.node, "note-final-closed");
        assert_eq!(final_close, RuntimeClose::Closed);
        assert_eq!(closed["released"], true);
        // A closed service can retain its endpoint receipt. Verify the real
        // listener is gone, retain that refusal control, then explicitly
        // withdraw only this private stale receipt to exercise the absent path.
        let endpoint_path = s.root.join(".khor/endpoint.json");
        let retired_endpoint = fs::read(&endpoint_path).unwrap();
        let endpoint: Value = serde_json::from_slice(&retired_endpoint).unwrap();
        assert_eq!(
            endpoint["pid"].as_u64(),
            Some(u64::from(std::process::id()))
        );
        let port = u16::try_from(endpoint["ipc_port"].as_u64().unwrap()).unwrap();
        let port_refused = std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_millis(200),
        )
        .err()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused);
        assert!(
            port_refused,
            "the actual retired listener must be closed before withdrawal"
        );
        let held = s.fence();
        let events = s.node.watch();
        let record = |command: &str, literal: &str| {
            let result = if command == "node-note" {
                s.rt.block_on(s.node.note(literal, &[]))
            } else {
                khor_gui_core::api::answer_on(
                    s.rt.handle(),
                    &s.root,
                    Some(&s.node),
                    "post",
                    json!({"typed":literal,"files":[]}),
                )
            };
            let log = s.node.log("wide/all");
            let literal_found = log.as_ref().is_ok_and(|log| {
                log.messages.iter().any(|message| {
                    message.body == khor_sync::chat::MsgBody::Text(literal.into())
                        && message.to.is_empty()
                })
            });
            json!({"command":command,"refused":result.is_err(),"answer":result,
                "actualLiteralWrittenInOriginalNode":literal_found,"originalLogReadable":log.is_ok()})
        };
        let stale_rows = [
            record("node-note", "@literal /still-literal with retired endpoint"),
            record(
                "core-api-post",
                "@literal /still-literal API with retired endpoint",
            ),
        ];
        let stale_event_count = std::iter::from_fn(|| events.try_recv().ok()).count();
        let stale_endpoint_unchanged = fs::read(&endpoint_path).unwrap() == retired_endpoint;
        fs::remove_file(&endpoint_path).unwrap();
        let endpoint_absent = !endpoint_path.exists();
        let rows = [
            record(
                "node-note",
                "@literal /still-literal direct after final close and withdrawal",
            ),
            record(
                "core-api-post",
                "@literal /still-literal API after final close and withdrawal",
            ),
        ];
        let count = std::iter::from_fn(|| events.try_recv().ok()).count();
        let after = probe(NAME, &s.node, "note-after-late-calls");
        let fence_still_held = Node::try_open(s.root.clone()).is_err();
        drop(held);
        let same_identity = s.node.device_str() == device
            && fs::read(s.root.join(".khor/identity.key")).unwrap() == identity;
        let same_process = birth() == initial_birth;
        observed(
            r,
            json!({"case":"literal-note-after-final-close","before":before,
            "finalCloseClosed":final_close==RuntimeClose::Closed,"closed":closed,
            "actualRetiredListenerConnectionRefused":port_refused,
            "staleEndpointControlRows":stale_rows,"staleEndpointControlEventCount":stale_event_count,
            "staleEndpointUnchangedBeforeWithdrawal":stale_endpoint_unchanged,
            "actualEndpointWithdrawalAfterVerifiedClose":true,
            "endpointAbsentBeforeLateCalls":endpoint_absent,"endpointStillAbsent":!endpoint_path.exists(),
            "constructorFence":fence_still_held,"sameOriginalNodeIdentity":same_identity,
            "samePidBirth":same_process,"actualLateCallRows":rows,
            "originalArcEventCount":count,"after":after}),
        );
        assert!(endpoint_absent && fence_still_held && same_identity && same_process);
        assert!(
            stale_endpoint_unchanged
                && stale_rows.iter().all(|row| row["refused"] == true
                    && row["actualLiteralWrittenInOriginalNode"] == false)
        );
        assert_eq!(stale_event_count, 0);
        assert_eq!(before["released"], false);
        assert_eq!(after["released"], true);
        assert!(rows.iter().all(
            |row| row["refused"] == true && row["actualLiteralWrittenInOriginalNode"] == false
        ));
        assert_eq!(
            count, 0,
            "closed original Arc must not publish a late write event"
        );
    });
}

#[test]
fn actual_pull_copy_keeps_its_role_until_kernel_io_returns_after_cancellation() {
    const NAME: &str = "actual_pull_copy_keeps_its_role_until_kernel_io_returns_after_cancellation";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let original = s.published();
        let started = birth();
        let _fence = s.fence();
        let before = probe(NAME, &s.node, "pull-before");
        let path = s.root.join("original-pull-copy.txt");
        fs::write(&path, BEFORE).unwrap();
        let destination = r.join("pull-copy");
        private_dir(&destination);
        let mut lease = KernelReadLease::new(r, &path);
        let blocked = || -> Vec<Value> {
            fs::read_dir("/proc/self/task")
                .unwrap()
                .flatten()
                .filter_map(|entry| {
                    let p = entry.path();
                    let wchan = fs::read_to_string(p.join("wchan")).ok()?;
                    wchan.contains("lease").then(|| {
                        json!({"tid":entry.file_name().to_string_lossy(),"comm":fs::read_to_string(p.join("comm")).unwrap(),"wchan":wchan})
                    })
                })
                .collect()
        };
        let (node, machine, source, into) = (
            s.node.clone(),
            s.node.name().to_owned(),
            path.clone(),
            destination.clone(),
        );
        let caller = s.rt.spawn(async move {
            node.pull_path_progress(
                &machine,
                source.to_str().unwrap(),
                &into,
                &Default::default(),
            )
            .await
        });
        let opened = lease.events.recv_timeout(Duration::from_secs(5));
        if !opened.as_ref().is_ok_and(|event| event == "LEASE_BREAK") {
            let early = if caller.is_finished() {
                Some(format!("{:?}", s.rt.block_on(caller)))
            } else {
                caller.abort();
                None
            };
            observed(
                r,
                json!({"case":"pull-copy-kernel-open-precondition","actualKernelOpenObserved":false,"event":format!("{opened:?}"),"earlyCallerResult":early}),
            );
            panic!("the copy did not reach the actual kernel open; {opened:?}, {early:?}");
        }
        until(Duration::from_secs(3), || !blocked().is_empty());
        let initial_workers = blocked();
        let part_files = || -> Vec<PathBuf> {
            let mut paths: Vec<_> = fs::read_dir(&destination)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            paths.sort();
            paths
        };
        let parts = part_files();
        assert_eq!(
            parts.len(),
            1,
            "the actual copy created its part before opening the source"
        );
        let caller_pending = !caller.is_finished();
        let same_owner = s.published() == original && birth() == started;
        caller.abort();
        let caller_cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
        let began = Instant::now();
        let outcome = s.rt.block_on(khor_node::link::shutdown(&s.root)).unwrap();
        let elapsed = began.elapsed().as_millis();
        let service = s.serve_result();
        if let Some(remaining) = Duration::from_secs(11).checked_sub(began.elapsed()) {
            std::thread::sleep(remaining);
        }
        let still_workers = blocked();
        let read_probe = lease.still_blocks_regular_read(r);
        let during = probe(NAME, &s.node, "pull-past-drain-before-io-release");
        let held_ms = began.elapsed().as_millis();
        let guardian_clean = lease.release();
        until(Duration::from_secs(5), || blocked().is_empty());
        until(Duration::from_secs(5), || {
            fs::read(&parts[0]).is_ok_and(|bytes| bytes == BEFORE)
        });
        let copied_after_cancellation = fs::read(&parts[0]).unwrap() == BEFORE;
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let after = probe(NAME, &s.node, "pull-after-actual-io-and-close");
        let late = s.rt.block_on(s.node.pull_path_progress(
            s.node.name(),
            path.to_str().unwrap(),
            &destination,
            &Default::default(),
        ));
        let late_refused = late.is_err();
        let no_late_file = part_files() == parts;
        observed(
            r,
            json!({"case":"actual-pull-copy-close","actualKernelOpenObserved":true,"before":before,"actualKernelLeaseGuardian":lease.initial,"actualInitialBlockedWorkers":initial_workers,"actualPartFilesBeforeCancellation":parts,"callerPendingWhenActualCopyOpenBlocked":caller_pending,"callerCancelledAfterActualCopyIoStarted":caller_cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"nonhostingProgressAllowed":!s.node.hosts(),"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"serveReturnedError":service.is_err(),"actualIoHeldMs":held_ms,"actualStillBlockedWorkers":still_workers,"actualIndependentReadProbe":read_probe,"duringActualIo":during,"guardianExitedCleanlyAndReaderThreadJoined":guardian_clean,"actualOriginalBytesCopiedAfterCallerCancellation":copied_after_cancellation,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after,"closedArcRefusedLateCopy":late_refused,"lateCopyResult":late,"noLateFileCreated":no_late_file}),
        );
        assert!(
            caller_pending
                && caller_cancelled
                && same_owner
                && !s.node.hosts()
                && !initial_workers.is_empty()
                && initial_workers == still_workers
                && read_probe["blocked"] == true
                && outcome == RuntimeClose::Busy
                && elapsed >= 10000
                && service.is_err()
                && guardian_clean
                && copied_after_cancellation
                && final_close == RuntimeClose::Closed
                && late_refused
                && no_late_file
        );
        assert_eq!(before["released"], false);
        assert_eq!(during["released"], false);
        assert_eq!(after["released"], true);
    });
}

#[test]
fn retired_pull_owner_cannot_open_a_new_endpoint_after_its_receipt_is_withdrawn() {
    const NAME: &str =
        "retired_pull_owner_cannot_open_a_new_endpoint_after_its_receipt_is_withdrawn";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let identity = fs::read(s.root.join(".khor/identity.key")).unwrap();
        let endpoint: Value = serde_json::from_slice(&s.published()).unwrap();
        let original_birth = birth();
        let source = r.join("retired-owner-original.txt");
        fs::write(&source, BEFORE).unwrap();
        let normal = r.join("retired-normal");
        let progress = r.join("retired-progress");
        private_dir(&normal);
        private_dir(&progress);
        s.close();
        let retired = probe(NAME, &s.node, "pull-retired-before-withdrawal");
        assert_eq!(retired["released"], true);
        let port = u16::try_from(endpoint["ipc_port"].as_u64().unwrap()).unwrap();
        assert!(
            std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(200),
            )
            .err()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused)
        );
        fs::remove_file(s.root.join(".khor/endpoint.json")).unwrap();
        let _fence = s.fence();
        let normal_result = s.rt.block_on(s.node.pull_resident(
            s.node.name(),
            source.to_str().unwrap(),
            &normal,
        ));
        let progress_result = s.rt.block_on(s.node.pull_path_progress(
            s.node.name(),
            source.to_str().unwrap(),
            &progress,
            &Default::default(),
        ));
        let no_files = fs::read_dir(&normal).unwrap().next().is_none()
            && fs::read_dir(&progress).unwrap().next().is_none();
        let unchanged = fs::read(s.root.join(".khor/identity.key")).unwrap() == identity
            && !s.root.join(".khor/endpoint.json").exists()
            && birth() == original_birth;
        let after = probe(NAME, &s.node, "pull-retired-after-calls");
        let closed =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        observed(
            r,
            json!({"case":"retired-pull-no-endpoint-replay","originalOwnerNonterminalStopped":true,"actualRetiredPortRefusedBeforeWithdrawal":true,"retired":retired,"normal":normal_result,"progress":progress_result,"noDestinationFilesCreated":no_files,"identityEndpointAndPidBirthKept":unchanged,"after":after,"finalClosed":closed==RuntimeClose::Closed}),
        );
        assert!(matches!(&normal_result, Err(why)if why==khor_catalog::msg::reach_needs_serve()));
        assert!(matches!(&progress_result, Err(why)if why==khor_catalog::msg::reach_needs_serve()));
        assert!(no_files && unchanged && closed == RuntimeClose::Closed);
        assert_eq!(after["released"], true);
    });
}

#[test]
fn published_pull_lease_keeps_real_copy_io_owned_after_caller_cancellation() {
    const NAME: &str = "published_pull_lease_keeps_real_copy_io_owned_after_caller_cancellation";
    isolated(NAME, |r| {
        let mut s = Resident::new(r);
        let original = s.published();
        let started = birth();
        let _fence = s.fence();
        let before = probe(NAME, &s.node, "pull-before");
        let path = s.root.join("original-pull-copy.txt");
        fs::write(&path, BEFORE).unwrap();
        let destination = r.join("pull-copy");
        private_dir(&destination);
        let mut lease = KernelReadLease::new(r, &path);
        let blocked = || -> Vec<Value> {
            fs::read_dir("/proc/self/task")
                .unwrap()
                .flatten()
                .filter_map(|entry| {
                    let p = entry.path();
                    let wchan = fs::read_to_string(p.join("wchan")).ok()?;
                    wchan.contains("lease").then(|| {
                        json!({"tid":entry.file_name().to_string_lossy(),"comm":fs::read_to_string(p.join("comm")).unwrap(),"wchan":wchan})
                    })
                })
                .collect()
        };
        let (owner_root, source, into) = (s.root.clone(), path.clone(), destination.clone());
        let caller = s.rt.spawn(async move {
            let client = khor_node::FilePullClient::published(&owner_root).await?;
            client
                .pull(
                    client.name(),
                    source.to_str().unwrap(),
                    &into,
                    &Default::default(),
                )
                .await
        });
        let opened = lease.events.recv_timeout(Duration::from_secs(5));
        if !opened.as_ref().is_ok_and(|event| event == "LEASE_BREAK") {
            let early = if caller.is_finished() {
                Some(format!("{:?}", s.rt.block_on(caller)))
            } else {
                caller.abort();
                None
            };
            observed(
                r,
                json!({"case":"pull-copy-kernel-open-precondition","actualKernelOpenObserved":false,"event":format!("{opened:?}"),"earlyCallerResult":early}),
            );
            panic!("the copy did not reach the actual kernel open; {opened:?}, {early:?}");
        }
        until(Duration::from_secs(3), || !blocked().is_empty());
        let initial_workers = blocked();
        let part_files = || -> Vec<PathBuf> {
            let mut paths: Vec<_> = fs::read_dir(&destination)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            paths.sort();
            paths
        };
        let parts = part_files();
        assert_eq!(
            parts.len(),
            1,
            "the actual copy created its part before opening the source"
        );
        let caller_pending = !caller.is_finished();
        let same_owner = s.published() == original && birth() == started;
        caller.abort();
        let caller_cancelled = s.rt.block_on(caller).unwrap_err().is_cancelled();
        let began = Instant::now();
        let outcome = s.rt.block_on(khor_node::link::shutdown(&s.root)).unwrap();
        let elapsed = began.elapsed().as_millis();
        let service = s.serve_result();
        if let Some(remaining) = Duration::from_secs(11).checked_sub(began.elapsed()) {
            std::thread::sleep(remaining);
        }
        let still_workers = blocked();
        let read_probe = lease.still_blocks_regular_read(r);
        let during = probe(NAME, &s.node, "pull-past-drain-before-io-release");
        let held_ms = began.elapsed().as_millis();
        let guardian_clean = lease.release();
        until(Duration::from_secs(5), || blocked().is_empty());
        until(Duration::from_secs(5), || {
            fs::read(&parts[0]).is_ok_and(|bytes| bytes == BEFORE)
        });
        let copied_after_cancellation = fs::read(&parts[0]).unwrap() == BEFORE;
        let final_close =
            s.rt.block_on(Node::shutdown_agent_runtime(&s.root))
                .unwrap();
        let after = probe(NAME, &s.node, "pull-after-actual-io-and-close");
        let late = s.rt.block_on(s.node.pull_path_progress(
            s.node.name(),
            path.to_str().unwrap(),
            &destination,
            &Default::default(),
        ));
        let late_refused = late.is_err();
        let no_late_file = part_files() == parts;
        observed(
            r,
            json!({"case":"actual-published-pull-lease-copy-close","actualKernelOpenObserved":true,"before":before,"actualKernelLeaseGuardian":lease.initial,"actualInitialBlockedWorkers":initial_workers,"actualPartFilesBeforeCancellation":parts,"callerPendingWhenActualCopyOpenBlocked":caller_pending,"callerCancelledAfterActualCopyIoStarted":caller_cancelled,"sameEndpointPidBirthBeforeClose":same_owner,"nonhostingProgressAllowed":!s.node.hosts(),"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":elapsed,"serveReturnedError":service.is_err(),"actualIoHeldMs":held_ms,"actualStillBlockedWorkers":still_workers,"actualIndependentReadProbe":read_probe,"duringActualIo":during,"guardianExitedCleanlyAndReaderThreadJoined":guardian_clean,"actualOriginalBytesCopiedAfterCallerCancellation":copied_after_cancellation,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after,"closedArcRefusedLateCopy":late_refused,"lateCopyResult":late,"noLateFileCreated":no_late_file}),
        );
        assert!(
            caller_pending
                && caller_cancelled
                && same_owner
                && !s.node.hosts()
                && !initial_workers.is_empty()
                && initial_workers == still_workers
                && read_probe["blocked"] == true
                && outcome == RuntimeClose::Busy
                && elapsed >= 10000
                && service.is_err()
                && guardian_clean
                && copied_after_cancellation
                && final_close == RuntimeClose::Closed
                && late_refused
                && no_late_file
        );
        assert_eq!(before["released"], false);
        assert_eq!(during["released"], false);
        assert_eq!(after["released"], true);
    });
}
