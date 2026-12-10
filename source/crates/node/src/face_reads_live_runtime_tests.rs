//! A reach name read that outlives its response retains the real owner's physical seat.
use super::metadata_runtime_tests::{close, runtime, serve, until};
use super::*;
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
#[test]
fn timed_out_reach_names_keep_actual_owner_generation_until_queued_read_is_discarded() {
    let owner = runtime("reach-names-actual-owner", 1);
    let caller = runtime("reach-names-caller", 1);
    let (root, node, server) = serve(&owner);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = owner.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let request = caller.spawn(async move {
        crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(200),
            crate::face_live::reach(
                node,
                "127.0.0.1".into(),
                port,
                crate::face_reach::NamesAt::BeforeBestEffort,
            ),
        )
        .await
    });
    until(|| READS.available_permits() == READ_SLOTS - 1);
    assert!(caller.block_on(request).unwrap().is_err());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(READS.available_permits(), READ_SLOTS - 1);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(release);
    owner.block_on(occupy).unwrap();
    until(|| {
        READS.available_permits() == READ_SLOTS && crate::khor_agent::runtime::idle(root.path())
    });
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    close(&owner, root.path(), server);
    eprintln!(
        "LIVE_REACH_NAMES actual_owner_pool=true clipped_original_deadline=true physical_seat_and_generation_held_after_response=true no_late_tcp=true"
    );
}
