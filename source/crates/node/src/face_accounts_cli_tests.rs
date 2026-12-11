use super::*;
use serde_json::json;
use std::{fs, io::Write, path::PathBuf, time::Duration};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>, String) {
    assert!(!crate::quota::as_the_account(), "private HOME required");
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let n = Arc::new(Node::open_hosting(root.path().to_owned(), "cli-accounts", false).unwrap());
    let a = n
        .register_account(
            "same",
            Provider::Deepseek,
            AccountKind::Bill,
            None,
            "synthetic-physical-account-key",
            None,
        )
        .unwrap();
    (root, n, a.id)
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
struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    payload: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::remove_file(&path);
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let guardian = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        Self {
            path,
            guardian: Some(guardian),
            payload,
        }
    }
    fn readers_started(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|p| fs::read_link(p.path()).is_ok_and(|p| p == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.payload).unwrap();
            file.write_all(&self.payload).unwrap();
            drop(file); // EOF lets the actual read_to_string finish.
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}
fn adopted() -> Vec<u8> {
    serde_json::to_vec(&crate::accounts::sub_provider_words()).unwrap()
}

#[test]
fn list_keeps_exact_columns_unknown_words_bounded_named_frames_and_original_budgets() {
    let mut rows = vec![AccountListing {
        id: "id".into(),
        name: "name".into(),
        provider: Provider::Other("new-vendor".into()),
        kind: AccountKind::Other("new-kind".into()),
        home: "original shown name".into(),
        base_url: Some("original URL".into()),
    }];
    let expected = serde_json::to_value(&rows).unwrap();
    let bytes =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceAccountList { rows: rows.clone() })
            .unwrap();
    let crate::ipc::Reply::FaceAccountList { rows: decoded } =
        crate::proto::decode(&bytes).unwrap()
    else {
        panic!("list reply")
    };
    assert_eq!(serde_json::to_value(decoded).unwrap(), expected);
    assert_eq!(expected[0].as_object().unwrap().len(), 6);
    rows[0].name = "x".repeat(crate::proto::MAX_FRAME + 1);
    let too_large = crate::ipc::encode_reply(&crate::ipc::Reply::FaceAccountList { rows }).unwrap();
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&too_large).unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    assert_eq!(
        crate::ipc::Op::FaceAccountList.deadline(),
        crate::ipc::DEADLINE_SLOW
    );
    assert_eq!(
        crate::ipc::Op::FaceAccountEdit {
            edit: AccountEdit::RemoveNamed { which: "id".into() }
        }
        .deadline(),
        crate::ipc::DEADLINE_LOCAL
    );
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "ACCOUNT_LIST_WIRE exact_six_fields=true unknown_words_preserved=true named_bounded_frame=true original_hops_bytes=true slow_adoption_budget=true original_edit_budget=true"
    );
}
#[test]
fn name_resolution_keeps_id_priority_and_original_ambiguity_on_existing_node() {
    let rt = runtime();
    let (root, n, id) = node();
    let second = n
        .register_account(
            "same",
            Provider::Deepseek,
            AccountKind::Bill,
            None,
            "synthetic-second-key",
            None,
        )
        .unwrap()
        .id;
    let named_id = n
        .register_account(
            &id,
            Provider::Deepseek,
            AccountKind::Bill,
            None,
            "synthetic-third-key",
            None,
        )
        .unwrap()
        .id;
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    let mut changes = n.session_revision.subscribe();
    assert_eq!(
        rt.block_on(resident(
            n.clone(),
            AccountEdit::RemoveNamed {
                which: "same".into()
            }
        ))
        .unwrap_err(),
        khor_catalog::cli::account_name_ambiguous("same")
    );
    assert!(!changes.has_changed().unwrap());
    rt.block_on(resident(
        n.clone(),
        AccountEdit::RemoveNamed { which: id.clone() },
    ))
    .unwrap()
    .into_changed()
    .unwrap();
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    let remaining = n.accounts().unwrap();
    assert!(!remaining.iter().any(|a| a.id == id));
    assert!(remaining.iter().any(|a| a.id == named_id));
    assert!(!root.path().join(".khor/keys").join(&id).exists());
    rt.block_on(resident(
        n.clone(),
        AccountEdit::RemoveNamed {
            which: "same".into(),
        },
    ))
    .unwrap()
    .into_changed()
    .unwrap();
    assert!(!n.accounts().unwrap().iter().any(|a| a.id == second));
    assert_eq!(
        rt.block_on(resident(
            n,
            AccountEdit::RemoveNamed {
                which: "absent".into()
            }
        ))
        .unwrap_err(),
        khor_catalog::msg::no_such_account("absent")
    );
    eprintln!(
        "ACCOUNT_NAMED actual_existing_node=true constructor_fence=true id_priority=true original_ambiguity_and_missing=true actual_key_removed=true success_only_event=true"
    );
}
#[test]
fn actual_adoption_read_keeps_node_and_seat_after_timeout_with_eight_inherited_waiters() {
    let rt = runtime();
    let (root, n, _) = node();
    let weak = Arc::downgrade(&n);
    let mut stall = ReadStall::new(root.path().join(".khor/subs-adopted.json"), adopted());
    let by = tokio::time::Instant::now() + Duration::from_secs(2);
    let first = rt.spawn(crate::deadline::scope(by, list_resident(n.clone())));
    until(&rt, || {
        stall.readers_started() && LISTS.available_permits() == 0
    });
    let mut waits = Vec::new();
    for _ in 0..8 {
        waits.push(rt.spawn(crate::deadline::scope(by, list_resident(n.clone()))));
    }
    until(&rt, || LIST_WAITING.available_permits() == 0);
    assert_eq!(
        rt.block_on(list_resident(n.clone())).unwrap_err(),
        khor_catalog::msg::account_edit_busy()
    );
    waits.pop().unwrap().abort();
    until(&rt, || LIST_WAITING.available_permits() == 1);
    drop(n);
    assert!(rt.block_on(first).unwrap().is_err());
    for waiter in waits {
        assert!(rt.block_on(waiter).unwrap().is_err());
    }
    assert!(tokio::time::Instant::now() < by + Duration::from_secs(1));
    assert!(
        weak.upgrade().is_some()
            && LISTS.available_permits() == 0
            && LIST_WAITING.available_permits() == 8
    );
    let (_other, independent, _) = node();
    assert_eq!(independent.accounts().unwrap().len(), 1);
    stall.release();
    until(&rt, || {
        weak.upgrade().is_none() && LISTS.available_permits() == 1
    });
    eprintln!(
        "ACCOUNT_LIST_FIFO actual_adoption_read=true caller_expired=true node_and_seat_retained=true eight_waiters=true ninth_busy=true cancelled_waiter_returned=true inherited_deadline_not_restarted=true independent_node_readable=true seat_returns_after_actual_io=true"
    );
}
#[test]
fn cancelled_jobs_in_saturated_blocking_pool_never_start_list_or_name_removal() {
    for listing in [true, false] {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (started, entered) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let occupied = rt.spawn_blocking(move || {
            started.send(()).unwrap();
            let _ = blocked.recv();
        });
        entered.recv_timeout(Duration::from_secs(8)).unwrap();
        let (root, n, id) = node();
        let weak = Arc::downgrade(&n);
        let mut stall = ReadStall::new(root.path().join(".khor/subs-adopted.json"), adopted());
        let job = rt.spawn(async move {
            if listing {
                list_resident(n).await.map(|_| ())
            } else {
                resident(n, AccountEdit::RemoveNamed { which: id })
                    .await
                    .map(|_| ())
            }
        });
        until(&rt, || {
            if listing {
                LISTS.available_permits() == 0
            } else {
                EDITS.available_permits() == 0
            }
        });
        job.abort();
        assert!(rt.block_on(job).unwrap_err().is_cancelled());
        assert!(weak.upgrade().is_some() && !stall.readers_started());
        drop(release);
        rt.block_on(occupied).unwrap();
        until(&rt, || {
            weak.upgrade().is_none()
                && if listing {
                    LISTS.available_permits() == 1
                } else {
                    EDITS.available_permits() == 1
                }
        });
        assert!(!stall.readers_started());
        stall.release();
        let reopened = Node::open_hosting(root.path().to_owned(), "reopen", false).unwrap();
        let accounts = reopened.accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert!(
            root.path()
                .join(".khor/keys")
                .join(&accounts[0].id)
                .is_file()
        );
    }
    eprintln!(
        "ACCOUNT_POOL actual_saturated_pool=true both_list_and_named_edit=true cancelled_job_retains_node_until_discard=true no_late_adoption_read=true no_late_key_removal=true seats_return_after_discard=true"
    );
}
#[test]
fn actual_blocked_endpoint_lookup_keeps_metadata_seat_until_read_finishes_without_initialization() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let payload = serde_json::to_vec(
        &json!({"id":"old","addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"old"}),
    )
    .unwrap();
    let mut stall = ReadStall::new(root.path().join(".khor/endpoint.json"), payload);
    let path = root.path().to_owned();
    let by = tokio::time::Instant::now() + Duration::from_millis(200);
    let job = rt.spawn(crate::deadline::scope(by, async move {
        list_on_resident(&path).await
    }));
    until(&rt, || {
        stall.readers_started() && METADATA.available_permits() == 0
    });
    assert!(rt.block_on(job).unwrap().is_err());
    assert_eq!(METADATA.available_permits(), 0);
    assert!(!root.path().join(".khor/identity.key").exists());
    stall.release();
    until(&rt, || METADATA.available_permits() == 1);
    assert!(!root.path().join(".khor/identity.key").exists());
    eprintln!(
        "ACCOUNT_METADATA actual_endpoint_read_blocked=true inherited_deadline=true metadata_seat_retained_until_actual_read=true no_second_identity=true seat_returns=true"
    );
}
