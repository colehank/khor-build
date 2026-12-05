//! Real owner/endpoint and filesystem controls complement the independent
//! App/CLI wire fixture. Run with the other physical-read controls serially.
use super::*;
use crate::face_reach::{self, DeviceName, NamesAt, View};
use khor_core::{ReachOutcome, ReachSeen, ReachView};
use tokio::io::AsyncWriteExt;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn node() -> (tempfile::TempDir, Node) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "reach-owner", false).unwrap();
    node.rename_machine(node.device_str(), "原始名称 / before")
        .unwrap();
    (root, node)
}

fn constructor_fence(root: &Path) -> std::fs::File {
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    fence
}

fn pile_fence(root: &Path) -> std::fs::File {
    let path = khor_sync::devices::devices_dir(root).join(".pile");
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    fence.try_lock().unwrap();
    let other = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    assert!(matches!(
        other.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    fence
}

fn own_name(view: &View) -> &str {
    &view
        .names
        .iter()
        .find(|d| d.id == view.local)
        .unwrap()
        .shown
}

#[test]
fn reach_wire_keeps_all_observation_fields_original_deadlines_and_frame_bound() {
    let outcomes = [
        ReachOutcome::Reached,
        ReachOutcome::Silent,
        ReachOutcome::Refused,
        ReachOutcome::Timeout,
        ReachOutcome::NoName,
        ReachOutcome::Unasked,
        ReachOutcome::Predates,
    ];
    let view = View {
        view: ReachView {
            host: "[::1]".into(),
            port: 2201,
            rows: outcomes
                .into_iter()
                .enumerate()
                .map(|(i, outcome)| {
                    (
                        format!("{i:064x}"),
                        ReachSeen {
                            outcome,
                            ms: Some(i as u32),
                            addr: Some("[::1]:2201".into()),
                            banner: Some("SSH-2.0-original-banner".into()),
                            host_key: Some("ab".repeat(32)),
                            why: Some(format!("reason-{i}")),
                        },
                    )
                })
                .collect(),
            entrance: Some("00".repeat(32)),
            disagree: true,
        },
        local: "00".repeat(32),
        names: vec![DeviceName {
            id: "00".repeat(32),
            shown: "实验室 / 原属主".into(),
        }],
    };
    let expected = serde_json::to_value(&view).unwrap();
    let bytes = crate::ipc::encode_reply(&crate::ipc::Reply::FaceReachProbe { view: view.clone() })
        .unwrap();
    let crate::ipc::Reply::FaceReachProbe { view: actual } = crate::proto::decode(&bytes).unwrap()
    else {
        panic!("typed reach reply required");
    };
    assert_eq!(serde_json::to_value(actual).unwrap(), expected);
    for names in [NamesAt::BeforeBestEffort, NamesAt::AfterRequired] {
        let op = crate::ipc::Op::FaceReachProbe {
            host: "[::1]".into(),
            port: 2201,
            names,
        };
        assert_eq!(op.deadline(), Duration::from_secs(30));
        let crate::ipc::Op::FaceReachProbe {
            host,
            port,
            names: decoded,
        } = crate::proto::decode(&crate::proto::encode(&op).unwrap()).unwrap()
        else {
            panic!("typed reach request required");
        };
        assert_eq!(host, "[::1]");
        assert_eq!(port, 2201);
        assert_eq!(
            serde_json::to_value(decoded).unwrap(),
            serde_json::to_value(names).unwrap()
        );
    }
    assert_eq!(
        crate::ipc::Op::ReachProbe {
            host: "127.0.0.1".into(),
            port: 22
        }
        .deadline(),
        Duration::from_secs(30)
    );
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    let mut oversized = view;
    oversized.names[0].shown = "x".repeat(crate::proto::MAX_FRAME);
    let encoded =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceReachProbe { view: oversized }).unwrap();
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&encoded).unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    eprintln!(
        "REACH_WIRE all_seven_outcomes_and_fields=true original_30s=true old_hops_bytes=true bounded_named_reply=true"
    );
}

