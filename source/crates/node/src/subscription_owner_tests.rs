use super::*;
use std::{fs, time::Duration};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>) {
    assert!(
        !crate::quota::as_the_account(),
        "subscription controls require a private HOME"
    );
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let n = Arc::new(
        Node::open_hosting(root.path().to_owned(), "subscription-physical", true).unwrap(),
    );
    (root, n)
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
fn import() -> Action {
    Action::Import {
        provider: "codex".into(),
    }
}
fn original_import(n: &Node) -> Result<Answer, String> {
    n.subscriptions_with_login(import(), |p| p.id == "codex")
}
#[cfg(unix)]
fn note(root: &Path) -> std::path::PathBuf {
    let path = root.join(".khor/subs-adopted.json");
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
                    "original import never reached marker FIFO"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("import marker: {e}"),
        }
    }
}
#[cfg(unix)]
fn release(path: &Path, mut writer: fs::File) {
    use std::io::Write;
    fs::remove_file(path).unwrap();
    fs::write(path, b"[]").unwrap();
    writer.write_all(b"[]").unwrap();
    drop(writer);
}

#[test]
fn original_discovery_import_named_fields_and_thirty_second_wire_budget_are_preserved() {
    let (_root, n) = node();
    let answer = original_import(&n).unwrap();
    let Answer::Imported { account } = &answer else {
        panic!("import")
    };
    assert_eq!(account.home, n.device_str());
    assert!(account.kind.is_sub());
    for action in [Action::Discover, import()] {
        let op = crate::ipc::Op::SubscriptionsOn {
            machine: "explicit-computer".into(),
            action,
        };
        assert_eq!(op.deadline(), Duration::from_secs(30));
        assert_eq!(
            serde_json::to_value(
                crate::proto::decode::<crate::ipc::Op>(&crate::proto::encode(&op).unwrap())
                    .unwrap()
            )
            .unwrap(),
            serde_json::to_value(op).unwrap()
        );
    }
    let reply = crate::ipc::Reply::Subscriptions { answer };
    let bytes = crate::ipc::encode_reply(&reply).unwrap();
    assert_eq!(
        serde_json::to_value(crate::proto::decode::<crate::ipc::Reply>(&bytes).unwrap()).unwrap(),
        serde_json::to_value(reply).unwrap()
    );
    assert!(validate(&import(), Answer::Candidates { candidates: vec![] }).is_err());
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "SUBSCRIPTION_WIRE explicit_target=true original_named_account=true original_thirty_seconds=true wrong_answer_refused=true old_hops_bytes=true"
    );
}

#[cfg(unix)]
#[test]
fn expired_real_import_keeps_node_import_lock_and_physical_seat_until_original_marker_finishes() {
    let rt = runtime();
    let (root, n) = node();
    let note = note(root.path());
    let weak = Arc::downgrade(&n);
    let task = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        physical(n, true, original_import),
    ));
    let output = writer(&note);
    assert_eq!(
        rt.block_on(task).unwrap().unwrap_err(),
        msg::storage_io_write_pending()
    );
    assert!(weak.upgrade().is_some());
    assert_eq!(WORK.available_permits(), 0);
    assert!(
        IMPORT.try_lock().is_err(),
        "original import/adoption lock must remain owned"
    );
    release(&note, output);
    until(&rt, || {
        WORK.available_permits() == 1 && weak.upgrade().is_none()
    });
    assert_eq!(
        serde_json::from_slice::<Vec<String>>(&fs::read(note).unwrap()).unwrap(),
        ["codex"]
    );
    let reopened = Node::open(root.path().to_owned()).unwrap();
    assert_eq!(reopened.accounts().unwrap().len(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "SUBSCRIPTION_PHYSICAL actual_import_and_marker_fifo=true caller_expired=true actual_node_and_seat_retained=true original_import_lock_retained=true original_registration_before_marker=true final_marker_and_single_account=true"
    );
}

