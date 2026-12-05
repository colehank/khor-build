use super::*;
use std::{fs, sync::Mutex, time::Duration};

static SERIAL: Mutex<()> = Mutex::new(());
const KEY: &str = "khor-private-fixture-only-network-secret";
const RELAY: &str = "http://127.0.0.1:19/";

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn policy() -> NetworkPolicy {
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    policy
}
fn seed() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    fs::write(
        crate::relay_prefs_path(root.path()),
        serde_json::to_vec(&serde_json::json!({
            "version":1,"policy":policy(),"relays":[],"revision":"network-initial"
        }))
        .unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "network-controls", false).unwrap());
    (root, node)
}
fn profile() -> NetworkProfile {
    NetworkProfile {
        version: 1,
        policy: policy(),
        relays: vec![crate::ProfileRelay {
            url: RELAY.into(),
            qad: Some(7842),
        }],
        preferred: Some(RELAY.into()),
    }
}

#[test]
fn network_wire_keeps_local_credentials_out_of_debug_and_replies() {
    let action = Action::SetRelays {
        wants: vec![RelayWant {
            url: RELAY.into(),
            token: Some(KEY.into()),
            qad: Some(7842),
        }],
        only_mine: true,
    };
    let op = crate::ipc::Op::FaceNetwork { action };
    let decoded: crate::ipc::Op =
        crate::proto::decode(&crate::proto::encode(&op).unwrap()).unwrap();
    assert!(matches!(&decoded, crate::ipc::Op::FaceNetwork {
        action: Action::SetRelays { wants, .. }
    } if wants[0].token.as_deref()==Some(KEY)));
    assert!(!format!("{decoded:?}").contains(KEY));
    let import = Action::Import {
        input: format!("https://profile.invalid/{KEY}"),
        key: Some(KEY.into()),
    };
    assert!(!format!("{import:?}").contains(KEY));
    assert!(!import.is_read());
    assert_eq!(import.deadline(), crate::ipc::DEADLINE_FAR);
}

#[test]
fn persisted_network_changes_wake_readers_without_replacing_the_active_plan() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let (_root, node) = seed();
    let rt = runtime();
    let initial = node.relay_plan.revision.clone();
    let mut changes = node.session_revision.subscribe();
    let reply = rt
        .block_on(resident(
            node.clone(),
            Action::SetRelays {
                wants: vec![RelayWant {
                    url: RELAY.into(),
                    token: Some(KEY.into()),
                    qad: Some(7842),
                }],
                only_mine: true,
            },
        ))
        .unwrap()
        .into_relays()
        .unwrap();
    assert_eq!(reply.mine, [RELAY]);
    assert_eq!(reply.keyed, [RELAY]);
    assert!(!serde_json::to_string(&reply).unwrap().contains(KEY));
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    let settings = rt
        .block_on(resident(node.clone(), Action::Settings))
        .unwrap()
        .into_settings()
        .unwrap();
    assert_eq!(settings.profile.relays[0].url, RELAY);
    assert!(!settings.resident && !settings.pending_restart);
    assert_eq!(node.relay_plan.revision, initial);
    let bytes = fs::read(crate::relay_prefs_path(node.root())).unwrap();
    let refused = rt.block_on(resident(
        node.clone(),
        Action::Preferred {
            url: Some("http://127.0.0.1:20/".into()),
        },
    ));
    assert_eq!(
        refused.unwrap_err(),
        khor_catalog::msg::preferred_not_a_relay("http://127.0.0.1:20/")
    );
    assert_eq!(
        fs::read(crate::relay_prefs_path(node.root())).unwrap(),
        bytes
    );
    assert!(!changes.has_changed().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(crate::relay_prefs_path(node.root()))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn a_download_cannot_replace_intervening_local_choices_and_next_import_uses_fresh_revision() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let (_root, node) = seed();
    let rt = runtime();
    let initial = node.relay_plan.revision.clone();
    let (started, captured) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel();
    let owner = Owner::Existing(node.clone());
    let pending = rt.spawn(import_from(
        owner,
        Some(("https://profile.invalid/network.json".into(), None)),
        move |_, _| async move {
            started.send(()).unwrap();
            released.await.unwrap();
            Ok((profile(), None))
        },
    ));
    rt.block_on(captured).unwrap();
    let mut changed = policy();
    changed.advertised_relays = true;
    rt.block_on(resident(
        node.clone(),
        Action::Policy {
            policy: changed.clone(),
        },
    ))
    .unwrap();
    let bytes = fs::read(crate::relay_prefs_path(node.root())).unwrap();
    let mut changes = node.session_revision.subscribe();
    changes.borrow_and_update();
    release.send(()).unwrap();
    let refused = rt.block_on(pending).unwrap().unwrap_err();
    assert_eq!(refused, khor_catalog::msg::network_profile_conflict());
    assert_eq!(
        fs::read(crate::relay_prefs_path(node.root())).unwrap(),
        bytes
    );
    assert_eq!(chosen_relays(node.root()).policy, Some(changed));
    assert!(!changes.has_changed().unwrap());
    let reply = rt
        .block_on(import_from(
            Owner::Existing(node.clone()),
            Some(("https://profile.invalid/network.json".into(), None)),
            |_, _| async { Ok((profile(), None)) },
        ))
        .unwrap()
        .into_settings()
        .unwrap();
    assert_eq!(reply.profile, profile());
    assert!(changes.has_changed().unwrap());
    assert_eq!(node.relay_plan.revision, initial);
    assert_eq!(DOWNLOADS.available_permits(), 1);
    eprintln!(
        "NETWORK_IMPORT actual_commit=true intervening_choice_preserved=true fresh_revision=true active_plan_unchanged=true"
    );
}

