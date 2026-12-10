use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::time::Duration;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct OperationGone(std::sync::mpsc::Sender<()>);
impl Drop for OperationGone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}

#[test]
fn updates_poll_and_finish_physical_work_on_the_actual_owner_after_caller_runtime_loss() {
    let _serial = SERIAL.lock().unwrap();
    let rt = runtime("update-actual-owner", 2);
    let caller = runtime("update-caller", 1);
    let (root, node, server) = serve(&rt);
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (started, ready) = std::sync::mpsc::channel();
    let path = root.path().join("physical-update-finished");
    let target = path.clone();
    let (gone, cancelled) = std::sync::mpsc::channel();
    let request = caller.spawn(run(
        node,
        "original update timeout",
        Box::pin(async move {
            let _gone = OperationGone(gone);
            assert_eq!(std::thread::current().name(), Some("update-actual-owner"));
            Io::current()
                .run(move || {
                    started
                        .send(std::thread::current().name().unwrap().to_owned())
                        .unwrap();
                    wait.recv_timeout(Duration::from_secs(5)).unwrap();
                    std::fs::write(target, b"original admitted update work")
                        .map_err(|error| error.to_string())
                })
                .await
        }),
    ));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "update-actual-owner"
    );
    request.abort();
    assert!(matches!(caller.block_on(request), Err(error) if error.is_cancelled()));
    cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(WORK.available_permits(), 3);
    assert!(!path.exists());
    drop(release);
    until(|| crate::khor_agent::runtime::idle(root.path()) && WORK.available_permits() == 4);
    assert_eq!(
        std::fs::read(path).unwrap(),
        b"original admitted update work"
    );
    close(&rt, root.path(), server);
}

#[test]
fn cancelled_update_queued_in_the_owner_pool_is_discarded_before_any_filesystem_effect() {
    let _serial = SERIAL.lock().unwrap();
    let rt = runtime("update-queued-owner", 1);
    let caller = runtime("update-queued-caller", 1);
    let (root, node, server) = serve(&rt);
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (started, ready) = std::sync::mpsc::channel();
    let occupied = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let path = root.path().join("must-not-start-update");
    let target = path.clone();
    let (gone, cancelled) = std::sync::mpsc::channel();
    let request = caller.spawn(run(
        node,
        "original update timeout",
        Box::pin(async move {
            let _gone = OperationGone(gone);
            Io::current()
                .run(move || {
                    std::fs::write(target, b"late update").map_err(|error| error.to_string())
                })
                .await
        }),
    ));
    until(|| WORK.available_permits() == 3);
    request.abort();
    assert!(matches!(caller.block_on(request), Err(error) if error.is_cancelled()));
    cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    drop(release);
    rt.block_on(occupied).unwrap();
    until(|| WORK.available_permits() == 4 && crate::khor_agent::runtime::idle(root.path()));
    assert!(!path.exists());
    close(&rt, root.path(), server);
}

struct Cleanup {
    root: std::path::PathBuf,
    node: std::sync::Weak<Node>,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        let held = self.node.upgrade().is_some() && !crate::khor_agent::runtime::idle(&self.root);
        std::fs::write(
            self.root.join("discarded-update-result"),
            if held { b"held" } else { b"lost" },
        )
        .unwrap();
    }
}

#[test]
fn discarded_update_result_cleanup_keeps_the_actual_generation_until_drop_finishes() {
    let _serial = SERIAL.lock().unwrap();
    let rt = runtime("update-cleanup-owner", 2);
    let caller = runtime("update-cleanup-caller", 1);
    let (root, node, server) = serve(&rt);
    let weak = Arc::downgrade(&node);
    let target = root.path().to_owned();
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (started, ready) = std::sync::mpsc::channel();
    let (gone, cancelled) = std::sync::mpsc::channel();
    let request = caller.spawn(run(
        node,
        "original update timeout",
        Box::pin(async move {
            let _gone = OperationGone(gone);
            Io::current()
                .run(move || {
                    started.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(5)).unwrap();
                    Ok(Cleanup {
                        root: target,
                        node: weak,
                    })
                })
                .await
        }),
    ));
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    request.abort();
    assert!(matches!(caller.block_on(request), Err(error) if error.is_cancelled()));
    cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(release);
    until(|| crate::khor_agent::runtime::idle(root.path()) && WORK.available_permits() == 4);
    assert_eq!(
        std::fs::read(root.path().join("discarded-update-result")).unwrap(),
        b"held"
    );
    close(&rt, root.path(), server);
}
