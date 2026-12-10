use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{fs, future::Future, time::Duration};

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}
fn key(root: &std::path::Path) -> Vec<u8> {
    fs::read(crate::doctor::identity_path(root)).unwrap()
}
fn ready(owner: &Owner, old: &str) -> Arc<Node> {
    let by = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(node) = owner.node() {
            if node.device_str() != old && node.require_serving().is_ok() {
                return node;
            }
        }
        assert!(
            std::time::Instant::now() < by,
            "successor did not become ready"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn hold_write(rt: &tokio::runtime::Runtime, node: &Arc<Node>) -> Release {
    let (send, wait) = std::sync::mpsc::channel();
    let (started, started_rx) = std::sync::mpsc::channel();
    let node = node.clone();
    let job = rt.spawn(async move {
        node.resident_work(move |node| {
            started.send(()).unwrap();
            let _ = wait.recv();
            fs::write(
                node.root().join("physical-before-reset"),
                b"finished original write",
            )
            .map_err(|error| error.to_string())
        })
        .await
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    job.abort();
    rt.block_on(job).unwrap_err();
    Release(Some(send))
}

#[test]
fn actual_identity_reset_waits_for_new_ready_and_transfers_the_real_role_without_restarting_the_face()
 {
    let rt = runtime("identity-lifecycle", 2);
    let (root, old, server) = serve(&rt);
    let old_key = key(root.path());
    let old_generation = *old.agent_generation.get().unwrap();
    let selector = old.identity_owner().unwrap();
    let before: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join(".khor/endpoint.json")).unwrap())
            .unwrap();
    rt.block_on(old.reset_identity(old.name())).unwrap();
    let next = ready(&selector, old.device_str());
    assert_ne!(key(root.path()), old_key);
    assert_eq!(next.name(), old.name());
    assert_eq!(next.hosts(), old.hosts());
    assert_eq!(*next.agent_generation.get().unwrap(), old_generation + 1);
    assert!(old.require_serving().is_err());
    assert!(crate::resident_owner::claim(old.device_str()).is_ok());
    assert!(crate::resident_owner::claim(next.device_str()).is_err());
    let after: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join(".khor/endpoint.json")).unwrap())
            .unwrap();
    assert_eq!(after["id"], next.device_str());
    assert_eq!(after["pid"], before["pid"]);
    assert_ne!(after["ipc_cookie"], before["ipc_cookie"]);
    assert_eq!(after["web"], before["web"]);
    rt.block_on(next.reset_identity(next.name())).unwrap();
    assert_eq!(
        *ready(&selector, next.device_str())
            .agent_generation
            .get()
            .unwrap(),
        old_generation + 2
    );
    close(&rt, root.path(), server);
}

#[test]
fn wrong_confirmation_leaves_the_actual_key_endpoint_and_generation_untouched() {
    let rt = runtime("identity-confirmation", 2);
    let (root, node, server) = serve(&rt);
    let before = key(root.path());
    let endpoint = fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    assert_eq!(
        rt.block_on(node.reset_identity("another machine"))
            .unwrap_err(),
        khor_catalog::msg::reset_wants_the_machine_name(node.name())
    );
    assert_eq!(key(root.path()), before);
    assert_eq!(
        fs::read(root.path().join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    assert!(node.require_serving().is_ok());
    close(&rt, root.path(), server);
}

#[test]
fn abandoning_an_accepted_reset_does_not_drop_the_old_physical_write_or_its_identity_role() {
    let rt = runtime("identity-caller-cancel", 2);
    let (root, node, server) = serve(&rt);
    let before = key(root.path());
    let selector = node.identity_owner().unwrap();
    let release = hold_write(&rt, &node);
    drop(node.request_identity_reset(node.name()).unwrap());
    until(|| selector.node().is_err());
    assert_eq!(key(root.path()), before);
    assert!(crate::resident_owner::claim(node.device_str()).is_err());
    assert!(!root.path().join("physical-before-reset").exists());
    drop(release);
    let _next = ready(&selector, node.device_str());
    assert_eq!(
        fs::read(root.path().join("physical-before-reset")).unwrap(),
        b"finished original write"
    );
    close(&rt, root.path(), server);
}

#[test]
fn a_busy_old_physical_owner_refuses_rekey_without_deleting_its_key_or_releasing_its_role() {
    let rt = runtime("identity-busy", 2);
    let (root, node, server) = serve(&rt);
    let before = key(root.path());
    let release = hold_write(&rt, &node);
    let error = rt
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(15), node.reset_identity(node.name()))
                .await
                .unwrap()
        })
        .unwrap_err();
    assert_eq!(error, "Agent runtime shutdown is busy; Root retained");
    assert_eq!(key(root.path()), before);
    assert!(crate::resident_owner::claim(node.device_str()).is_err());
    assert!(rt.block_on(server).unwrap().is_err());
    drop(release);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        rt.block_on(Node::retire_agent_runtime(root.path(), false))
            .unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    assert!(crate::resident_owner::claim(node.device_str()).is_ok());
}

