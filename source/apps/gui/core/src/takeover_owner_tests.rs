//! Selected-owner behavior with the original business refusals, not real producer qualification.
use super::*;
use khor_node::SessionId;
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpListener,
    time::{Duration, Instant},
};

fn runtime(name: &str) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(8)
        .thread_name(name)
        .enable_all()
        .build()
        .unwrap()
}
struct Served {
    root: PathBuf,
    rt: Option<tokio::runtime::Runtime>,
    node: Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
    publication: Vec<u8>,
}
impl Served {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-takeover-owner-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir_all(root.join(".khor")).unwrap();
        let mut policy = khor_node::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let rt = runtime("takeover-business-node");
        let node = Node::open_hosting(root.clone(), "takeover-business-node", true).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        let publication = loop {
            let raw = fs::read(root.join(".khor/endpoint.json")).unwrap_or_default();
            if serde_json::from_slice::<Value>(&raw).is_ok_and(|v| v["web"]["state"] == "disabled")
            {
                break raw;
            }
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(5));
        };
        Self {
            root,
            rt: Some(rt),
            node,
            server: Some(server),
            publication,
        }
    }
    fn client(&self, external: bool) -> (Client, Startup) {
        let (client, startup) = Client::starting(self.root.clone());
        if external {
            startup.external_ready();
        } else {
            startup.ready(&self.node).unwrap();
        }
        (client, startup)
    }
    fn expected(&self, id: &str) -> [String; 2] {
        [
            self.node.takeover(&SessionId(id.to_owned())).unwrap_err(),
            self.node
                .takeover_term(&SessionId(id.to_owned()))
                .unwrap_err(),
        ]
    }
    fn fence(&self, withdraw: bool) -> fs::File {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.try_lock().unwrap();
        assert_eq!(
            Node::try_open(self.root.clone()).err().as_deref(),
            Some("document transfer state busy")
        );
        if withdraw {
            fs::remove_file(self.root.join(".khor/endpoint.json")).unwrap();
        }
        file
    }
    fn close(&mut self) {
        if let Some(server) = self.server.take() {
            fs::write(self.root.join(".khor/endpoint.json"), &self.publication).unwrap();
            let rt = self.rt.as_ref().unwrap();
            assert_eq!(
                rt.block_on(khor_node::link::stop_serving(&self.root))
                    .unwrap(),
                khor_node::khor_agent::RuntimeClose::Closed
            );
            rt.block_on(server).unwrap().unwrap();
        }
    }
}
impl Drop for Served {
    fn drop(&mut self) {
        self.close();
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(Duration::from_millis(100));
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn differential_session(root: &std::path::Path, node: &Node) -> String {
    let id = SessionId(format!(
        "{}/{}",
        khor_core::kind::TUI,
        khor_node::live::clean_leaf(&format!(
            "takeover-{}",
            khor_node::link::fresh_hex().unwrap()
        ))
    ));
    let live = khor_node::live::LiveKind::new(root.to_owned(), node.device());
    live.register(
        &id,
        khor_core::kind::GUI,
        "original conversation form",
        None,
        None,
    )
    .unwrap();
    assert_eq!(live.on_record(&id).unwrap().0, khor_core::kind::GUI);
    id.0
}
fn shared(
    face: &tokio::runtime::Runtime,
    root: &std::path::Path,
    node: Option<&Arc<Node>>,
    terminal: bool,
    id: &str,
) -> Result<String, String> {
    crate::api::answer_on(
        face.handle(),
        root,
        node,
        if terminal {
            "takeover_term"
        } else {
            "takeover"
        },
        json!({"id":id}),
    )
}

#[test]
fn native_and_shared_takeover_use_the_actual_owner_under_the_original_constructor_fence() {
    let fixture = Served::new();
    let face = runtime("takeover-face");
    let id = differential_session(&fixture.root, &fixture.node);
    let expected = fixture.expected(&id);
    assert_ne!(
        expected[0], expected[1],
        "the fixture must distinguish both conversion directions"
    );
    let (client, _startup) = fixture.client(false);
    let identity = fs::read(fixture.root.join(".khor/identity.key")).unwrap();
    let fence = fixture.fence(true);
    let native = [
        face.block_on(client.takeover(&id)),
        face.block_on(client.takeover_term(&id)),
    ];
    let supplied = [
        shared(&face, &fixture.root, Some(&fixture.node), false, &id),
        shared(&face, &fixture.root, Some(&fixture.node), true, &id),
    ];
    let cli = khor_commands::execute_with_on(
        fixture.node.clone(),
        &["takeover".into(), id.clone()],
        None,
        None,
    );
    eprintln!("TAKEOVER_OWNER selected_cli={cli:?}");
    eprintln!(
        "TAKEOVER_OWNER constructor_fence=true endpoint_withdrawn=true native={native:?} supplied={supplied:?} expected={expected:?}"
    );
    assert_eq!(cli.error.as_ref(), Some(&expected[0]));
    for i in 0..2 {
        assert_eq!(native[i].as_ref().unwrap_err(), &expected[i]);
        assert_eq!(supplied[i].as_ref().unwrap_err(), &expected[i]);
    }
    assert_eq!(
        fs::read(fixture.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!fixture.root.join(".khor/endpoint.json").exists());
    drop(fence);
}

#[test]
fn external_takeover_reaches_the_published_nodes_original_algorithm_without_a_cold_owner() {
    let fixture = Served::new();
    let face = runtime("takeover-face");
    let id = differential_session(&fixture.root, &fixture.node);
    let expected = fixture.expected(&id);
    assert_ne!(
        expected[0], expected[1],
        "the fixture must distinguish both conversion directions"
    );
    let (client, _startup) = fixture.client(true);
    let fence = fixture.fence(false);
    let results = [
        face.block_on(client.takeover(&id)),
        face.block_on(client.takeover_term(&id)),
    ];
    let cli = khor_commands::execute(&fixture.root, &["takeover".into(), id.clone()], None);
    eprintln!("TAKEOVER_OWNER published_cli={cli:?}");
    eprintln!(
        "TAKEOVER_OWNER published=true constructor_fence=true replies={results:?} expected={expected:?}"
    );
    assert_eq!(cli.error.as_ref(), Some(&expected[0]));
    for i in 0..2 {
        assert_eq!(results[i].as_ref().unwrap_err(), &expected[i]);
    }
    assert!(client.node().unwrap().is_none());
    drop(fence);
}

#[test]
fn unavailable_or_unsupported_owners_never_create_an_identity_or_contact_a_stub_endpoint() {
    let face = runtime("takeover-face");
    let mut observations = Vec::new();
    for state in 0..6 {
        let root = std::env::temp_dir().join(format!(
            "khor-takeover-unavailable-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (client, startup) = Client::starting(root.clone());
        match state {
            1 => startup.finished(Ok(())),
            2 => startup.finished(Err("fixture startup failure".into())),
            3 | 4 | 5 => {
                startup.external_ready();
            }
            _ => {}
        }
        if state >= 4 {
            fs::create_dir(root.join(".khor")).unwrap();
            let mut publication = json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"unsupported","ipc_max_version":2,"face_takeover":false});
            if state == 5 {
                publication.as_object_mut().unwrap().remove("face_takeover");
            }
            fs::write(root.join(".khor/endpoint.json"), publication.to_string()).unwrap();
        }
        let first = face.block_on(client.takeover("shell/takeover-missing"));
        let second = face.block_on(client.takeover_term("shell/takeover-missing"));
        let created = root.join(".khor/identity.key").exists();
        let contacted = listener.accept().is_ok();
        eprintln!(
            "TAKEOVER_OWNER state={state} first={first:?} second={second:?} identity_created={created} endpoint_contacted={contacted}"
        );
        observations.push(first.is_err() && second.is_err() && !created && !contacted);
        fs::remove_dir_all(root).unwrap();
    }
    assert!(observations.into_iter().all(|v| v));
}

#[test]
fn a_retained_retired_owner_cannot_convert_or_contact_its_published_replacement() {
    let mut fixture = Served::new();
    let face = runtime("takeover-face");
    let (client, _startup) = fixture.client(false);
    fixture.close();
    let expected = fixture.node.require_serving().unwrap_err();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(fixture.root.join(".khor/endpoint.json"), json!({"id":"08".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"replacement","ipc_max_version":2,"face_takeover":true}).to_string()).unwrap();
    let first = face.block_on(client.takeover("shell/takeover-missing"));
    let second = face.block_on(client.takeover_term("shell/takeover-missing"));
    let contacted = listener.accept().is_ok();
    eprintln!(
        "TAKEOVER_OWNER actual_node_retired=true first={first:?} second={second:?} expected={expected:?} replacement_contacted={contacted}"
    );
    assert_eq!(first.unwrap_err(), expected);
    assert_eq!(second.unwrap_err(), expected);
    assert!(!contacted);
}

#[test]
fn an_explicitly_supplied_cold_node_is_reused_while_explicit_root_none_keeps_its_cold_facade() {
    let face = runtime("takeover-face");
    let root = std::env::temp_dir().join(format!(
        "khor-takeover-explicit-cold-{}",
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&root).unwrap();
    let node = Arc::new(Node::open_hosting(root.clone(), "explicit-cold", true).unwrap());
    let id = differential_session(&root, &node);
    let expected = [
        node.takeover(&SessionId(id.clone())).unwrap_err(),
        node.takeover_term(&SessionId(id.clone())).unwrap_err(),
    ];
    assert_ne!(
        expected[0], expected[1],
        "the fixture must distinguish both conversion directions"
    );
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let supplied = [
        shared(&face, &root, Some(&node), false, &id),
        shared(&face, &root, Some(&node), true, &id),
    ];
    let cold = [
        shared(&face, &root, None, false, &id),
        shared(&face, &root, None, true, &id),
    ];
    let cli = khor_commands::execute(&root, &["takeover".into(), id.clone()], None);
    eprintln!("TAKEOVER_OWNER explicit_cold_cli={cli:?}");
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut endpoint = json!({"id":"07".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"legacy-fixture","ipc_max_version":2,"face_takeover":false});
    fs::write(root.join(".khor/endpoint.json"), endpoint.to_string()).unwrap();
    let legacy_cli = khor_commands::execute(&root, &["takeover".into(), id.clone()], None);
    endpoint["face_takeover"] = true.into();
    endpoint["ipc_max_version"] = 1.into();
    fs::write(root.join(".khor/endpoint.json"), endpoint.to_string()).unwrap();
    let bad_lease_cli = khor_commands::execute(&root, &["takeover".into(), id.clone()], None);
    let contacted = listener.accept().is_ok();
    eprintln!(
        "TAKEOVER_OWNER legacy_cli={legacy_cli:?} bad_lease_cli={bad_lease_cli:?} endpoint_contacted={contacted}"
    );
    eprintln!(
        "TAKEOVER_OWNER explicit_cold_supplied=true supplied={supplied:?} root_none={cold:?} expected={expected:?}"
    );
    drop(gate);
    drop(node);
    fs::remove_dir_all(root).unwrap();
    assert_eq!(cli.error.as_deref(), Some("document transfer state busy"));
    assert_eq!(
        legacy_cli.error.as_deref(),
        Some("document transfer state busy")
    );
    assert_eq!(
        bad_lease_cli.error,
        Some(khor_catalog::msg::serve_non_answer(
            "takeover lease capability"
        ))
    );
    assert!(!contacted);
    for i in 0..2 {
        assert_eq!(supplied[i].as_ref().unwrap_err(), &expected[i]);
        assert_eq!(
            cold[i].as_ref().unwrap_err(),
            "document transfer state busy"
        );
    }
}
