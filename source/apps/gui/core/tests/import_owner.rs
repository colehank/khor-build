//! Import catalogs and actions reach their existing owner before initialization.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::Node;
use serde_json::{Value, json};

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("khor-import-owner-{tag}-{}", std::process::id()));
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
            json!({"relays":["http://127.0.0.1:9"],"only_mine":true}).to_string(),
        )
        .unwrap();
        Self(path)
    }
    fn files(&self) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = fs::read_dir(self.0.join(".khor"))
            .unwrap()
            .map(|row| row.unwrap().file_name())
            .collect();
        names.sort();
        names
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn seed(root: &Scratch) -> Node {
    let node = Node::open_as(root.0.clone(), "import-owner").unwrap();
    node.register_agent(
        "fixture-source",
        &["/unavailable/import-owner-provider".into()],
    )
    .unwrap();
    node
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
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                    Err(error) => panic!("cannot hold initialization gate: {error}"),
                }
            }
        })
        .await
    })
    .expect("startup releases the initialization gate");
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    home: &str,
    action: Value,
) -> Result<Value, String> {
    let reply = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        node,
        "session_import",
        json!({"home":home,"action":action}),
    )?;
    serde_json::from_str(&reply).map_err(|error| error.to_string())
}
fn catalog(reply: Value, home: &str) {
    assert_eq!(reply["kind"], "catalog");
    assert_eq!(reply["value"]["home"], home);
    assert!(reply["value"]["at_ms"].as_i64().unwrap() > 0);
    assert_eq!(reply["value"]["rows"], json!([]));
    let agent = reply["value"]["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["agent"] == "fixture-source")
        .unwrap();
    assert_eq!(agent["status"], "unasked");
    assert_eq!(agent["at_ms"], Value::Null);
}
fn refused_action(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    home: &str,
) {
    let error = answer(
        rt,
        root,
        node,
        home,
        json!({"kind":"apply","agent":"fixture-source","native_id":"original","intent":"fork","token":"invalid"}),
    )
    .unwrap_err();
    assert!(error.contains("Invalid session import action"), "{error}");
    assert!(!root.0.join(".khor/import-actions").exists());
    assert!(!root.0.join(".khor/import-catalog").exists());
}

#[test]
fn in_process_import_uses_the_existing_node_without_a_local_endpoint() {
    let root = Scratch::new("direct");
    let rt = runtime();
    let node = Arc::new(seed(&root));
    let home = node.device_str().to_owned();
    let gate = gate(&root, &rt);
    catalog(
        answer(&rt, &root, Some(&node), &home, json!({"kind":"read"}))
            .expect("an in-process import query reuses the existing node"),
        &home,
    );
    refused_action(&rt, &root, Some(&node), &home);
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}

#[test]
fn desktop_import_reaches_the_resident_before_initializing() {
    let root = Scratch::new("ipc");
    let rt = runtime();
    let node = seed(&root);
    let home = node.device_str().to_owned();
    let resident = rt.spawn(async move { node.serve().await });
    let endpoint = root.0.join(".khor/endpoint.json");
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            while !endpoint.exists() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
    })
    .expect("the real resident publishes local IPC");
    let original = fs::read(&endpoint).unwrap();
    let gate = gate(&root, &rt);
    let reply = answer(&rt, &root, None, &home, json!({"kind":"read"}));
    let identity = fs::read(&endpoint).unwrap();
    if reply.is_ok() {
        refused_action(&rt, &root, None, &home);
    }
    drop(gate);
    resident.abort();
    let _ = rt.block_on(resident);
    catalog(
        reply.expect("a desktop import query reaches its owner before initialization"),
        &home,
    );
    assert_eq!(identity, original);
}

#[test]
fn a_failed_import_endpoint_never_initializes_identity_or_trust() {
    let root = Scratch::new("bad-endpoint");
    let rt = runtime();
    fs::write(root.0.join(".khor/endpoint.json"), b"{broken").unwrap();
    let before = root.files();
    assert!(answer(&rt, &root, None, &"00".repeat(32), json!({"kind":"read"})).is_err());
    assert_eq!(
        root.files(),
        before,
        "an unanswered import never initializes identity or trust"
    );
}

#[test]
fn invalid_import_metadata_is_refused_before_standalone_initialization() {
    for (tag, home, action) in [
        (
            "invalid-home",
            "not-a-device".to_owned(),
            json!({"kind":"read"}),
        ),
        (
            "oversized",
            "00".repeat(32),
            json!({"kind":"refresh","agent":"x".repeat(17*1024)}),
        ),
    ] {
        let root = Scratch::new(tag);
        let rt = runtime();
        let before = root.files();
        assert!(answer(&rt, &root, None, &home, action).is_err());
        assert_eq!(
            root.files(),
            before,
            "invalid import metadata has no identity side effects"
        );
    }
}

#[test]
fn standalone_import_retains_the_catalog_and_action_validation() {
    let root = Scratch::new("standalone");
    let rt = runtime();
    let node = seed(&root);
    let home = node.device_str().to_owned();
    drop(node);
    catalog(
        answer(&rt, &root, None, &home, json!({"kind":"read"})).unwrap(),
        &home,
    );
    refused_action(&rt, &root, None, &home);
    assert!(!root.0.join(".khor/endpoint.json").exists());
}
