use super::*;
use std::{fs, sync::Mutex, time::Duration};

pub(super) static SERIAL: Mutex<()> = Mutex::new(());
const CREDENTIAL: &str = "fixture-only-trust-sensitive-value";

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn seed(name: &str) -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Arc::new(Node::open_hosting(root.path().to_owned(), name, false).unwrap());
    (root, node)
}

#[test]
fn local_trust_wire_preserves_credentials_without_debugging_them() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for action in [
        Action::Pair {
            ticket: CREDENTIAL.into(),
        },
        Action::Recover {
            words: CREDENTIAL.into(),
        },
    ] {
        let bytes = crate::proto::encode(&crate::ipc::Op::FaceTrust { action }).unwrap();
        let decoded: crate::ipc::Op = crate::proto::decode(&bytes).unwrap();
        assert!(!format!("{decoded:?}").contains(CREDENTIAL));
        assert!(
            matches!(decoded, crate::ipc::Op::FaceTrust {action: Action::Pair {ticket}} if ticket == CREDENTIAL)
                || matches!(crate::proto::decode::<crate::ipc::Op>(&bytes).unwrap(), crate::ipc::Op::FaceTrust {action: Action::Recover {words}} if words == CREDENTIAL)
        );
    }
    for answer in [
        Answer::Words {
            words: CREDENTIAL.into(),
        },
        Answer::Invitation {
            ticket: CREDENTIAL.into(),
        },
    ] {
        let reply = crate::ipc::Reply::FaceTrust { answer };
        assert!(!format!("{reply:?}").contains(CREDENTIAL));
        let bytes = crate::ipc::encode_reply(&reply).unwrap();
        let back: crate::ipc::Reply = crate::proto::decode(&bytes).unwrap();
        assert!(!format!("{back:?}").contains(CREDENTIAL));
        assert!(
            matches!(back, crate::ipc::Reply::FaceTrust {answer: Answer::Words {words}} if words == CREDENTIAL)
                || matches!(crate::proto::decode::<crate::ipc::Reply>(&bytes).unwrap(), crate::ipc::Reply::FaceTrust {answer: Answer::Invitation {ticket}} if ticket == CREDENTIAL)
        );
    }
    let reply = crate::ipc::Reply::FaceTrust {
        answer: Answer::Waiting {
            holds: true,
            rows: vec![PendingRow {
                id: "fixture".into(),
                name: "x".repeat(crate::proto::MAX_FRAME),
                kind: "device".into(),
                since_ms: Some(7),
            }],
        },
    };
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&crate::ipc::encode_reply(&reply).unwrap())
            .unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    eprintln!("TRUST_WIRE credentials_roundtrip=true debug_redacted=true bounded_named_reply=true");
}

#[test]
fn explicit_words_keep_confirmation_and_only_clear_the_original_unshown_mark() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (root, node) = seed("trust-words");
    let key = fs::read(root.path().join(".khor/root.key")).unwrap();
    let public = fs::read(root.path().join(".khor/root.pub")).unwrap();
    let expected = node.root_words().unwrap();
    fs::write(root.path().join(".khor/root.unshown"), b"").unwrap();
    let rt = runtime();
    let expected_refusal = node
        .root_words_confirmed("another-fixture-machine")
        .unwrap_err();
    let mut changes = node.session_revision.subscribe();
    assert_eq!(
        rt.block_on(resident(
            node.clone(),
            Action::RootWords {
                confirmation: Some("another-fixture-machine".into())
            }
        ))
        .unwrap_err(),
        expected_refusal
    );
    assert!(root.path().join(".khor/root.unshown").exists());
    assert!(!changes.has_changed().unwrap());
    let answer = rt
        .block_on(resident(
            node.clone(),
            Action::RootWords {
                confirmation: Some(node.shown_name()),
            },
        ))
        .unwrap();
    assert!(
        matches!(&answer, Answer::Words {words} if words == &expected),
        "original explicit recovery view must match"
    );
    assert!(!format!("{answer:?}").contains(&expected));
    assert!(!root.path().join(".khor/root.unshown").exists());
    assert!(fs::read(root.path().join(".khor/root.key")).unwrap() == key);
    assert_eq!(
        fs::read(root.path().join(".khor/root.pub")).unwrap(),
        public
    );
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    assert!(
        matches!(rt.block_on(resident(node.clone(), Action::State)).unwrap(), Answer::State {state} if state.holds && !state.unshown)
    );
    assert!(!changes.has_changed().unwrap());
    eprintln!(
        "TRUST_WORDS_EFFECT actual_confirmation=true original_words_match=true only_unshown_cleared=true key_unchanged=true readers_woken=true"
    );
}

