//! Original SSH join outcomes use the selected foreground owner, under a real constructor fence.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, runtime};
use khor_gui_core::{
    add::{AddAsk, LoginAsk},
    client::Client,
};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

async fn begin(client: &Client, _root: &Path, token: String, ask: AddAsk) -> Result<(), String> {
    client.add_start(token, ask).await
}
async fn promote(
    client: &Client,
    _root: &Path,
    token: String,
    machine: String,
) -> Result<(), String> {
    client.promote_start(token, machine).await
}
async fn copy_id(client: &Client, _root: &Path, ask: LoginAsk) -> Result<String, String> {
    client.open_copy_id(ask).await
}
fn ask(on: Option<String>) -> AddAsk {
    AddAsk {
        host: "  127.0.0.1  ".into(),
        port: Some(1),
        jump: None,
        on,
        identity: None,
        secret: None,
        install: false,
    }
}
fn login() -> LoginAsk {
    LoginAsk {
        host: "127.0.0.1".into(),
        port: Some(2222),
        jump: Some("jump fixture".into()),
        identity: Some("key 中 path".into()),
    }
}
fn token() -> String {
    khor_node::link::fresh_hex().unwrap()
}
fn finish(token: &str) -> khor_gui_core::add::AddEnd {
    let by = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(done) = khor_gui_core::add::add_read(token).unwrap().done {
            return done;
        }
        assert!(Instant::now() < by, "SSH job did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn selected_routed_add_uses_the_actual_roster_without_cold_construction() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "join-route");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let missing = format!("missing-{}", token());
    let devices = owner.node.devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, owner.node.device_str());
    let expected = khor_catalog::msg::no_such_machine(
        &missing,
        devices[0].label.as_deref().unwrap_or(&devices[0].name),
    );
    let held = owner.fence_without_metadata();
    let key = token();
    rt.block_on(begin(
        &owner.client,
        &owner.root.0,
        key.clone(),
        ask(Some(missing)),
    ))
    .unwrap();
    let result = finish(&key);
    owner.root.observe(json!({"case":"actual-join-route","actualError":result.error,"expectedError":expected,"constructorFenceProved":true,"identityKept":fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists()}));
    assert_eq!(result.error.as_deref(), Some(expected.as_str()));
    // A secret is still refused before contacting another sponsor. It is
    // never stored locally or embedded in a device-network AddOverSsh request.
    for passphrase in [false, true] {
        let machine = format!("other-sponsor-{}", token());
        let mut remote = ask(Some(machine.clone()));
        remote.secret = Some("fixture-only-never-forwarded-secret".into());
        if passphrase {
            remote.identity = Some("fixture-key-path".into());
        }
        let expected = if passphrase {
            khor_catalog::msg::add_on_no_passphrase(&machine)
        } else {
            khor_catalog::msg::add_on_no_password(&machine)
        };
        let key = token();
        rt.block_on(begin(&owner.client, &owner.root.0, key.clone(), remote))
            .unwrap();
        assert_eq!(finish(&key).error.as_deref(), Some(expected.as_str()));
        assert!(khor_gui_core::add::add_read(&key).unwrap().marks.is_empty());
    }
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    owner.close();
}

#[test]
fn selected_promotion_uses_the_actual_roster_without_cold_construction() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "join-promote");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let missing = format!("missing-{}", token());
    let expected = owner.node.promote(&missing, &mut |_, _| {}).unwrap_err();
    let held = owner.fence_without_metadata();
    let key = token();
    rt.block_on(promote(&owner.client, &owner.root.0, key.clone(), missing))
        .unwrap();
    let result = finish(&key);
    owner.root.observe(json!({"case":"actual-join-promote","actualError":result.error,"expectedError":expected,"constructorFenceProved":true,"identityKept":fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists()}));
    assert_eq!(result.error.as_deref(), Some(expected.as_str()));
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    owner.close();
}

