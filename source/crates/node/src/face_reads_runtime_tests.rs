//! Run serially with the original shared physical-read controls.
use super::*;

pub(crate) fn runtime(name: &str, blocking: usize) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name(name)
        .max_blocking_threads(blocking)
        .enable_all()
        .build()
        .unwrap()
}

pub(crate) fn until(check: impl Fn() -> bool) {
    let by = std::time::Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(
            std::time::Instant::now() < by,
            "physical owner did not reach expected state"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn serve(
    rt: &tokio::runtime::Runtime,
) -> (
    tempfile::TempDir,
    Arc<Node>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    serve_with_hosting(rt, false)
}

pub(crate) fn serve_hosting(
    rt: &tokio::runtime::Runtime,
) -> (
    tempfile::TempDir,
    Arc<Node>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    serve_with_hosting(rt, true)
}

fn serve_with_hosting(
    rt: &tokio::runtime::Runtime,
    hosting: bool,
) -> (
    tempfile::TempDir,
    Arc<Node>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "metadata-runtime", hosting).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        let _ = tx.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .unwrap()
            .unwrap()
    });
    until(|| {
        std::fs::read(root.path().join(".khor/endpoint.json"))
            .ok()
            .is_some_and(|bytes| {
                serde_json::from_slice::<serde_json::Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
            })
    });
    (root, node, server)
}

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

pub(crate) fn close(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    server: tokio::task::JoinHandle<Result<(), String>>,
) {
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root)).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(server).unwrap().unwrap();
}

#[test]
fn running_metadata_io_keeps_the_actual_runtime_generation_and_seat_after_caller_runtime_ends() {
    let owner = runtime("metadata-actual-owner", 2);
    let caller = runtime("metadata-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let request = caller.spawn(node_query(node.clone(), None, move |_| {
        started
            .send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        let _ = rx.recv();
        Ok(())
    }));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "metadata-actual-owner"
    );
    assert_eq!(READS.available_permits(), READ_SLOTS - 1);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(READS.available_permits(), READ_SLOTS - 1);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(node.require_serving().is_ok());
    drop(release);
    until(|| {
        READS.available_permits() == READ_SLOTS && crate::khor_agent::runtime::idle(root.path())
    });
    close(&owner, root.path(), server);
    eprintln!(
        "METADATA_RUNTIME actual_serve=true actual_owner_thread=true caller_runtime_ended=true physical_seat_and_generation_held_until_finish=true"
    );
}

#[test]
fn cancelled_metadata_job_in_the_actual_blocking_pool_is_discarded_without_running_its_scan() {
    let owner = runtime("metadata-actual-owner", 1);
    let caller = runtime("metadata-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = owner.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let marker = root.path().join("late-scan");
    let write = marker.clone();
    let request = caller.spawn(node_query(node.clone(), None, move |_| {
        std::fs::write(write, b"late scan executed").map_err(|e| e.to_string())
    }));
    until(|| READS.available_permits() == READ_SLOTS - 1);
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    assert_eq!(READS.available_permits(), READ_SLOTS - 1);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!marker.exists());
    drop(release);
    owner.block_on(occupy).unwrap();
    until(|| {
        READS.available_permits() == READ_SLOTS && crate::khor_agent::runtime::idle(root.path())
    });
    assert!(!marker.exists());
    close(&owner, root.path(), server);
    eprintln!(
        "METADATA_POOL actual_serve=true actual_owner_blocking_pool=true cancelled_before_start=true no_late_scan=true physical_seat_and_generation_released_on_discard=true"
    );
}
