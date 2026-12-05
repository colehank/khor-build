//! Private hosting resident shared by agent runtime controls.
use crate::{Node, face_reads::metadata_runtime_tests::until};
use std::{sync::Arc, time::Duration};

pub(super) fn serve(
    rt: &tokio::runtime::Runtime,
) -> (
    tempfile::TempDir,
    Arc<Node>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    assert!(
        !crate::quota::as_the_account(),
        "agent controls require a private HOME"
    );
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "agent-runtime-control", true).unwrap();
    let (send, receive) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        let _ = send.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    until(|| {
        std::fs::read(root.path().join(".khor/endpoint.json"))
            .ok()
            .is_some_and(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .is_ok_and(|value| value["web"]["state"] == "disabled")
            })
    });
    (root, node, server)
}
