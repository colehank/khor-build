use super::*;
use serde_json::json;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn owned_node() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "usage-agent-owner", false).unwrap());
    node.register_agent(
        "dsh",
        &["/original/dsh".into(), "--profile".into(), "work".into()],
    )
    .unwrap();
    node.register_agent(
        "z-custom",
        &["/program with space".into(), "two words".into()],
    )
    .unwrap();
    (root, node)
}

fn expected_agents(node: &Node) -> Vec<AgentView> {
    node.agents()
        .unwrap()
        .into_iter()
        .map(|(name, spec)| AgentView {
            name,
            command: spec.typed(),
        })
        .collect()
}

#[test]
fn complete_usage_and_agent_wire_keep_the_original_frame_limit_and_fields() {
    let view = khor_core::Usage {
        days: vec![khor_core::UsageDay {
            day: "1999-01-02".into(),
            category: "vendor".into(),
            tokens: khor_core::Tokens {
                input: 1,
                cached_input: 2,
                cache_write: 3,
                output: 4,
            },
        }],
        models: vec![khor_core::UsageModelDay {
            day: "1999-01-02".into(),
            category: "vendor".into(),
            model: None,
            tokens: khor_core::Tokens {
                input: 1,
                cached_input: 2,
                cache_write: 3,
                output: 4,
            },
        }],
        unreadable: 37,
        today: Some("2040-01-01".into()),
    };
    let bytes =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceUsage { view: view.clone() }).unwrap();
    let crate::ipc::Reply::FaceUsage { view: actual } = crate::proto::decode(&bytes).unwrap()
    else {
        panic!("typed usage response required")
    };
    assert_eq!(actual, view);
    let row = AgentView {
        name: "z-custom".into(),
        command: "'/program with space' 'two words'".into(),
    };
    let bytes = crate::ipc::encode_reply(&crate::ipc::Reply::FaceAgents {
        rows: vec![row.clone()],
    })
    .unwrap();
    let crate::ipc::Reply::FaceAgents { rows } = crate::proto::decode(&bytes).unwrap() else {
        panic!("typed agent response required")
    };
    assert_eq!(rows, [row]);
    let mut large = view;
    large.days[0].day = "x".repeat(crate::proto::MAX_FRAME);
    for reply in [
        crate::ipc::Reply::FaceUsage { view: large },
        crate::ipc::Reply::FaceAgents {
            rows: vec![AgentView {
                name: "large".into(),
                command: "x".repeat(crate::proto::MAX_FRAME),
            }],
        },
    ] {
        let bytes = crate::ipc::encode_reply(&reply).unwrap();
        assert!(matches!(
            crate::proto::decode::<crate::ipc::Reply>(&bytes).unwrap(),
            crate::ipc::Reply::FaceReadTooLarge
        ));
    }
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "USAGE_AGENTS_WIRE actual_round_trip=true original_all_fields=true original_frame_limit=true bounded_encoder=true old_hops_bytes=true"
    );
}

#[test]
fn real_history_and_registry_remain_owned_with_the_os_constructor_fence_held() {
    let rt = runtime();
    let (root, node) = owned_node();
    let dir = root.path().join(".claude/projects/p");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("s.jsonl"),
        concat!(
            "{\"type\":\"assistant\",\"timestamp\":\"1999-01-02T06:00:00Z\",\"message\":{\"id\":\"old\",\"model\":\"fixture-model\",\"usage\":{\"input_tokens\":1,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":7}}}\n",
            "{\"type\":\"assistant\",\"timestamp\":\"2001-05-06T06:00:00Z\",\"message\":{\"id\":\"later\",\"usage\":{\"input_tokens\":2,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":11}}}\n",
        ),
    )
    .unwrap();
    let original = node.usage_everywhere().unwrap();
    assert_eq!(original.days.len(), 2);
    assert_eq!(
        original.days.iter().map(|v| v.tokens.output).sum::<u64>(),
        18
    );
    assert_eq!(original.models.len(), 2);
    assert!(original.models.iter().any(|v| v.model.is_none()));
    assert!(
        original
            .models
            .iter()
            .any(|v| v.model.as_deref() == Some("fixture-model"))
    );
    assert!(original.today.is_some());
    let agents = expected_agents(&node);
    assert_eq!(agents.iter().filter(|v| v.name == "dsh").count(), 1);
    assert_eq!(
        agents.iter().find(|v| v.name == "dsh").unwrap().command,
        "/original/dsh --profile work"
    );
    assert!(agents.windows(2).all(|v| v[0].name < v[1].name));
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    assert_eq!(rt.block_on(resident_usage(node.clone())).unwrap(), original);
    assert_eq!(rt.block_on(resident_agents(node)).unwrap(), agents);
    eprintln!(
        "USAGE_AGENTS_GATE actual_os_constructor_fence=true real_two_historical_days=true real_named_and_unnamed_models=true original_defaults_and_override=true supplied_owner=true"
    );
}

