//! Foreground listings borrow a real owner or the original published Ls protocol.
#![cfg(target_os = "linux")]
use khor_node::{Node, ipc, proto};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const COOKIE: &str = "private-directory-fixture";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-foreground-directory-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("FOREGROUND_DIRECTORY {} {value}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
struct Served<'a> {
    rt: &'a tokio::runtime::Runtime,
    root: Scratch,
    node: Option<Arc<Node>>,
    client: khor_gui_core::client::Client,
    _startup: Arc<khor_gui_core::client::Startup>,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl<'a> Served<'a> {
    fn start(rt: &'a tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        fs::create_dir(root.0.join(".khor")).unwrap();
        fs::write(
            root.0.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        let node = Node::open_hosting(root.0.clone(), "directory-actual-owner", false).unwrap();
        let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
        let startup = Arc::new(startup);
        let ready = startup.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            ready.ready(node).unwrap();
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        let path = root.0.join(".khor/endpoint.json");
        let endpoint = loop {
            if let Ok(bytes) = fs::read(&path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        Self {
            rt,
            root,
            node: Some(node),
            client,
            _startup: startup,
            endpoint,
            server: Some(server),
        }
    }
    fn fence(&self) -> fs::File {
        let f = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.0.join(".khor/trust-mutation/gate"))
            .unwrap();
        f.try_lock().unwrap();
        assert_eq!(
            Node::try_open(self.root.0.clone()).err().as_deref(),
            Some("document transfer state busy")
        );
        f
    }
    fn close(&mut self) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        assert_eq!(
            self.rt
                .block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        self.rt
            .block_on(self.server.take().unwrap())
            .unwrap()
            .unwrap();
    }
}
impl Drop for Served<'_> {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            let _ = fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint);
            let _ = self
                .rt
                .block_on(khor_node::link::stop_serving(&self.root.0));
            server.abort();
        }
    }
}
fn publish(root: &Scratch, port: u16) {
    fs::create_dir_all(root.0.join(".khor")).unwrap();
    // Deliberately omit every newer capability and the leased framing marker.
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":COOKIE}).to_string()).unwrap();
}
fn external(root: &Scratch) -> khor_gui_core::client::Client {
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    // External mode remains usable after the startup sender leaves, as in the app.
    client
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    Ls { machine: String, path: String },
}

#[test]
fn actual_owned_listing_uses_its_fixed_node_under_a_constructor_fence_without_metadata() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let listed = served.root.0.join("listed 中");
    fs::create_dir(&listed).unwrap();
    fs::write(listed.join("one.txt"), b"actual file bytes").unwrap();
    fs::create_dir(listed.join("nested")).unwrap();
    let identity = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    fs::remove_file(served.root.0.join(".khor/endpoint.json")).unwrap();
    let held = served.fence();
    // The actual old native adapter calls this root-only Core function.
    let old = rt.block_on(khor_gui_core::files::ls(
        &served.root.0,
        "",
        listed.to_str().unwrap(),
    ));
    assert_eq!(
        old.as_ref().err().map(String::as_str),
        Some("document transfer state busy")
    );
    let rows = rt
        .block_on(served.client.ls(
            "",
            listed.to_str().unwrap(),
            Some(khor_node::directory_timing::UiTiming {
                id: 1,
                clicked_at: 0,
                invoked_at: 0,
            }),
        ))
        .unwrap();
    assert_eq!(rows.path, listed.to_str().unwrap());
    assert!(!rows.truncated);
    assert_eq!(rows.entries.len(), 2);
    assert!(
        rows.entries
            .iter()
            .any(|r| r.name == "one.txt" && !r.dir && r.size == b"actual file bytes".len() as u64)
    );
    assert!(rows.entries.iter().any(|r| r.name == "nested" && r.dir));
    assert!(!served.root.0.join(".khor/endpoint.json").exists());
    assert_eq!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    served.root.observe(json!({"actualNonhostingNode":!served.node.as_ref().unwrap().hosts(),"actualServeReady":true,"endpointAbsent":true,"constructorFenceProved":true,"oldNativeCoreCall":old.err(),"newForegroundListing":serde_json::to_value(rows).unwrap(),"identityKept":true,"nativeAppExecuted":false}));
    drop(held);
    served.close();
    let weak = Arc::downgrade(served.node.as_ref().unwrap());
    let retained_client = served.client.clone();
    drop(served);
    drop(rt);
    let by = Instant::now() + Duration::from_secs(4);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "an idle foreground Client must retain only a weak owner"
    );
    drop(retained_client);
}

