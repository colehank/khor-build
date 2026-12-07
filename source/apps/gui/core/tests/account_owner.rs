//! Real account writes keep their existing owner and machine-local credentials.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{AccountKind, Node, Provider, ipc, proto};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

const KEY: &str = "khor-fixture-only-account-key";
const NEXT_KEY: &str = "khor-fixture-only-replacement-key";

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-account-owner-{tag}-{}-{}",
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
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained account fixture: {}", self.0.display());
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
fn seed(root: &Scratch) -> (Node, String, String, String) {
    let node = Node::open_hosting(root.0.clone(), "account-owner", false).unwrap();
    let make = |name| {
        node.register_account(
            name,
            Provider::Newapi,
            AccountKind::Bill,
            Some("http://127.0.0.1:9"),
            KEY,
            Some(10.0),
        )
        .unwrap()
        .id
    };
    let first = make("first");
    let removed = make("removed");
    let device = node.device_str().to_owned();
    (node, first, removed, device)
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
fn register_args() -> Value {
    json!({"name":"registered","provider":"newapi","kind":"bill","base_url":"http://127.0.0.1:9/","key":KEY,"budget":5.0})
}
fn exercise(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    first: &str,
    removed: &str,
) -> Vec<(&'static str, Result<String, String>)> {
    [
        ("register_account", register_args()),
        ("pin_account", json!({"id":first,"on":true})),
        ("rename_account", json!({"id":first,"name":"renamed"})),
        (
            "update_account",
            json!({"id":first,"name":"edited","base_url":"http://127.0.0.1:10/new/","key":NEXT_KEY,"budget":20.0,"unit":" req "}),
        ),
        ("remove_account", json!({"id":removed})),
    ]
    .into_iter()
    .map(|(command, args)| (command, answer(rt, root, node, command, args)))
    .collect()
}
fn check(
    root: &Scratch,
    node: &Node,
    first: &str,
    removed: &str,
    device: &str,
    replies: Vec<(&str, Result<String, String>)>,
) {
    let mut registered = None;
    for (command, reply) in replies {
        let reply = reply.unwrap_or_else(|why| panic!("{command} must reach its owner: {why}"));
        if command == "register_account" {
            registered = Some(serde_json::from_str::<String>(&reply).unwrap());
        } else {
            assert_eq!(reply, "null");
        }
    }
    let registered = registered.unwrap();
    let rows = node.accounts().unwrap();
    assert_eq!(rows.len(), 2);
    let edited = rows.iter().find(|row| row.id == first).unwrap();
    assert_eq!(edited.name, "edited");
    assert_eq!(edited.base_url.as_deref(), Some("http://127.0.0.1:10/new"));
    assert_eq!(edited.budget, Some(20.0));
    assert_eq!(edited.unit.as_deref(), Some("req"));
    assert!(edited.pinned);
    assert_eq!(edited.home, device);
    let added = rows.iter().find(|row| row.id == registered).unwrap();
    assert_eq!(added.home, device);
    assert_eq!(added.provider, Provider::Newapi);
    for (id, expected) in [(first, NEXT_KEY), (registered.as_str(), KEY)] {
        let path = root.0.join(".khor/keys").join(id);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
    assert!(!root.0.join(".khor/keys").join(removed).exists());
    assert!(!rows.iter().any(|row| row.id == removed));
    eprintln!("ACCOUNT_OWNER five_actual_writes=true credentials_local=true private_mode=true");
}

#[test]
fn account_api_uses_the_existing_node_while_initialization_is_locked() {
    let root = Scratch::new("in-process");
    let rt = runtime();
    let (node, first, removed, device) = seed(&root);
    let node = Arc::new(node);
    let held = gate(&root, &rt);
    let replies = exercise(&rt, &root, Some(&node), &first, &removed);
    drop(held);
    check(&root, &node, &first, &removed, &device, replies);
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn desktop_account_writes_reach_the_real_owner_before_initialization() {
    let root = Scratch::new("ipc");
    let rt = runtime();
    let (node, first, removed, device) = seed(&root);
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
    let replies = exercise(&rt, &root, None, &first, &removed);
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
    assert_eq!(original, after, "the original owner endpoint remains");
    let inspect = Node::open_hosting(root.0.clone(), "inspector", false).unwrap();
    check(&root, &inspect, &first, &removed, &device, replies);
}

#[test]
fn account_writes_without_a_resident_preserve_the_legacy_path() {
    let root = Scratch::new("standalone");
    let rt = runtime();
    let (node, first, removed, device) = seed(&root);
    drop(node);
    let replies = exercise(&rt, &root, None, &first, &removed);
    let inspect = Node::open_hosting(root.0.clone(), "inspector", false).unwrap();
    check(&root, &inspect, &first, &removed, &device, replies);
}

#[test]
fn an_old_account_owner_gets_no_new_write_frame() {
    let root = Scratch::new("old-owner");
    let rt = runtime();
    let (node, first, removed, device) = seed(&root);
    drop(node);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({"id":device,"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-cookie","face_account_edits":false}).to_string(),
    )
    .unwrap();
    let replies = exercise(&rt, &root, None, &first, &removed);
    assert!(
        matches!(listener.accept(), Err(error) if error.kind()==std::io::ErrorKind::WouldBlock)
    );
    let inspect = Node::open_hosting(root.0.clone(), "inspector", false).unwrap();
    check(&root, &inspect, &first, &removed, &device, replies);
}

#[test]
fn lost_account_write_replies_never_initialize_another_node() {
    let rt = runtime();
    let mut records = Vec::new();
    for (command, args) in [
        ("register_account", register_args()),
        ("pin_account", json!({"id":"fixture","on":true})),
        ("rename_account", json!({"id":"fixture","name":"next"})),
        (
            "update_account",
            json!({"id":"fixture","name":"next","key":NEXT_KEY}),
        ),
        ("remove_account", json!({"id":"fixture"})),
    ] {
        let root = Scratch::new(command);
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        fs::write(
            root.0.join(".khor/endpoint.json"),
            json!({"id":"fixture","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-cookie","face_account_edits":true}).to_string(),
        )
        .unwrap();
        let owner = rt.spawn(async move {
            let Ok(Ok((stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return false;
            };
            let mut frame = Vec::new();
            stream
                .take(32 * 1024)
                .read_to_end(&mut frame)
                .await
                .unwrap();
            let request: ipc::Handoff = proto::decode(&frame).unwrap();
            assert_eq!(request.cookie, "fixture-cookie");
            format!("{:?}", request.op).starts_with("FaceAccountEdit")
            // The actually accepted local write loses its reply here.
        });
        let reply = answer(&rt, &root, None, command, args);
        let seen = rt.block_on(owner).unwrap();
        records.push((
            command,
            seen,
            reply.is_err(),
            !root.0.join(".khor/identity.key").exists(),
        ));
    }
    eprintln!("ACCOUNT_LOST_REPLY {records:?}");
    assert!(
        records
            .iter()
            .all(|(_, seen, refused, untouched)| *seen && *refused && *untouched)
    );
}

#[test]
fn malformed_account_owner_metadata_never_initializes_identity() {
    let root = Scratch::new("malformed");
    let rt = runtime();
    fs::write(root.0.join(".khor/endpoint.json"), b"{incomplete").unwrap();
    assert!(
        answer(
            &rt,
            &root,
            None,
            "pin_account",
            json!({"id":"fixture","on":true})
        )
        .is_err()
    );
    assert!(!root.0.join(".khor/identity.key").exists());
}

#[test]
fn an_account_key_still_belongs_to_its_home_machine() {
    let root = Scratch::new("foreign-key");
    let rt = runtime();
    let (node, first, _, _) = seed(&root);
    let mut foreign = node
        .accounts()
        .unwrap()
        .into_iter()
        .find(|row| row.id == first)
        .unwrap();
    foreign.home = "ab".repeat(32);
    foreign.name = "foreign account".into();
    let mut loaded = khor_sync::store::load_pile::<khor_sync::accounts::AccountDoc>(
        &khor_sync::accounts::accounts_dir(&root.0),
        u64::MAX - 93,
    )
    .unwrap();
    loaded.doc.set(&foreign).unwrap();
    loaded.store.flush(&loaded.doc).unwrap();
    drop(loaded);
    let node = Arc::new(node);
    let held = gate(&root, &rt);
    let result = answer(
        &rt,
        &root,
        Some(&node),
        "update_account",
        json!({"id":first,"name":"changed","base_url":"http://127.0.0.1:9","key":NEXT_KEY}),
    );
    drop(held);
    assert_eq!(
        result.unwrap_err(),
        khor_catalog::msg::account_key_elsewhere("foreign account")
    );
    assert_eq!(
        fs::read_to_string(root.0.join(".khor/keys").join(first)).unwrap(),
        KEY
    );
    assert!(
        node.accounts()
            .unwrap()
            .iter()
            .any(|row| row.name == "foreign account" && row.home == foreign.home)
    );
}
