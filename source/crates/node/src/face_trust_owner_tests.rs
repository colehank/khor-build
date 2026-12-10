use super::tests::SERIAL;
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{
    fs,
    sync::mpsc,
    time::{Duration, Instant},
};

struct Release(Option<mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
fn occupy(rt: &tokio::runtime::Runtime) -> Release {
    let (tx, rx) = mpsc::channel();
    let (started, ready) = mpsc::channel();
    rt.spawn_blocking(move || {
        let _ = started.send(());
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    Release(Some(tx))
}

#[test]
fn an_accepted_leave_finishes_both_durable_phases_after_the_caller_runtime_ends() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let rt = runtime("trust-owner", 1);
    let caller = runtime("trust-caller", 1);
    let (root, node, server) = serve(&rt);
    let identity = fs::read(root.path().join(".khor/identity.key")).unwrap();
    let key = fs::read(root.path().join(".khor/root.key")).unwrap();
    {
        let loaded = node.devices_loaded().unwrap();
        loaded.doc.upsert(&"aa".repeat(32), "alpha", &[]).unwrap();
        loaded.doc.upsert(&"bb".repeat(32), "beta", &[]).unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
    }
    node.ws_pin(node.device_str(), "/fixture/owned", false)
        .unwrap();
    let mut changed = node.session_revision.subscribe();
    changed.borrow_and_update();
    fs::remove_file(root.path().join(".khor/endpoint.json")).unwrap();
    let owner_pool = occupy(&rt);
    let caller_pool = occupy(&caller);
    let name = node.shown_name();
    let request = caller.spawn(resident(node.clone(), Action::Leave { name_typed: name }));
    until(|| WRITES.available_permits() == 0);
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(50));
    assert_eq!(WRITES.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(
        !node
            .devices_loaded()
            .unwrap()
            .doc
            .gone_ids()
            .contains(&node.device_str().to_owned())
    );
    drop(caller_pool);
    drop(owner_pool);
    let by = Instant::now() + Duration::from_secs(60);
    while WRITES.available_permits() != 1 || !crate::khor_agent::runtime::idle(root.path()) {
        assert!(
            Instant::now() < by,
            "accepted leave did not finish on its node runtime"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(changed.has_changed().unwrap());
    assert_eq!(node.devices().unwrap().len(), 1);
    assert!(
        !node
            .devices_loaded()
            .unwrap()
            .doc
            .gone_ids()
            .contains(&node.device_str().to_owned())
    );
    assert!(fs::read(root.path().join(".khor/identity.key")).unwrap() == identity);
    assert!(fs::read(root.path().join(".khor/root.key")).unwrap() == key);
    assert!(
        node.workspaces()
            .unwrap()
            .iter()
            .any(|w| w.path == "/fixture/owned")
    );
    assert_eq!(WRITE_WAITING.available_permits(), 8);
    close(&rt, root.path(), server);
    eprintln!(
        "TRUST_ACTUAL_LEAVE actual_serve=true endpoint_record_absent=true actual_owner_pool_admitted=true caller_runtime_ended=true original_tombstone_and_final_table_completed=true keys_and_own_workspace_kept=true"
    );
}

struct KeyPipe {
    entered: mpsc::Receiver<bool>,
    release: Option<mpsc::Sender<()>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for KeyPipe {
    fn drop(&mut self) {
        if let Some(tx) = self.release.take() {
            let _ = tx.send(());
        }
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}
fn key_pipe(node: &Node) -> KeyPipe {
    use std::{
        ffi::CString,
        io::Write,
        os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    };
    let path = node.root().join(".khor/root.key");
    let bytes = fs::read(&path).unwrap();
    let permissions = fs::metadata(&path).unwrap().permissions();
    fs::remove_file(&path).unwrap();
    let name = CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let (tx, entered) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let by = Instant::now() + Duration::from_secs(5);
        let (mut writer, seen) = loop {
            match fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            {
                Ok(writer) => break (writer, true),
                Err(e) if e.raw_os_error() == Some(libc::ENXIO) && Instant::now() < by => {
                    std::thread::sleep(Duration::from_millis(2))
                }
                _ => {
                    break (
                        fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .custom_flags(libc::O_NONBLOCK)
                            .open(&path)
                            .unwrap(),
                        false,
                    );
                }
            }
        };
        let _ = tx.send(seen);
        let _ = released.recv_timeout(Duration::from_secs(10));
        let restored = path.with_extension("actual-trust-restored");
        fs::write(&restored, &bytes).unwrap();
        fs::set_permissions(&restored, permissions).unwrap();
        fs::rename(restored, &path).unwrap();
        let _ = writer.write_all(&bytes);
    });
    KeyPipe {
        entered,
        release: Some(release),
        worker: Some(worker),
    }
}

#[test]
fn a_real_trust_key_read_keeps_the_actual_generation_and_write_seat_until_eof() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let rt = runtime("trust-owner", 2);
    let caller = runtime("trust-caller", 1);
    let (root, node, server) = serve(&rt);
    let bytes = fs::read(root.path().join(".khor/root.key")).unwrap();
    fs::write(root.path().join(".khor/root.unshown"), b"").unwrap();
    let blocked = key_pipe(&node);
    let request = caller.spawn(resident(
        node.clone(),
        Action::RootWords { confirmation: None },
    ));
    assert!(
        blocked
            .entered
            .recv_timeout(Duration::from_secs(6))
            .unwrap()
    );
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(50));
    assert_eq!(WRITES.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(root.path().join(".khor/root.unshown").exists());
    drop(blocked);
    until(|| WRITES.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path()));
    assert!(!root.path().join(".khor/root.unshown").exists());
    assert!(fs::read(root.path().join(".khor/root.key")).unwrap() == bytes);
    close(&rt, root.path(), server);
    eprintln!(
        "TRUST_ACTUAL_KEY actual_serve=true real_fifo_read=true caller_runtime_ended=true physical_seat_and_actual_generation_held_until_eof=true original_unshown_mark_cleared=true key_bytes_kept=true"
    );
}

#[test]
fn cancelling_all_eight_actual_trust_waiters_never_shows_words_and_restores_admission() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let rt = runtime("trust-owner", 2);
    let caller = runtime("trust-caller", 1);
    let (root, node, server) = serve(&rt);
    fs::write(root.path().join(".khor/root.unshown"), b"").unwrap();
    let held = WRITES.try_acquire().unwrap();
    let mut pending = Vec::new();
    for _ in 0..8 {
        pending.push(caller.spawn(resident(
            node.clone(),
            Action::RootWords { confirmation: None },
        )));
    }
    until(|| WRITE_WAITING.available_permits() == 0);
    assert_eq!(
        caller
            .block_on(resident(
                node.clone(),
                Action::RootWords { confirmation: None }
            ))
            .unwrap_err(),
        khor_catalog::msg::trust_edit_busy()
    );
    for request in pending {
        request.abort();
        assert!(caller.block_on(request).unwrap_err().is_cancelled());
    }
    until(|| {
        WRITE_WAITING.available_permits() == 8 && crate::khor_agent::runtime::idle(root.path())
    });
    assert!(root.path().join(".khor/root.unshown").exists());
    drop(held);
    assert!(matches!(
        caller
            .block_on(resident(
                node.clone(),
                Action::RootWords { confirmation: None }
            ))
            .unwrap(),
        Answer::Words { .. }
    ));
    assert!(!root.path().join(".khor/root.unshown").exists());
    assert_eq!(WRITES.available_permits(), 1);
    close(&rt, root.path(), server);
    eprintln!(
        "TRUST_ACTUAL_QUEUE actual_serve=true eight_waiters=true ninth_busy=true cancelled_waiters_never_show_words=true following_original_write_completed=true"
    );
}
