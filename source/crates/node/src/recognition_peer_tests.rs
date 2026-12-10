use super::*;
use std::time::Duration;

#[path = "../tests/util/mod.rs"]
mod util;

fn node(name: &str) -> (tempfile::TempDir, Node) {
    let root = tempfile::tempdir().unwrap();
    util::hermetic(root.path());
    fs::create_dir(root.path().join(".codex")).unwrap();
    fs::write(config_path(root.path()), format!("model='{name}'\n")).unwrap();
    let node = Node::open_hosting(root.path().to_owned(), name, true).unwrap();
    (root, node)
}
fn serve(
    rt: &tokio::runtime::Runtime,
    node: Node,
) -> (Arc<Node>, tokio::task::JoinHandle<Result<(), String>>) {
    let (ready, receive) = oneshot::channel();
    let task = rt.spawn(node.serve_with(move |node| {
        let _ = ready.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    (owner, task)
}
fn fence(root: &Path) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    gate
}

#[test]
fn a_real_paired_peer_owns_recognition_writes_and_both_resident_endpoints_survive() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (a_root, a) = node("recognition-source");
    let (b_root, b) = node("recognition-target");
    let (b, b_task) = serve(&rt, b);
    // The existing document-flow fixture allows90s to establish the real pair.
    // Every recognition action below keeps its original30s operation budget.
    let ticket = b.invite().unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), a.pair(&ticket))
            .await
            .unwrap()
            .unwrap();
    });
    let (a, a_task) = serve(&rt, a);
    let a_endpoint = a.current_ears().unwrap();
    let b_endpoint = b.current_ears().unwrap();
    let original_a = fs::read(config_path(a_root.path())).unwrap();
    let a_gate = fence(a_root.path());
    let b_gate = fence(b_root.path());
    let target = b.device_str().to_owned();
    for action in [
        Action::Read,
        Action::Enable(Agent::Codex),
        Action::Disable(Agent::Codex),
    ] {
        let wants_title = action == Action::Enable(Agent::Codex);
        let reply = rt
            .block_on(a.recognition_resident(&target, action))
            .unwrap();
        assert_eq!(
            serde_json::to_value(reply).unwrap(),
            serde_json::to_value(b.recognition_here(Action::Read).unwrap()).unwrap()
        );
        assert_eq!(native_title(b_root.path()), wants_title);
        assert_eq!(fs::read(config_path(a_root.path())).unwrap(), original_a);
        assert!(!backup_path(a_root.path()).exists());
        assert!(Arc::ptr_eq(&a_endpoint, &a.current_ears().unwrap()));
        assert!(Arc::ptr_eq(&b_endpoint, &b.current_ears().unwrap()));
    }
    assert!(!backup_path(b_root.path()).exists());
    assert!(
        fs::read_to_string(config_path(b_root.path()))
            .unwrap()
            .contains("recognition-target")
    );
    drop((a_gate, b_gate));
    for root in [a_root.path(), b_root.path()] {
        assert_eq!(
            rt.block_on(crate::link::stop_serving(root)).unwrap(),
            crate::khor_agent::RuntimeClose::Closed
        );
    }
    rt.block_on(a_task).unwrap().unwrap();
    rt.block_on(b_task).unwrap().unwrap();
    assert!(a_endpoint.is_closed() && b_endpoint.is_closed());
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "RECOGNITION_PEER actual_pair_and_authenticated_device_protocol=true actual_remote_read_enable_disable=true only_named_vendor_config_changed=true both_constructor_fences=true same_two_endpoints=true original_restore_and_normal_close=true"
    );
}
