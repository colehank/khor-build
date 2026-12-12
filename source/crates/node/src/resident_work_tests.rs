use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{future::Future, time::Duration};

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}

#[test]
fn cancelled_maintenance_keeps_actual_owner_and_compaction_fence_until_the_write_finishes() {
    let owner = runtime("maintenance-actual-owner", 2);
    let caller = runtime("maintenance-caller", 1);
    let (root, node, server) = serve(&owner);
    let fence = owner.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            node.store_gate.clone().write_owned(),
        )
        .await
        .expect("initial compaction fence must become available")
    });
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (started, ready) = std::sync::mpsc::channel();
    let path = root.path().join("maintenance-completed");
    let write = path.clone();
    let actual = node.clone();
    let request = caller.spawn(async move {
        actual
            .resident_work(move |_| {
                let _fence = fence;
                started
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap();
                let _ = wait.recv();
                std::fs::write(write, b"original physical write").map_err(|e| e.to_string())
            })
            .await
    });
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "maintenance-actual-owner"
    );
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(node.store_gate.try_read().is_err());
    assert!(!path.exists());
    drop(release);
    until(|| crate::khor_agent::runtime::idle(root.path()) && node.store_gate.try_read().is_ok());
    assert_eq!(std::fs::read(path).unwrap(), b"original physical write");
    close(&owner, root.path(), server);
    eprintln!(
        "RESIDENT_MAINTENANCE_RUNNING actual_node=true actual_pool=true generation_and_compactor_fence_held_after_cancel=true original_write_completed=true"
    );
}

#[test]
fn cancelled_queued_maintenance_is_discarded_without_a_late_write_or_store_fence_release() {
    let owner = runtime("maintenance-actual-owner", 1);
    let caller = runtime("maintenance-caller", 1);
    let (root, node, server) = serve(&owner);
    // Establish the original fence before occupying the only physical worker:
    // a startup compactor may itself be waiting for that worker while holding
    // a read fence. None of the cancellation assertions starts before setup.
    let fence = owner.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            node.store_gate.clone().write_owned(),
        )
        .await
        .expect("initial compaction fence must become available")
    });
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (occupied, ready) = std::sync::mpsc::channel();
    let occupy = owner.spawn_blocking(move || {
        occupied.send(()).unwrap();
        let _ = wait.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let path = root.path().join("queued-maintenance-must-not-write");
    let write = path.clone();
    let actual = node.clone();
    let (submitted, pending) = std::sync::mpsc::channel();
    let request = caller.spawn(async move {
        let mut submitted = Some(submitted);
        let mut work = Box::pin(actual.resident_work(move |_| {
            let _fence = fence;
            std::fs::write(write, b"late queued work").map_err(|e| e.to_string())
        }));
        std::future::poll_fn(|context| {
            let result = work.as_mut().poll(context);
            if result.is_pending() {
                if let Some(send) = submitted.take() {
                    send.send(()).unwrap();
                }
            }
            result
        })
        .await
    });
    pending.recv_timeout(Duration::from_secs(5)).unwrap();
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(node.store_gate.try_read().is_err());
    assert!(!path.exists());
    drop(release);
    owner.block_on(occupy).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()) && node.store_gate.try_read().is_ok());
    assert!(!path.exists());
    close(&owner, root.path(), server);
    eprintln!(
        "RESIDENT_MAINTENANCE_QUEUED actual_node=true actual_pool=true cancelled_before_start=true no_late_write=true owner_and_store_fence_released_only_at_discard=true"
    );
}

#[test]
fn retired_maintenance_refuses_the_captured_node_without_reading_a_replacement_endpoint() {
    let owner = runtime("maintenance-actual-owner", 2);
    let (root, node, server) = serve(&owner);
    close(&owner, root.path(), server);
    let endpoint = root.path().join(".khor/endpoint.json");
    std::fs::write(&endpoint, b"replacement publication must not be read").unwrap();
    let path = root.path().join("retired-maintenance-must-not-write");
    let write = path.clone();
    let result =
        owner.block_on(node.resident_work(move |_| {
            std::fs::write(write, b"retired work").map_err(|e| e.to_string())
        }));
    assert!(result.is_err());
    assert!(!path.exists());
    assert_eq!(
        std::fs::read(endpoint).unwrap(),
        b"replacement publication must not be read"
    );
    eprintln!(
        "RESIDENT_MAINTENANCE_RETIRED actual_old_node=true no_endpoint_refresh=true no_late_write=true"
    );
}
