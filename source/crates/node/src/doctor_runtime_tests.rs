//! Actual serving runtime, physical check seat and generation boundaries.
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
fn serving_doctor_io_retains_its_actual_runtime_generation_and_seat_after_caller_exit() {
    let owner = runtime("doctor-actual-owner", 2);
    let caller = runtime("doctor-foreign-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let path = root.path().join("doctor-physical-completed");
    let write = path.clone();
    let request = caller.spawn(execution::context(
        Some(node),
        true,
        execution::row(
            "store",
            execution::blocking(move || {
                started
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap();
                let _ = rx.recv();
                std::fs::write(write, b"original diagnostic job")
            }),
        ),
    ));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "doctor-actual-owner"
    );
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(execution::available("store").0, 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    drop(release);
    until(|| {
        execution::available("store") == (1, 8) && crate::khor_agent::runtime::idle(root.path())
    });
    assert_eq!(std::fs::read(path).unwrap(), b"original diagnostic job");
    close(&owner, root.path(), server);
}
#[test]
fn cancelled_doctor_in_the_actual_pool_never_starts_and_holds_its_seat_until_discarded() {
    let owner = runtime("doctor-actual-owner", 1);
    let caller = runtime("doctor-foreign-caller", 1);
    let (root, node, server) = serve(&owner);
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = owner.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let path = root.path().join("late-doctor");
    let write = path.clone();
    let request = caller.spawn(execution::context(
        Some(node),
        true,
        execution::row(
            "store",
            execution::blocking(move || std::fs::write(write, b"late diagnostic")),
        ),
    ));
    until(|| execution::available("store").0 == 0);
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(execution::available("store").0, 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    drop(release);
    owner.block_on(occupy).unwrap();
    until(|| {
        execution::available("store") == (1, 8) && crate::khor_agent::runtime::idle(root.path())
    });
    assert!(!path.exists());
    close(&owner, root.path(), server);
}
#[test]
fn retired_serving_doctor_refuses_before_its_physical_check() {
    let owner = runtime("doctor-actual-owner", 1);
    let (root, node, server) = serve(&owner);
    close(&owner, root.path(), server);
    let path = root.path().join("retired-doctor");
    let write = path.clone();
    let result = owner.block_on(execution::context(
        Some(node),
        true,
        execution::row(
            "store",
            execution::blocking(move || std::fs::write(write, b"retired diagnostic")),
        ),
    ));
    assert!(result.is_err());
    assert!(!path.exists());
    assert_eq!(execution::available("store"), (1, 8));
}
