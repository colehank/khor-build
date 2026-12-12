//! Selected owner boundaries for the original agent and subscription operations.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

fn fence(owner: &Served<'_>, remove_publication: bool) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(owner.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    let by = Instant::now() + Duration::from_secs(8);
    loop {
        match gate.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) => {
                assert!(
                    Instant::now() < by,
                    "startup did not release the constructor fence"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("constructor fence: {error}"),
        }
    }
    assert!(khor_node::Node::try_open(owner.root.0.clone()).is_err());
    if remove_publication {
        fs::remove_file(owner.root.0.join(".khor/endpoint.json")).unwrap();
    }
    gate
}

async fn controls(client: &Client, owner: &Served<'_>) {
    let paths = [
        "agent-opened",
        "opened",
        "subs-adopted.json",
        "codex-title.json",
    ];
    let before: Vec<_> = paths
        .iter()
        .map(|name| fs::read(owner.root.0.join(".khor").join(name)).ok())
        .collect();
    assert_eq!(
        client
            .agent_recognition(owner.node.device_str(), "read", None)
            .await
            .unwrap_err(),
        khor_catalog::msg::recognition_computer()
    );
    assert!(
        client
            .subscription_candidates(owner.node.device_str())
            .await
            .unwrap()
            .is_empty()
    );
    let provider = "not-a-private-subscription-provider";
    assert_eq!(
        client
            .import_subscription(owner.node.device_str(), provider)
            .await
            .unwrap_err(),
        khor_catalog::msg::no_such_provider(provider)
    );
    let original_refusal = owner
        .node
        .start_session("/private/no-workspace", "", "chat", "")
        .unwrap_err();
    assert_eq!(
        client
            .open_session("/private/no-workspace", "", "chat", "", "", None)
            .await
            .unwrap_err(),
        original_refusal
    );
    for (name, previous) in paths.iter().zip(before) {
        assert_eq!(
            fs::read(owner.root.0.join(".khor").join(name)).ok(),
            previous,
            "changed {name}"
        );
    }
}

#[test]
fn owned_agent_controls_keep_the_selected_node_without_publication_or_another_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "agent-controls-owned");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let gate = fence(&owner, true);
    rt.block_on(controls(&owner.client, &owner));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    drop(gate);
}

#[test]
fn external_agent_controls_reach_the_actual_published_owner_with_the_constructor_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "agent-controls-external");
    let client = fixture::external(&owner.root);
    let gate = fence(&owner, false);
    rt.block_on(controls(&client, &owner));
    assert!(client.node().unwrap().is_none());
    drop(gate);
}

#[test]
fn shared_agent_controls_use_the_supplied_node_and_leave_the_callers_other_root_untouched() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "agent-controls-shared");
    let caller = fixture::Scratch::new("agent-controls-other-root");
    let gate = fence(&owner, true);
    let answer = |command, args| {
        khor_gui_core::api::answer_on(rt.handle(), &caller.0, Some(&owner.node), command, args)
    };
    assert_eq!(
        answer(
            "agent_recognition",
            json!({"machine":owner.node.device_str(),"action":"read"})
        )
        .unwrap_err(),
        khor_catalog::msg::recognition_computer()
    );
    let raw = answer(
        "subscription_candidates",
        json!({"machine":owner.node.device_str()}),
    )
    .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), json!([]));
    let provider = "not-a-private-subscription-provider";
    assert_eq!(
        answer(
            "import_subscription",
            json!({"machine":owner.node.device_str(),"provider":provider})
        )
        .unwrap_err(),
        khor_catalog::msg::no_such_provider(provider)
    );
    assert_eq!(
        answer(
            "open_session",
            json!({"dir":"/private/no-workspace","form":"chat"})
        )
        .unwrap_err(),
        owner
            .node
            .start_session("/private/no-workspace", "", "chat", "")
            .unwrap_err()
    );
    assert!(!caller.0.join(".khor").exists());
    drop(gate);
}

async fn unavailable(client: &Client) {
    assert!(
        client
            .agent_recognition("explicit-computer", "read", None)
            .await
            .is_err()
    );
    assert!(
        client
            .subscription_candidates("explicit-computer")
            .await
            .is_err()
    );
    assert!(
        client
            .import_subscription("explicit-computer", "codex")
            .await
            .is_err()
    );
    assert!(
        client
            .open_session(
                "/opaque/workspace",
                "original title",
                "chat",
                "codex",
                "",
                Some("original-managed-agent-token")
            )
            .await
            .is_err()
    );
}

#[test]
fn starting_stopped_failed_and_absent_external_agent_controls_create_no_identity() {
    let rt = runtime();
    for state in ["starting", "stopped", "failed", "external"] {
        let root = fixture::Scratch::new(state);
        let (client, startup) = Client::starting(root.0.clone());
        match state {
            "stopped" => startup.finished(Ok(())),
            "failed" => startup.finished(Err("fixture startup failed".into())),
            "external" => startup.external_ready(),
            _ => {}
        }
        rt.block_on(unavailable(&client));
        assert!(!root.0.join(".khor").exists());
    }
}