#[test]
fn selected_copy_id_keeps_the_actual_nonhosting_refusal_without_cold_construction() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "join-copy-id");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let expected = owner
        .node
        .open_persistent(
            khor_node::kind::SHELL,
            "ssh-copy-id",
            &["/bin/true".into()],
            (80, 24),
        )
        .unwrap_err();
    let held = owner.fence_without_metadata();
    let result = rt.block_on(copy_id(&owner.client, &owner.root.0, login()));
    owner.root.observe(json!({"case":"actual-join-copy-id","actualError":result.as_ref().err(),"expectedError":expected,"constructorFenceProved":true,"identityKept":fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists()}));
    assert_eq!(result.unwrap_err(), expected);
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(held);
    owner.close();
}

#[test]
fn explicit_root_invalid_join_keeps_validation_before_identity_or_job() {
    let root = Scratch::new("join-invalid");
    let mut invalid = ask(None);
    invalid.host = " \n ".into();
    let key = token();
    assert_eq!(
        khor_gui_core::add::add_start(&root.0, key.clone(), invalid).unwrap_err(),
        khor_catalog::msg::add_need_host()
    );
    assert!(khor_gui_core::add::add_read(&key).is_err());
    assert!(!root.0.join(".khor").exists());
}

#[test]
fn starting_stopped_and_actual_retired_join_owners_never_construct_or_switch() {
    let rt = runtime();
    let root = Scratch::new("join-lifecycle");
    let (client, startup) = Client::starting(root.0.clone());
    for (expected, stopped) in [
        (khor_catalog::msg::app_node_starting(), false),
        (khor_catalog::msg::app_node_stopped(), true),
    ] {
        if stopped {
            startup.finished(Ok(()));
        }
        let key = token();
        assert_eq!(
            rt.block_on(client.add_start(key.clone(), ask(None)))
                .unwrap_err(),
            expected
        );
        assert_eq!(
            rt.block_on(client.promote_start(key.clone(), "missing".into()))
                .unwrap_err(),
            expected
        );
        assert_eq!(
            rt.block_on(client.open_copy_id(login())).unwrap_err(),
            expected
        );
        assert!(khor_gui_core::add::add_read(&key).is_err());
        assert!(!root.0.join(".khor").exists());
    }
    let mut owner = Served::start_isolated(&rt, "join-retired");
    owner.close();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let replacement = json!({"id":"17".repeat(32),"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"replacement","face_join":true}).to_string();
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    fs::write(&endpoint, &replacement).unwrap();
    let key = token();
    rt.block_on(owner.client.add_start(key.clone(), ask(None)))
        .unwrap();
    assert_eq!(
        finish(&key).error.as_deref(),
        Some(khor_catalog::msg::reach_needs_serve())
    );
    let key = token();
    rt.block_on(owner.client.promote_start(key.clone(), "missing".into()))
        .unwrap();
    assert_eq!(
        finish(&key).error.as_deref(),
        Some(khor_catalog::msg::reach_needs_serve())
    );
    assert_eq!(
        rt.block_on(owner.client.open_copy_id(login())).unwrap_err(),
        khor_catalog::msg::reach_needs_serve()
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read_to_string(endpoint).unwrap(), replacement);
    owner.root.observe(json!({"case":"join-owner-lifecycle","startingAndStoppedRefusedBeforeJob":true,"actualRetiredOwnerRefused":true,"noReplacementContact":true}));
}

#[test]
fn external_join_keeps_one_token_original_step_projection_and_local_secret_redaction() {
    use khor_node::{face_join, ipc, join, satellite::Refusal};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let root = Scratch::new("join-wire");
    root.no_relays();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint = root.0.join(".khor/endpoint.json");
    let original = json!({"id":"18".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"join-private","face_join":true}).to_string();
    fs::write(&endpoint, &original).unwrap();
    let key = token();
    let expected = key.clone();
    let server = rt.spawn(async move {
        for round in 0..2 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let handoff: ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, "join-private");
            assert!(!format!("{:?}", handoff.op).contains("fixture-local-secret"));
            let ipc::Op::FaceJoin { request } = handoff.op else {
                panic!("another operation")
            };
            let run = if round == 0 {
                let face_join::Request::Add { token, ask } = request else {
                    panic!("not initial add")
                };
                assert_eq!(token, expected);
                assert_eq!(ask.host, "127.0.0.1");
                assert_eq!(ask.port, Some(1));
                assert_eq!(ask.secret.as_deref(), Some("fixture-local-secret"));
                assert!(!ask.install);
                join::Run::default()
            } else {
                let face_join::Request::Read { token } = request else {
                    panic!("add was replayed")
                };
                assert_eq!(token, expected);
                join::Run {
                    marks: vec![
                        (join::Step::Connect, join::Mark::Live),
                        (
                            join::Step::Connect,
                            join::Mark::Refused(Refusal::Key, "原拒绝 中".into()),
                        ),
                        (
                            join::Step::Satellite,
                            join::Mark::Done("last original mark".into()),
                        ),
                    ],
                    done: Some(Err("original join refusal".into())),
                }
            };
            stream
                .write_all(
                    &khor_node::proto::encode(&ipc::Reply::FaceJoin {
                        value: face_join::Reply::Run(run),
                    })
                    .unwrap(),
                )
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        listener
    });
    let client = fixture::external(&root);
    let mut request = ask(None);
    request.secret = Some("fixture-local-secret".into());
    rt.block_on(client.add_start(key.clone(), request)).unwrap();
    let done = finish(&key);
    assert_eq!(done.error.as_deref(), Some("original join refusal"));
    assert_eq!(done.refusal, Some(khor_gui_core::add::AddRefusal::Key));
    let run = khor_gui_core::add::add_read(&key).unwrap();
    assert_eq!(run.marks.len(), 2);
    assert_eq!(run.marks[0].note, "原拒绝 中");
    assert_eq!(run.marks[1].note, "last original mark");
    let listener = rt.block_on(server).unwrap();
    rt.block_on(client.add_start(key, ask(Some("another-machine".into()))))
        .unwrap();
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(150), listener.accept()).await
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(endpoint).unwrap(), original);
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"case":"join-wire-projection","wireOnly":true,"oneAdmissionOneRead":true,"sameTokenNeverResubmitted":true,"originalMarksAndRefusal":true,"localSecretDebugRedacted":true,"noIdentity":true}));
}