#[test]
fn actual_owner_and_endpoint_keep_app_before_and_cli_after_names_across_tcp_probes() {
    let rt = runtime();
    let (root, node) = node();
    let node = Arc::new(node);
    let endpoint = rt
        .block_on(node.bind_client(node.secret_key().clone()))
        .unwrap();
    let original_id = endpoint.id();
    let public = std::fs::read(root.path().join(".khor/root.pub")).unwrap();
    let key = std::fs::read(root.path().join(".khor/root.key")).unwrap();
    let _constructor = constructor_fence(root.path());
    for (when, before, after, expected) in [
        (
            NamesAt::BeforeBestEffort,
            "App before",
            "App during TCP",
            "App before",
        ),
        (
            NamesAt::AfterRequired,
            "CLI before",
            "CLI during TCP",
            "CLI during TCP",
        ),
    ] {
        node.rename_machine(node.device_str(), before).unwrap();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let writer_node = node.clone();
        let writer = rt.spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::task::spawn_blocking(move || {
                writer_node
                    .rename_machine(writer_node.device_str(), after)
                    .unwrap();
            })
            .await
            .unwrap();
            stream.write_all(b"SSH-2.0-actual-owner\r\n").await.unwrap();
        });
        let view = rt
            .block_on(face_reach::with_endpoint(
                node.clone(),
                &endpoint,
                "127.0.0.1",
                port,
                when,
            ))
            .unwrap();
        rt.block_on(writer).unwrap();
        assert_eq!(view.local, node.device_str());
        assert_eq!(own_name(&view), expected);
        assert_eq!(view.view.rows.len(), 1);
        assert_eq!(view.view.rows[0].0, view.local);
        let seen = &view.view.rows[0].1;
        assert_eq!(seen.outcome, ReachOutcome::Reached);
        assert_eq!(seen.banner.as_deref(), Some("SSH-2.0-actual-owner"));
        assert!(seen.ms.is_some() && seen.addr.is_some());
        assert_eq!(endpoint.id(), original_id);
        assert!(!endpoint.is_closed());
    }
    assert_eq!(
        std::fs::read(root.path().join(".khor/root.pub")).unwrap(),
        public
    );
    assert_eq!(
        std::fs::read(root.path().join(".khor/root.key")).unwrap(),
        key
    );
    rt.block_on(endpoint.close());
    eprintln!(
        "REACH_OWNER actual_tcp_twice=true actual_mid_probe_rename=true original_app_before_cli_after=true os_constructor_fence=true original_endpoint_and_identity=true"
    );
}

#[test]
fn real_resident_handoff_answers_both_name_policies_and_the_original_raw_probe() {
    let rt = runtime();
    let (root, node) = node();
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
    let original = owner.current_ears().unwrap();
    let fence = constructor_fence(root.path());
    let endpoint: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.path().join(".khor/endpoint.json")).unwrap())
            .unwrap();
    assert!(
        endpoint["face_read_version"]
            .as_u64()
            .is_some_and(|version| version >= 11)
    );
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let writer = rt.spawn(async move {
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream
                .write_all(b"SSH-2.0-real-resident-handoff\r\n")
                .await
                .unwrap();
        }
    });
    for names in [NamesAt::BeforeBestEffort, NamesAt::AfterRequired] {
        let view = rt
            .block_on(face_reach::on_resident(
                root.path(),
                "127.0.0.1",
                port,
                names,
            ))
            .unwrap()
            .expect("new resident must advertise its reach operation");
        assert_eq!(view.local, owner.device_str());
        assert_eq!(own_name(&view), "原始名称 / before");
        assert_eq!(view.view.rows.len(), 1);
        assert_eq!(view.view.rows[0].1.outcome, ReachOutcome::Reached);
        assert_eq!(
            view.view.rows[0].1.banner.as_deref(),
            Some("SSH-2.0-real-resident-handoff")
        );
    }
    let old = rt
        .block_on(crate::ipc::call(
            endpoint["ipc_port"].as_u64().unwrap() as u16,
            endpoint["ipc_cookie"].as_str().unwrap(),
            crate::ipc::Op::ReachProbe {
                host: "127.0.0.1".into(),
                port,
            },
        ))
        .unwrap();
    assert!(matches!(old, crate::ipc::Reply::ReachProbe {view}
        if view.rows.len()==1 && view.rows[0].1.outcome==ReachOutcome::Reached));
    rt.block_on(writer).unwrap();
    assert!(Arc::ptr_eq(&owner.current_ears().unwrap(), &original));
    assert!(!original.is_closed());
    drop(fence);
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root.path())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(serving).unwrap().unwrap();
    assert!(original.is_closed());
    eprintln!(
        "REACH_RESIDENT actual_server_handoff=true app_and_cli_name_policies=true old_raw_operation=true actual_tcp_three_times=true same_owner_endpoint=true os_constructor_fence=true normal_resident_close=true"
    );
}

