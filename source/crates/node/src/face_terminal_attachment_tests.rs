use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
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
    let created = Arc::new(AtomicUsize::new(0));
    let stopped = Arc::new(AtomicUsize::new(0));
    let named = created.clone();
    let retiring = stopped.clone();
    let actual = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .thread_name_fn(move || {
            named.fetch_add(1, Ordering::SeqCst);
            "attachment-business-owner".into()
        })
        .on_thread_stop(move || {
            retiring.fetch_add(1, Ordering::SeqCst);
        })
        .enable_all()
        .build()
        .unwrap();
    let (root, node, server) = serve(&actual);
    let selected = Resident::new(&node).unwrap();
    let closed = Resident::new(&node).unwrap();
    let pointer = Arc::as_ptr(&node) as usize;
    until(|| crate::khor_agent::runtime::idle(root.path()));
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
    let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = observed.clone();
    let named = created.clone();
    let retiring = stopped.clone();
    let (done, answer) = mpsc::channel();
    let face = std::thread::spawn(move || {
        let result = selected.request("FaceChatRoute", move |node| {
            record.lock().unwrap().push((
                Arc::as_ptr(&node) as usize,
                std::thread::current().name().unwrap().to_owned(),
                named.load(Ordering::SeqCst),
                retiring.load(Ordering::SeqCst),
            ));
            Box::pin(async { Ok(()) })
        });
        let _ = done.send(result);
    });
    until(|| !crate::khor_agent::runtime::idle(root.path()));
    actual.shutdown_timeout(Duration::from_millis(100));
    assert!(observed.lock().unwrap().is_empty());
    // Timeout return does not mean the deliberately blocked workers stopped.
    // A queued request may finish on its original owner as they are released.
    drop(releases);
    let queued = answer.recv_timeout(Duration::from_secs(5)).unwrap();
    face.join().unwrap();
    until(|| stopped.load(Ordering::SeqCst) == created.load(Ordering::SeqCst));
    assert!(created.load(Ordering::SeqCst) >= 2);
    let calls = observed.lock().unwrap();
    assert!(calls.len() <= 1);
    if queued.is_ok() {
        assert_eq!(calls.len(), 1);
    }
    for (actual_pointer, thread, created_before, stopped_before) in calls.iter() {
        assert_eq!(*actual_pointer, pointer);
        assert_eq!(thread.as_str(), "attachment-business-owner");
        assert!(stopped_before < created_before);
    }
    // Once every real runtime thread retired, even a retained resident must
    // refuse without polling the supplied operation or constructing an owner.
    let called = Arc::new(AtomicBool::new(false));
    let mark = called.clone();
    assert!(
        closed
            .request("FaceChatRoute", move |_| {
                mark.store(true, Ordering::Release);
                Box::pin(async { Ok(()) })
            })
            .is_err()
    );
    assert!(!called.load(Ordering::Acquire));
    eprintln!(
        "ATTACHMENT_RUNTIME_SHUTDOWN created={} stopped={} queued_calls={} queued_ok={} closed_rejected_without_work=true",
        created.load(Ordering::SeqCst),
        stopped.load(Ordering::SeqCst),
        calls.len(),
        queued.is_ok()
    );
    drop(server);
    drop(node);
}
