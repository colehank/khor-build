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
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "journal-owner", false).unwrap());
    (root, node)
}

#[test]
fn formatted_journal_wire_preserves_rows_and_the_original_frame_limit() {
    let row = crate::journal::Line {
        at: 7,
        when: "01:02:03".into(),
        peer: Some("public-peer-id".into()),
        machine: "current-alias".into(),
        text: "connection event".into(),
        trouble: true,
    };
    let bytes = crate::ipc::encode_reply(&crate::ipc::Reply::FaceJournal {
        rows: vec![row.clone()],
    })
    .unwrap();
    let crate::ipc::Reply::FaceJournal { rows } = crate::proto::decode(&bytes).unwrap() else {
        panic!("journal reply type changed")
    };
    assert_eq!(rows, vec![row.clone()]);
    let mut large = row;
    large.text = "x".repeat(crate::proto::MAX_FRAME);
    let bytes =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceJournal { rows: vec![large] }).unwrap();
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&bytes).unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    eprintln!("JOURNAL_WIRE actual_round_trip=true original_frame_limit=true bounded_encoder=true");
}

#[test]
fn original_journal_and_formatting_remain_readable_with_the_os_trust_gate_held() {
    let rt = runtime();
    let (root, node) = node();
    let journal = crate::journal::Journal::open(root.path());
    journal.note(None, crate::journal::What::Started);
    journal.note(Some("aaaaaaaa"), crate::journal::What::Departed);
    assert!(journal.flush(Duration::from_secs(2)));
    let expected = node.journal(Some("aaaaaaaa"), u64::MAX);
    assert_eq!(expected.len(), 2);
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
    assert_eq!(
        rt.block_on(resident_journal(node, "aaaaaaaa".into(), u64::MAX))
            .unwrap(),
        expected
    );
    eprintln!(
        "JOURNAL_GATE actual_os_fence=true original_files_and_format=true supplied_owner=true"
    );
}

#[test]
fn an_already_expired_journal_does_not_start_or_wait_for_a_disk_read() {
    let rt = runtime();
    let (_root, node) = node();
    let before = READS.available_permits();
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now(),
            resident_journal(node, "aaaaaaaa".into(), 1),
        ))
        .is_err()
    );
    assert_eq!(READS.available_permits(), before);
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    eprintln!(
        "JOURNAL_EXPIRED original_deadline=true no_physical_admission=true no_queued_request=true"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_real_fifo_read_keeps_its_physical_permit_after_the_reader_times_out() {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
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
    let held = rt.block_on(async {
        let mut held = Vec::new();
        for _ in 0..READ_SLOTS - 1 {
            held.push(READS.acquire().await.unwrap());
        }
        held
    });
    let caller = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        resident_journal(node, "aaaaaaaa".into(), 1),
    ));
    // O_NONBLOCK succeeds only when the real filesystem reader has reached
    // this FIFO. Keeping this writer open holds its read until actual EOF.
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
                    "actual FIFO read required"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("opening actual FIFO writer: {e}"),
        }
    };
    assert!(rt.block_on(caller).unwrap().is_err());
    assert_eq!(READS.available_permits(), 0);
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
            while READS.available_permits() == 0 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
    assert_eq!(READS.available_permits(), 1);
    drop(held);
    assert_eq!(READS.available_permits(), READ_SLOTS);
    eprintln!(
        "JOURNAL_FIFO actual_fifo_open=true caller_deadline=true physical_permit_retained=true released_only_after_eof=true"
    );
}
