//! Whole-file writes use the chosen Node; completed app-cache originals do not.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant},
};

fn fence(owner: &Served<'_>, remove: bool) -> fs::File {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(owner.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    let by = Instant::now() + Duration::from_secs(8);
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("constructor fence: {e}"),
        }
    }
    assert!(khor_node::Node::try_open(owner.root.0.clone()).is_err());
    if remove {
        fs::remove_file(owner.root.0.join(".khor/endpoint.json")).unwrap();
    }
    file
}

async fn controls(client: &Client, owner: &Served<'_>) {
    let path = owner.root.0.join("original-save.txt");
    let first = client
        .write_text("", path.to_str().unwrap(), "", "original text\n照片".into())
        .await
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), "original text\n照片".as_bytes());
    assert_eq!(
        first.digest,
        khor_node::files::digest("original text\n照片".as_bytes())
    );
    assert!(first.at_ms > 0);
    assert!(
        client
            .write_text("", path.to_str().unwrap(), "", "stale body".into())
            .await
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), "original text\n照片".as_bytes());
    let next = client
        .write_text(
            "",
            path.to_str().unwrap(),
            &first.digest,
            "next text".into(),
        )
        .await
        .unwrap();
    assert_eq!(next.digest, khor_node::files::digest(b"next text"));
    assert_eq!(fs::read(&path).unwrap(), b"next text");
    assert!(
        client
            .write_text("", "relative", "", "invalid".into())
            .await
            .is_err()
    );
}

#[test]
fn owned_saves_keep_the_actual_node_without_publication_and_preserve_original_conflicts() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "save-owned");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let gate = fence(&owner, true);
    rt.block_on(controls(&owner.client, &owner));
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}

#[test]
fn external_saves_use_the_real_streamed_body_and_keep_the_full_text_beyond_a_control_frame() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "save-external");
    let client = fixture::external(&owner.root);
    let gate = fence(&owner, false);
    rt.block_on(controls(&client, &owner));
    let path = owner.root.0.join("beyond-control-frame.txt");
    let text = "x".repeat(khor_node::proto::MAX_FRAME + 65536);
    let digest = khor_node::files::digest(text.as_bytes());
    let receipt = rt
        .block_on(client.write_text("", path.to_str().unwrap(), "", text))
        .unwrap();
    assert_eq!(receipt.digest, digest);
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        (khor_node::proto::MAX_FRAME + 65536) as u64
    );
    assert_eq!(khor_node::files::digest(&fs::read(path).unwrap()), digest);
    drop(gate);
}

#[test]
fn unready_absent_and_old_capability_saves_never_initialize_a_second_identity_or_write() {
    let rt = runtime();
    for state in [
        "starting",
        "stopped",
        "failed",
        "external",
        "old-capability",
    ] {
        let root = fixture::Scratch::new(state);
        root.no_relays();
        let path = root.0.join("original.txt");
        fs::write(&path, b"original").unwrap();
        let (client, startup) = Client::starting(root.0.clone());
        let listener = if state == "old-capability" {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-old-save","ipc_max_version":2,"file_save_stream":false}).to_string()).unwrap();
            Some(listener)
        } else {
            None
        };
        match state {
            "stopped" => startup.finished(Ok(())),
            "failed" => startup.finished(Err("fixture failed".into())),
            "external" | "old-capability" => startup.external_ready(),
            _ => {}
        }
        assert!(
            rt.block_on(client.write_text(
                "",
                path.to_str().unwrap(),
                &khor_node::files::digest(b"original"),
                "late text".into()
            ))
            .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), b"original");
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
        if let Some(listener) = listener {
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
    }
}

#[test]
fn a_retired_save_client_keeps_the_original_file_and_does_not_follow_a_new_publication() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "save-retired");
    let path = owner.root.0.join("retained.txt");
    fs::write(&path, b"original").unwrap();
    owner.close();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-replacement-save","ipc_max_version":2,"file_save_stream":true}).to_string()).unwrap();
    assert!(
        rt.block_on(owner.client.write_text(
            "",
            path.to_str().unwrap(),
            &khor_node::files::digest(b"original"),
            "late".into()
        ))
        .is_err()
    );
    assert_eq!(fs::read(path).unwrap(), b"original");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn accepted_body_with_a_lost_or_wrong_reply_remains_unconfirmed_and_is_never_replayed() {
    use std::io::{Read, Write};
    let rt = runtime();
    for wrong_kind in [false, true] {
        let root = fixture::Scratch::new("save-unconfirmed");
        root.no_relays();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-save-reply","ipc_max_version":2,"file_save_stream":true}).to_string()).unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let by = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < by);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("save listener: {e}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(count < 65536);
            let mut bytes = vec![0; count];
            stream.read_exact(&mut bytes).unwrap();
            let request: khor_node::ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "fixture-only-save-reply");
            let khor_node::ipc::Op::SaveFile { save } = request.op else {
                panic!("original SaveFile operation")
            };
            let save = serde_json::to_value(save).unwrap();
            assert_eq!(save["machine"], "original-machine");
            assert_eq!(save["path"], "/original/path.txt");
            assert_eq!(save["was"], "original-version");
            assert_eq!(
                save["bytes"].as_u64().unwrap(),
                b"original body".len() as u64
            );
            stream.write_all(&[1]).unwrap(); // Original SAVE_BODY_READY, before any body bytes.
            let bytes = usize::try_from(save["bytes"].as_u64().unwrap()).unwrap();
            let mut body = vec![0; bytes];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(body, b"original body");
            if wrong_kind {
                stream
                    .write_all(
                        &khor_node::proto::encode(&khor_node::ipc::Reply::FaceRecents {
                            rows: vec![],
                        })
                        .unwrap(),
                    )
                    .unwrap();
            }
            drop(stream);
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        });
        let client = fixture::external(&root);
        let why = rt
            .block_on(client.write_text(
                "original-machine",
                "/original/path.txt",
                "original-version",
                "original body".into(),
            ))
            .unwrap_err();
        assert!(why.starts_with("KHOR_FILE_SAVE_UNCONFIRMED\n"));
        done.send(()).unwrap();
        worker.join().unwrap();
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
    }
}

#[test]
fn completed_cache_originals_keep_their_own_lease_across_every_node_startup_state() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let rt = runtime();
    for state in ["starting", "stopped", "failed", "external"] {
        let root = fixture::Scratch::new(state);
        let (client, startup) = Client::starting(root.0.clone());
        match state {
            "stopped" => startup.finished(Ok(())),
            "failed" => startup.finished(Err("fixture failed".into())),
            "external" => startup.external_ready(),
            _ => {}
        }
        let id = "completed-original";
        let body = b"completed cache bytes";
        khor_gui_core::file_handoff::upload::begin(&root.0, id, "original.txt").unwrap();
        khor_gui_core::file_handoff::upload::append(&root.0, id, 0, &STANDARD.encode(body))
            .unwrap();
        assert!(rt.block_on(client.file_handoff_ready(id)).is_err());
        khor_gui_core::file_handoff::upload::finish(&root.0, id, body.len() as u64).unwrap();
        let ready = rt.block_on(client.file_handoff_ready(id)).unwrap();
        assert_eq!(fs::read(ready.path()).unwrap(), body);
        assert!(!ready.is_cancelled());
        khor_gui_core::file_handoff::cancel(&root.0, id).unwrap();
        assert!(ready.is_cancelled());
        assert!(ready.path().is_file());
        assert!(rt.block_on(client.file_handoff_ready(id)).is_err());
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
        // This is the cache/lease boundary, not an OS opener or installed Busy run.
        drop(ready);
    }
}