#[test]
fn expired_usage_and_agent_requests_do_not_wait_or_take_physical_seats() {
    let rt = runtime();
    let (_root, node) = owned_node();
    let physical = READS.available_permits();
    for agents in [false, true] {
        let result = rt.block_on(crate::deadline::scope(tokio::time::Instant::now(), async {
            if agents {
                resident_agents(node.clone()).await.map(|_| ())
            } else {
                resident_usage(node.clone()).await.map(|_| ())
            }
        }));
        assert!(result.is_err());
        assert_eq!(READS.available_permits(), physical);
        assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    }
    eprintln!(
        "USAGE_AGENTS_EXPIRED original_absolute_deadline=true no_physical_admission=true no_queued_request=true"
    );
}

#[test]
fn standalone_registry_keeps_its_original_cold_wait_beyond_the_resident_budget() {
    let rt = runtime();
    let (root, node) = owned_node();
    let expected = expected_agents(&node);
    let mut held = rt.block_on(async {
        let mut held = Vec::new();
        for _ in 0..READ_SLOTS {
            held.push(READS.acquire().await.unwrap());
        }
        held
    });
    let path = root.path().to_owned();
    let mut caller = rt.spawn(async move { agents(&path).await });
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            // The standalone constructor has finished before its actual
            // query queues. Block the registry only after that boundary.
            while JOURNAL_WAITING.available_permits() != 7 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/agents/.pile"))
        .unwrap();
    fence.try_lock().unwrap();
    drop(held.pop().unwrap());
    rt.block_on(async {
        tokio::time::sleep(crate::ipc::DEADLINE_LOCAL + Duration::from_millis(250)).await;
    });
    assert!(
        !caller.is_finished(),
        "standalone must not invent a resident deadline"
    );
    assert_eq!(READS.available_permits(), 0);
    drop(fence);
    let actual = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), &mut caller)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    });
    assert_eq!(actual, expected);
    drop(held);
    assert_eq!(READS.available_permits(), READ_SLOTS);
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    eprintln!(
        "USAGE_AGENTS_COMPAT_WAIT public_standalone=true actual_locked_registry=true beyond_resident_five_seconds=true original_rows_after_release=true physical_seats_restored=true"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn an_actual_blocked_registry_read_keeps_its_physical_seat_after_caller_expiry() {
    let rt = runtime();
    let (root, node) = owned_node();
    let file = root.path().join(".khor/agents/.pile");
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&file)
        .unwrap();
    fence.try_lock().unwrap();
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&file)
        .unwrap();
    assert!(matches!(
        probe.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(probe);
    let open_piles = || {
        std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(Result::ok)
            .filter(|v| std::fs::read_link(v.path()).is_ok_and(|p| p == file))
            .count()
    };
    let before = open_piles();
    let held = rt.block_on(async {
        let mut held = Vec::new();
        for _ in 0..READ_SLOTS - 1 {
            held.push(READS.acquire().await.unwrap());
        }
        held
    });
    let caller = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        resident_agents(node),
    ));
    let by = std::time::Instant::now() + Duration::from_secs(3);
    while open_piles() <= before {
        assert!(
            std::time::Instant::now() < by,
            "worker must actually open the locked pile"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(rt.block_on(caller).unwrap().is_err());
    assert_eq!(READS.available_permits(), 0);
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    drop(fence);
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while READS.available_permits() == 0 {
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
        "USAGE_AGENTS_BLOCKED actual_worker_opened_os_locked_pile=true caller_expired=true physical_permit_retained=true released_after_actual_disk_read=true"
    );
}

#[test]
fn queued_query_cancellation_restores_all_eight_waiters_and_another_owner_can_read() {
    let rt = runtime();
    let (_root, node) = owned_node();
    let (_other_root, other) = owned_node();
    let expected = expected_agents(&other);
    let held = rt.block_on(async {
        let mut held = Vec::new();
        for _ in 0..READ_SLOTS {
            held.push(READS.acquire().await.unwrap());
        }
        held
    });
    let callers: Vec<_> = (0..8)
        .map(|i| {
            let node = node.clone();
            rt.spawn(async move {
                if i % 2 == 0 {
                    resident_usage(node).await.map(|_| ())
                } else {
                    resident_agents(node).await.map(|_| ())
                }
            })
        })
        .collect();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), async {
            while JOURNAL_WAITING.available_permits() != 0 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
    assert!(rt.block_on(resident_agents(node)).is_err());
    for caller in &callers {
        caller.abort();
    }
    for caller in callers {
        assert!(rt.block_on(caller).unwrap_err().is_cancelled());
    }
    assert_eq!(JOURNAL_WAITING.available_permits(), 8);
    assert_eq!(READS.available_permits(), 0);
    drop(held);
    assert_eq!(rt.block_on(resident_agents(other)).unwrap(), expected);
    assert_eq!(READS.available_permits(), READ_SLOTS);
    eprintln!(
        "USAGE_AGENTS_CANCEL eight_actual_waiters=true ninth_busy=true cancelled_queue_restored=true actual_other_owner_read=true no_physical_seat_leaked=true"
    );
}
