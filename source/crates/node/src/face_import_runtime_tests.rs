use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve};
use std::time::{Duration, Instant};
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
fn occupy(rt: &tokio::runtime::Runtime) -> (Release, tokio::task::JoinHandle<()>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let task = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    (Release(Some(tx)), task)
}
#[test]
fn warm_candidate_reads_keep_the_original_five_second_boundary_while_the_owner_pool_is_occupied() {
    let rt = runtime("candidates-owner", 1);
    let caller = runtime("candidates-caller", 1);
    let (root, node, server) = serve(&rt);
    let (release, occupy) = occupy(&rt);
    let began = Instant::now();
    let mut request = caller.spawn(resident_candidates(node));
    let result =
        caller.block_on(async { tokio::time::timeout(Duration::from_secs(7), &mut request).await });
    let elapsed = began.elapsed();
    let bounded = matches!(&result, Ok(Ok(Err(_))));
    if result.is_err() {
        request.abort();
        let _ = caller.block_on(request);
    }
    caller.shutdown_timeout(Duration::from_millis(100));
    drop(release);
    rt.block_on(occupy).unwrap();
    close(&rt, root.path(), server);
    assert!(
        bounded,
        "warm candidate request exceeded its original 5s budget"
    );
    assert!(elapsed >= Duration::from_millis(4500) && elapsed < Duration::from_secs(7));
}
#[test]
fn an_explicit_cold_candidate_read_keeps_its_original_wait_beyond_five_seconds() {
    let rt = runtime("candidates-cold", 1);
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "candidates-cold", false).unwrap());
    let (release, occupy) = occupy(&rt);
    let request = rt.spawn(resident_candidates(node));
    std::thread::sleep(Duration::from_millis(5300));
    let waited = !request.is_finished();
    drop(release);
    rt.block_on(occupy).unwrap();
    assert!(
        rt.block_on(async { tokio::time::timeout(Duration::from_secs(5), request).await })
            .unwrap()
            .unwrap()
            .is_ok()
    );
    assert!(waited, "cold compatibility gained a new 5s ceiling");
}
