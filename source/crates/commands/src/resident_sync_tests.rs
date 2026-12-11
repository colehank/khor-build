//! A published resident can answer while its ordinary store cannot be opened.
use super::execution;
use khor_node::{ipc, proto};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "khor-resident-sync-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        // An ordinary constructor must refuse this gate, preserving its bytes.
        fs::create_dir_all(path.join(".khor/doc-transfer-state/gate")).unwrap();
        Self(path)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    fn visit(root: &Path, path: &Path, rows: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
        let metadata = fs::symlink_metadata(path).unwrap();
        assert!(!metadata.file_type().is_symlink());
        rows.push((
            path.strip_prefix(root).unwrap().to_owned(),
            metadata.is_file().then(|| fs::read(path).unwrap()),
        ));
        if metadata.is_dir() {
            for entry in fs::read_dir(path).unwrap() {
                visit(root, &entry.unwrap().path(), rows);
            }
        }
    }
    let mut rows = Vec::new();
    visit(root, root, &mut rows);
    rows.sort();
    rows
}

fn exercise(reply: Option<ipc::Reply>) -> (execution::CommandOutcome, usize) {
    let root = Root::new();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        serde_json::json!({
            "id": "sync-fixture", "pid": std::process::id(), "addrs": [],
            "ipc_port": listener.local_addr().unwrap().port(),
            "ipc_cookie": "resident-sync-fixture"
        })
        .to_string(),
    )
    .unwrap();
    let before = snapshot(&root.0);
    let resident = thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(5);
        let mut requests = 0;
        let mut reply = reply;
        while Instant::now() < end {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut bytes = Vec::new();
                    (&mut stream)
                        .take(1024 * 1024)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    let request: ipc::Handoff = proto::decode(&bytes).unwrap();
                    assert_eq!(request.cookie, "resident-sync-fixture");
                    assert!(matches!(request.op, ipc::Op::SyncNow));
                    requests += 1;
                    if let Some(reply) = reply.take() {
                        stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
                    }
                    drop(stream);
                    let until = Instant::now() + Duration::from_millis(150);
                    while Instant::now() < until {
                        match listener.accept() {
                            Ok(_) => requests += 1,
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(error) => panic!("{error}"),
                        }
                    }
                    return requests;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        }
        requests
    });
    let outcome = execution::execute(&root.0, &["sync".into()], None);
    let requests = resident.join().unwrap();
    std::println!("RESIDENT_SYNC_RESULT requests={requests} outcome={outcome:?}");
    assert_eq!(
        snapshot(&root.0),
        before,
        "resident sync must not initialize or repair a second node"
    );
    (outcome, requests)
}

#[test]
fn published_resident_sync_precedes_ordinary_store_construction() {
    let (outcome, requests) = exercise(Some(ipc::Reply::Synced {
        outcomes: vec![("peer".into(), Ok("fixture-resident-round".into()))],
    }));
    assert_eq!(requests, 1);
    assert_eq!(outcome.exit_code, 0, "{outcome:?}");
    assert!(outcome.error.is_none());
    assert!(outcome.stdout.contains("peer: fixture-resident-round"));
}

#[test]
fn refused_resident_sync_does_not_construct_a_fallback_node() {
    let (outcome, requests) = exercise(Some(ipc::Reply::Refused {
        why: "fixture-resident-refused".into(),
    }));
    assert_eq!(requests, 1);
    assert_eq!(outcome.exit_code, 1);
    assert_eq!(outcome.error.as_deref(), Some("fixture-resident-refused"));
}

#[test]
fn lost_resident_sync_reply_is_not_replayed_or_reinitialized() {
    let (outcome, requests) = exercise(None);
    assert_eq!(requests, 1);
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.error.is_some());
}
