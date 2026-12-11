//! Actual shared metadata I/O, timers, caller cancellation and published owners.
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

const CHILD: &str = "KHOR_SHARED_METADATA_CHILD";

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
        body(&root);
        return;
    }
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "khor-shared-metadata-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    )));
    private_dir(&scratch.0);
    private_dir(&scratch.0.join("home"));
    private_dir(&scratch.0.join("runtime"));
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env(CHILD, &scratch.0)
        .env_remove("KHOR_SHARED_METADATA_PROBE")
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
        eprintln!("RESIDENT_METADATA {observed}");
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
        let node = Node::open_hosting(store.clone(), "real-shared-metadata", false).unwrap();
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

fn reading(path: &Path) -> bool {
    fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter(|p| fs::read_link(p.path()).is_ok_and(|p| p == path))
        .count()
        > 1
}
fn fifo(path: &Path) -> fs::File {
    fs::remove_file(path).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
    fs::File::options()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}
struct MetadataFifo {
    path: PathBuf,
    payload: Vec<u8>,
    guardian: Option<fs::File>,
}
impl MetadataFifo {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
        let guardian = Some(fifo(&path));
        Self {
            path,
            payload,
            guardian,
        }
    }
    fn next_read(&mut self) {
        let mut old = self.guardian.take().unwrap();
        // Publish the next actual FIFO before allowing the first snapshot's
        // read-to-EOF to complete. Refused connect must reopen this new file.
        self.guardian = Some(fifo(&self.path));
        old.write_all(&self.payload).unwrap();
        drop(old);
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.payload).unwrap();
            file.write_all(&self.payload).unwrap();
        }
    }
}
impl Drop for MetadataFifo {
    fn drop(&mut self) {
        self.release();
    }
}
#[derive(Clone, Copy)]
enum MetadataClient {
    Journal,
    FileSave,
    Accounts,
    Doctor,
    FileOpen,
}
impl MetadataClient {
    fn name(self) -> &'static str {
        match self {
            Self::Journal => "journal",
            Self::FileSave => "file-save",
            Self::Accounts => "accounts",
            Self::Doctor => "doctor",
            Self::FileOpen => "file-open",
        }
    }
    fn supported(self, endpoint: &Value) -> bool {
        match self {
            Self::Journal => endpoint["face_journal_report"] == true,
            Self::FileSave => endpoint["file_save_stream"] == true,
            Self::Accounts => endpoint["face_cli_accounts"] == true,
            Self::Doctor => endpoint["face_doctor"] == true,
            Self::FileOpen => endpoint["face_read_version"]
                .as_u64()
                .is_some_and(|v| v >= 1),
        }
    }
    async fn request(self, root: &Path) -> Result<(), String> {
        match self {
            Self::Journal => khor_node::face_journal_report::on_resident(root, 1)
                .await
                .map(drop),
            Self::FileSave => khor_node::FileClient::save_to_resident(
                root,
                "",
                root.join("metadata-save.txt").to_str().unwrap(),
                &khor_node::files::digest(b"before-save"),
                b"after-save",
            )
            .await
            .map(drop)
            .map_err(khor_node::files::SaveError::words),
            Self::Accounts => khor_node::face_accounts::list_on_resident(root)
                .await
                .map(drop),
            Self::Doctor => khor_node::face_doctor::on_resident(root).await.map(drop),
            Self::FileOpen => khor_node::FileClient::open(root).await.map(drop),
        }
    }
}
fn blocked_metadata(r: &Path, refresh: bool) {
    blocked_metadata_client(r, refresh, MetadataClient::Journal);
}
fn blocked_metadata_client(r: &Path, refresh: bool, client: MetadataClient) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let mut s = Resident::new(r);
    let original = s.published();
    let started = birth();
    let _gate = s.fence();
    let mut endpoint: Value = serde_json::from_slice(&original).unwrap();
    assert!(client.supported(&endpoint));
    let save_path = s.root.join("metadata-save.txt");
    fs::write(&save_path, b"before-save").unwrap();
    let unused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = unused.local_addr().unwrap().port();
    drop(unused);
    endpoint["ipc_port"] = json!(port);
    let path = s.root.join(".khor/endpoint.json");
    let stall = MetadataFifo::new(path.clone(), serde_json::to_vec(&endpoint).unwrap());
    let ticks = Arc::new(AtomicU64::new(0));
    let returned = Arc::new(AtomicBool::new(false));
    let observe_ticks = ticks.clone();
    let observe_returned = returned.clone();
    let guard = std::thread::spawn(move || {
        let mut stall = stall;
        until(Duration::from_secs(8), || reading(&stall.path));
        if refresh {
            stall.next_read();
            until(Duration::from_secs(8), || reading(&stall.path));
        }
        std::thread::sleep(Duration::from_millis(100));
        let before = observe_ticks.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(600));
        let after = observe_ticks.load(Ordering::SeqCst);
        let finished = observe_returned.load(Ordering::SeqCst);
        let actual_reader = reading(&stall.path);
        // Cleanup always releases the actual native read before any assertion.
        std::thread::sleep(Duration::from_millis(1300));
        stall.release();
        json!({"actualInitialRead":true,"actualRefusedConnectRefresh":refresh,"runtimeTimerAdvancedWhileIoBlocked":after>before,"timerTicksBefore":before,"timerTicksAfter":after,"callerFinishedBeforeActualIoEnded":finished,"actualReadFdStillOpenAtSample":actual_reader})
    });
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (expired, elapsed) = rt.block_on(async {
        let clock_ticks = ticks.clone();
        let clock = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(20)).await;
                clock_ticks.fetch_add(1, Ordering::SeqCst);
            }
        });
        let began = Instant::now();
        let result =
            tokio::time::timeout(Duration::from_millis(400), client.request(&s.root)).await;
        let elapsed = began.elapsed().as_millis();
        returned.store(true, Ordering::SeqCst);
        while !guard.is_finished() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        clock.abort();
        let _ = clock.await;
        (result.is_err(), elapsed)
    });
    let mut io = guard.join().unwrap();
    // The test client's temporary closed-port receipt is not the owner's
    // metadata; restore its exact original ready publication for close checks.
    fs::write(&path, &original).unwrap();
    let unchanged = s.published() == original && birth() == started;
    s.close();
    io["case"] = json!(if refresh {
        "refused-refresh"
    } else {
        "initial-lookup"
    });
    io["callerDeadlineExpired"] = json!(expired);
    io["callerElapsedMs"] = json!(elapsed);
    io["singleThreadClientRuntime"] = json!(true);
    io["realPublishedEndpoint"] = json!(true);
    io["constructorFence"] = json!(true);
    io["ownerEndpointPidBirthRestored"] = json!(unchanged);
    io["normalClose"] = json!(true);
    if !matches!(client, MetadataClient::Journal) {
        io["case"] = json!(format!(
            "{}-{}",
            client.name(),
            if refresh {
                "refused-refresh"
            } else {
                "initial-lookup"
            }
        ));
        io["client"] = json!(client.name());
        io["saveNeverDelivered"] = json!(fs::read(&save_path).unwrap() == b"before-save");
    }
    observed(r, io.clone());
    assert!(
        io["runtimeTimerAdvancedWhileIoBlocked"] == true
            && io["callerFinishedBeforeActualIoEnded"] == true
            && io["actualReadFdStillOpenAtSample"] == true
            && expired
            && elapsed < 1000
            && unchanged
            && io["saveNeverDelivered"].as_bool().unwrap_or(true),
        "actual shared metadata I/O blocked the async caller or its timer: {io}"
    );
}

