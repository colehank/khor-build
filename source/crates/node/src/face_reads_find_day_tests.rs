use super::*;
use khor_core::{DayCell, State};
#[cfg(unix)]
use std::path::PathBuf;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>, crate::SessionId) {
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
        Node::open_hosting(root.path().to_owned(), "find-day-physical-owner", true).unwrap(),
    );
    let id = node
        .open_ephemeral("shell", "sphinx original session")
        .unwrap();
    node.sessions().unwrap();
    let now = crate::live::now_ms();
    let mut day = crate::day::Day::empty(now);
    day.observe(now - 12 * 60_000, [(id.0.clone(), State::Busy)]);
    day.observe(now - 10 * 60_000, Vec::<(String, State)>::new());
    day.observe(now - 5 * 60_000, [(id.0.clone(), State::Idle)]);
    day.save(root.path()).unwrap();
    (root, node, id)
}
fn fence(root: &Path) -> std::fs::File {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    f
}
#[test]
fn named_find_and_day_frames_keep_all_fields_three_marks_and_original_limits() {
    let hit = FindHit {
        kind: "tab".into(),
        id: "actual-tab".into(),
        label: "实验室".into(),
        note: Some("https://fixture.invalid".into()),
    };
    let rows = BTreeMap::from([(
        "shell/fixture".into(),
        vec![
            DayRun {
                mark: DayMark::Word("busy".into()),
                cells: 2,
            },
            DayRun {
                mark: DayMark::Unwatched,
                cells: 3,
            },
            DayRun {
                mark: DayMark::Absent,
                cells: 4,
            },
        ],
    )]);
    for reply in [
        crate::ipc::Reply::FaceFind {
            rows: vec![hit.clone()],
        },
        crate::ipc::Reply::FaceDayStrips { rows: rows.clone() },
    ] {
        let expected = serde_json::to_value(&reply).unwrap();
        let encoded = crate::ipc::encode_reply(&reply).unwrap();
        let actual: crate::ipc::Reply = crate::proto::decode(&encoded).unwrap();
        assert_eq!(serde_json::to_value(actual).unwrap(), expected);
    }
    for op in [
        crate::ipc::Op::FaceFind {
            word: "  SpHiNx  ".into(),
        },
        crate::ipc::Op::FaceDayStrips { cells: u32::MAX },
    ] {
        assert_eq!(op.deadline(), Duration::from_secs(5));
        assert_eq!(
            serde_json::to_value(
                crate::proto::decode::<crate::ipc::Op>(&crate::proto::encode(&op).unwrap())
                    .unwrap()
            )
            .unwrap(),
            serde_json::to_value(&op).unwrap()
        );
    }
    let mut large = hit;
    large.label = "x".repeat(crate::proto::MAX_FRAME);
    let too_large =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceFind { rows: vec![large] }).unwrap();
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&too_large).unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "FIND_DAY_WIRE actual_all_fields=true three_distinct_marks=true original_local_deadline=true old_hops_bytes=true original_frame_limit=true"
    );
}
#[test]
fn supplied_owner_keeps_original_search_roster_and_last_observed_peer_days() {
    let rt = runtime();
    let (root, node, id) = node();
    let told = "a".repeat(64);
    let mute = "b".repeat(64);
    {
        let mut loaded = node.devices_loaded().unwrap();
        loaded.doc.upsert(&told, "sphinx told", &[]).unwrap();
        loaded.doc.upsert(&mute, "sphinx mute", &[]).unwrap();
        loaded.store.flush(&loaded.doc).unwrap();
    }
    let mut row = node
        .sessions()
        .unwrap()
        .into_iter()
        .find(|r| r.session.id == id)
        .unwrap()
        .session;
    row.id = crate::SessionId("shell/on-told".into());
    row.home = crate::device_id_from_hex(&told).unwrap();
    let mut not_listed = row.clone();
    not_listed.id = crate::SessionId("shell/not-on-roster".into());
    node.cache_peer_rows(&told, "sphinx told", &[row.clone(), not_listed])
        .unwrap();
    row.id = crate::SessionId("shell/on-mute".into());
    row.home = crate::device_id_from_hex(&mute).unwrap();
    node.cache_peer_rows(&mute, "sphinx mute", &[row]).unwrap();
    // A cached shell is a candidate until the replicated roster lists it.
    // Seed the original registration instead of asking the query to invent it.
    {
        let mut loaded = node.roster_loaded().unwrap();
        for id in ["shell/on-told", "shell/on-mute"] {
            loaded.doc.put(id, khor_sync::roster::Entry::New).unwrap();
        }
        loaded.store.flush(&loaded.doc).unwrap();
    }
    let now = crate::live::now_ms();
    let mut their_day = crate::day::Day::empty(now - 5 * 60_000);
    their_day.observe(
        now - 5 * 60_000,
        [("shell/on-told".to_owned(), State::Busy)],
    );
    node.cache_peer_day(&told, &their_day.to_wire()).unwrap();
    let original = serde_json::to_value(node.find(" sphinx ").unwrap()).unwrap();
    let _gate = fence(root.path());
    std::fs::remove_file(root.path().join(".khor/roster-upgraded")).unwrap();
    let hits = rt
        .block_on(resident_find(node.clone(), " sphinx ".into()))
        .unwrap();
    assert_eq!(serde_json::to_value(hits).unwrap(), original);
    assert!(root.path().join(".khor/roster-upgraded").exists());
    let rows = rt
        .block_on(resident_day_strips(node.clone(), 1440))
        .unwrap();
    let expected = node.day_strips(1440).unwrap();
    assert!(!expected.contains_key("shell/not-on-roster"));
    assert!(!rows.contains_key("shell/not-on-roster"));
    for (id, runs) in &expected {
        let mapped: Vec<_> = runs
            .iter()
            .map(|run| DayRun {
                mark: match run.cell {
                    DayCell::Word(word) => DayMark::Word(word.key().to_owned()),
                    DayCell::Unwatched => DayMark::Unwatched,
                    DayCell::Absent => DayMark::Absent,
                },
                cells: run.cells,
            })
            .collect();
        assert_eq!(rows[id], mapped);
    }
    assert!(
        rows["shell/on-told"]
            .iter()
            .any(|r| r.mark == DayMark::Word("busy".into()))
    );
    assert_eq!(
        rows["shell/on-told"].last().unwrap().mark,
        DayMark::Unwatched
    );
    assert!(rows["shell/on-told"].last().unwrap().cells >= 5);
    assert!(
        rows["shell/on-mute"]
            .iter()
            .all(|r| r.mark == DayMark::Unwatched)
    );
    for cells in [0, 7, u32::MAX] {
        let rows = rt
            .block_on(resident_day_strips(node.clone(), cells))
            .unwrap();
        assert!(
            rows.values()
                .all(|runs| runs.iter().map(|r| r.cells).sum::<u32>() == cells.clamp(1, 1440))
        );
    }
    eprintln!(
        "FIND_DAY_OWNER actual_constructor_fence=true original_search_and_roster_upgrade=true real_peer_day=true original_busy_then_unwatched_tail=true never_observed_peer_unwatched=true original_resolution_clamp=true"
    );
}
#[test]
fn both_queued_queries_keep_the_original_absolute_deadline_and_restore_waiters() {
    let rt = runtime();
    let (_root, node, _) = node();
    let held = READS.try_acquire_many(READ_SLOTS as u32).unwrap();
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(35),
            resident_find(node.clone(), "sphinx".into())
        ))
        .is_err()
    );
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(35),
            resident_day_strips(node.clone(), 7)
        ))
        .is_err()
    );
    assert_eq!(READS.available_permits(), 0);
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    drop(held);
    assert!(
        !rt.block_on(resident_find(node, "sphinx".into()))
            .unwrap()
            .is_empty()
    );
    assert_eq!(READS.available_permits(), READ_SLOTS);
    eprintln!(
        "FIND_DAY_QUEUED actual_four_seats=true original_deadline=true no_detached_waiters=true all_seats_restored=true"
    );
}

