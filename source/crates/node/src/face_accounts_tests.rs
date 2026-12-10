use super::*;
use std::{fs, sync::Mutex, time::Duration};

static SERIAL: Mutex<()> = Mutex::new(());
const KEY: &str = "khor-private-fixture-only-account-secret";

fn registration() -> AccountEdit {
    AccountEdit::Register {
        name: "fixture account".into(),
        provider: Provider::Deepseek,
        kind: AccountKind::Bill,
        base_url: None,
        key: KEY.into(),
        budget: Some(10.0),
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn account_ipc_roundtrips_the_key_without_debugging_its_contents() {
    let edit = registration();
    let decoded: AccountEdit = crate::proto::decode(&crate::proto::encode(&edit).unwrap()).unwrap();
    assert!(matches!(&decoded, AccountEdit::Register {key, ..} if key==KEY));
    let op = crate::ipc::Op::FaceAccountEdit { edit: decoded };
    let debug = format!("{op:?}");
    assert!(debug.contains("RegisterAccount"));
    assert!(!debug.contains(KEY));
    let update = crate::ipc::Op::FaceAccountEdit {
        edit: AccountEdit::Update {
            id: "fixture".into(),
            name: "fixture".into(),
            base_url: None,
            key: Some(KEY.into()),
            budget: None,
            unit: None,
        },
    };
    assert!(!format!("{update:?}").contains(KEY));
}

#[test]
fn actual_account_success_wakes_readers_but_rejection_does_not() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let root = tempfile::tempdir().unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "account-events", false).unwrap());
    let mut changes = node.session_revision.subscribe();
    let rt = runtime();
    let id = rt
        .block_on(resident(node.clone(), registration()))
        .unwrap()
        .into_id()
        .unwrap();
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    let rows = node.accounts().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].home, node.device_str());
    assert_eq!(
        fs::read_to_string(root.path().join(".khor/keys").join(&id)).unwrap(),
        KEY
    );
    let denied = rt.block_on(resident(
        node.clone(),
        AccountEdit::Rename {
            id,
            name: " ".into(),
        },
    ));
    assert_eq!(denied.unwrap_err(), khor_catalog::msg::account_name_blank());
    let mut unknown = registration();
    if let AccountEdit::Register { provider, .. } = &mut unknown {
        *provider = Provider::Other("fixture-unknown-provider".into());
    }
    assert_eq!(
        rt.block_on(resident(node.clone(), unknown)).unwrap_err(),
        khor_catalog::msg::no_such_provider("fixture-unknown-provider")
    );
    assert!(!changes.has_changed().unwrap());
    assert_eq!(node.accounts().unwrap().len(), 1);
}

