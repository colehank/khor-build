//! Editor calls keep their existing owner without a second Node or editor launch.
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

const COOKIE: &str = "fixture-only-code-owner";
const MACHINE: &str = "fixture-editor-peer";
const REFUSAL: &str = "fixture definitive editor refusal";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-code-owner-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&path, &path.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            path.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(path)
    }
    fn observe(&self, v: Value) {
        fs::write(self.0.join("observed.json"), v.to_string()).unwrap();
        eprintln!("CODE_OWNER {} {v}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained code owner fixture: {}", self.0.display());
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
    op: &str,
    machine: &str,
) -> Result<Value, String> {
    if api {
        let reply = khor_gui_core::api::answer_on(
            rt.handle(),
            &root.0,
            node,
            op,
            json!({"machine":machine,"dir":"/工 a#b"}),
        )?;
        return serde_json::from_str(&reply).map_err(|e| e.to_string());
    }
    assert!(node.is_none());
    rt.block_on(async {
        match op {
            "code_here" => khor_gui_core::code::here(&root.0, machine)
                .await
                .map(|e| serde_json::to_value(e).unwrap()),
            "code_open" => khor_gui_core::code::open(&root.0, machine, "/工 a#b")
                .await
                .map(|e| serde_json::to_value(e).unwrap()),
            "code_stop" => khor_gui_core::code::stop(&root.0, machine)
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
        drop(Node::open_hosting(root.0.clone(), "code-client", false).unwrap());
        Some(fence(&root))
    } else {
        None
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    // Deliberately no new capabilities: these operations are in the original IPC.
    let endpoint=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE}).to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let owner = rt.spawn(async move {
        let mut actions = Vec::new();
        for _ in 0..6 {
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
            let (op, machine, reply) = match handoff.op {
                ipc::Op::CodeHereOn { machine } => (
                    "code_here",
                    machine,
                    ipc::Reply::CodeHere {
                        version: "fixture-1.82".into(),
                        ready: true,
                    },
                ),
                ipc::Op::CodeOpenOn { machine, root } => {
                    assert!(root.is_empty());
                    (
                        "code_open",
                        machine,
                        ipc::Reply::CodeAt {
                            addr: "127.0.0.1:8123".into(),
                            token: "fixture-token".into(),
                        },
                    )
                }
                ipc::Op::CodeStopOn { machine, root } => {
                    assert!(root.is_empty());
                    (
                        "code_stop",
                        machine,
                        ipc::Reply::Accepted {
                            moved: 0,
                            landed: vec![],
                        },
                    )
                }
                _ => panic!("editor call changed protocol"),
            };
            assert_eq!(machine, MACHINE);
            actions.push(op);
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
            stream.shutdown().await.unwrap();
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err(),
            "dispatched operation was replayed"
        );
        actions
    });
    let mut replies = Vec::new();
    let mut matched = true;
    for api in [false, true] {
        for op in ["code_here", "code_open", "code_stop"] {
            let reply = call(&rt, &root, None, api, op, MACHINE);
            let expected = if refuse {
                match op {
                    "code_here" => Ok(json!({"version":"","ready":false})),
                    _ => Err(REFUSAL.to_owned()),
                }
            } else {
                Ok(match op {
                    "code_here" => json!({"version":"fixture-1.82","ready":true}),
                    "code_open" => {
                        json!({"url":"http://127.0.0.1:8123/?tkn=fixture-token&folder=/%E5%B7%A5%20a%23b"})
                    }
                    _ => Value::Null,
                })
            };
            matched &= reply == expected;
            replies.push(json!({"api":api,"op":op,"reply":reply}));
        }
    }
    let actions = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    root.observe(json!({"warm":warm,"refuse":refuse,"constructorFenceProved":held.is_some(),"actions":actions,"replies":replies,"matched":matched,"identityKept":identity_kept,"endpointKept":endpoint_kept,"editorProcessStarted":false}));
    assert!(matched && identity_kept && endpoint_kept);
    assert_eq!(
        actions,
        [
            "code_here",
            "code_open",
            "code_stop",
            "code_here",
            "code_open",
            "code_stop"
        ]
    );
}
#[test]
fn warm_core_and_api_editor_calls_use_published_owner_before_constructor() {
    published(true, false)
}
#[test]
fn fresh_core_and_api_editor_calls_do_not_create_identity() {
    published(false, false)
}
#[test]
fn editor_definitive_refusals_keep_default_probe_and_never_replay() {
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
        let node = Node::open_hosting(root.0.clone(), "owned-editor", false).unwrap();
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
        let endpoint_path = root.0.join(".khor/endpoint.json");
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(bytes) = fs::read(&endpoint_path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final owner publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        fs::remove_file(endpoint_path).unwrap();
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
    let mut replies = Vec::new();
    let mut matched = true;
    for op in ["code_here", "code_open", "code_stop"] {
        // No local editor is launched: Open asks for an unknown machine;
        // Stop only releases the absent child held by this test process.
        let machine = if op == "code_stop" {
            served.node.name().to_owned()
        } else {
            MACHINE.to_owned()
        };
        let reply = call(&rt, &caller, Some(&served.node), true, op, &machine);
        matched &= if closed {
            reply.as_ref().err().map(String::as_str) == Some(khor_catalog::msg::reach_needs_serve())
        } else {
            match op {
                "code_here" => reply == Ok(json!({"version":"","ready":false})),
                "code_open" => reply.as_ref().err().is_some_and(|e| e.contains(MACHINE)),
                _ => reply == Ok(Value::Null),
            }
        };
        replies.push(json!({"op":op,"reply":reply}));
    }
    let identity_kept = fs::read(caller.0.join(".khor/identity.key")).unwrap() == identity;
    caller.observe(json!({"actualServeReady":true,"endpointRemoved":true,"differentCallerRoot":caller.0!=served.root.0,"constructorFenceProved":true,"closed":closed,"replies":replies,"matched":matched,"identityKept":identity_kept,"editorProcessStarted":false}));
    drop(held);
    if !closed {
        served.close(&rt);
    }
    assert!(matched && identity_kept);
}
#[test]
fn api_uses_actual_ready_arc_without_endpoint_or_caller_constructor() {
    owned(false)
}
#[test]
fn api_refuses_ended_arc_without_reopening_the_caller() {
    owned(true)
}
#[test]
fn explicit_root_only_probe_without_owner_keeps_original_cold_initialization() {
    let root = Scratch::new();
    let rt = runtime();
    assert!(!root.0.join(".khor/identity.key").exists());
    let reply = call(&rt, &root, None, false, "code_here", "");
    root.observe(json!({"probeReturned":reply.is_ok(),"coldIdentityCreated":root.0.join(".khor/identity.key").is_file(),"endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),"editorProcessStarted":false}));
    assert!(reply.is_ok());
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn foreground_editor_states_and_absent_external_owner_refuse_without_initialization() {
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
            assert_eq!(client.code_here("").await.err().as_deref(), Some(expected));
            assert_eq!(
                client.code_open("", "").await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(client.code_stop("").await.err().as_deref(), Some(expected));
        });
    }
    let (external, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    rt.block_on(async {
        let expected = khor_catalog::msg::app_node_stopped();
        assert_eq!(
            external.code_here("").await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            external.code_open("", "").await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            external.code_stop("").await.err().as_deref(),
            Some(expected)
        );
    });
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"startingRefusals":3,"stoppedRefusals":3,"absentExternalRefusals":3,"identityAbsent":true}));
}

#[test]
fn foreground_editor_borrows_ready_owner_and_does_not_retain_ended_node() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let (client, startup) = khor_gui_core::client::Client::starting(served.root.0.clone());
    startup.ready(&served.node).unwrap();
    let held = fence(&served.root);
    rt.block_on(async {
        let probe = client.code_here(MACHINE).await.unwrap();
        assert!(probe.version.is_empty() && !probe.ready);
        assert!(
            client
                .code_open(MACHINE, "")
                .await
                .unwrap_err()
                .contains(MACHINE)
        );
        client.code_stop(served.node.name()).await.unwrap();
    });
    assert!(!served.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    served.close(&rt);
    rt.block_on(async {
        let expected = khor_catalog::msg::reach_needs_serve();
        assert_eq!(client.code_here("").await.err().as_deref(), Some(expected));
        assert_eq!(
            client.code_open("", "").await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(client.code_stop("").await.err().as_deref(), Some(expected));
    });
    startup.finished(Ok(()));
    let weak = Arc::downgrade(&served.node);
    drop(served);
    drop(rt);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "finished foreground client retained Node"
    );
    assert!(client.node().is_err());
}

#[test]
fn published_empty_local_probe_keeps_original_zero_port_order_without_identity() {
    let root = Scratch::new();
    let rt = runtime();
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":COOKIE}).to_string()).unwrap();
    // No editor launch: the original local --version probe remains local.
    assert!(call(&rt, &root, None, false, "code_here", "").is_ok());
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    rt.block_on(async {
        client.code_here("").await.unwrap();
        assert!(client.code_open(MACHINE, "").await.is_err());
        assert!(client.code_stop(MACHINE).await.is_err());
    });
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(
        json!({"localEmptyProbeReturned":true,"zeroPortActionsRefused":2,"identityAbsent":true}),
    );
}
