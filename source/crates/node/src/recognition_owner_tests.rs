use super::*;
use std::time::Duration;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    fs::create_dir(root.path().join(".codex")).unwrap();
    fs::write(config_path(root.path()), "model='fixture-first'\n").unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "recognition-owned", true).unwrap());
    (root, node)
}
fn fence(root: &Path) -> fs::File {
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    gate
}
fn until(rt: &tokio::runtime::Runtime, mut done: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(4), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    })
}
#[test]
fn original_recognition_frames_keep_every_report_field_and_the_thirty_second_budget() {
    let (_root, node) = node();
    let report = node.recognition_here(Action::Read).unwrap();
    for action in [
        Action::Read,
        Action::Enable(Agent::Codex),
        Action::Disable(Agent::Codex),
        Action::Enable(Agent::Claude),
        Action::Disable(Agent::Claude),
    ] {
        let op = crate::ipc::Op::RecognitionOn {
            machine: "explicit computer".into(),
            action,
        };
        assert_eq!(op.deadline(), Duration::from_secs(30));
        assert_eq!(
            serde_json::to_value(
                crate::proto::decode::<crate::ipc::Op>(&crate::proto::encode(&op).unwrap())
                    .unwrap()
            )
            .unwrap(),
            serde_json::to_value(&op).unwrap()
        );
    }
    let reply = crate::ipc::Reply::Recognition { report };
    assert_eq!(
        serde_json::to_value(
            crate::proto::decode::<crate::ipc::Reply>(&crate::ipc::encode_reply(&reply).unwrap())
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(&reply).unwrap()
    );
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "RECOGNITION_WIRE original_operation_and_all_fields=true five_actions=true original_thirty_seconds=true old_hops_bytes=true"
    );
}
#[test]
fn supplied_owner_keeps_real_vendor_changes_backups_and_user_edits_under_the_constructor_fence() {
    let rt = runtime();
    let (root, node) = node();
    let _gate = fence(root.path());
    let machine = node.device_str().to_owned();
    let original = node.recognition_here(Action::Read).unwrap();
    assert_eq!(
        serde_json::to_value(
            rt.block_on(node.recognition_resident(&machine, Action::Read))
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(original).unwrap()
    );
    rt.block_on(node.recognition_resident(&machine, Action::Enable(Agent::Codex)))
        .unwrap();
    assert!(native_title(root.path()));
    let record: TitleBackup =
        serde_json::from_str(&read(&backup_path(root.path())).unwrap().unwrap()).unwrap();
    assert!(!record.pending && record.original.is_none());
    let path = config_path(root.path());
    fs::write(
        &path,
        fs::read_to_string(&path)
            .unwrap()
            .replace("fixture-first", "user-second"),
    )
    .unwrap();
    rt.block_on(node.recognition_resident(&machine, Action::Disable(Agent::Codex)))
        .unwrap();
    assert!(!native_title(root.path()));
    assert!(!backup_path(root.path()).exists());
    assert!(fs::read_to_string(path).unwrap().contains("user-second"));
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "RECOGNITION_OWNER actual_constructor_fence=true original_report=true actual_vendor_write_and_restore=true original_backup_order=true unrelated_user_edit_preserved=true"
    );
}