#[test]
fn cancelled_legacy_account_root_admission_never_registers_after_release() {
    use std::{future::Future, task::Poll};

    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let root = tempfile::tempdir().unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "account-root-wait", false).unwrap();
    let original = registration().apply(&node).unwrap().into_id().unwrap();
    // This is the actual asynchronous admission gate. The OS trust fence
    // used by the core refusal control starts only after this gate opens.
    // Root->root on one thread deliberately refuses instead of waiting.
    // A real independent owner must hold this admission on another thread.
    struct RootOwner {
        release: Option<std::sync::mpsc::Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for RootOwner {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() {
                let _ = release.send(());
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
    let (ready, waiting) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let path = root.path().to_owned();
    let thread = std::thread::spawn(move || {
        let _permit = crate::doc_transfer_state::RootPermit::try_acquire(&path).unwrap();
        ready.send(()).unwrap();
        released.recv_timeout(Duration::from_secs(15)).unwrap();
    });
    let owner = RootOwner {
        release: Some(release),
        thread: Some(thread),
    };
    waiting.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    let rt = runtime();
    let mut pending = Box::pin(edit(root.path(), registration()));
    rt.block_on(std::future::poll_fn(|cx| match pending.as_mut().poll(cx) {
        Poll::Pending => Poll::Ready(()),
        Poll::Ready(value) => panic!("the actual root admission must wait: {value:?}"),
    }));
    drop(pending);
    drop(owner);
    // Drain every detached blocking job before checking the durable state.
    drop(rt);
    let rows = node.accounts().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, original);
    assert_eq!(
        fs::read_dir(root.path().join(".khor/keys"))
            .unwrap()
            .count(),
        1
    );
    eprintln!(
        "ACCOUNT_ADMISSION_CANCEL actual_root_permit=true first_poll_pending=true no_late_registration=true foreign_owner_thread=true"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn cancelled_account_call_keeps_the_actual_disk_work_seat_and_bounded_waiters() {
    use std::{
        ffi::CString,
        io::Write,
        os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
        sync::mpsc,
        thread,
        time::Instant,
    };

    // The release owns a bounded OS thread, independent of the Tokio reactor.
    struct EpochBlock {
        entered: mpsc::Receiver<bool>,
        release: Option<mpsc::Sender<()>>,
        thread: Option<thread::JoinHandle<bool>>,
    }
    impl EpochBlock {
        fn finish(mut self) -> bool {
            let _ = self.release.take().unwrap().send(());
            self.thread.take().unwrap().join().unwrap()
        }
    }
    impl Drop for EpochBlock {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() {
                let _ = release.send(());
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
    fn block(node: &Node) -> EpochBlock {
        let epoch = khor_sync::accounts::accounts_dir(node.root()).join(".epoch");
        let bytes = fs::read(&epoch).unwrap();
        let permissions = fs::metadata(&epoch).unwrap().permissions();
        fs::remove_file(&epoch).unwrap();
        let raw = CString::new(epoch.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        let (entered_tx, entered) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let thread = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(2);
            let (mut writer, seen) = loop {
                match fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&epoch)
                {
                    Ok(writer) => break (writer, true),
                    Err(error) if error.raw_os_error() == Some(libc::ENXIO) => {
                        if Instant::now() >= until {
                            // Never leave a late reader stuck after a broken fixture.
                            break (
                                fs::OpenOptions::new()
                                    .read(true)
                                    .write(true)
                                    .custom_flags(libc::O_NONBLOCK)
                                    .open(&epoch)
                                    .unwrap(),
                                false,
                            );
                        }
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("private account epoch: {error}"),
                }
            };
            let _ = entered_tx.send(seen);
            let _ = released.recv_timeout(Duration::from_secs(3));
            let restored = epoch.with_extension("account-restored");
            fs::write(&restored, &bytes).unwrap();
            fs::set_permissions(&restored, permissions).unwrap();
            fs::rename(restored, &epoch).unwrap();
            writer.write_all(&bytes).unwrap();
            seen
        });
        EpochBlock {
            entered,
            release: Some(release),
            thread: Some(thread),
        }
    }

    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let rt = runtime();
    let first_root = tempfile::tempdir().unwrap();
    let second_root = tempfile::tempdir().unwrap();
    let first = Arc::new(
        Node::open_hosting(first_root.path().to_owned(), "account-stalled", false).unwrap(),
    );
    let second = Arc::new(
        Node::open_hosting(second_root.path().to_owned(), "account-fresh", false).unwrap(),
    );
    let first_id = registration().apply(&first).unwrap().into_id().unwrap();
    let second_id = registration().apply(&second).unwrap().into_id().unwrap();
    let blocked = block(&first);
    let node = first.clone();
    let id = first_id.clone();
    let caller = rt.spawn(async move { resident(node, AccountEdit::Pin { id, on: true }).await });
    assert!(
        blocked
            .entered
            .recv_timeout(Duration::from_secs(3))
            .unwrap(),
        "the actual account reader must open the FIFO"
    );
    caller.abort();
    assert!(rt.block_on(caller).unwrap_err().is_cancelled());
    let node = second.clone();
    let id = second_id.clone();
    let mut next = rt.spawn(async move {
        resident(
            node,
            AccountEdit::Rename {
                id,
                name: "after actual IO".into(),
            },
        )
        .await
    });
    rt.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(80), &mut next)
                .await
                .is_err(),
            "a different real node cannot bypass the still-running filesystem work"
        );
        let mut queued = Vec::new();
        for _ in 0..7 {
            let node = second.clone();
            let id = second_id.clone();
            queued.push(tokio::spawn(async move {
                resident(node, AccountEdit::Pin { id, on: true }).await
            }));
        }
        tokio::time::timeout(Duration::from_secs(1), async {
            while WAITING.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let busy = tokio::time::timeout(
            Duration::from_millis(200),
            resident(
                second.clone(),
                AccountEdit::Pin {
                    id: second_id.clone(),
                    on: false,
                },
            ),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(busy, khor_catalog::msg::account_edit_busy());
        for waiting in queued {
            waiting.abort();
            assert!(waiting.await.unwrap_err().is_cancelled());
        }
    });
    assert_eq!(second.accounts().unwrap()[0].name, "fixture account");
    assert!(blocked.finish());
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), next)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .into_changed()
            .unwrap();
    });
    assert!(
        first.accounts().unwrap()[0].pinned,
        "the actual accepted write finishes after caller cancellation"
    );
    assert_eq!(second.accounts().unwrap()[0].name, "after actual IO");
    assert!(
        !second.accounts().unwrap()[0].pinned,
        "cancelled waiters never write"
    );
    assert_eq!(EDITS.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "ACCOUNT_CANCELLATION actual_fifo=true caller_cancelled=true different_node_waited=true ninth_waiter_busy=true accepted_write_completed=true"
    );
}
