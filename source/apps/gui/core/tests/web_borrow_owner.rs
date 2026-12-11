//! Page borrows use the existing node, keep their unlisted protocol and close semantics.
#![cfg(target_os = "linux")]
use khor_node::{Node, ipc, proto};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-web-borrow-owner";
const MACHINE: &str = "fixture-network-peer";
const SESSION: &str = "fixture-unlisted-borrow";
const REFUSAL: &str = "fixture definitive borrow refusal";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-web-borrow-owner-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join(".khor")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        for p in [&path, &path.join(".khor")] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(
            path.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(path)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("WEB_BORROW_OWNER {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained web borrow fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn fence(root: &Scratch) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn call(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    api: bool,
    operation: &str,
) -> Result<Value, String> {
    if api {
        let reply = khor_gui_core::api::answer_on(
            rt.handle(),
            &root.0,
            node,
            operation,
            json!({"machine":MACHINE,"session":SESSION}),
        )?;
        return serde_json::from_str(&reply).map_err(|e| e.to_string());
    }
    assert!(node.is_none());
    rt.block_on(async {
        match operation {
            "open_page" => khor_gui_core::web::borrow_web(&root.0, MACHINE)
                .await
                .map(|v| serde_json::to_value(v).unwrap()),
            "close_web" => khor_gui_core::web::drop_web_borrow(&root.0, SESSION)
                .await
                .map(|()| Value::Null),
            _ => unreachable!(),
        }
    })
}
fn published(warm: bool, refuse: bool) {
    let root = Scratch::new();
    let rt = runtime();
    let held = if warm {
        drop(Node::open_hosting(root.0.clone(), "borrow-client", false).unwrap());
        Some(fence(&root))
    } else {
        None
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE}).to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let owner = rt.spawn(async move {
        let mut actions = Vec::new();
        for _ in 0..4 {
            let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return actions;
            };
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, COOKIE);
            let (operation, reply) = match handoff.op {
                ipc::Op::BorrowUnlisted { machine } => {
                    assert_eq!(machine, MACHINE);
                    (
                        "open_page",
                        ipc::Reply::Borrowing {
                            session: SESSION.into(),
                            addr: "127.0.0.1:8172".into(),
                        },
                    )
                }
                ipc::Op::DropBorrow { session } => {
                    assert_eq!(session, SESSION);
                    (
                        "close_web",
                        ipc::Reply::Accepted {
                            moved: 0,
                            landed: vec![],
                        },
                    )
                }
                _ => panic!("page borrow must retain original unlisted IPC"),
            };
            actions.push(operation);
            let reply = if refuse {
                ipc::Reply::Refused {
                    why: REFUSAL.into(),
                }
            } else {
                reply
            };
            stream
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
        }
        actions
    });
    let mut matched = true;
    let mut replies = Vec::new();
    for api in [false, true] {
        for operation in ["open_page", "close_web"] {
            let reply = call(&rt, &root, None, api, operation);
            matched &= if refuse {
                reply == Err(REFUSAL.into())
            } else if operation == "open_page" {
                reply == Ok(json!({"session":SESSION,"addr":"127.0.0.1:8172"}))
            } else {
                reply == Ok(Value::Null)
            };
            replies.push(json!({"api":api,"operation":operation,"reply":reply}));
        }
    }
    let actual = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    root.observe(json!({"warm":warm,"constructorFenceProved":warm,"refuse":refuse,"actualOriginalIpc":actual,"replies":replies,"matched":matched,"identityKept":identity_kept,"endpointKept":endpoint_kept,"actualNetworkBorrowStarted":false}));
    drop(held);
    assert!(matched && identity_kept && endpoint_kept);
    assert_eq!(
        actual,
        vec!["open_page", "close_web", "open_page", "close_web"]
    );
}
#[test]
fn warm_core_and_api_borrows_use_original_published_ipc_before_constructor() {
    published(true, false)
}
#[test]
fn fresh_core_and_api_borrows_do_not_create_another_identity() {
    published(false, false)
}
#[test]
fn definitive_borrow_and_close_refusals_are_preserved_without_replay() {
    published(false, true)
}