#[cfg(unix)]
fn hold_config(root: &Path) -> (PathBuf, Vec<u8>) {
    let path = config_path(root);
    let bytes = fs::read(&path).unwrap();
    let backup = path.with_extension("toml-fifo-backup");
    fs::rename(&path, &backup).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
    (backup, bytes)
}
#[cfg(unix)]
fn writer(path: &Path) -> fs::File {
    use std::os::unix::fs::OpenOptionsExt;
    let by = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        match fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        {
            Ok(file) => return file,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                assert!(
                    std::time::Instant::now() < by,
                    "actual configuration reader never reached FIFO"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("FIFO writer: {e}"),
        }
    }
}
#[cfg(unix)]
fn release(root: &Path, backup: PathBuf, bytes: &[u8], mut writer: fs::File) {
    use std::io::Write;
    fs::rename(backup, config_path(root)).unwrap();
    writer.write_all(bytes).unwrap();
    drop(writer);
}
#[test]
fn the_original_one_physical_seat_has_eight_cancellable_waiters_and_no_late_writes() {
    let rt = runtime();
    let (_root, node) = node();
    let held = WORK.try_acquire().unwrap();
    let changed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut waiters = Vec::new();
    for _ in 0..8 {
        let node = node.clone();
        let changed = changed.clone();
        waiters.push(rt.spawn(async move {
            physical(node, true, move |_| {
                changed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
            .await
        }));
    }
    until(&rt, || WAITING.available_permits() == 0);
    assert_eq!(
        rt.block_on(physical(node.clone(), true, |_| Ok(())))
            .unwrap_err(),
        msg::recognition_busy()
    );
    for waiter in waiters {
        waiter.abort();
        assert!(rt.block_on(waiter).unwrap_err().is_cancelled());
    }
    assert_eq!(WAITING.available_permits(), 8);
    assert!(
        rt.block_on(crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(35),
            local(node.clone(), Action::Read),
        ))
        .is_err()
    );
    assert_eq!(WAITING.available_permits(), 8);
    drop(held);
    rt.block_on(local(node, Action::Read)).unwrap();
    assert_eq!(changed.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "RECOGNITION_ADMISSION actual_one_seat_and_eight_waiters=true ninth_busy=true original_absolute_deadline=true cancelled_waits_never_write=true all_seats_restored=true"
    );
}
#[cfg(unix)]
#[test]
fn an_expired_real_vendor_write_retains_its_node_lock_and_physical_seat_until_the_write_finishes() {
    let rt = runtime();
    let (root, node) = node();
    let weak = Arc::downgrade(&node);
    let (backup, bytes) = hold_config(root.path());
    let task = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        local(node, Action::Enable(Agent::Codex)),
    ));
    let writer = writer(&config_path(root.path()));
    let why = rt.block_on(task).unwrap().unwrap_err();
    assert_eq!(why, msg::storage_io_write_pending());
    assert_eq!(WORK.available_permits(), 0);
    assert!(weak.upgrade().is_some());
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/recognition.lock"))
        .unwrap();
    assert!(gate.try_lock().is_err());
    release(root.path(), backup, &bytes, writer);
    until(&rt, || {
        WORK.available_permits() == 1 && weak.upgrade().is_none()
    });
    gate.try_lock().unwrap();
    assert!(native_title(root.path()));
    let record: TitleBackup =
        serde_json::from_str(&read(&backup_path(root.path())).unwrap().unwrap()).unwrap();
    assert!(!record.pending);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "RECOGNITION_PHYSICAL actual_vendor_config_fifo=true caller_expired=true owner_and_file_lock_and_seat_retained=true original_config_restored_before_eof=true actual_write_finished_once=true backup_confirmed=true"
    );
}
#[cfg(unix)]
#[test]
fn standalone_cold_configuration_read_keeps_the_original_wait_beyond_five_seconds() {
    let rt = runtime();
    let (root, node) = node();
    let machine = node.device_str().to_owned();
    let expected = serde_json::to_value(node.recognition_here(Action::Read).unwrap()).unwrap();
    let (backup, bytes) = hold_config(root.path());
    let path = config_path(root.path());
    let home = root.path().to_owned();
    let release = std::thread::spawn(move || {
        let output = writer(&path);
        std::thread::sleep(Duration::from_millis(6100));
        release(&home, backup, &bytes, output);
    });
    let started = std::time::Instant::now();
    let got = rt
        .block_on(on(root.path(), &machine, Action::Read))
        .unwrap();
    release.join().unwrap();
    assert!(started.elapsed() > Duration::from_secs(5));
    assert_eq!(serde_json::to_value(got).unwrap(), expected);
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "RECOGNITION_COLD actual_vendor_config_fifo=true actual_wait_beyond_five_seconds=true original_standalone_wait_and_report=true"
    );
}
#[test]
fn real_resident_handoff_and_supplied_arc_keep_the_endpoint_and_close_normally() {
    let rt = runtime();
    let (root, node) = node();
    let node = Arc::try_unwrap(node).ok().unwrap();
    let (ready, receiver) = tokio::sync::oneshot::channel();
    let serving = rt.spawn(node.serve_with(move |owner| {
        let _ = ready.send(owner.clone());
        crate::face::WebStatus::Disabled
    }));
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receiver)
            .await
            .unwrap()
            .unwrap()
    });
    let endpoint = owner.current_ears().unwrap();
    let gate = fence(root.path());
    let machine = owner.device_str().to_owned();
    for action in [
        Action::Read,
        Action::Enable(Agent::Codex),
        Action::Disable(Agent::Codex),
    ] {
        let wire = rt
            .block_on(on(root.path(), &machine, action.clone()))
            .unwrap();
        let direct = rt
            .block_on(owner.recognition_resident(&machine, Action::Read))
            .unwrap();
        assert_eq!(
            serde_json::to_value(wire).unwrap(),
            serde_json::to_value(direct).unwrap()
        );
        assert!(Arc::ptr_eq(&endpoint, &owner.current_ears().unwrap()));
    }
    assert!(!endpoint.is_closed());
    drop(gate);
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root.path())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(serving).unwrap().unwrap();
    assert!(endpoint.is_closed());
    eprintln!(
        "RECOGNITION_RESIDENT actual_authenticated_handoff_and_arc=true actual_read_enable_disable=true same_endpoint=true actual_constructor_fence=true normal_close=true"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn public_recognition_keeps_the_admitted_vendor_write_after_foreign_caller_runtime_exit() {
    use crate::face_reads::metadata_runtime_tests::{close, runtime as named_runtime};
    let rt = named_runtime("recognition-public-owner", 2);
    let caller = named_runtime("recognition-public-caller", 1);
    let (root, node) = node();
    let node = Arc::try_unwrap(node).ok().unwrap();
    let (ready, receive) = oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        let _ = ready.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let (backup, bytes) = hold_config(root.path());
    let owned = node.clone();
    let request = caller.spawn(async move {
        owned
            .recognition_resident(owned.device_str(), Action::Enable(Agent::Codex))
            .await
    });
    let output = writer(&config_path(root.path()));
    assert_eq!(WORK.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(WORK.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/recognition.lock"))
        .unwrap();
    assert!(lock.try_lock().is_err());
    release(root.path(), backup, &bytes, output);
    until(&rt, || {
        WORK.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path())
    });
    lock.try_lock().unwrap();
    assert!(native_title(root.path()));
    let saved: TitleBackup =
        serde_json::from_str(&read(&backup_path(root.path())).unwrap().unwrap()).unwrap();
    assert!(!saved.pending);
    drop(lock);
    close(&rt, root.path(), server);
    eprintln!(
        "RECOGNITION_PUBLIC_CANCEL actual_resident_and_public_api=true actual_vendor_fifo=true foreign_caller_runtime_ended=true started_write_and_lock_and_seat_and_generation_retained=true actual_write_and_backup_finished=true"
    );
}