#[test]
fn cancelling_a_fetch_releases_bounded_waiters_without_a_late_profile_write() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let (_root, node) = seed();
    let rt = runtime();
    let bytes = fs::read(crate::relay_prefs_path(node.root())).unwrap();
    let changes = node.session_revision.subscribe();
    let (started, captured) = tokio::sync::oneshot::channel();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let pending = rt.spawn(import_from(
        Owner::Existing(node.clone()),
        Some(("https://profile.invalid/network.json".into(), None)),
        move |_, _| async move {
            started.send(()).unwrap();
            released.await.unwrap();
            Ok((profile(), None))
        },
    ));
    rt.block_on(captured).unwrap();
    rt.block_on(async {
        let mut queued = Vec::new();
        for _ in 0..8 {
            queued.push(tokio::spawn(import_from(
                Owner::Existing(node.clone()),
                Some(("https://profile.invalid/network.json".into(), None)),
                |_, _| async { panic!("cancelled queued fetch must not start") },
            )));
        }
        tokio::time::timeout(Duration::from_secs(1), async {
            while DOWNLOAD_WAITING.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let refused = import_from(
            Owner::Existing(node.clone()),
            Some(("https://profile.invalid/network.json".into(), None)),
            |_, _| async { panic!("ninth download waiter must be refused") },
        )
        .await
        .unwrap_err();
        assert_eq!(refused, khor_catalog::msg::network_edit_busy());
        for task in queued {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        }
        pending.abort();
        assert!(pending.await.unwrap_err().is_cancelled());
    });
    assert!(release.send(()).is_err());
    drop(rt);
    assert_eq!(
        fs::read(crate::relay_prefs_path(node.root())).unwrap(),
        bytes
    );
    assert!(!changes.has_changed().unwrap());
    assert_eq!(DOWNLOADS.available_permits(), 1);
    assert_eq!(DOWNLOAD_WAITING.available_permits(), 8);
    eprintln!(
        "NETWORK_FETCH_CANCEL actual_await=true ninth_waiter_busy=true no_late_write=true seats_restored=true"
    );
}

#[test]
fn invalid_url_and_missing_refresh_source_do_not_initialize_a_legacy_identity() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let rt = runtime();
    for input in ["http://profile.invalid/a", "https://profile.invalid/a?x=1"] {
        let why = rt
            .block_on(request(
                root.path(),
                Action::Import {
                    input: input.into(),
                    key: None,
                },
            ))
            .unwrap_err();
        assert_eq!(why, khor_catalog::msg::bad_network_profile_source());
    }
    assert_eq!(
        rt.block_on(request(root.path(), Action::Refresh))
            .unwrap_err(),
        khor_catalog::msg::no_network_profile_source()
    );
    assert_eq!(fs::read_dir(root.path().join(".khor")).unwrap().count(), 0);
}