#[test]
fn file_save_initial_metadata_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "file_save_initial_metadata_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, false, MetadataClient::FileSave),
    );
}
#[test]
fn file_save_refused_refresh_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "file_save_refused_refresh_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, true, MetadataClient::FileSave),
    );
}
#[test]
fn accounts_initial_metadata_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "accounts_initial_metadata_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, false, MetadataClient::Accounts),
    );
}
#[test]
fn accounts_refused_refresh_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "accounts_refused_refresh_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, true, MetadataClient::Accounts),
    );
}
#[test]
fn doctor_initial_metadata_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "doctor_initial_metadata_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, false, MetadataClient::Doctor),
    );
}
#[test]
fn doctor_refused_refresh_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "doctor_refused_refresh_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, true, MetadataClient::Doctor),
    );
}
#[test]
fn file_open_initial_metadata_keeps_runtime_timer_and_caller_deadline() {
    isolated(
        "file_open_initial_metadata_keeps_runtime_timer_and_caller_deadline",
        |r| blocked_metadata_client(r, false, MetadataClient::FileOpen),
    );
}
#[test]
fn healthy_metadata_clients_keep_published_owner_and_confirmed_file_save() {
    isolated(
        "healthy_metadata_clients_keep_published_owner_and_confirmed_file_save",
        |r| {
            let mut s = Resident::new(r);
            let original = s.published();
            let started = birth();
            let _gate = s.fence();
            let path = s.root.join("metadata-save.txt");
            fs::write(&path, b"before-save").unwrap();
            let (save, accounts, doctor, opened) = s.rt.block_on(async {
                let save = khor_node::FileClient::save_to_resident(
                    &s.root,
                    "",
                    path.to_str().unwrap(),
                    &khor_node::files::digest(b"before-save"),
                    b"after-save",
                )
                .await
                .unwrap()
                .unwrap();
                let accounts = khor_node::face_accounts::list_on_resident(&s.root)
                    .await
                    .unwrap()
                    .is_some();
                let doctor = khor_node::face_doctor::on_resident(&s.root)
                    .await
                    .unwrap()
                    .is_some_and(|checks| !checks.is_empty());
                let files = khor_node::FileClient::open(&s.root).await.unwrap();
                let (_, entries, _) = files.list("", s.root.to_str().unwrap()).await.unwrap();
                (
                    save,
                    accounts,
                    doctor,
                    entries
                        .iter()
                        .any(|entry| entry.name == "metadata-save.txt"),
                )
            });
            let confirmed = save.1 == khor_node::files::digest(b"after-save")
                && fs::read(&path).unwrap() == b"after-save";
            let unchanged = s.published() == original && birth() == started;
            s.close();
            observed(
                r,
                json!({"case":"healthy-metadata-clients","actualFileSaveConfirmed":confirmed,"actualAccountOwner":accounts,"actualDoctorOwner":doctor,"actualFileOpenAndList":opened,"constructorFence":true,"sameEndpointPidBirth":unchanged,"normalClose":true}),
            );
            assert!(confirmed && accounts && doctor && opened && unchanged);
        },
    );
}
#[test]
fn initial_shared_metadata_read_does_not_block_runtime_or_caller_deadline() {
    isolated(
        "initial_shared_metadata_read_does_not_block_runtime_or_caller_deadline",
        |r| blocked_metadata(r, false),
    );
}
#[test]
fn refused_connect_shared_refresh_does_not_block_runtime_or_caller_deadline() {
    isolated(
        "refused_connect_shared_refresh_does_not_block_runtime_or_caller_deadline",
        |r| blocked_metadata(r, true),
    );
}
#[test]
fn healthy_shared_metadata_keeps_the_owner_export_and_legacy_selection() {
    isolated(
        "healthy_shared_metadata_keeps_the_owner_export_and_legacy_selection",
        |r| {
            let mut s = Resident::new(r);
            let bytes = s.published();
            let started = birth();
            let _gate = s.fence();
            let path =
                s.rt.block_on(khor_node::face_journal_report::on_resident(&s.root, 1))
                    .unwrap()
                    .unwrap();
            let actual_report = Path::new(&path).is_file();
            let mut old: Value = serde_json::from_slice(&bytes).unwrap();
            old["face_journal_report"] = json!(false);
            fs::write(
                s.root.join(".khor/endpoint.json"),
                serde_json::to_vec(&old).unwrap(),
            )
            .unwrap();
            let legacy =
                s.rt.block_on(khor_node::face_journal_report::on_resident(&s.root, 1))
                    .unwrap()
                    .is_none();
            fs::remove_file(s.root.join(".khor/endpoint.json")).unwrap();
            let absent =
                s.rt.block_on(khor_node::face_journal_report::on_resident(&s.root, 1))
                    .unwrap()
                    .is_none();
            fs::write(s.root.join(".khor/endpoint.json"), &bytes).unwrap();
            let unchanged = s.published() == bytes && birth() == started;
            s.close();
            observed(
                r,
                json!({"case":"healthy-and-legacy","actualOwnerExport":actual_report,"constructorFence":true,"oldCapabilityNeverDelivered":legacy,"absentOwnerNeverDelivered":absent,"sameEndpointPidBirth":unchanged,"normalClose":true}),
            );
            assert!(actual_report && legacy && absent && unchanged);
        },
    );
}