#[test]
fn invitation_keeps_the_original_mint_and_paused_refusal() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (root, node) = seed("trust-invite");
    let rt = runtime();
    fs::write(root.path().join(".khor/endpoint.json"), serde_json::to_vec(&serde_json::json!({"id":node.device_str(),"addrs":[],"relays":[],"pid":std::process::id()})).unwrap()).unwrap();
    let before = crate::live::now_ms();
    let answer = rt.block_on(resident(node.clone(), Action::Invite)).unwrap();
    assert!(matches!(answer, Answer::Invitation {ticket} if !ticket.is_empty()));
    let minted: Vec<_> = fs::read_dir(root.path().join(".khor/invites"))
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    assert_eq!(minted.len(), 1);
    let instant: i64 = fs::read_to_string(&minted[0]).unwrap().parse().unwrap();
    assert!(instant >= before && instant <= crate::live::now_ms());
    assert_eq!(minted[0].file_name().unwrap().to_str().unwrap().len(), 64);
    crate::pause::set_on(root.path(), true).unwrap();
    assert_eq!(
        rt.block_on(resident(node.clone(), Action::Invite))
            .unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    assert_eq!(
        fs::read_dir(root.path().join(".khor/invites"))
            .unwrap()
            .count(),
        1
    );
    // A malformed owner/ticket must not replace the original paused refusal.
    fs::write(root.path().join(".khor/endpoint.json"), b"{broken").unwrap();
    assert_eq!(
        rt.block_on(on_resident(
            root.path(),
            &Action::Pair {
                ticket: "invalid fixture".into()
            }
        ))
        .unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    eprintln!(
        "TRUST_INVITE actual_mint_instant=true hashed_token_path=true paused_before_owner_and_ticket=true"
    );
}

#[test]
fn cancelled_leave_finishes_the_original_local_phases_after_its_actual_sync_wait() {
    use tokio::io::AsyncWriteExt;

    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (root, node) = seed("trust-leave");
    let alpha = "aa".repeat(32);
    let beta = "bb".repeat(32);
    {
        let loaded = node.devices_loaded().unwrap();
        loaded.doc.upsert(&alpha, "alpha", &[]).unwrap();
        loaded.doc.upsert(&beta, "beta", &[]).unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
    }
    node.ws_pin(node.device_str(), "/fixture/mine", false)
        .unwrap();
    node.ws_pin(&alpha, "/fixture/theirs", false).unwrap();
    let identity = fs::read(root.path().join(".khor/identity.key")).unwrap();
    let key = fs::read(root.path().join(".khor/root.key")).unwrap();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    fs::write(root.path().join(".khor/endpoint.json"), serde_json::to_vec(&serde_json::json!({"id":node.device_str(),"addrs":[],"relays":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-leave-cookie","ipc_max_version":2})).unwrap()).unwrap();
    let (entered, received) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel();
    let server = rt.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = crate::ipc::lease::read(&mut stream).await.unwrap();
        assert_eq!(request.handoff.cookie, "fixture-only-leave-cookie");
        assert!(matches!(request.handoff.op, crate::ipc::Op::SyncNow));
        entered.send(()).unwrap();
        released.await.unwrap();
        stream
            .write_all(
                &crate::proto::encode(&crate::ipc::Reply::Synced {
                    outcomes: vec![
                        ("alpha".into(), Ok("fixture-received".into())),
                        ("beta".into(), Err("fixture-offline".into())),
                    ],
                })
                .unwrap(),
            )
            .await
            .unwrap();
    });
    let caller = rt.spawn(resident(
        node.clone(),
        Action::Leave {
            name_typed: node.shown_name(),
        },
    ));
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), received)
            .await
            .unwrap()
            .unwrap();
    });
    // Read the actual freshly loaded durable table while the request is
    // suspended at propagation: step one happened, step two has not.
    let loaded = node.devices_loaded().unwrap();
    assert!(
        loaded
            .doc
            .gone_ids()
            .contains(&node.device_str().to_owned())
    );
    assert_eq!(loaded.doc.all().len() + loaded.doc.gone_ids().len(), 3);
    drop(loaded);
    caller.abort();
    assert!(rt.block_on(caller).unwrap_err().is_cancelled());
    assert_eq!(WRITES.available_permits(), 0);
    release.send(()).unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while WRITES.available_permits() != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    });
    drop(rt);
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
    let workspaces = node.workspaces().unwrap();
    assert_eq!(workspaces.len(), 1);
    assert_eq!(workspaces[0].path, "/fixture/mine");
    assert_eq!(WRITE_WAITING.available_permits(), 8);
    eprintln!(
        "TRUST_LEAVE actual_tombstone_persisted_before_sync=true authenticated_sync_wait=true cancelled_caller_keeps_owner=true final_table_persisted=true own_workspace_and_keys_kept=true"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn cancelled_words_keep_the_physical_write_seat_and_cancelled_waiters_never_show_words() {
    use std::{
        ffi::CString,
        io::Write,
        os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
        sync::mpsc,
        thread,
        time::Instant,
    };
    struct Block {
        entered: mpsc::Receiver<bool>,
        release: Option<mpsc::Sender<()>>,
        thread: Option<thread::JoinHandle<bool>>,
    }
    impl Drop for Block {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() {
                let _ = release.send(());
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
    fn block(node: &Node) -> Block {
        let path = node.root().join(".khor/root.key");
        let bytes = fs::read(&path).unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        fs::remove_file(&path).unwrap();
        let raw = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        let (entered_tx, entered) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let thread = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(3);
            let (mut writer, seen) = loop {
                match fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&path)
                {
                    Ok(writer) => break (writer, true),
                    Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                        if Instant::now() >= until {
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
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => panic!("private recovery-key FIFO could not open"),
                }
            };
            let _ = entered_tx.send(seen);
            let _ = released.recv_timeout(Duration::from_secs(6));
            let restored = path.with_extension("trust-restored");
            fs::write(&restored, &bytes).unwrap();
            fs::set_permissions(&restored, permissions).unwrap();
            fs::rename(restored, &path).unwrap();
            let _ = writer.write_all(&bytes);
            seen
        });
        Block {
            entered,
            release: Some(release),
            thread: Some(thread),
        }
    }
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (first_root, first) = seed("trust-blocked-first");
    let (second_root, second) = seed("trust-blocked-second");
    let rt = runtime();
    let blocked = block(&first);
    let owner = first.clone();
    let caller = rt.spawn(async move {
        let by = tokio::time::Instant::now() + Duration::from_millis(100);
        tokio::time::timeout_at(
            by,
            crate::deadline::scope(
                by,
                resident(owner, Action::RootWords { confirmation: None }),
            ),
        )
        .await
    });
    assert!(
        blocked
            .entered
            .recv_timeout(Duration::from_secs(4))
            .unwrap(),
        "the actual key reader must reach the FIFO"
    );
    assert!(rt.block_on(caller).unwrap().is_err());
    assert_eq!(WRITES.available_permits(), 0);
    rt.block_on(async {
        let mut queued = Vec::new();
        for _ in 0..8 {queued.push(tokio::spawn(resident(second.clone(), Action::RootWords { confirmation: None })));}
        tokio::time::timeout(Duration::from_secs(1), async {
            while WRITE_WAITING.available_permits() != 0 {tokio::task::yield_now().await;}
        }).await.unwrap();
        assert_eq!(resident(second.clone(), Action::RootWords { confirmation: None }).await.unwrap_err(), khor_catalog::msg::trust_edit_busy());
        // A real read of a different node remains serviceable while the
        // bounded physical write is blocked, rather than joining that queue.
        assert!(matches!(tokio::time::timeout(Duration::from_secs(1), resident(second.clone(), Action::State)).await.unwrap().unwrap(), Answer::State {state} if state.holds && state.unshown));
        for task in queued {task.abort();assert!(task.await.unwrap_err().is_cancelled());}
    });
    assert!(second_root.path().join(".khor/root.unshown").exists());
    drop(blocked);
    // Draining accepted work also proves the expired request can finish the
    // original local side effect, without a second request or replay.
    drop(rt);
    assert!(!first_root.path().join(".khor/root.unshown").exists());
    assert!(second_root.path().join(".khor/root.unshown").exists());
    assert_eq!(WRITES.available_permits(), 1);
    assert_eq!(WRITE_WAITING.available_permits(), 8);
    assert_eq!(READS.available_permits(), 4);
    eprintln!(
        "TRUST_PHYSICAL actual_key_fifo=true caller_deadline_expired=true physical_seat_retained=true ninth_waiter_busy=true read_still_answers=true cancelled_waiters_no_late_mark_clear=true seats_restored=true"
    );
}