#[test]
fn a_persisted_policy_with_a_failed_reply_observation_still_wakes_readers() {
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let (_root, node) = seed();
    fs::write(node.root().join(".khor/endpoint.json"), b"{broken").unwrap();
    let rt = runtime();
    let changes = node.session_revision.subscribe();
    let mut changed = policy();
    changed.advertised_relays = true;
    let reply = rt.block_on(resident(
        node.clone(),
        Action::Policy {
            policy: changed.clone(),
        },
    ));
    let why = reply.unwrap_err();
    let prefix = khor_catalog::msg::network_edit_unconfirmed("");
    assert!(why.starts_with(prefix.trim_end()), "{why}");
    assert_eq!(chosen_relays(node.root()).policy, Some(changed));
    assert!(changes.has_changed().unwrap());
    eprintln!(
        "NETWORK_UNCONFIRMED actual_persisted_write=true reply_observation_failed=true readers_woken=true"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn cancelled_network_disk_work_keeps_its_seat_until_the_actual_fifo_read_finishes() {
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
    impl Block {
        fn finish(mut self) -> bool {
            let _ = self.release.take().unwrap().send(());
            self.thread.take().unwrap().join().unwrap()
        }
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
        let path = crate::relay_prefs_path(node.root());
        let bytes = fs::read(&path).unwrap();
        let permissions = fs::metadata(&path).unwrap().permissions();
        fs::remove_file(&path).unwrap();
        let raw = CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        let (entered_tx, entered) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let thread = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(2);
            let (mut writer, seen) = loop {
                match fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&path)
                {
                    Ok(writer) => break (writer, true),
                    Err(error) if error.raw_os_error() == Some(libc::ENXIO) => {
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
                    Err(error) => panic!("private relay preferences: {error}"),
                }
            };
            let _ = entered_tx.send(seen);
            let _ = released.recv_timeout(Duration::from_secs(3));
            let restored = path.with_extension("network-restored");
            fs::write(&restored, &bytes).unwrap();
            fs::set_permissions(&restored, permissions).unwrap();
            fs::rename(restored, &path).unwrap();
            writer.write_all(&bytes).unwrap();
            seen
        });
        Block {
            entered,
            release: Some(release),
            thread: Some(thread),
        }
    }
    let _serial = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    let (_first_root, first) = seed();
    let (_second_root, second) = seed();
    let rt = runtime();
    let mut changed = policy();
    changed.advertised_relays = true;
    let mut first_changes = first.session_revision.subscribe();
    let blocked = block(&first);
    let caller = rt.spawn(resident(
        first.clone(),
        Action::Policy {
            policy: changed.clone(),
        },
    ));
    assert!(
        blocked
            .entered
            .recv_timeout(Duration::from_secs(3))
            .unwrap(),
        "the actual persisted relay reader must open the FIFO"
    );
    caller.abort();
    assert!(rt.block_on(caller).unwrap_err().is_cancelled());
    let mut next = rt.spawn(resident(
        second.clone(),
        Action::Policy {
            policy: changed.clone(),
        },
    ));
    rt.block_on(async {
        assert!(
            tokio::time::timeout(Duration::from_millis(80), &mut next)
                .await
                .is_err(),
            "a different node cannot bypass the still-running filesystem work"
        );
        let mut queued = Vec::new();
        for _ in 0..7 {
            queued.push(tokio::spawn(resident(second.clone(), Action::Settings)));
        }
        tokio::time::timeout(Duration::from_secs(1), async {
            while WAITING.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            resident(second.clone(), Action::Settings)
                .await
                .unwrap_err(),
            khor_catalog::msg::network_edit_busy()
        );
        for task in queued {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        }
    });
    assert_eq!(chosen_relays(second.root()).policy, Some(policy()));
    assert!(blocked.finish());
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), next)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
    assert_eq!(chosen_relays(first.root()).policy, Some(changed.clone()));
    assert_eq!(chosen_relays(second.root()).policy, Some(changed));
    assert!(first_changes.has_changed().unwrap());
    first_changes.borrow_and_update();
    assert_eq!(WORK.available_permits(), 1);
    assert_eq!(WAITING.available_permits(), 8);
    eprintln!(
        "NETWORK_CANCELLATION actual_fifo=true caller_cancelled=true different_node_waited=true ninth_waiter_busy=true accepted_write_completed=true"
    );
}
