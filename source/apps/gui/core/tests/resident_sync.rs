//! The desktop reaches the existing sync owner before opening local state.
use std::{fs, path::PathBuf, time::Duration};

use khor_node::{Node, ipc, proto};
use serde_json::json;
use tokio::{io::AsyncReadExt, time::timeout};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("khor-face-sync-{tag}-{}", std::process::id()));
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
            json!({"relays":["http://127.0.0.1:9"],"only_mine":true}).to_string(),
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn explicit_sync_reaches_the_resident_while_initialization_is_locked() {
    let root = Scratch::new("resident");
    let node = Node::open_as(root.0.clone(), "sync-owner").unwrap();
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

    let outcomes = timeout(Duration::from_secs(15), khor_gui_core::sync_now(&root.0))
        .await
        .expect("the empty sync round remains bounded")
        .expect("explicit sync reaches its owner before local initialization");
    assert!(outcomes.is_empty());
    assert_eq!(fs::read(&endpoint).unwrap(), original_endpoint);
    drop(gate);
    resident.abort();
    let _ = resident.await;
}

#[tokio::test]
async fn a_lost_sync_reply_does_not_construct_a_second_node() {
    let root = Scratch::new("lost-reply");
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":"fixture", "addrs":[], "pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),
            "ipc_cookie":"fixture-cookie"
        })
        .to_string(),
    )
    .unwrap();
    let owner = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        stream.take(4096).read_to_end(&mut request).await.unwrap();
        let request: ipc::Handoff = proto::decode(&request).unwrap();
        assert_eq!(request.cookie, "fixture-cookie");
        assert!(matches!(request.op, ipc::Op::SyncNow));
        // The accepted request loses its reply. The caller must stop here.
    });
    let result = khor_gui_core::sync_now(&root.0).await;
    owner.await.unwrap();
    assert!(result.is_err());
    assert!(
        !root.0.join(".khor/identity.key").exists(),
        "a dispatched sync never initializes another node"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_without_a_resident_preserves_the_standalone_path() {
    let root = Scratch::new("standalone");
    assert!(!root.0.join(".khor/endpoint.json").exists());
    let outcomes = timeout(Duration::from_secs(90), khor_gui_core::sync_now(&root.0))
        .await
        .expect("the standalone round remains bounded")
        .unwrap();
    assert!(outcomes.is_empty());
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[tokio::test]
async fn malformed_endpoint_does_not_start_standalone_sync() {
    let root = Scratch::new("malformed-endpoint");
    fs::write(root.0.join(".khor/endpoint.json"), b"{incomplete").unwrap();
    assert!(khor_gui_core::sync_now(&root.0).await.is_err());
    assert!(
        !root.0.join(".khor/identity.key").exists(),
        "invalid endpoint metadata is not evidence that no resident exists"
    );
}

#[tokio::test]
async fn unreadable_endpoint_does_not_start_standalone_sync() {
    let root = Scratch::new("unreadable-endpoint");
    // EISDIR is deterministic even when an isolated test runs as uid 0.
    fs::create_dir(root.0.join(".khor/endpoint.json")).unwrap();
    assert!(khor_gui_core::sync_now(&root.0).await.is_err());
    assert!(
        !root.0.join(".khor/identity.key").exists(),
        "an unreadable endpoint never authorizes another node"
    );
}
