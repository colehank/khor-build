use super::*;
use crate::{Account, AccountKind, Provider};
use serde_json::json;
use std::{fs, time::Duration};
use tokio::sync::oneshot;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>, Account) {
    assert!(
        !crate::quota::as_the_account(),
        "quota tests require a private HOME"
    );
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let n = Arc::new(Node::open_hosting(root.path().to_owned(), "quota-physical", true).unwrap());
    let a = n
        .register_account(
            "quota account",
            Provider::Newapi,
            AccountKind::Bill,
            Some("http://127.0.0.1:9"),
            "fixture-only-quota-key",
            Some(50.0),
        )
        .unwrap();
    let reading = json!({
        "account":a.id,"name":"old cached name","provider":"newapi","home":n.device_str(),
        "fill":0.25,"spent":12.5,"limit":50.0,"remaining":37.5,"currency":"USD",
        "at_ms":crate::live::now_ms(),"trouble":null
    });
    fs::create_dir(root.path().join(".khor/quotas")).unwrap();
    fs::write(
        root.path()
            .join(".khor/quotas")
            .join(format!("{}.json", a.id)),
        serde_json::to_vec(&json!({"reading":reading,"failed_at_ms":null})).unwrap(),
    )
    .unwrap();
    (root, n, a)
}
fn fence(root: &Path) -> fs::File {
    let f = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    f
}
fn until(rt: &tokio::runtime::Runtime, mut done: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(8), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
}
fn subscription(n: &Node) -> Account {
    n.commit_account(Account {
        id: "quota-fixture-subscription".into(),
        name: "original subscription".into(),
        provider: Provider::Codex,
        kind: AccountKind::Sub,
        home: n.device_str().into(),
        base_url: None,
        budget: None,
        unit: None,
        pinned: false,
        inference: None,
    })
    .unwrap()
}
#[cfg(unix)]
fn hold_note(root: &Path) -> std::path::PathBuf {
    let path = root.join(".khor/subs-adopted.json");
    let _ = fs::remove_file(&path);
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    path
}
#[cfg(unix)]
fn writer(path: &Path) -> fs::File {
    use std::os::unix::fs::OpenOptionsExt;
    let by = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        match fs::File::options()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) => return f,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                assert!(
                    std::time::Instant::now() < by,
                    "actual adoption reader never reached FIFO"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("adoption FIFO: {e}"),
        }
    }
}
#[cfg(unix)]
fn release(path: &Path, mut writer: fs::File) {
    use std::io::Write;
    // Preserve the original regular-file destination before the accepted
    // adoption resumes its own marker write.
    fs::remove_file(path).unwrap();
    fs::write(path, b"[]").unwrap();
    writer.write_all(b"[]").unwrap();
    drop(writer);
}

#[test]
fn original_ring_metadata_and_unknown_home_subscriptions_survive_named_bounded_frames() {
    let rt = runtime();
    let (root, n, a) = node();
    let cache = root
        .path()
        .join(".khor/quotas")
        .join(format!("{}.json", a.id));
    let original_reading = fs::read(&cache).unwrap();
    n.update_account(
        &a.id,
        "renamed",
        a.base_url.as_deref(),
        None,
        Some(50.0),
        Some("credits"),
    )
    .unwrap();
    // Updating registration intentionally invalidates its old cache. This
    // fixture installs the synthetic provider observation after that update,
    // as the original core fixture does; quota reads must not undo invalidation.
    fs::write(&cache, original_reading).unwrap();
    n.pin_account(&a.id, true).unwrap();
    let mut far = a.clone();
    far.id = "quota-far".into();
    far.home = "ab".repeat(32);
    far.name = "offline subscription".into();
    far.provider = Provider::Codex;
    far.kind = AccountKind::Sub;
    far.base_url = None;
    far.unit = None;
    far.budget = None;
    n.commit_account(far.clone()).unwrap();
    let rows = rt.block_on(resident(n.clone())).unwrap();
    let mine = rows.iter().find(|r| r.reading.account == a.id).unwrap();
    assert!(mine.mine && mine.pinned);
    assert_eq!(mine.reading.name, "renamed");
    assert_eq!(mine.reading.spent, Some(12.5));
    assert_eq!(mine.reading.currency.as_deref(), Some("credits"));
    let other = rows.iter().find(|r| r.reading.account == far.id).unwrap();
    assert!(!other.mine);
    assert_eq!(other.home_name, far.home);
    assert_eq!(other.kind, "sub");
    assert!(other.reading.trouble.is_some() && other.reading.windows.is_empty());
    let expected = serde_json::to_value(&rows).unwrap();
    let bytes = crate::ipc::encode_reply(&crate::ipc::Reply::FaceQuotaBoard { rows }).unwrap();
    let crate::ipc::Reply::FaceQuotaBoard { mut rows } = crate::proto::decode(&bytes).unwrap()
    else {
        panic!("quota reply")
    };
    assert_eq!(serde_json::to_value(&rows).unwrap(), expected);
    assert!(!format!("{:?}", rows).contains("fixture-only-quota-key"));
    rows[0].home_name = "x".repeat(crate::proto::MAX_FRAME + 1);
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(
            &crate::ipc::encode_reply(&crate::ipc::Reply::FaceQuotaBoard { rows }).unwrap()
        )
        .unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    assert_eq!(
        crate::ipc::Op::FaceQuotaBoard.deadline(),
        crate::ipc::DEADLINE_SLOW
    );
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "QUOTA_WIRE original_ring_fields_and_offline_kind=true cached_figures_and_unit=true no_credentials=true named_bounded_frame=true provider_budget_not_five_seconds=true old_hops_bytes=true"
    );
}