#[test]
fn a_retired_owned_node_never_rebinds_to_a_replacement_publication() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "agent-controls-retired");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    owner.close();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-agent-replacement","face_agent_open":true}).to_string()).unwrap();
    rt.block_on(unavailable(&owner.client));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
}

#[test]
fn an_old_external_owner_without_agent_start_capability_is_not_contacted_or_replaced() {
    let rt = runtime();
    let root = fixture::Scratch::new("agent-controls-old-capability");
    root.no_relays();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-agent-old"}).to_string()).unwrap();
    let client = fixture::external(&root);
    assert!(
        rt.block_on(client.open_session(
            "/opaque/workspace",
            "original title",
            "chat",
            "codex",
            "",
            Some("original-managed-agent-token")
        ))
        .is_err()
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(!root.0.join(".khor/identity.key").exists());
    assert!(!root.0.join(".khor/agent-opened").exists());
}

#[test]
fn wrong_external_replies_and_lost_agent_write_receipts_never_replay_or_construct_a_node() {
    use std::io::{Read, Write};
    #[derive(serde::Deserialize)]
    struct Request {
        cookie: String,
        op: khor_node::ipc::Op,
    }
    let rt = runtime();
    for case in 0..5 {
        let root = fixture::Scratch::new("agent-controls-lost-reply");
        root.no_relays();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-agent-reply","ipc_max_version":2,"face_agent_open":true}).to_string()).unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let by = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < by, "agent request was not delivered");
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("agent listener: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut first = [0];
            stream.read_exact(&mut first).unwrap();
            let bytes = if first[0] == 0xff {
                let mut header = [0; 21];
                header[0] = first[0];
                stream.read_exact(&mut header[1..]).unwrap();
                assert_eq!(&header[..9], b"\xffKHORIPC2");
                let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                assert!(count > 0 && count <= 64 * 1024);
                let mut bytes = vec![0; count];
                stream.read_exact(&mut bytes).unwrap();
                bytes
            } else {
                let mut bytes = first.to_vec();
                Read::by_ref(&mut stream)
                    .take(64 * 1024 - 1)
                    .read_to_end(&mut bytes)
                    .unwrap();
                bytes
            };
            let request: Request = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "fixture-only-agent-reply");
            match request.op {
                khor_node::ipc::Op::RecognitionOn { machine, action } => {
                    assert!(case <= 1);
                    assert_eq!(machine, "explicit-original-target");
                    assert_eq!(
                        action,
                        if case == 0 {
                            khor_node::recognition::Action::Read
                        } else {
                            khor_node::recognition::Action::Enable(
                                khor_node::recognition::Agent::Codex,
                            )
                        }
                    );
                }
                khor_node::ipc::Op::SubscriptionsOn { machine, action } => {
                    assert!(case == 2 || case == 3);
                    assert_eq!(machine, "explicit-original-target");
                    match action {
                        khor_node::subscriptions::Action::Discover => assert_eq!(case, 2),
                        khor_node::subscriptions::Action::Import { provider } => {
                            assert_eq!(case, 3);
                            assert_eq!(provider, "codex");
                        }
                    }
                }
                khor_node::ipc::Op::OpenAgentOn {
                    machine,
                    dir,
                    title,
                    form,
                    agent,
                    token,
                } => {
                    assert_eq!(case, 4);
                    assert_eq!(
                        (
                            machine.as_str(),
                            dir.as_str(),
                            title.as_str(),
                            form.as_str(),
                            agent.as_str()
                        ),
                        (
                            "explicit-original-target",
                            "/opaque/workspace",
                            "original title",
                            "chat",
                            "codex"
                        )
                    );
                    assert_eq!(token.as_deref(), Some("original-managed-agent-token"));
                }
                other => panic!("unexpected agent request: {other:?}"),
            }
            if case == 0 || case == 2 {
                stream
                    .write_all(
                        &khor_node::proto::encode(&khor_node::ipc::Reply::FaceReadTooLarge)
                            .unwrap(),
                    )
                    .unwrap();
            }
            drop(stream);
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        });
        let client = fixture::external(&root);
        rt.block_on(async {
            match case {
                0 => {
                    assert!(
                        client
                            .agent_recognition("explicit-original-target", "read", None)
                            .await
                            .is_err()
                    );
                }
                1 => {
                    assert!(
                        client
                            .agent_recognition("explicit-original-target", "enable", Some("codex"))
                            .await
                            .is_err()
                    );
                }
                2 => {
                    assert!(
                        client
                            .subscription_candidates("explicit-original-target")
                            .await
                            .is_err()
                    );
                }
                3 => {
                    assert!(
                        client
                            .import_subscription("explicit-original-target", "codex")
                            .await
                            .is_err()
                    );
                }
                _ => {
                    assert!(
                        client
                            .open_session(
                                "/opaque/workspace",
                                "original title",
                                "chat",
                                "codex",
                                "explicit-original-target",
                                Some("original-managed-agent-token")
                            )
                            .await
                            .is_err()
                    );
                }
            }
        });
        done.send(()).unwrap();
        worker.join().unwrap();
        for name in [
            "identity.key",
            "trust-mutation",
            "agent-opened",
            "opened",
            "subs-adopted.json",
        ] {
            assert!(!root.0.join(".khor").join(name).exists(), "created {name}");
        }
    }
}
