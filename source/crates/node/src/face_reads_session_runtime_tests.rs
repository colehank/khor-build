//! Actual serving-node batch ownership, in addition to the original coalescing tests.
use super::metadata_runtime_tests::{close, runtime, serve, until};

#[test]
fn ending_the_runtime_discards_an_unpolled_batch_and_wakes_its_live_caller() {
    use std::{
        future::Future,
        task::{Context, Waker},
    };
    let owner = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let caller = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let reads = Arc::new(SessionReads::default());
    let scanned = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let scan = scanned.clone();
    let mut request = Box::pin(reads.read(Arrange::Recent, move || {
        scan.store(true, std::sync::atomic::Ordering::Relaxed);
        panic!("the ended runtime must never start this scan")
    }));
    {
        let _entered = owner.enter();
        let mut cx = Context::from_waker(Waker::noop());
        assert!(request.as_mut().poll(&mut cx).is_pending());
    }
    assert_eq!(reads.pending.lock().unwrap().len(), 1);
    owner.shutdown_timeout(Duration::from_millis(100));
    let result =
        caller.block_on(async { tokio::time::timeout(Duration::from_secs(1), request).await });
    eprintln!(
        "SESSION_RUNTIME_END_OBS {}",
        serde_json::json!({"timedOut":result.is_err(),"pendingBatches":reads.pending.lock().unwrap().len(),"physicalSeats":READS.available_permits(),"scanStarted":scanned.load(std::sync::atomic::Ordering::Relaxed)})
    );
    let result = result.unwrap();
    assert_eq!(result.unwrap_err(), "resident session read stopped");
    assert!(reads.pending.lock().unwrap().is_empty());
    assert_eq!(READS.available_permits(), READ_SLOTS);
    assert!(!scanned.load(std::sync::atomic::Ordering::Relaxed));
    eprintln!(
        "SESSION_RUNTIME_END actual_unpolled_tokio_task=true owner_runtime_ended=true live_caller_woke=true pending_entry_removed=true no_scan=true"
    );
}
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
fn an_actual_session_scan_keeps_its_runtime_generation_and_physical_seat_after_the_caller_ends() {
    let owner = runtime("session-actual-owner", 2);
    let caller = runtime("session-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let request = caller.spawn(session_query(node.clone(), Arrange::Recent, move |_| {
        started
            .send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        let _ = rx.recv();
        Ok(Vec::new())
    }));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "session-actual-owner"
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
        "SESSION_RUNTIME actual_serve=true actual_owner_thread=true caller_runtime_ended=true physical_seat_and_generation_retained_until_scan_eof=true"
    );
}

#[test]
fn two_real_owner_waiters_share_one_queued_scan_and_cancelling_one_keeps_the_other() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let owner = runtime("session-actual-owner", 2);
    let caller = runtime("session-caller", 1);
    let (root, node, server) = serve(&owner);
    let busy = caller
        .block_on(READS.acquire_many(READ_SLOTS as u32))
        .unwrap();
    let scans = Arc::new(AtomicUsize::new(0));
    let count = scans.clone();
    let first = caller.spawn(session_query(node.clone(), Arrange::Recent, move |_| {
        assert_eq!(
            std::thread::current().name().unwrap(),
            "session-actual-owner"
        );
        count.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    }));
    until(|| {
        node.session_reads
            .get()
            .is_some_and(|reads| reads.pending.lock().unwrap().len() == 1)
    });
    let second = caller.spawn(session_query(node.clone(), Arrange::Recent, |_| {
        panic!("a joined waiter must not start another scan")
    }));
    let reads = node.session_reads.get().unwrap();
    until(|| {
        reads
            .pending
            .lock()
            .unwrap()
            .iter()
            .any(|(_, batch)| batch.receiver_count() == 2)
    });
    first.abort();
    assert!(caller.block_on(first).unwrap_err().is_cancelled());
    until(|| {
        reads
            .pending
            .lock()
            .unwrap()
            .iter()
            .any(|(_, batch)| batch.receiver_count() == 1)
    });
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(scans.load(Ordering::Relaxed), 0);
    drop(busy);
    assert!(caller.block_on(second).unwrap().unwrap().is_empty());
    assert_eq!(scans.load(Ordering::Relaxed), 1);
    until(|| {
        READS.available_permits() == READ_SLOTS && crate::khor_agent::runtime::idle(root.path())
    });
    close(&owner, root.path(), server);
    eprintln!(
        "SESSION_SHARED actual_serve=true actual_owner_runtime=true two_waiters=true one_cancelled=true other_completed=true exactly_one_scan=true all_physical_seats_and_generation_released=true"
    );
}