#[cfg(unix)]
#[test]
fn actual_import_blocks_one_worker_with_eight_cancellable_waiters_and_no_queued_import() {
    let rt = runtime();
    let (root, n) = node();
    let note = note(root.path());
    let first = rt.spawn(physical(n.clone(), true, original_import));
    let output = writer(&note);
    let mut tasks = Vec::new();
    for _ in 0..8 {
        tasks.push(rt.spawn(physical(n.clone(), true, |n| {
            n.subscriptions_with_login(
                Action::Import {
                    provider: "claude".into(),
                },
                |_| true,
            )
        })));
    }
    until(&rt, || WAITING.available_permits() == 0);
    assert_eq!(
        rt.block_on(physical(n.clone(), true, original_import))
            .unwrap_err(),
        msg::storage_io_write_pending()
    );
    for task in tasks {
        task.abort();
        assert!(rt.block_on(task).unwrap_err().is_cancelled());
    }
    assert_eq!(WAITING.available_permits(), 8);
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(35),
            physical(n.clone(), true, original_import)
        ))
        .is_err()
    );
    release(&note, output);
    assert!(matches!(
        rt.block_on(first).unwrap().unwrap(),
        Answer::Imported { .. }
    ));
    assert_eq!(n.accounts().unwrap().len(), 1);
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "SUBSCRIPTION_ADMISSION actual_import_fifo=true one_worker=true eight_waiters=true ninth_refused=true cancelled_waits_never_import=true same_absolute_deadline=true all_seats_restored=true"
    );
}

#[test]
fn a_cancelled_job_in_the_real_blocking_queue_never_starts_an_import() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (root, n) = node();
    let weak = Arc::downgrade(&n);
    let (entered, waiting) = std::sync::mpsc::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let blocker = rt.spawn_blocking(move || {
        entered.send(()).unwrap();
        blocked.recv().unwrap();
    });
    waiting.recv_timeout(Duration::from_secs(8)).unwrap();
    let started = Arc::new(AtomicBool::new(false));
    let flag = started.clone();
    let task = rt.spawn(physical(n, true, move |n| {
        flag.store(true, Ordering::SeqCst);
        original_import(n)
    }));
    until(&rt, || WORK.available_permits() == 0);
    task.abort();
    assert!(rt.block_on(task).unwrap_err().is_cancelled());
    assert!(!started.load(Ordering::SeqCst));
    release.send(()).unwrap();
    rt.block_on(blocker).unwrap();
    until(&rt, || {
        WORK.available_permits() == 1 && weak.upgrade().is_none()
    });
    assert!(!started.load(Ordering::SeqCst));
    assert!(!root.path().join(".khor/subs-adopted.json").exists());
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "SUBSCRIPTION_CANCEL actual_tokio_blocking_queue=true cancelled_before_start=true no_original_import_or_marker=true node_and_physical_seat_released=true"
    );
}

#[cfg(unix)]
#[test]
fn original_physical_import_without_an_enclosing_deadline_keeps_its_cold_wait() {
    let rt = runtime();
    let (root, n) = node();
    let note = note(root.path());
    let thread = std::thread::spawn(move || {
        let output = writer(&note);
        std::thread::sleep(Duration::from_millis(6100));
        release(&note, output);
    });
    let began = std::time::Instant::now();
    assert!(matches!(
        rt.block_on(physical(n, true, original_import)).unwrap(),
        Answer::Imported { .. }
    ));
    thread.join().unwrap();
    assert!(began.elapsed() > Duration::from_secs(5));
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "SUBSCRIPTION_COLD original_import_and_marker_fifo=true no_enclosing_deadline=true actual_physical_wait_beyond_five_seconds=true"
    );
}

#[test]
fn real_authenticated_local_handoff_and_supplied_arc_keep_the_endpoint_and_normal_close() {
    let rt = runtime();
    let (root, n) = node();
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
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    let identity = owner.device_str().to_owned();
    for answer in [
        rt.block_on(on(root.path(), &identity, Action::Discover))
            .unwrap(),
        rt.block_on(owner.subscriptions_resident(&identity, Action::Discover))
            .unwrap(),
        rt.block_on(owner.subscriptions_on(&identity, Action::Discover))
            .unwrap(),
    ] {
        let Answer::Candidates { candidates } = answer else {
            panic!("discovery")
        };
        assert!(candidates.is_empty());
    }
    assert!(
        rt.block_on(owner.subscriptions_resident(&identity, import()))
            .is_err()
    );
    assert!(owner.accounts().unwrap().is_empty());
    assert!(!root.path().join(".khor/subs-adopted.json").exists());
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
        "SUBSCRIPTION_RESIDENT actual_authenticated_ipc=true same_arc_and_endpoint=true actual_constructor_fence=true original_empty_login_and_import_refusal=true no_registration=true normal_close=true"
    );
}