struct Served {
    root: Scratch,
    node: Arc<Node>,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        let node = Node::open_hosting(root.0.clone(), "owned-borrow", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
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
        let path = root.0.join(".khor/endpoint.json");
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(bytes) = fs::read(&path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final owner publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        fs::remove_file(path).unwrap();
        Self {
            root,
            node,
            endpoint,
            server: Some(server),
        }
    }
    fn close(&mut self, rt: &tokio::runtime::Runtime) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        assert_eq!(
            rt.block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        rt.block_on(self.server.take().unwrap()).unwrap().unwrap();
    }
}
fn owned(closed: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let caller = Scratch::new();
    drop(Node::open_hosting(caller.0.clone(), "different-caller", false).unwrap());
    let held = fence(&caller);
    let identity = fs::read(caller.0.join(".khor/identity.key")).unwrap();
    if closed {
        served.close(&rt);
    }
    let mut matched = true;
    let mut replies = Vec::new();
    for operation in ["open_page", "close_web"] {
        let reply = call(&rt, &caller, Some(&served.node), true, operation);
        matched &= if closed {
            reply.as_ref().err().map(String::as_str) == Some(khor_catalog::msg::reach_needs_serve())
        } else if operation == "open_page" {
            reply
                .as_ref()
                .err()
                .is_some_and(|why| why.contains(MACHINE))
        } else {
            reply == Ok(Value::Null)
        };
        replies.push(json!({"operation":operation,"reply":reply}));
    }
    let identity_kept = fs::read(caller.0.join(".khor/identity.key")).unwrap() == identity;
    caller.observe(json!({"actualServeReady":true,"endpointRemoved":true,"differentCallerRoot":caller.0!=served.root.0,"constructorFenceProved":true,"closed":closed,"replies":replies,"matched":matched,"identityKept":identity_kept,"actualNetworkBorrowStarted":false}));
    drop(held);
    if !closed {
        served.close(&rt);
    }
    assert!(matched && identity_kept);
}
#[test]
fn api_borrow_and_close_use_actual_ready_arc_without_caller_constructor() {
    owned(false)
}
#[test]
fn api_borrow_and_close_refuse_the_ended_arc_without_cold_replay() {
    owned(true)
}
#[test]
fn explicit_root_without_owner_keeps_cold_borrow_refusal_and_idempotent_close() {
    let root = Scratch::new();
    let rt = runtime();
    assert!(!root.0.join(".khor/identity.key").exists());
    let closed = call(&rt, &root, None, false, "close_web");
    let opened = call(&rt, &root, None, false, "open_page");
    let identity_created = root.0.join(".khor/identity.key").is_file();
    root.observe(json!({"closed":closed,"opened":opened,"coldIdentityCreated":identity_created,"endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),"actualNetworkBorrowStarted":false}));
    assert_eq!(closed, Ok(Value::Null));
    assert_eq!(opened, Err(khor_catalog::msg::borrow_needs_serve().into()));
    assert!(identity_created);
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn foreground_states_refuse_and_absent_external_close_stays_idempotent() {
    let rt = runtime();
    let root = Scratch::new();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    for stopped in [false, true] {
        if stopped {
            startup.finished(Ok(()));
        }
        let expected = if stopped {
            khor_catalog::msg::app_node_stopped()
        } else {
            khor_catalog::msg::app_node_starting()
        };
        rt.block_on(async {
            assert_eq!(
                client.borrow_web(MACHINE).await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client.drop_web_borrow(SESSION).await.err().as_deref(),
                Some(expected)
            );
        });
    }
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    rt.block_on(async {
        assert_eq!(
            client.borrow_web(MACHINE).await.err().as_deref(),
            Some(khor_catalog::msg::borrow_needs_serve())
        );
        client.drop_web_borrow(SESSION).await.unwrap();
    });
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"startingRefusals":2,"stoppedRefusals":2,"externalBorrowRefused":true,"absentExternalCloseAccepted":true,"identityAbsent":true}));
}

#[test]
fn foreground_ready_borrow_uses_its_arc_and_releases_the_ended_owner() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let (client, startup) = khor_gui_core::client::Client::starting(served.root.0.clone());
    startup.ready(&served.node).unwrap();
    let held = fence(&served.root);
    rt.block_on(async {
        assert!(
            client
                .borrow_web(MACHINE)
                .await
                .unwrap_err()
                .contains(MACHINE)
        );
        client.drop_web_borrow(SESSION).await.unwrap();
    });
    assert!(!served.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    served.close(&rt);
    rt.block_on(async {
        let expected = khor_catalog::msg::reach_needs_serve();
        assert_eq!(
            client.borrow_web(MACHINE).await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            client.drop_web_borrow(SESSION).await.err().as_deref(),
            Some(expected)
        );
    });
    startup.finished(Ok(()));
    let weak = Arc::downgrade(&served.node);
    drop(served);
    drop(rt);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(weak.upgrade().is_none());
    assert!(client.node().is_err());
}

#[test]
fn foreground_lost_open_and_close_replies_are_never_replayed_or_initialized() {
    for operation in ["open_page", "close_web"] {
        let rt = runtime();
        let root = Scratch::new();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE}).to_string()).unwrap();
        let owner = rt.spawn(async move {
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
            let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, COOKIE);
            match (operation, handoff.op) {
                ("open_page", ipc::Op::BorrowUnlisted { machine }) => assert_eq!(machine, MACHINE),
                ("close_web", ipc::Op::DropBorrow { session }) => assert_eq!(session, SESSION),
                _ => panic!("original unlisted borrow protocol changed"),
            }
            drop(stream);
            tokio::time::timeout(Duration::from_millis(250), listener.accept())
                .await
                .is_err()
        });
        let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
        startup.external_ready();
        let reply = rt.block_on(async {
            if operation == "open_page" {
                client
                    .borrow_web(MACHINE)
                    .await
                    .map(|v| serde_json::to_value(v).unwrap())
            } else {
                client.drop_web_borrow(SESSION).await.map(|()| Value::Null)
            }
        });
        let no_replay = rt.block_on(owner).unwrap();
        let identity_absent = !root.0.join(".khor/identity.key").exists();
        root.observe(json!({"operation":operation,"originalIpcAcceptedOnce":true,"reply":reply,"noReplay":no_replay,"identityAbsent":identity_absent,"actualNetworkBorrowStarted":false}));
        assert!(reply.is_err() && no_replay && identity_absent);
    }
}

#[test]
fn direct_api_page_remains_node_free_even_without_an_owner() {
    let root = Scratch::new();
    let rt = runtime();
    let response = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        None,
        "open_page",
        json!({"machine":""}),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap(),
        json!({"session":"","addr":""})
    );
    assert!(!root.0.join(".khor/identity.key").exists());
}
