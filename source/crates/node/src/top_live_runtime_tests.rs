//! Actual machine-card work keeps its original two physical seats on the owner runtime.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
#[test]
fn accepted_real_top_read_keeps_owner_pool_generation_and_slot_after_caller_ends() {
    let owner = runtime("top-actual-owner", 1);
    let caller = runtime("top-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = owner.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let request = caller.spawn(crate::face_live::load(
        node.clone(),
        String::new(),
        2,
        khor_core::TopBy::Pid,
        false,
    ));
    until(|| READ_SLOTS.available_permits() == 1);
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(READ_SLOTS.available_permits(), 1);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(release);
    owner.block_on(occupy).unwrap();
    until(|| READ_SLOTS.available_permits() == 2 && crate::khor_agent::runtime::idle(root.path()));
    close(&owner, root.path(), server);
    eprintln!(
        "LIVE_TOP_RUNTIME real_load_handler=true original_two_seats=true actual_owner_pool=true caller_ended=true generation_held_until_real_read_finished=true"
    );
}
