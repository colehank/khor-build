use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

#[test]
fn actual_owner_io_keeps_its_seat_generation_and_write_after_the_caller_runtime_ends() {
    let rt = runtime("face-actual-owner", 2);
    let caller = runtime("face-caller", 1);
    let (root, node, server) = serve(&rt);
    let seat = Arc::new(Semaphore::new(1));
    let permit = seat.clone().try_acquire_owned().unwrap();
    let owner = Owner::node(node.clone()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let path = root.path().join("completed-io");
    let write = path.clone();
    let request = caller.spawn(async move {
        owner
            .spawn(None, move || {
                let _permit = permit;
                started
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap();
                let _ = rx.recv();
                std::fs::write(write, b"original admitted write").map_err(|e| e.to_string())
            })
            .await
            .unwrap()
    });
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "face-actual-owner"
    );
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(seat.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    drop(release);
    until(|| seat.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(std::fs::read(path).unwrap(), b"original admitted write");
    close(&rt, root.path(), server);
    eprintln!(
        "FACE_IO_RUNNING actual_serve=true actual_owner_thread=true caller_runtime_ended=true physical_seat_and_generation_held_until_original_write=true"
    );
}

#[test]
fn a_cancelled_job_in_the_actual_owner_pool_releases_only_when_discarded_and_never_writes() {
    let rt = runtime("face-actual-owner", 1);
    let caller = runtime("face-caller", 1);
    let (root, node, server) = serve(&rt);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let seat = Arc::new(Semaphore::new(1));
    let permit = seat.clone().try_acquire_owned().unwrap();
    let owner = Owner::node(node.clone()).unwrap();
    let path = root.path().join("late-io");
    let write = path.clone();
    let (submitted, submitted_rx) = std::sync::mpsc::channel();
    let request = caller.spawn(async move {
        let result = owner.spawn(None, move || {
            let _permit = permit;
            std::fs::write(write, b"late write").map_err(|e| e.to_string())
        });
        submitted.send(()).unwrap();
        result.await.unwrap()
    });
    submitted_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    assert_eq!(seat.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    drop(release);
    rt.block_on(occupy).unwrap();
    until(|| seat.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    close(&rt, root.path(), server);
    assert!(Owner::node(node).is_err());
    eprintln!(
        "FACE_IO_QUEUED actual_serve=true actual_owner_pool=true cancelled_before_start=true no_late_write=true retired_actual_node_refused=true"
    );
}
