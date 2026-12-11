//! Controlled local sockets verify admission, complete replies and physical observation.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn publish(root: &std::path::Path, port: u16, changed: bool) {
    std::fs::write(root.join(".khor/endpoint.json"), serde_json::json!({"id":if changed {"08".repeat(32)}else{"09".repeat(32)},"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":"takeover-fixture-cookie","ipc_max_version":2,"face_takeover":true}).to_string()).unwrap();
}
fn request() -> Request {
    Request {
        id: crate::SessionId("shell/controlled-takeover".into()),
        terminal: true,
    }
}
async fn payload(stream: &mut tokio::net::TcpStream) -> (Request, Option<tokio::time::Instant>) {
    let received = ipc::lease::read(stream).await.unwrap();
    assert_eq!(received.handoff.cookie, "takeover-fixture-cookie");
    let ipc::Op::FaceTakeover { request } = received.handoff.op else {
        panic!("wrong takeover operation")
    };
    assert!(request.terminal);
    assert_eq!(request.id.0, "shell/controlled-takeover");
    (request, received.by)
}
fn restore(root: &std::path::Path, publication: &[u8]) {
    std::fs::write(root.join(".khor/endpoint.json"), publication).unwrap();
}

#[test]
fn wrong_cookie_missing_or_expired_admission_never_starts_a_conversion() {
    let actual = runtime("takeover-transport-node", 8);
    let (root, node, server) = serve(&actual);
    let publication = std::fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    for mode in 0..3 {
        let listener = actual
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        publish(root.path(), listener.local_addr().unwrap().port(), false);
        let called = Arc::new(AtomicBool::new(false));
        let mark = called.clone();
        let node = node.clone();
        let serving = actual.spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (request, by) = payload(&mut stream).await;
            let by = match mode {
                1 => None,
                2 => Some(tokio::time::Instant::now() - Duration::from_millis(1)),
                _ => by,
            };
            serve_with(node, stream, request, mode != 0, by, move |node, _| {
                mark.store(true, Ordering::Release);
                super::super::begin(node.clone(), |_| Ok(()))
            })
            .await
        });
        let result = on_published(root.path(), request());
        actual.block_on(serving).unwrap().unwrap();
        assert!(result.is_err());
        assert!(!called.load(Ordering::Acquire));
    }
    restore(root.path(), &publication);
    close(&actual, root.path(), server);
}

#[test]
fn progress_keeps_the_original_completion_after_far_without_switching_to_a_new_endpoint() {
    let actual = runtime("takeover-transport-node", 8);
    let (root, node, server) = serve(&actual);
    let publication = std::fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    let listener = actual
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    publish(root.path(), listener.local_addr().unwrap().port(), false);
    let replacement = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    let (began, started) = std::sync::mpsc::channel();
    let count = Arc::new(AtomicUsize::new(0));
    let mark = count.clone();
    let owner = node.clone();
    let serving = actual.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let (request, by) = payload(&mut stream).await;
        mark.fetch_add(1, Ordering::AcqRel);
        serve_with(owner, stream, request, true, by, move |node, _| {
            super::super::begin(node.clone(), move |_| {
                began.send(()).unwrap();
                std::thread::sleep(ipc::DEADLINE_FAR + Duration::from_secs(1));
                Ok(())
            })
        })
        .await
    });
    let path = root.path().to_path_buf();
    let now = std::time::Instant::now();
    let client = std::thread::spawn(move || on_published(&path, request()));
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    publish(root.path(), replacement.local_addr().unwrap().port(), true);
    client.join().unwrap().unwrap();
    actual.block_on(serving).unwrap().unwrap();
    assert!(now.elapsed() >= ipc::DEADLINE_FAR);
    assert_eq!(count.load(Ordering::Acquire), 1);
    assert!(replacement.accept().is_err());
    assert_eq!(crate::agent_open::STARTS.available_permits(), 4);
    restore(root.path(), &publication);
    close(&actual, root.path(), server);
}

#[test]
fn a_lost_reply_is_not_replayed_and_does_not_release_the_actual_physical_conversion() {
    let actual = runtime("takeover-transport-node", 8);
    let (root, node, server) = serve(&actual);
    let publication = std::fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    let listener = actual
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    publish(root.path(), listener.local_addr().unwrap().port(), false);
    let replacement = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    let (release, wait) = std::sync::mpsc::channel();
    let (began, started) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel();
    let owner = node.clone();
    let replaced_root = root.path().to_path_buf();
    let port = replacement.local_addr().unwrap().port();
    let serving = actual.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let (_request, _by) = payload(&mut stream).await;
        let completion = super::super::begin(owner, move |_| {
            began.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(15)).unwrap();
            done.send(()).unwrap();
            Ok(())
        })
        .unwrap();
        stream.write_all(MAGIC).await.unwrap();
        stream.write_u8(READY).await.unwrap();
        publish(&replaced_root, port, true);
        drop(completion);
        drop(stream);
    });
    let result = on_published(root.path(), request());
    actual.block_on(serving).unwrap();
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let pending = khor_catalog::msg::storage_io_write_pending().to_string();
    assert!(result.unwrap_err().contains(pending.as_str()));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(crate::agent_open::STARTS.available_permits(), 3);
    assert!(replacement.accept().is_err());
    let _ = release.send(());
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    until(|| crate::agent_open::STARTS.available_permits() == 4);
    restore(root.path(), &publication);
    close(&actual, root.path(), server);
}

#[test]
fn wrong_typed_truncated_or_extended_replies_never_confirm_or_replay_a_conversion() {
    for mode in 0..3 {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".khor")).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        publish(root.path(), listener.local_addr().unwrap().port(), false);
        let replacement = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        replacement.set_nonblocking(true).unwrap();
        let path = root.path().to_path_buf();
        let port = replacement.local_addr().unwrap().port();
        let serving = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(ipc::DEADLINE_LOCAL)).unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let len = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(len <= crate::proto::MAX_FRAME);
            let mut bytes = vec![0; len];
            stream.read_exact(&mut bytes).unwrap();
            let handoff: ipc::Handoff = crate::proto::decode(&bytes).unwrap();
            assert!(matches!(handoff.op, ipc::Op::FaceTakeover { .. }));
            publish(&path, port, true);
            stream.write_all(MAGIC).unwrap();
            stream.write_all(&[READY, FINAL]).unwrap();
            let mut bytes = Vec::new();
            codec::write(
                &if mode == 0 {
                    ipc::Reply::FaceChatFiles { paths: vec![] }
                } else {
                    ipc::Reply::FaceTakeover
                },
                &mut bytes,
            )
            .unwrap();
            if mode == 1 {
                bytes.truncate(bytes.len() - 4);
            }
            if mode == 2 {
                bytes.push(7);
            }
            stream.write_all(&bytes).unwrap();
        });
        let result = on_published(root.path(), request());
        serving.join().unwrap();
        let pending = khor_catalog::msg::storage_io_write_pending().to_string();
        assert!(result.unwrap_err().contains(pending.as_str()));
        assert!(replacement.accept().is_err());
        assert!(!root.path().join(".khor/identity.key").exists());
    }
}
