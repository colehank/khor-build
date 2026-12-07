use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[test]
fn a_plain_face_worker_dispatches_the_original_request_on_the_actual_node_runtime_and_generation() {
    let actual = runtime("attachment-business-owner", 2);
    let (root, node, server) = serve(&actual);
    let selected = Resident::new(&node).unwrap();
    let pointer = Arc::as_ptr(&node) as usize;
    let result = std::thread::spawn(move || {
        selected.request("FaceChatRoute", |node| {
            Box::pin(async move {
                let current = std::thread::current().name().unwrap().to_owned();
                let (send, receive) = tokio::sync::oneshot::channel();
                tokio::runtime::Handle::current().spawn(async move {
                    let _ = send.send(std::thread::current().name().unwrap().to_owned());
                });
                let nested = receive
                    .await
                    .map_err(|error| Rejoin::Gone(error.to_string()))?;
                Ok((
                    current,
                    nested,
                    Arc::as_ptr(&node) as usize,
                    !crate::khor_agent::runtime::idle(node.root()),
                ))
            })
        })
    })
    .join()
    .unwrap()
    .unwrap();
    assert_eq!(
        result,
        (
            "attachment-business-owner".into(),
            "attachment-business-owner".into(),
            pointer,
            true
        )
    );
    close(&actual, root.path(), server);
}

#[test]
fn a_retired_resident_refuses_work_before_and_after_its_callers_node_reference_is_released() {
    let actual = runtime("attachment-business-owner", 2);
    let (root, node, server) = serve(&actual);
    let selected = Resident::new(&node).unwrap();
    let identity = std::fs::read(root.path().join(".khor/identity.key")).unwrap();
    close(&actual, root.path(), server);
    let called = Arc::new(AtomicBool::new(false));
    let mut retained = Some(node);
    for gone in [false, true] {
        if gone {
            drop(retained.take());
        }
        let marker = called.clone();
        let result = selected.request("FaceChatRoute", move |_| {
            marker.store(true, Ordering::Release);
            Box::pin(async { Ok(()) })
        });
        assert!(result.is_err());
        assert!(!called.load(Ordering::Acquire));
    }
    assert_eq!(
        std::fs::read(root.path().join(".khor/identity.key")).unwrap(),
        identity
    );
}

#[test]
fn shutting_down_the_actual_runtime_drops_an_unpolled_request_and_wakes_its_blocking_face() {
    let actual = runtime("attachment-business-owner", 2);
    let (root, node, server) = serve(&actual);
    let selected = Resident::new(&node).unwrap();
    let mut releases = Vec::new();
    for _ in 0..2 {
        let (send, receive) = mpsc::channel::<()>();
        let (began, started) = mpsc::channel();
        actual.spawn(async move {
            let _ = began.send(());
            let _ = receive.recv_timeout(Duration::from_secs(15));
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        releases.push(send);
    }
    let called = Arc::new(AtomicBool::new(false));
    let mark = called.clone();
    let (done, answer) = mpsc::channel();
    let face = std::thread::spawn(move || {
        let result = selected.request("FaceChatRoute", move |_| {
            mark.store(true, Ordering::Release);
            Box::pin(async { Ok(()) })
        });
        let _ = done.send(result);
    });
    until(|| !crate::khor_agent::runtime::idle(root.path()));
    actual.shutdown_timeout(Duration::from_millis(100));
    drop(releases);
    assert!(
        answer
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_err()
    );
    face.join().unwrap();
    assert!(!called.load(Ordering::Acquire));
    drop(server);
    drop(node);
}
