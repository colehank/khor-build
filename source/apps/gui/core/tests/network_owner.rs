//! Network preferences are owned locally; a running endpoint keeps its active configuration.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{FaceShape, NetworkPolicy, Node, ipc, proto};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

const KEY: &str = "khor-fixture-only-relay-token";
const A: &str = "http://127.0.0.1:19/";
const B: &str = "http://127.0.0.1:20/";

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-network-owner-{tag}-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&root, &root.join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(
                &json!({"version":1,"policy":policy(),"relays":[],"revision":"fixture-initial"}),
            )
            .unwrap(),
        )
        .unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained network fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn gate(root: &Scratch, rt: &tokio::runtime::Runtime) -> fs::File {
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                match gate.try_lock() {
                    Ok(()) => break,
                    Err(std::fs::TryLockError::WouldBlock) => {
                        tokio::time::sleep(Duration::from_millis(20)).await
                    }
                    Err(error) => panic!("actual initialization gate: {error}"),
                }
            }
        })
        .await
        .unwrap();
    });
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
    args: Value,
) -> Result<String, String> {
    match node {
        Some(node) => {
            khor_gui_core::api::answer_on(rt.handle(), &root.0, Some(node), command, args)
        }
        None => khor_gui_core::api::answer(rt, &root.0, command, &args),
    }
}

