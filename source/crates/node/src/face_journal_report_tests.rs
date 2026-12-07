use super::*;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Arc::new(
        Node::open_hosting(root.path().to_owned(), "journal-report-owner", false).unwrap(),
    );
    (root, node)
}

#[test]
fn report_path_wire_is_bounded_and_preserves_the_original_frame_limit() {
    let path = "/fixture/.khor/reports/connections-20261130-000000.txt";
    let bytes = ipc::encode_reply(&ipc::Reply::FaceJournalReport { path: path.into() }).unwrap();
    let ipc::Reply::FaceJournalReport { path: decoded } = crate::proto::decode(&bytes).unwrap()
    else {
        panic!("report reply type changed")
    };
    assert_eq!(decoded, path);
    let bytes = ipc::encode_reply(&ipc::Reply::FaceJournalReport {
        path: "x".repeat(crate::proto::MAX_FRAME),
    })
    .unwrap();
    assert!(matches!(
        crate::proto::decode::<ipc::Reply>(&bytes).unwrap(),
        ipc::Reply::FaceReadTooLarge
    ));
    eprintln!(
        "JOURNAL_REPORT_WIRE actual_round_trip=true original_frame_limit=true bounded_encoder=true"
    );
}
#[test]
fn the_existing_owner_exports_with_the_os_constructor_fence_held() {
    let rt = runtime();
    let (root, node) = node();
    let key = std::fs::read(root.path().join(".khor/identity.key")).unwrap();
    let journal = crate::journal::Journal::open(root.path());
    journal.note(None, crate::journal::What::Started);
    assert!(journal.flush(std::time::Duration::from_secs(2)));
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    assert!(matches!(
        probe.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let path = PathBuf::from(rt.block_on(resident(node, u64::MAX)).unwrap());
    assert_eq!(path.parent().unwrap(), root.path().join(".khor/reports"));
    assert!(!std::fs::read_to_string(path).unwrap().is_empty());
    assert!(std::fs::read(root.path().join(".khor/identity.key")).unwrap() == key);
    eprintln!(
        "JOURNAL_REPORT_GATE actual_os_fence=true actual_report_written=true original_owner_and_identity=true"
    );
}
#[test]
fn an_expired_export_never_admits_or_writes_a_report() {
    let rt = runtime();
    let (root, node) = node();
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now(),
            resident(node, 1)
        ))
        .is_err()
    );
    assert!(!root.path().join(".khor/reports").exists());
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "JOURNAL_REPORT_EXPIRED original_deadline=true no_physical_admission=true no_report_written=true"
    );
}

#[test]
fn cancelling_real_queued_exports_restores_waiters_and_never_writes_later() {
    use std::{
        future::{Future, poll_fn},
        task::Poll,
    };
    let rt = runtime();
    let (cancelled_root, cancelled_node) = node();
    let (other_root, other_node) = node();
    let before = std::fs::read(cancelled_root.path().join(".khor/identity.key")).unwrap();
    rt.block_on(async {
        let active = WORK.acquire().await.unwrap();
        let mut queued = Vec::new();
        for _ in 0..8 {
            let mut future = Box::pin(resident(cancelled_node.clone(), 1));
            assert!(matches!(
                poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx))).await,
                Poll::Pending
            ));
            queued.push(future);
        }
        assert_eq!(WAITING.available_permits(), 0);
        assert_eq!(
            resident(cancelled_node.clone(), 1).await.unwrap_err(),
            khor_catalog::msg::storage_io_busy()
        );
        drop(queued);
        assert_eq!(WAITING.available_permits(), 8);
        drop(active);
        let path = PathBuf::from(resident(other_node, 1).await.unwrap());
        assert_eq!(
            path.parent().unwrap(),
            other_root.path().join(".khor/reports")
        );
        assert!(path.is_file());
    });
    assert!(!cancelled_root.path().join(".khor/reports").exists());
    assert!(std::fs::read(cancelled_root.path().join(".khor/identity.key")).unwrap() == before);
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "JOURNAL_REPORT_CANCEL eight_actual_waiters=true ninth_busy=true queued_cancel_restores_seats=true other_owner_exports=true no_late_report_or_identity_change=true"
    );
}
#[cfg(target_os = "linux")]
#[test]
fn a_real_blocked_export_keeps_its_owner_and_seat_until_eof_and_file_write() {
    use std::{io::Write, os::unix::fs::OpenOptionsExt, time::Duration};
    let rt = runtime();
    let (root, node) = node();
    let dir = crate::journal::dir(root.path());
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("here.jsonl");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let caller = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        resident(node, 1),
    ));
    let until = std::time::Instant::now() + Duration::from_secs(3);
    let mut writer = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&fifo)
        {
            Ok(writer) => break writer,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                assert!(
                    std::time::Instant::now() < until,
                    "actual FIFO reader required"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("opening actual report FIFO writer: {e}"),
        }
    };
    // The real open reader still blocks on this inode until writer EOF. Unlink
    // prevents the original report's later verdict scan from opening a second
    // FIFO; it neither releases this physical read nor substitutes its data.
    std::fs::remove_file(&fifo).unwrap();
    let error = rt.block_on(caller).unwrap().unwrap_err();
    assert!(error.contains(&khor_catalog::msg::journal_report_unconfirmed("")));
    assert_eq!(WORK.available_permits(), 0);
    assert!(!root.path().join(".khor/reports").exists());
    let entry = crate::journal::Entry {
        at: crate::now_ms(),
        peer: None,
        what: crate::journal::What::Started,
    };
    writer
        .write_all(&serde_json::to_vec(&entry).unwrap())
        .unwrap();
    writer.write_all(b"\n").unwrap();
    drop(writer);
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while WORK.available_permits() == 0 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
    let reports = std::fs::read_dir(root.path().join(".khor/reports"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(reports.len(), 1);
    assert!(!std::fs::read_to_string(&reports[0]).unwrap().is_empty());
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "JOURNAL_REPORT_FIFO actual_fifo_reader=true caller_unconfirmed=true physical_permit_retained=true released_after_eof_and_report_write=true"
    );
}
