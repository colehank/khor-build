//! The in-process API uses its existing node even with local IPC unavailable.
use std::{fs, path::PathBuf, sync::Arc};

use khor_node::Node;
use serde_json::json;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn resident_device_api_edits_do_not_require_a_local_client_endpoint() {
    let root =
        Scratch(std::env::temp_dir().join(format!("khor-device-api-{}", std::process::id())));
    fs::create_dir(&root.0).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let node = Arc::new(Node::open_as(root.0.clone(), "resident").unwrap());
    let id = node.device_str().to_owned();
    assert!(!root.0.join(".khor/endpoint.json").exists());
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());

    let pin = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        Some(&node),
        "pin_device",
        json!({"machine":"resident", "on":true}),
    )
    .unwrap();
    assert_eq!(pin, "null");
    let rename = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        Some(&node),
        "rename_machine",
        json!({"id":id, "name":"Resident writer"}),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<String>(&rename).unwrap(),
        "Resident writer"
    );
    let rows = rt
        .block_on(khor_node::face_reads::resident_devices(node.clone()))
        .unwrap();
    let own = rows.iter().find(|row| row.id == id).unwrap();
    assert!(own.pinned);
    assert_eq!(own.shown, "Resident writer");
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}