#[cfg(unix)]
fn held_day(root: &Path) -> (PathBuf, Vec<u8>) {
    let path = crate::day::path(root);
    let bytes = std::fs::read(&path).unwrap();
    let backup = path.with_extension("json-fifo-backup");
    std::fs::rename(&path, &backup).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    (backup, bytes)
}
#[cfg(unix)]
fn fifo_writer(path: &Path) -> std::fs::File {
    use std::os::unix::fs::OpenOptionsExt;
    let until = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) => return f,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                assert!(
                    std::time::Instant::now() < until,
                    "actual day-file reader required"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("actual day writer: {e}"),
        }
    }
}
#[cfg(unix)]
#[test]
fn expired_actual_day_read_retains_the_owner_and_physical_seat_until_eof() {
    use std::io::Write;
    let rt = runtime();
    let (root, node, _) = node();
    let weak = Arc::downgrade(&node);
    let (backup, bytes) = held_day(root.path());
    let held = READS.try_acquire_many((READ_SLOTS - 1) as u32).unwrap();
    let caller = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        resident_day_strips(node, 1440),
    ));
    let mut writer = fifo_writer(&crate::day::path(root.path()));
    assert!(rt.block_on(caller).unwrap().is_err());
    assert_eq!(READS.available_permits(), 0);
    assert!(weak.upgrade().is_some());
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    std::fs::rename(backup, crate::day::path(root.path())).unwrap();
    writer.write_all(&bytes).unwrap();
    drop(writer);
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while READS.available_permits() == 0 || weak.upgrade().is_some() {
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
        "FIND_DAY_PHYSICAL actual_day_file_fifo=true caller_expired=true owner_and_physical_permit_retained=true original_file_restored_before_eof=true all_seats_restored=true"
    );
}
#[cfg(unix)]
#[test]
fn standalone_cold_day_read_keeps_its_original_wait_beyond_five_seconds() {
    use std::io::Write;
    let rt = runtime();
    let (root, node, id) = node();
    let original = day_rows(&node, 1440).unwrap();
    let (backup, bytes) = held_day(root.path());
    let path = crate::day::path(root.path());
    let release = std::thread::spawn(move || {
        let mut writer = fifo_writer(&path);
        std::thread::sleep(Duration::from_millis(6100));
        std::fs::rename(backup, path).unwrap();
        writer.write_all(&bytes).unwrap();
    });
    let began = std::time::Instant::now();
    let rows = rt.block_on(day_strips(root.path(), 1440)).unwrap();
    release.join().unwrap();
    assert!(began.elapsed() > Duration::from_secs(5));
    assert_eq!(
        rows[&id.0].iter().map(|r| &r.mark).collect::<Vec<_>>(),
        original[&id.0].iter().map(|r| &r.mark).collect::<Vec<_>>()
    );
    assert_eq!(rows[&id.0].iter().map(|r| r.cells).sum::<u32>(), 1440);
    eprintln!(
        "FIND_DAY_COLD actual_day_file_fifo=true real_wait_exceeds_five_seconds=true original_legacy_wait=true original_history=true"
    );
}
#[test]
fn actual_resident_handoff_owns_find_and_day_queries_under_the_constructor_fence() {
    let rt = runtime();
    let (root, node, id) = node();
    let node = Arc::try_unwrap(node).ok().unwrap();
    let (ready, owner) = tokio::sync::oneshot::channel();
    let serving = rt.spawn(node.serve_with(move |node| {
        let _ = ready.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), owner)
            .await
            .unwrap()
            .unwrap()
    });
    let endpoint = owner.current_ears().unwrap();
    let _gate = fence(root.path());
    let found = rt.block_on(find(root.path(), "sphinx")).unwrap();
    assert!(found.iter().any(|h| h.kind == "session" && h.id == id.0));
    let rows = rt.block_on(day_strips(root.path(), 7)).unwrap();
    assert_eq!(rows[&id.0].iter().map(|r| r.cells).sum::<u32>(), 7);
    assert!(Arc::ptr_eq(&owner.current_ears().unwrap(), &endpoint));
    assert!(!endpoint.is_closed());
    drop(_gate);
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root.path())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(serving).unwrap().unwrap();
    assert!(endpoint.is_closed());
    eprintln!(
        "FIND_DAY_RESIDENT actual_authenticated_handoff=true actual_queries=true same_owner_and_endpoint=true constructor_fenced=true normal_close=true"
    );
}