#[test]
fn directory_starting_stopped_and_missing_external_refuse_without_identity() {
    let root = Scratch::new();
    let rt = runtime();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    assert_eq!(
        rt.block_on(client.ls(
            "",
            "/",
            Some(khor_node::directory_timing::UiTiming {
                id: 2,
                clicked_at: 0,
                invoked_at: 0
            })
        ))
        .err()
        .as_deref(),
        Some(khor_catalog::msg::app_node_starting())
    );
    assert!(!root.0.join(".khor").exists());
    startup.finished(Ok(()));
    assert_eq!(
        rt.block_on(client.ls("", "/", None)).err().as_deref(),
        Some(khor_catalog::msg::app_node_stopped())
    );
    let missing = Scratch::new();
    assert_eq!(
        rt.block_on(external(&missing).ls("", "/", None))
            .err()
            .as_deref(),
        Some(khor_catalog::msg::app_node_stopped())
    );
    assert!(!missing.0.join(".khor").exists());
    root.observe(json!({"startingRefused":true,"stoppedRefused":true,"missingExternalRefused":true,"noIdentityOrMetadataCreated":true}));
}

#[test]
fn original_legacy_listing_wire_order_and_refusal_do_not_construct_or_replay() {
    let root = Scratch::new();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    publish(&root, listener.local_addr().unwrap().port());
    let before = fs::read(root.0.join(".khor/endpoint.json")).unwrap();
    let server = rt.spawn(async move {
        for n in 0..2 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let request: Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, COOKIE);
            let Operation::Ls { machine, path } = request.op;
            assert_eq!(machine, "original-peer");
            assert_eq!(path, "/original-order");
            let reply = if n == 0 {
                ipc::Reply::Dir {
                    path: "/actual-original-order".into(),
                    entries: vec![
                        proto::DirEntry {
                            name: "z-last".into(),
                            dir: false,
                            size: 17,
                            at_ms: 21,
                            from: Some("original-sender".into()),
                            received_ms: Some(34),
                        },
                        proto::DirEntry {
                            name: "a-first".into(),
                            dir: true,
                            size: 0,
                            at_ms: 22,
                            from: None,
                            received_ms: None,
                        },
                    ],
                    truncated: true,
                }
            } else {
                ipc::Reply::Refused {
                    why: "legacy listing refused".into(),
                }
            };
            stream
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        tokio::time::timeout(Duration::from_millis(750), listener.accept())
            .await
            .is_err()
    });
    let client = external(&root);
    let rows = rt
        .block_on(client.ls("original-peer", "/original-order", None))
        .unwrap();
    let value = serde_json::to_value(rows).unwrap();
    assert_eq!(
        value,
        json!({"path":"/actual-original-order","entries":[{"name":"z-last","dir":false,"size":17,"at_ms":21,"from":"original-sender","received_ms":34},{"name":"a-first","dir":true,"size":0,"at_ms":22,"from":null,"received_ms":null}],"truncated":true})
    );
    assert_eq!(
        rt.block_on(client.ls("original-peer", "/original-order", None))
            .err()
            .as_deref(),
        Some("legacy listing refused")
    );
    assert!(rt.block_on(server).unwrap());
    assert!(!root.0.join(".khor/identity.key").exists());
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        before
    );
    root.observe(json!({"legacyCapabilitiesOmitted":true,"originalDirectoryProjection":value,"requests":2,"noReplayAfterRefusal":true,"noIdentityCreated":true,"actualOldBinary":false}));
}

#[test]
fn ended_owned_listing_never_switches_to_another_published_identity() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let identity = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    served.close();
    let held = served.fence();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    publish(&served.root, listener.local_addr().unwrap().port());
    let monitor = rt.spawn(async move {
        tokio::time::timeout(Duration::from_millis(750), listener.accept())
            .await
            .is_err()
    });
    let reply = rt.block_on(served.client.ls("", "/", None));
    assert_eq!(
        reply.err().as_deref(),
        Some(khor_catalog::msg::reach_needs_serve())
    );
    assert!(rt.block_on(monitor).unwrap());
    assert_eq!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    served.root.observe(json!({"endedActualOwner":true,"replacementIdentityNotContacted":true,"noColdConstruction":true,"identityKept":true}));
    drop(held);
}

#[test]
fn explicit_root_directory_without_a_resident_keeps_cold_compatibility() {
    let root = Scratch::new();
    fs::create_dir(root.0.join(".khor")).unwrap();
    fs::write(
        root.0.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let listed = root.0.join("cold");
    fs::create_dir(&listed).unwrap();
    fs::write(listed.join("original.txt"), b"cold original").unwrap();
    let rt = runtime();
    let rows = rt
        .block_on(khor_gui_core::files::ls(
            &root.0,
            "",
            listed.to_str().unwrap(),
        ))
        .unwrap();
    assert_eq!(rows.path, listed.to_str().unwrap());
    assert!(
        rows.entries
            .iter()
            .any(|r| r.name == "original.txt" && r.size == 13)
    );
    assert!(root.0.join(".khor/identity.key").is_file());
    root.observe(json!({"explicitRootColdCompatibility":true,"identityCreatedOnlyByExplicitRoot":true,"originalFileListed":true}));
}