#[test]
fn final_shutdown_during_the_old_drain_cancels_the_successor_and_preserves_the_old_key() {
    let rt = runtime("identity-final-stop", 2);
    let (root, node, server) = serve(&rt);
    let before = key(root.path());
    let selector = node.identity_owner().unwrap();
    let release = hold_write(&rt, &node);
    let mut reset = node.request_identity_reset(node.name()).unwrap();
    until(|| selector.node().is_err());
    let path = root.path().to_owned();
    let (polled, stopped) = std::sync::mpsc::channel();
    let stopping = rt.spawn(async move {
        let mut stop = Box::pin(crate::link::shutdown(&path));
        let mut polled = Some(polled);
        std::future::poll_fn(|context| {
            let result = stop.as_mut().poll(context);
            if let Some(send) = polled.take() {
                send.send(()).unwrap();
            }
            result
        })
        .await
    });
    stopped.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(release);
    assert_eq!(
        rt.block_on(stopping).unwrap().unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    assert!(rt.block_on(reset.wait()).is_err());
    assert!(rt.block_on(server).unwrap().is_err());
    assert_eq!(key(root.path()), before);
    assert!(node.require_serving().is_err());
    assert!(Node::open_hosting(root.path().to_owned(), node.name(), false).is_ok());
}

#[test]
fn the_original_ipc_lease_receives_its_reset_reply_after_the_old_handler_group_is_drained() {
    let rt = runtime("identity-ipc", 2);
    let (root, node, server) = serve(&rt);
    let selector = node.identity_owner().unwrap();
    assert_eq!(
        rt.block_on(reset_on_resident(root.path(), node.name()))
            .unwrap(),
        Some(())
    );
    let next = ready(&selector, node.device_str());
    check_installed(root.path(), next.device_str()).unwrap();
    close(&rt, root.path(), server);
}

#[test]
fn a_cold_node_captured_before_rekey_cannot_later_serve_the_obsolete_credential() {
    let rt = runtime("identity-stale-cold", 2);
    let (root, node, server) = serve(&rt);
    let cold = Node::open_hosting(root.path().to_owned(), node.name(), false).unwrap();
    rt.block_on(node.reset_identity(node.name())).unwrap();
    let current_key = key(root.path());
    close(&rt, root.path(), server);
    assert_eq!(
        rt.block_on(cold.serve()).unwrap_err(),
        "AgentResidentStaleOwner"
    );
    assert_eq!(key(root.path()), current_key);
}

#[test]
fn an_older_published_resident_refuses_reset_without_a_cold_fallback_or_any_request_bytes() {
    let rt = runtime("identity-legacy", 2);
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = serde_json::json!({"id":"af".repeat(32),"pid":std::process::id(),"addrs":[],"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"legacy"}).to_string();
    fs::write(root.path().join(".khor/endpoint.json"), &endpoint).unwrap();
    assert!(
        rt.block_on(reset_on_resident(root.path(), "machine"))
            .unwrap_err()
            .contains("identity reset capability")
    );
    assert!(listener.accept().is_err());
    assert!(!crate::doctor::identity_path(root.path()).exists());
    assert_eq!(
        fs::read(root.path().join(".khor/endpoint.json")).unwrap(),
        endpoint.as_bytes()
    );
}

#[test]
fn actual_lifecycle_completion_keeps_final_shutdown_busy_and_the_new_role_until_its_write_returns()
{
    let rt = runtime("completion-actual-owner", 2);
    let (root, node, server) = serve(&rt);
    let selector = node.identity_owner().unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (send, wait) = std::sync::mpsc::channel();
    let release = Release(Some(send));
    node.reset_identity_with_completion(node.name(), move |completion| {
        completion.result?;
        started
            .send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        let _ = wait.recv();
        fs::write(
            completion.node.root().join("lifecycle-result"),
            b"original completion",
        )
        .map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(15)).unwrap(),
        "completion-actual-owner"
    );
    let next = selector.node().unwrap();
    assert_ne!(next.device_str(), node.device_str());
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        rt.block_on(Node::shutdown_agent_runtime(root.path()))
            .unwrap(),
        crate::khor_agent::RuntimeClose::Busy
    );
    assert!(!root.path().join("lifecycle-result").exists());
    assert!(crate::resident_owner::claim(next.device_str()).is_err());
    drop(release);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        fs::read(root.path().join("lifecycle-result")).unwrap(),
        b"original completion"
    );
    close(&rt, root.path(), server);
}

#[test]
fn aborting_the_old_controller_records_interruption_on_its_actual_runtime_without_releasing_live_work()
 {
    let rt = runtime("completion-cancel-owner", 2);
    let (root, node, server) = serve(&rt);
    let before = key(root.path());
    let selector = node.identity_owner().unwrap();
    let old_work = hold_write(&rt, &node);
    let (started, ready) = std::sync::mpsc::channel();
    let (send, wait) = std::sync::mpsc::channel();
    let completion = Release(Some(send));
    node.reset_identity_with_completion(node.name(), move |result| {
        assert!(result.result.is_err());
        started
            .send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        let _ = wait.recv();
        fs::write(
            result.node.root().join("interrupted-lifecycle-result"),
            b"interrupted",
        )
        .map_err(|error| error.to_string())
    })
    .unwrap();
    until(|| selector.node().is_err());
    server.abort();
    assert!(rt.block_on(server).unwrap_err().is_cancelled());
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "completion-cancel-owner"
    );
    assert_eq!(key(root.path()), before);
    assert!(crate::resident_owner::claim(node.device_str()).is_err());
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(completion);
    until(|| !crate::khor_agent::runtime::control_active(root.path()));
    assert_eq!(
        fs::read(root.path().join("interrupted-lifecycle-result")).unwrap(),
        b"interrupted"
    );
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(old_work);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        rt.block_on(Node::retire_agent_runtime(root.path(), false))
            .unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    assert!(crate::resident_owner::claim(node.device_str()).is_ok());
}