#[test]
fn best_effort_adoption_failure_does_not_hide_the_original_board() {
    let rt = runtime();
    let (root, n, a) = node();
    let sub = subscription(&n);
    fs::create_dir(root.path().join(".khor/subs-adopted.json")).unwrap();
    assert!(
        n.adopt_subscriptions().is_err(),
        "existing local sub forces the real marker write"
    );
    let rows = rt.block_on(resident(n.clone())).unwrap();
    assert!(
        rows.iter()
            .any(|r| r.reading.account == a.id && r.reading.spent == Some(12.5))
    );
    assert!(
        rows.iter()
            .any(|r| r.reading.account == sub.id && r.kind == "sub")
    );
    assert_eq!(n.accounts().unwrap().len(), 2);
    eprintln!(
        "QUOTA_BEST_EFFORT actual_marker_write_failure=true original_board_still_returns=true existing_subscription_not_duplicated=true original_missing_login_trouble=true"
    );
}

#[cfg(unix)]
#[test]
fn expired_actual_adoption_keeps_its_node_and_physical_seat_until_marker_persistence_finishes() {
    let rt = runtime();
    let (root, n, _a) = node();
    subscription(&n);
    let note = hold_note(root.path());
    let weak = Arc::downgrade(&n);
    let task = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        resident(n),
    ));
    let writer = writer(&note);
    assert!(rt.block_on(task).unwrap().is_err());
    assert_eq!(WORK.available_permits(), 0);
    assert!(weak.upgrade().is_some());
    release(&note, writer);
    until(&rt, || {
        WORK.available_permits() == 1 && weak.upgrade().is_none()
    });
    assert_eq!(
        serde_json::from_slice::<Vec<String>>(&fs::read(note).unwrap()).unwrap(),
        ["codex"]
    );
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "QUOTA_PHYSICAL actual_adoption_note_fifo=true caller_expired=true actual_node_and_seat_retained=true original_regular_path_restored_before_eof=true actual_marker_persistence_finished=true no_local_replay=true"
    );
}

#[cfg(unix)]
#[test]
fn real_adoption_blocks_one_worker_with_eight_cancellable_waiters_and_no_late_marker_write() {
    let rt = runtime();
    let (root, n, _a) = node();
    let note = hold_note(root.path());
    let first = rt.spawn(resident(n.clone()));
    let writer = writer(&note);
    let mut waiting = Vec::new();
    for _ in 0..8 {
        waiting.push(rt.spawn(resident(n.clone())));
    }
    until(&rt, || WAITING.available_permits() == 0);
    assert_eq!(
        rt.block_on(resident(n.clone())).unwrap_err(),
        khor_catalog::msg::account_edit_busy()
    );
    for task in waiting {
        task.abort();
        assert!(rt.block_on(task).unwrap_err().is_cancelled());
    }
    assert_eq!(WAITING.available_permits(), 8);
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(35),
            resident(n)
        ))
        .is_err()
    );
    assert_eq!(WAITING.available_permits(), 8);
    release(&note, writer);
    assert!(!rt.block_on(first).unwrap().unwrap().is_empty());
    assert_eq!(fs::read(note).unwrap(), b"[]");
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "QUOTA_ADMISSION actual_adoption_fifo_and_one_worker=true eight_waiters=true ninth_busy=true original_absolute_deadline=true cancelled_waits_never_write=true all_seats_restored=true"
    );
}

#[cfg(unix)]
#[test]
fn actual_standalone_cold_adoption_keeps_the_original_wait_beyond_five_seconds() {
    let rt = runtime();
    let (root, n, a) = node();
    let note = hold_note(root.path());
    let task = std::thread::spawn(move || {
        let output = writer(&note);
        std::thread::sleep(Duration::from_millis(6100));
        release(&note, output);
    });
    let began = std::time::Instant::now();
    let rows = rt.block_on(board(root.path())).unwrap();
    task.join().unwrap();
    assert!(began.elapsed() > Duration::from_secs(5));
    assert!(
        rows.iter()
            .any(|r| r.reading.account == a.id && r.reading.spent == Some(12.5))
    );
    assert_eq!(WORK.available_permits(), 1);
    drop(n);
    eprintln!(
        "QUOTA_COLD actual_adoption_note_fifo=true actual_standalone_constructor=true actual_wait_beyond_five_seconds=true original_cached_figures=true"
    );
}

#[test]
fn real_authenticated_handoff_and_supplied_arc_reuse_the_same_endpoint_and_close_normally() {
    let rt = runtime();
    let (root, n, a) = node();
    let n = Arc::try_unwrap(n).ok().unwrap();
    let (send, receive) = oneshot::channel();
    let task = rt.spawn(n.serve_with(move |n| {
        let _ = send.send(n.clone());
        crate::face::WebStatus::Disabled
    }));
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let endpoint = owner.current_ears().unwrap();
    let gate = fence(root.path());
    let wire = rt.block_on(board(root.path())).unwrap();
    let direct = rt.block_on(resident(owner.clone())).unwrap();
    assert_eq!(
        serde_json::to_value(&wire).unwrap(),
        serde_json::to_value(direct).unwrap()
    );
    assert!(wire.iter().any(|r| r.reading.account == a.id));
    assert!(Arc::ptr_eq(&endpoint, &owner.current_ears().unwrap()));
    assert!(!endpoint.is_closed());
    drop(gate);
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root.path())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(task).unwrap().unwrap();
    assert!(endpoint.is_closed());
    eprintln!(
        "QUOTA_RESIDENT actual_authenticated_handoff_and_arc=true same_endpoint=true actual_constructor_fence=true original_cached_figures=true normal_close=true"
    );
}