#[test]
fn queued_reach_obeys_the_original_shorter_deadline_without_a_late_tcp_probe() {
    let rt = runtime();
    let (_root, node) = node();
    let node = Arc::new(node);
    let endpoint = rt
        .block_on(node.bind_client(node.secret_key().clone()))
        .unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let held = READS.try_acquire_many(READ_SLOTS as u32).unwrap();
    let result = rt.block_on(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(60),
        face_reach::with_endpoint(
            node,
            &endpoint,
            "127.0.0.1",
            port,
            NamesAt::BeforeBestEffort,
        ),
    ));
    assert!(result.is_err());
    assert_eq!(READS.available_permits(), 0);
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    drop(held);
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), listener.accept()).await
        })
        .is_err()
    );
    assert_eq!(READS.available_permits(), READ_SLOTS);
    rt.block_on(endpoint.close());
    eprintln!(
        "REACH_QUEUED original_absolute_deadline=true actual_four_seats=true no_late_tcp_probe=true waiting_and_physical_seats_restored=true"
    );
}

#[test]
fn cancelled_real_device_read_keeps_its_owner_and_physical_seat_until_os_unlock() {
    let rt = runtime();
    let (root, node) = node();
    let node = Arc::new(node);
    let weak = Arc::downgrade(&node);
    let endpoint = Arc::new(
        rt.block_on(node.bind_client(node.secret_key().clone()))
            .unwrap(),
    );
    let pile = pile_fence(root.path());
    let held = READS.try_acquire_many((READ_SLOTS - 1) as u32).unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let job_endpoint = endpoint.clone();
    let caller = rt.spawn(async move {
        crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(500),
            face_reach::with_endpoint(
                node,
                &job_endpoint,
                "127.0.0.1",
                port,
                NamesAt::BeforeBestEffort,
            ),
        )
        .await
    });
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), async {
            while READS.available_permits() != 0 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
    assert!(rt.block_on(caller).unwrap().is_err());
    assert_eq!(READS.available_permits(), 0);
    assert!(
        weak.upgrade().is_some(),
        "admitted physical I/O retains the supplied Node"
    );
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    pile.unlock().unwrap();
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
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), listener.accept()).await
        })
        .is_err()
    );
    rt.block_on(endpoint.close());
    eprintln!(
        "REACH_PHYSICAL actual_device_pile_os_lock=true caller_deadline_expired=true original_owner_and_physical_seat_retained=true release_only_after_unlock=true no_late_tcp_probe=true seats_restored=true"
    );
}

#[test]
fn real_cold_device_names_keep_the_reach_budget_beyond_the_five_second_read_default() {
    let rt = runtime();
    let (root, node) = node();
    let node = Arc::new(node);
    let endpoint = rt
        .block_on(node.bind_client(node.secret_key().clone()))
        .unwrap();
    let pile = pile_fence(root.path());
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(6100));
        pile.unlock().unwrap();
    });
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let writer = rt.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream
            .write_all(b"SSH-2.0-cold-original-budget\r\n")
            .await
            .unwrap();
    });
    let began = std::time::Instant::now();
    let result = rt.block_on(face_reach::with_endpoint(
        node,
        &endpoint,
        "127.0.0.1",
        port,
        NamesAt::BeforeBestEffort,
    ));
    release.join().unwrap();
    let view = result.unwrap();
    rt.block_on(writer).unwrap();
    assert!(began.elapsed() > Duration::from_secs(5));
    assert_eq!(own_name(&view), "原始名称 / before");
    assert_eq!(view.view.rows[0].1.outcome, ReachOutcome::Reached);
    assert_eq!(
        view.view.rows[0].1.banner.as_deref(),
        Some("SSH-2.0-cold-original-budget")
    );
    assert_eq!(READS.available_permits(), READ_SLOTS);
    rt.block_on(endpoint.close());
    eprintln!(
        "REACH_COLD actual_device_pile_os_lock=true real_wait_exceeds_five_seconds=true original_reach_budget=true actual_tcp_after_read=true"
    );
}
