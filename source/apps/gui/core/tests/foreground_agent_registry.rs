//! The four original registry verbs keep their selected owner and result shape.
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

fn known() -> String {
    khor_gui_core::agents::agents_known()
        .into_iter()
        .find(|row| row.argv.is_some())
        .unwrap()
        .id
}
fn fence(owner: &Served<'_>, remove: bool) -> fs::File {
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
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("constructor fence: {error}"),
        }
    }
    assert!(khor_node::Node::try_open(owner.root.0.clone()).is_err());
    if remove {
        fs::remove_file(owner.root.0.join(".khor/endpoint.json")).unwrap();
    }
    gate
}
async fn controls(client: &Client, owner: &Served<'_>) {
    let id = known();
    client.register_known_agent(&id).await.unwrap();
    assert!(owner.node.agent(&id).unwrap().is_some());
    assert_eq!(
        serde_json::to_value(client.agent_seen(&id).await.unwrap()).unwrap(),
        json!({"said":"unasked"})
    );
    assert_eq!(
        client.agent_ask(&id).await.unwrap_err(),
        khor_catalog::msg::agent_ask_needs_a_computer()
    );
    let native = "tui/khor-looking opaque/provider id";
    assert_eq!(
        client.resume_session(&id, native).await.unwrap_err(),
        owner.node.resume_agent_session(&id, native).unwrap_err()
    );
    assert!(!owner.root.0.join(".khor/import-actions").exists());
    assert!(!owner.root.0.join(".khor/agent-opened").exists());
}

#[test]
fn owned_registry_calls_keep_the_actual_node_without_endpoint_metadata_or_a_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "registry-owned");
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
fn external_registry_calls_use_the_real_advertised_owner_and_original_recorded_shape() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "registry-external");
    let client = fixture::external(&owner.root);
    let gate = fence(&owner, false);
    rt.block_on(controls(&client, &owner));
    assert!(client.node().unwrap().is_none());
    drop(gate);
}

#[test]
fn shared_registry_calls_use_the_supplied_node_and_never_touch_another_callers_root() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "registry-shared");
    let caller = fixture::Scratch::new("registry-other-root");
    let gate = fence(&owner, true);
    let id = known();
    let answer = |command, args| {
        khor_gui_core::api::answer_on(rt.handle(), &caller.0, Some(&owner.node), command, args)
    };
    assert_eq!(
        answer("register_known_agent", json!({"id":id})).unwrap(),
        "null"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&answer("agent_seen", json!({"name":id})).unwrap()).unwrap(),
        json!({"said":"unasked"})
    );
    assert_eq!(
        answer("agent_ask", json!({"name":id})).unwrap_err(),
        khor_catalog::msg::agent_ask_needs_a_computer()
    );
    let native = "opaque original provider/session";
    assert_eq!(
        answer("resume_session", json!({"agent":id,"session":native})).unwrap_err(),
        owner.node.resume_agent_session(&id, native).unwrap_err()
    );
    assert!(!caller.0.join(".khor").exists());
    drop(gate);
}

async fn unavailable(client: &Client) {
    assert!(
        client
            .register_known_agent("original-known-id")
            .await
            .is_err()
    );
    assert!(client.agent_seen("original-provider").await.is_err());
    assert!(client.agent_ask("original-provider").await.is_err());
    assert!(
        client
            .resume_session("original-provider", "opaque native session/id")
            .await
            .is_err()
    );
}

#[test]
fn unready_absent_and_old_capability_registry_calls_never_initialize_an_identity() {
    let rt = runtime();
    for state in [
        "starting",
        "stopped",
        "failed",
        "external",
        "old-capability",
    ] {
        let root = fixture::Scratch::new(state);
        let (client, startup) = Client::starting(root.0.clone());
        let listener = if state == "old-capability" {
            root.no_relays();
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-old-registry","ipc_max_version":2}).to_string()).unwrap();
            Some(listener)
        } else {
            None
        };
        match state {
            "stopped" => startup.finished(Ok(())),
            "failed" => startup.finished(Err("fixture startup failed".into())),
            "external" | "old-capability" => startup.external_ready(),
            _ => {}
        }
        rt.block_on(unavailable(&client));
        if let Some(listener) = listener {
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        }
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
    }
}

#[test]
fn retired_registry_calls_do_not_follow_a_new_publication() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "registry-retired");
    owner.close();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-registry-replacement","ipc_max_version":2,"face_agent_registry":true}).to_string()).unwrap();
    rt.block_on(unavailable(&owner.client));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn wrong_stream_kinds_and_lost_write_replies_keep_original_ids_and_never_replay() {
    use std::io::{Read, Write};
    let rt = runtime();
    for case in 0..5 {
        let root = fixture::Scratch::new("registry-lost-reply");
        root.no_relays();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-registry-reply","ipc_max_version":2,"face_agent_registry":true}).to_string()).unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let by = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < by);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("registry listener: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(count < 64 * 1024);
            let mut bytes = vec![0; count];
            stream.read_exact(&mut bytes).unwrap();
            let request: khor_node::ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "fixture-only-registry-reply");
            let khor_node::ipc::Op::FaceAgentRegistry { request } = request.op else {
                panic!("registry operation")
            };
            use khor_node::face_agent_registry::{Reply, Request};
            match request {
                Request::Seen { name } => {
                    assert_eq!(case, 0);
                    assert_eq!(name, "original-provider");
                }
                Request::RegisterKnown { id } => {
                    assert_eq!(case, 1);
                    assert_eq!(id, "original-known-id");
                }
                Request::Ask { name } => {
                    assert!(case == 2 || case == 4);
                    assert_eq!(name, "original-provider");
                }
                Request::Resume { agent, session } => {
                    assert_eq!(case, 3);
                    assert_eq!(agent, "original-provider");
                    assert_eq!(session, "opaque native session/id");
                }
            }
            if case == 0 || case == 4 {
                let data = khor_node::proto::encode(&khor_node::ipc::Reply::FaceAgentRegistry {
                    reply: Reply::Registered,
                })
                .unwrap();
                stream.write_all(b"\xffKHORREG1").unwrap();
                stream
                    .write_all(&(data.len() as u32).to_be_bytes())
                    .unwrap();
                stream.write_all(&data).unwrap();
                stream.write_all(&0u32.to_be_bytes()).unwrap();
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
                    assert!(client.agent_seen("original-provider").await.is_err());
                }
                1 => {
                    assert!(
                        client
                            .register_known_agent("original-known-id")
                            .await
                            .is_err()
                    );
                }
                2 => {
                    assert!(client.agent_ask("original-provider").await.is_err());
                }
                3 => {
                    assert!(
                        client
                            .resume_session("original-provider", "opaque native session/id")
                            .await
                            .is_err()
                    );
                }
                _ => {
                    assert!(
                        client
                            .agent_ask("original-provider")
                            .await
                            .unwrap_err()
                            .contains(khor_catalog::msg::storage_io_write_pending())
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
            "import-actions",
        ] {
            assert!(!root.0.join(".khor").join(name).exists());
        }
    }
}
