//! Whole-file compatibility with a real legacy owner and its checked device metadata.
#![cfg(target_os = "linux")]
use khor_node::{FilePullClient, Node, ipc, proto};
use khor_sync::{
    devices::{DeviceDoc, devices_dir},
    store::read_snapshot,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
struct Scratch(PathBuf);
impl Scratch {
    fn new(label: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "published-pull-{label}-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        Self(p)
    }
    fn observe(&self, v: Value) {
        fs::write(self.0.join("observed.json"), v.to_string()).unwrap();
        eprintln!("PUBLISHED_PULL_OWNER {} {v}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained published pull fixture: {}", self.0.display());
    }
}
fn fingerprint(root: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, p: &Path, out: &mut BTreeMap<String, String>) {
        for item in fs::read_dir(p).unwrap() {
            let p = item.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out)
            } else if p.is_file() {
                out.insert(
                    p.strip_prefix(base).unwrap().to_string_lossy().into_owned(),
                    blake3::hash(&fs::read(p).unwrap()).to_hex().to_string(),
                );
            }
        }
    }
    let p = devices_dir(root);
    let mut out = BTreeMap::new();
    walk(&p, &p, &mut out);
    out
}
fn fence(root: &Path) -> fs::File {
    let f = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.to_path_buf()).is_err());
    f
}
fn foreground(
    root: &Path,
) -> (
    khor_gui_core::client::Client,
    khor_gui_core::client::Startup,
) {
    let (c, s) = khor_gui_core::client::Client::starting(root.to_path_buf());
    s.external_ready();
    (c, s)
}
fn wait(root: &Path, id: &str) -> khor_gui_core::file_handoff::FileHandoff {
    let by = Instant::now() + Duration::from_secs(5);
    loop {
        let s = khor_gui_core::file_handoff::state(root, id).unwrap();
        if s.ready || s.error.is_some() {
            return s;
        }
        assert!(
            Instant::now() < by,
            "handoff did not finish in its original five seconds: {s:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn fake(root: &Path, hosts: bool, port: u16) -> Node {
    fs::create_dir(root.join(".khor")).unwrap();
    fs::write(
        root.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let node = Node::open_hosting(root.to_path_buf(), "legacy-pull-owner", hosts).unwrap();
    fs::write(root.join(".khor/endpoint.json"),json!({"id":node.device_str(),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":"legacy-pull-cookie"}).to_string()).unwrap();
    let doc = read_snapshot::<DeviceDoc>(&devices_dir(root), 0).unwrap();
    let info = doc.get(node.device_str()).unwrap();
    assert_eq!(info.name, node.name());
    assert_eq!(info.hosts, hosts);
    node
}
fn stock(label: &str) -> (Scratch, PathBuf, PathBuf, Vec<u8>, Value, fs::File) {
    assert_eq!(std::env::var("KHOR_TEST_LEGACY_ISOLATED").unwrap(), "1");
    let evidence = Scratch::new(label);
    let root = PathBuf::from(std::env::var_os("KHOR_TEST_STOCK_ROOT").unwrap());
    let path = PathBuf::from(std::env::var_os("KHOR_TEST_STOCK_FILE").unwrap());
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 360256);
    let endpoint: Value =
        serde_json::from_slice(&fs::read(root.join(".khor/endpoint.json")).unwrap()).unwrap();
    assert!(endpoint.get("file_pull").is_none());
    let before = fingerprint(&root);
    let doc = read_snapshot::<DeviceDoc>(&devices_dir(&root), 0).unwrap();
    let info = doc.get(endpoint["id"].as_str().unwrap()).unwrap();
    assert_eq!(info.name, "fixture-old-rc36");
    assert!(info.hosts);
    assert_eq!(fingerprint(&root), before);
    let held = fence(&root);
    evidence.observe(json!({"phase":"qualified-before-client","actualSource":"0b0814c5de844879745c248a4768aa0bfc885f78","actualSnapshotName":info.name,"actualSnapshotHosts":info.hosts,"readOnlySnapshotUnchanged":true,"constructorFenceProved":true,"actualOriginalBytes":bytes.len()}));
    (evidence, root, path, bytes, endpoint, held)
}
fn same_owner(root: &Path, before: &Value) {
    let after: Value =
        serde_json::from_slice(&fs::read(root.join(".khor/endpoint.json")).unwrap()).unwrap();
    for key in ["id", "pid", "ipc_port", "ipc_cookie"] {
        assert_eq!(after[key], before[key]);
    }
}

#[test]
#[ignore = "requires the actual frozen rc36 process, supplied by the isolated controller"]
fn actual_rc36_downloads_use_the_old_owner_without_cold_initialization() {
    let (evidence, root, path, bytes, endpoint, _held) = stock("actual-download");
    let rt = runtime();
    let identity = fs::read(root.join(".khor/identity.key")).unwrap();
    let table = fingerprint(&root);
    let (client, _startup) = foreground(&root);
    let external = rt.block_on(client.pull("fixture-old-rc36", path.to_str().unwrap()));
    let standalone = rt.block_on(khor_gui_core::files::pull(
        &root,
        "fixture-old-rc36",
        path.to_str().unwrap(),
    ));
    let external_match = external
        .as_ref()
        .is_ok_and(|p| fs::read(p).unwrap() == bytes);
    let discovery_match = standalone
        .as_ref()
        .is_ok_and(|p| fs::read(p).unwrap() == bytes);
    evidence.observe(json!({"external":external,"discovery":standalone,"externalOriginalBytesMatched":external_match,"discoveryOriginalBytesMatched":discovery_match,"identityKept":fs::read(root.join(".khor/identity.key")).unwrap()==identity,"deviceFilesKept":fingerprint(&root)==table}));
    same_owner(&root, &endpoint);
    assert!(external_match && discovery_match);
    assert_eq!(fs::read(root.join(".khor/identity.key")).unwrap(), identity);
    assert_eq!(fingerprint(&root), table);
}

#[test]
#[ignore = "requires the actual frozen rc36 process, supplied by the isolated controller"]
fn actual_rc36_handoffs_keep_complete_originals_in_the_callers_cache() {
    let (evidence, root, path, bytes, endpoint, _held) = stock("actual-handoff");
    let table = fingerprint(&root);
    let identity = fs::read(root.join(".khor/identity.key")).unwrap();
    let (client, _startup) = foreground(&root);
    let mut results = Vec::new();
    for external in [true, false] {
        let id = if external {
            "legacy-published-handoff"
        } else {
            "legacy-discovered-handoff"
        };
        let started = if external {
            client.file_handoff_start(id, "", path.to_str().unwrap())
        } else {
            khor_gui_core::file_handoff::start(&root, id, "", path.to_str().unwrap())
        };
        assert!(started.is_ok(), "{started:?}");
        let state = wait(&root, id);
        let ready = khor_gui_core::file_handoff::ready_path(&root, id);
        let matched = ready.as_ref().is_ok_and(|p| fs::read(p).unwrap() == bytes);
        results.push(json!({"external":external,"state":state,"originalBytesMatched":matched,"readyPath":ready}));
    }
    evidence.observe(json!({"cases":results,"identityKept":fs::read(root.join(".khor/identity.key")).unwrap()==identity,"deviceFilesKept":fingerprint(&root)==table}));
    assert!(results.iter().all(|v| v["originalBytesMatched"] == true
        && v["state"]["ready"] == true
        && v["state"]["moved"] == bytes.len() as u64
        && v["state"]["total"] == bytes.len() as u64));
    same_owner(&root, &endpoint);
    assert_eq!(fingerprint(&root), table);
}

#[test]
fn legacy_device_snapshot_preserves_nonhosting_and_local_temporary_rules() {
    let root = Scratch::new("nonhosting");
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let node = fake(&root.0, false, listener.local_addr().unwrap().port());
    let _held = fence(&root.0);
    let before = fingerprint(&root.0);
    let (client, _startup) = foreground(&root.0);
    let pulled = rt.block_on(client.pull(node.name(), "/not-read"));
    let local = rt.block_on(client.pull_temp("", "/local-original"));
    let remote = rt.block_on(client.pull_temp("another-machine", "/not-read"));
    let no_wire = rt
        .block_on(async {
            tokio::time::timeout(Duration::from_millis(150), listener.accept()).await
        })
        .is_err();
    root.observe(json!({"actualSnapshotHosts":false,"pullError":pulled.as_ref().err(),"localTemporary":local,"remoteError":remote.as_ref().err(),"noWire":no_wire,"deviceFilesKept":fingerprint(&root.0)==before}));
    assert_eq!(
        pulled.err().as_deref(),
        Some(khor_catalog::msg::pull_needs_a_computer())
    );
    assert_eq!(
        remote.err().as_deref(),
        Some(khor_catalog::msg::pull_needs_a_computer())
    );
    assert_eq!(local.unwrap(), "/local-original");
    assert!(no_wire);
    assert_eq!(fingerprint(&root.0), before);
}

#[test]
fn legacy_stat_refusal_is_not_replayed_through_a_constructor() {
    let root = Scratch::new("refusal");
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let node = fake(&root.0, true, listener.local_addr().unwrap().port());
    let _held = fence(&root.0);
    let before = fingerprint(&root.0);
    root.observe(json!({"phase":"qualified-before-client","actualSnapshotName":node.name(),"actualSnapshotHosts":true,"constructorFenceProved":true}));
    let owner = rt.spawn(async move {
        let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
        else {
            return 0;
        };
        let mut bytes = Vec::new();
        (&mut stream)
            .take(32768)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let h: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(h.cookie, "legacy-pull-cookie");
        assert!(matches!(h.op, ipc::Op::StatOn { .. }));
        stream
            .write_all(
                &proto::encode(&ipc::Reply::Refused {
                    why: "definitive old stat refusal".into(),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        1
    });
    let answer: Result<_, String> = rt.block_on(async {
        let client = FilePullClient::published(&root.0).await?;
        client.stat(node.name(), "/not-read").await
    });
    let calls = rt.block_on(owner).unwrap();
    root.observe(
        json!({"answer":answer,"ownerCalls":calls,"deviceFilesKept":fingerprint(&root.0)==before}),
    );
    assert_eq!(answer.err().as_deref(), Some("definitive old stat refusal"));
    assert_eq!(calls, 1);
    assert_eq!(fingerprint(&root.0), before);
}

#[test]
fn cancelled_legacy_handoffs_keep_slots_and_work_until_actual_unary_completion() {
    let root = Scratch::new("cancel");
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let node = fake(&root.0, true, listener.local_addr().unwrap().port());
    let _held = fence(&root.0);
    let before = fingerprint(&root.0);
    let (client, _startup) = foreground(&root.0);
    let (reported, mut receiving) = tokio::sync::mpsc::unbounded_channel();
    let release = Arc::new(AtomicBool::new(false));
    let bytes = Arc::new(vec![97u8; 1000]);
    let opened = release.clone();
    let original = bytes.clone();
    let owner = rt.spawn(async move {
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                break;
            };
            let tx = reported.clone();
            let release = opened.clone();
            let data = original.clone();
            tasks.push(tokio::spawn(async move {
                let mut bytes = Vec::new();
                (&mut stream)
                    .take(32768)
                    .read_to_end(&mut bytes)
                    .await
                    .unwrap();
                let h: ipc::Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(h.cookie, "legacy-pull-cookie");
                let reply = match h.op {
                    ipc::Op::StatOn { .. } => ipc::Reply::Stat {
                        total: data.len() as u64,
                        at_ms: 1,
                        digest: String::new(),
                    },
                    ipc::Op::Pull { path, dir, .. } => {
                        let dir = PathBuf::from(dir);
                        tx.send(dir.clone()).unwrap();
                        while !release.load(Ordering::Acquire) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                        assert!(
                            dir.is_dir(),
                            "cancel deleted an unfinished legacy destination"
                        );
                        let path = dir.join(Path::new(&path).file_name().unwrap());
                        fs::write(&path, data.as_slice()).unwrap();
                        ipc::Reply::Pulled {
                            moved: data.len() as u64,
                            dest: path.to_string_lossy().into_owned(),
                        }
                    }
                    other => panic!(
                        "legacy compatibility must use whole Pull, not a substitute: {other:?}"
                    ),
                };
                stream
                    .write_all(&proto::encode(&reply).unwrap())
                    .await
                    .unwrap();
                stream.shutdown().await.unwrap();
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
    });
    for i in 0..4 {
        client
            .file_handoff_start(
                &format!("legacy-cancel-{i}"),
                "",
                &format!("/original-{i}.bin"),
            )
            .unwrap();
    }
    let directories = rt.block_on(async {
        let mut dirs = Vec::new();
        for _ in 0..4 {
            if let Ok(Some(p)) =
                tokio::time::timeout(Duration::from_secs(3), receiving.recv()).await
            {
                dirs.push(p);
            } else {
                break;
            }
        }
        dirs
    });
    root.observe(json!({"phase":"original-unary-requests","actualPulls":directories.len(),"states":(0..4).map(|i|khor_gui_core::file_handoff::state(&root.0,&format!("legacy-cancel-{i}")).unwrap()).collect::<Vec<_>>()}));
    assert_eq!(directories.len(), 4);
    for i in 0..4 {
        khor_gui_core::file_handoff::cancel(&root.0, &format!("legacy-cancel-{i}")).unwrap();
    }
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        client
            .file_handoff_start("legacy-fifth", "", "/fifth.bin")
            .err()
            .as_deref(),
        Some(khor_catalog::msg::storage_io_busy())
    );
    for i in 0..4 {
        let state =
            khor_gui_core::file_handoff::state(&root.0, &format!("legacy-cancel-{i}")).unwrap();
        assert!(state.cancelled && !state.ready);
        assert!(
            khor_gui_core::file_handoff::ready_path(&root.0, &format!("legacy-cancel-{i}"))
                .is_err()
        );
    }
    assert!(directories.iter().all(|d| d.is_dir()));
    release.store(true, Ordering::Release);
    rt.block_on(owner).unwrap();
    let by = Instant::now() + Duration::from_secs(5);
    while directories.iter().any(|d| d.exists()) && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(directories.iter().all(|d| !d.exists()));
    assert_eq!(fingerprint(&root.0), before);
    root.observe(json!({"actualPulls":4,"cancelRequested":4,"fifthRefusedUntilCompletion":true,"pendingWorkKeptUntilActualReply":true,"cancelledWorkRemovedAfterActualReply":true,"noReadyPathPublished":true,"deviceFilesKept":true}));
}

#[test]
fn root_only_handoff_without_a_published_owner_keeps_its_original_copy() {
    let root = Scratch::new("cold");
    let source = root.0.join("original.bin");
    let bytes = vec![93; 16384];
    fs::write(&source, &bytes).unwrap();
    khor_gui_core::file_handoff::start(&root.0, "legacy-cold", "", source.to_str().unwrap())
        .unwrap();
    let state = wait(&root.0, "legacy-cold");
    let ready = khor_gui_core::file_handoff::ready_path(&root.0, "legacy-cold").unwrap();
    assert!(state.ready);
    assert_eq!(fs::read(ready).unwrap(), bytes);
    assert!(root.0.join(".khor/identity.key").is_file());
    root.observe(json!({"originalColdIdentityCreated":true,"originalBytesMatched":true}));
}

#[test]
fn legacy_nonhosting_local_temporary_path_does_not_require_a_handoff_port() {
    let root = Scratch::new("zero-port");
    let node = fake(&root.0, false, 0);
    let _held = fence(&root.0);
    let before = fingerprint(&root.0);
    let rt = runtime();
    let (client, _startup) = foreground(&root.0);
    assert_eq!(
        rt.block_on(client.pull_temp("", "/local-original"))
            .unwrap(),
        "/local-original"
    );
    assert_eq!(
        rt.block_on(client.pull(node.name(), "/not-read"))
            .err()
            .as_deref(),
        Some(khor_catalog::msg::pull_needs_a_computer())
    );
    assert_eq!(fingerprint(&root.0), before);
    root.observe(json!({"actualSnapshotHosts":false,"handoffPort":0,"localTemporaryPathKept":true,"downloadRefusedAsNonhosting":true,"deviceFilesKept":true}));
}
