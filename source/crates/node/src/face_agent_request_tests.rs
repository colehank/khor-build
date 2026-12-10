//! Async polling belongs to the resident; leaving callers cancel unadmitted work.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::time::Duration;

struct Dropped(std::sync::mpsc::Sender<()>);
impl Drop for Dropped {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[test]
fn async_agent_work_polls_on_the_actual_resident_and_is_cancelled_when_its_caller_runtime_ends() {
    let rt = runtime("agent-request-actual-owner", 2);
    let caller = runtime("agent-request-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    let owner = Owner::node(node.clone()).unwrap();
    let (started, ready) = std::sync::mpsc::channel();
    let (dropped, gone) = std::sync::mpsc::channel();
    let request = caller.spawn(owner.run(
        "RecognitionOn",
        crate::ipc::DEADLINE_FAR,
        Box::pin(async move {
            let _drop = Dropped(dropped);
            started
                .send(std::thread::current().name().unwrap().to_owned())
                .unwrap();
            std::future::pending::<()>().await;
        }),
    ));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "agent-request-actual-owner"
    );
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    gone.recv_timeout(Duration::from_secs(5)).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert!(!node.current_ears().unwrap().is_closed());
    close(&rt, root.path(), server);
    eprintln!(
        "AGENT_ASYNC_OWNER actual_resident=true actual_async_owner_thread=true foreign_caller_runtime_ended=true async_request_cancelled=true generation_released=true endpoint_survives=true"
    );
}

#[test]
fn the_earlier_absolute_deadline_crosses_runtimes_and_counts_one_timeout() {
    let rt = runtime("agent-request-actual-owner", 2);
    let caller = runtime("agent-request-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    let owner = Owner::node(node.clone()).unwrap();
    let by = Instant::now() + Duration::from_millis(100);
    let late = node
        .wires
        .counts
        .ops_late
        .load(std::sync::atomic::Ordering::SeqCst);
    let (observed, received) = std::sync::mpsc::channel();
    let (dropped, gone) = std::sync::mpsc::channel();
    let result = caller.block_on(crate::deadline::scope(
        by,
        owner.run(
            "RecognitionOn",
            crate::ipc::DEADLINE_FAR,
            Box::pin(async move {
                let _drop = Dropped(dropped);
                observed.send(crate::deadline::current()).unwrap();
                std::future::pending::<()>().await;
            }),
        ),
    ));
    assert_eq!(
        received.recv_timeout(Duration::from_secs(5)).unwrap(),
        Some(by)
    );
    assert_eq!(
        result.unwrap_err(),
        khor_catalog::msg::serve_op_timed_out("RecognitionOn", crate::ipc::DEADLINE_FAR.as_secs())
    );
    gone.recv_timeout(Duration::from_secs(5)).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(
        node.wires
            .counts
            .ops_late
            .load(std::sync::atomic::Ordering::SeqCst),
        late + 1
    );
    caller.shutdown_timeout(Duration::from_millis(100));
    close(&rt, root.path(), server);
    eprintln!(
        "AGENT_ASYNC_DEADLINE actual_resident=true original_earlier_absolute_deadline=true original_named_timeout=true timeout_counted_once=true no_pending_request_after_return=true"
    );
}