#[test]
fn external_join_does_not_move_progress_or_replay_admission_to_a_replacement() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let root = Scratch::new("join-wire-replacement");
    root.no_relays();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    let endpoint = root.0.join(".khor/endpoint.json");
    fs::write(&endpoint, json!({"id":"19".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"join-original","face_join":true}).to_string()).unwrap();
    let changed = json!({"id":"20".repeat(32),"addrs":[],"pid":std::process::id()+1,"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"join-replacement","face_join":true}).to_string();
    let path = endpoint.clone();
    let next = changed.clone();
    let key = token();
    let expected = key.clone();
    let server = rt.spawn(async move {
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut bytes = Vec::new();
        (&mut stream)
            .take(65536)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let handoff: khor_node::ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
        assert_eq!(handoff.cookie, "join-original");
        let khor_node::ipc::Op::FaceJoin {
            request: khor_node::face_join::Request::Promote { token, machine },
        } = handoff.op
        else {
            panic!("wrong initial request")
        };
        assert_eq!(token, expected);
        assert_eq!(machine, "original-machine");
        fs::write(path, next).unwrap();
        stream
            .write_all(
                &khor_node::proto::encode(&khor_node::ipc::Reply::FaceJoin {
                    value: khor_node::face_join::Reply::Run(khor_node::join::Run::default()),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
    });
    let client = fixture::external(&root);
    rt.block_on(client.promote_start(key.clone(), "original-machine".into()))
        .unwrap();
    assert_eq!(
        finish(&key).error.as_deref(),
        Some(khor_catalog::msg::app_node_stopped())
    );
    rt.block_on(server).unwrap();
    rt.block_on(client.promote_start(key, "replacement-machine".into()))
        .unwrap();
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read_to_string(endpoint).unwrap(), changed);
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"case":"join-wire-generation","wireOnly":true,"noProgressToReplacement":true,"noAdmissionReplay":true,"noIdentity":true}));
}