fn policy() -> NetworkPolicy {
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    policy
}
fn seed(root: &Scratch) -> Node {
    Node::open_hosting(root.0.clone(), "network-owner", false).unwrap()
}
fn profile() -> Value {
    json!({"version":1,"policy":policy(),"relays":[{"url":A,"qad":7842}],"preferred":A})
}
fn requests() -> Vec<(&'static str, Value)> {
    let mut next = policy();
    next.advertised_relays = true;
    vec![
        ("network_settings", json!({})),
        ("relays", json!({})),
        ("set_network_policy", json!({"policy":next})),
        (
            "set_relays",
            json!({"relays":[{"url":A,"token":KEY,"qad":7842},{"url":B}],"only_mine":true}),
        ),
        ("set_preferred_relay", json!({"url":B})),
        (
            "restyle",
            json!({"machine":"","shape":FaceShape::ALL[1].key()}),
        ),
        (
            "import_network_profile",
            json!({"input":profile().to_string(),"key":null}),
        ),
    ]
}
fn exercise(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
) -> Vec<(&'static str, Result<String, String>)> {
    let mut replies: Vec<_> = requests()
        .into_iter()
        .map(|(name, args)| (name, answer(rt, root, node, name, args)))
        .collect();
    replies.push((
        "network_settings_after",
        answer(rt, root, node, "network_settings", json!({})),
    ));
    replies.push(("relays_after", answer(rt, root, node, "relays", json!({}))));
    replies
}
fn check(
    root: &Scratch,
    node: &Node,
    replies: Vec<(&str, Result<String, String>)>,
    resident: bool,
) {
    for (name, reply) in replies {
        let text = reply.unwrap_or_else(|why| panic!("{name} must reach its owner: {why}"));
        assert!(
            !text.contains(KEY),
            "a settings reply exposed a relay credential"
        );
        let value: Value = serde_json::from_str(&text).unwrap();
        match name {
            "set_relays" => {
                assert_eq!(value["mine"], json!([A, B]));
                assert_eq!(value["in_use"], json!([A, B]));
                assert_eq!(value["keyed"], json!([A]));
                assert_eq!(value["only_mine"], true);
            }
            "set_preferred_relay" | "restyle" => assert!(value.is_null()),
            "import_network_profile" | "network_settings_after" => {
                assert_eq!(value["profile"], profile());
                assert_eq!(value["explicit"], true);
                assert_eq!(value["invalid"], false);
                assert_eq!(value["source"], Value::Null);
                assert_eq!(value["resident"], resident);
                assert_eq!(value["pending_restart"], resident);
            }
            "relays_after" => {
                assert_eq!(value["mine"], json!([A]));
                assert_eq!(value["in_use"], json!([A]));
                assert_eq!(value["keyed"], json!([A]));
                assert_eq!(value["preferred"], A);
            }
            _ => {}
        }
    }
    let path = root.0.join(".khor/relays.json");
    let stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored["relays"].as_array().unwrap().len(), 1);
    assert_eq!(stored["relays"][0]["token"], KEY);
    assert_eq!(stored["relays"][0]["qad"], 7842);
    assert_eq!(stored["preferred"], A);
    assert!(stored["source"].is_null());
    assert_eq!(
        node.restyle(None, None, None).unwrap().shape,
        FaceShape::ALL[1]
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    eprintln!(
        "NETWORK_OWNER five_actual_writes=true credentials_local=true stored_configuration_fresh=true pending_restart_preserved=true"
    );
}
#[test]
fn network_api_uses_the_existing_node_and_fresh_persisted_configuration() {
    let root = Scratch::new("in-process");
    let rt = runtime();
    let node = Arc::new(seed(&root));
    let held = gate(&root, &rt);
    let replies = exercise(&rt, &root, Some(&node));
    drop(held);
    check(&root, &node, replies, false);
    assert!(!root.0.join(".khor/endpoint.json").exists());
}
#[test]
fn desktop_network_preferences_reach_the_real_owner_without_rebinding_it() {
    let root = Scratch::new("ipc");
    let rt = runtime();
    let node = seed(&root);
    let resident = rt.spawn(node.serve());
    let endpoint = root.0.join(".khor/endpoint.json");
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            while !endpoint.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    });
    let original = fs::read(&endpoint).unwrap();
    let held = gate(&root, &rt);
    let replies = exercise(&rt, &root, None);
    let after = fs::read(&endpoint).unwrap();
    drop(held);
    rt.block_on(async {
        assert!(matches!(
            khor_node::link::stop_serving(&root.0).await.unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        ));
        tokio::time::timeout(Duration::from_secs(15), resident)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
    assert_eq!(
        original, after,
        "the active endpoint and its original revision must remain unchanged"
    );
    check(&root, &seed(&root), replies, true);
}
#[test]
fn network_preferences_without_a_resident_preserve_legacy_results() {
    let root = Scratch::new("standalone");
    let rt = runtime();
    drop(seed(&root));
    let replies = exercise(&rt, &root, None);
    check(&root, &seed(&root), replies, false);
}
#[test]
fn an_older_network_owner_receives_no_unsupported_frame() {
    let root = Scratch::new("old-owner");
    let rt = runtime();
    let node = seed(&root);
    let id = node.device_str().to_owned();
    drop(node);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":id,"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-cookie","network_revision":"fixture-initial","face_network":false}).to_string()).unwrap();
    let replies = exercise(&rt, &root, None);
    assert!(matches!(listener.accept(),Err(error) if error.kind()==std::io::ErrorKind::WouldBlock));
    check(&root, &seed(&root), replies, true);
}
#[test]
fn lost_network_write_replies_never_reopen_or_replay_preferences() {
    let rt = runtime();
    let mut rows = Vec::new();
    let mut writes = requests()
        .into_iter()
        .filter(|(name, _)| !matches!(*name, "network_settings" | "relays"))
        .collect::<Vec<_>>();
    writes.push(("refresh_network_profile", json!({})));
    for (name, args) in writes {
        let root = Scratch::new(name);
        let before = fs::read(root.0.join(".khor/relays.json")).unwrap();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"fixture","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-cookie","face_network":true}).to_string()).unwrap();
        let owner = rt.spawn(async move {
            let Ok(Ok((stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return false;
            };
            let mut frame = Vec::new();
            stream
                .take(64 * 1024)
                .read_to_end(&mut frame)
                .await
                .unwrap();
            let request: ipc::Handoff = proto::decode(&frame).unwrap();
            assert_eq!(request.cookie, "fixture-cookie");
            assert!(!format!("{:?}", request.op).contains(KEY));
            let seen = format!("{:?}", request.op).starts_with("FaceNetwork");
            assert!(
                tokio::time::timeout(Duration::from_millis(500), listener.accept())
                    .await
                    .is_err(),
                "a sent write was replayed"
            );
            seen
        });
        let reply = answer(&rt, &root, None, name, args);
        let seen = rt.block_on(owner).unwrap();
        rows.push((
            name,
            seen,
            reply.is_err(),
            !root.0.join(".khor/identity.key").exists(),
            before == fs::read(root.0.join(".khor/relays.json")).unwrap(),
        ));
    }
    eprintln!("NETWORK_LOST_REPLY {rows:?}");
    assert!(
        rows.iter()
            .all(|(_, seen, refused, untouched, unchanged)| *seen
                && *refused
                && *untouched
                && *unchanged)
    );
}
#[test]
fn malformed_network_owner_metadata_never_initializes_identity() {
    let rt = runtime();
    let mut rows = Vec::new();
    for (name, args) in requests() {
        let root = Scratch::new(name);
        let before = fs::read(root.0.join(".khor/relays.json")).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), b"{incomplete").unwrap();
        let reply = answer(&rt, &root, None, name, args);
        rows.push((
            name,
            reply.is_err(),
            !root.0.join(".khor/identity.key").exists(),
            before == fs::read(root.0.join(".khor/relays.json")).unwrap(),
        ));
    }
    assert!(
        rows.iter()
            .all(|(_, refused, untouched, unchanged)| *refused && *untouched && *unchanged),
        "{rows:?}"
    );
}
#[test]
fn network_refusals_use_the_owner_and_preserve_the_original_bytes() {
    let root = Scratch::new("refusals");
    let rt = runtime();
    let node = Arc::new(seed(&root));
    let mut invalid = policy();
    invalid.dns_origins = vec!["not a dns origin".into()];
    let bad_relay = khor_node::Relay {
        url: "not a relay".into(),
        ..Default::default()
    };
    let cases = vec![
        (
            "set_network_policy",
            json!({"policy":invalid}),
            node.set_network_policy(invalid).unwrap_err(),
        ),
        (
            "set_relays",
            json!({"relays":[{"url":"not a relay"}],"only_mine":true}),
            node.set_relays(&[bad_relay], true).unwrap_err(),
        ),
        (
            "set_preferred_relay",
            json!({"url":B}),
            node.set_preferred_relay(Some(B)).unwrap_err(),
        ),
        (
            "restyle",
            json!({"shape":"not-a-shape"}),
            node.restyle(None, None, Some("not-a-shape")).unwrap_err(),
        ),
        (
            "import_network_profile",
            json!({"input":"{bad"}),
            node.import_network_profile("{bad").unwrap_err(),
        ),
        (
            "refresh_network_profile",
            json!({}),
            khor_catalog::msg::no_network_profile_source().to_string(),
        ),
    ];
    let before = fs::read(root.0.join(".khor/relays.json")).unwrap();
    let held = gate(&root, &rt);
    let mut rows = Vec::new();
    for (name, args, want) in cases {
        rows.push((name, answer(&rt, &root, Some(&node), name, args), want));
    }
    drop(held);
    assert_eq!(before, fs::read(root.0.join(".khor/relays.json")).unwrap());
    for (name, reply, want) in rows {
        assert_eq!(
            reply.unwrap_err(),
            want,
            "{name} must be refused by its actual owner"
        );
    }
}
