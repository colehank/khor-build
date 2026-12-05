//! Connection diagnostics belong to the resident, including when local
//! initialization is busy. An unavailable resident is a read-only state.
use std::{fs, path::PathBuf, time::Duration};

use khor_node::Node;
use serde_json::json;
use tokio::time::timeout;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("khor-connections-{tag}-{}", std::process::id()));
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
            json!({
                "relays":["http://127.0.0.1:9"],
                "only_mine":true,
                "preferred":"http://127.0.0.1:9"
            })
            .to_string(),
        )
        .unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(root: &Scratch) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = fs::read_dir(root.0.join(".khor"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connections_use_the_resident_while_initialization_is_locked() {
    let root = Scratch::new("resident");
    let node = Node::open_as(root.0.clone(), "connections").unwrap();
    let resident = tokio::spawn(async move { node.serve().await });
    let endpoint = root.0.join(".khor/endpoint.json");
    timeout(Duration::from_secs(90), async {
        while !endpoint.exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the resident publishes its local endpoint");
    let original_endpoint = fs::read(&endpoint).unwrap();
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    timeout(Duration::from_secs(15), async {
        loop {
            match gate.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(error) => panic!("initialization gate could not be held: {error}"),
            }
        }
    })
    .await
    .expect("startup releases the initialization gate before the control");
    assert!(Node::try_open(root.0.clone()).is_err());

    let view = timeout(Duration::from_secs(15), khor_gui_core::connections(&root.0))
        .await
        .expect("connection diagnostics remain bounded")
        .expect("the resident answers without reopening local identity and trust");
    assert!(view.unread.is_none());
    assert_eq!(view.preferred_relay.as_deref(), Some("http://127.0.0.1:9"));
    assert_eq!(fs::read(&endpoint).unwrap(), original_endpoint);
    drop(gate);
    resident.abort();
    let _ = resident.await;
}

#[tokio::test]
async fn connections_without_a_resident_do_not_initialize_a_node() {
    let root = Scratch::new("absent");
    let before = files(&root);
    let view = khor_gui_core::connections(&root.0).await.unwrap();
    assert_eq!(view.unread.as_deref(), Some("no-serve"));
    assert_eq!(view.preferred_relay.as_deref(), Some("http://127.0.0.1:9"));
    assert!(view.peers.is_empty() && view.relays.is_empty());
    assert_eq!(files(&root), before, "diagnostics never create local state");
}

#[tokio::test]
async fn connections_with_an_unusable_endpoint_do_not_initialize_a_node() {
    let root = Scratch::new("unanswered");
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":"fixture", "addrs":[], "pid":std::process::id(),
            "ipc_port":0, "ipc_cookie":"fixture-cookie"
        })
        .to_string(),
    )
    .unwrap();
    let before = files(&root);
    let view = khor_gui_core::connections(&root.0).await.unwrap();
    assert_eq!(view.unread.as_deref(), Some("unanswered"));
    assert_eq!(view.preferred_relay.as_deref(), Some("http://127.0.0.1:9"));
    assert_eq!(files(&root), before, "failed IPC never becomes a new node");
}
