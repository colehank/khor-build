//! Maintenance uses the selected identity, including physical and retired boundaries.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use serde_json::{Value, json};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};
async fn exercise(client: &Client, node: &Arc<khor_node::Node>) {
    let identity = fs::read(node.root().join(".khor/identity.key")).unwrap();
    let key = fs::read(node.root().join(".khor/root.key")).unwrap();
    let _ = client.quota_board().await.unwrap();
    let _ = client.import_candidates().await.unwrap();
    assert!(client.import_sessions(Vec::new()).await.unwrap().is_empty());
    let report = client.journal_report(37).await.unwrap();
    let report = std::path::Path::new(&report);
    assert!(report.starts_with(node.root()) && report.is_file());
    assert!(
        client
            .machine_log("wide/all")
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    let checks = client.doctor().await.unwrap();
    assert_eq!(
        checks.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(),
        khor_node::doctor::KEYS
            .iter()
            .copied()
            .filter(|key| khor_node::doctor::applies(key, node.hosts()))
            .collect::<Vec<_>>()
    );
    assert!(!client.doctor_fix("identity").await.unwrap().is_empty());
    assert_eq!(
        fs::read(node.root().join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(fs::read(node.root().join(".khor/root.key")).unwrap(), key);
}
#[test]
fn seven_maintenance_commands_use_selected_actual_node_without_publication_or_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "maintenance-owned");
    let fence = owner.fence_without_metadata();
    rt.block_on(exercise(&owner.client, &owner.node));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert!(Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    drop(fence);
}
#[test]
fn external_maintenance_uses_the_real_resident_without_constructor_fallback() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "maintenance-external");
    let external = fixture::external(&owner.root);
    let fence = owner.fence();
    rt.block_on(exercise(&external, &owner.node));
    assert!(external.node().unwrap().is_none());
    drop(fence);
}
fn api_calls() -> Vec<(&'static str, Value)> {
    vec![
        ("quota_board", json!({})),
        ("import_candidates", json!({})),
        ("import_sessions", json!({"ids":[]})),
        ("journal_report", json!({"minutes":37})),
        ("machine_log", json!({"id":"wide/all"})),
        ("doctor", json!({})),
        ("doctor_fix", json!({"key":"identity"})),
    ]
}
#[test]
fn maintenance_shared_api_uses_supplied_node_and_keeps_a_different_caller_root_untouched() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "maintenance-api");
    let caller = fixture::Scratch::new("maintenance-api-caller");
    let fence = owner.fence_without_metadata();
    for (command, args) in api_calls() {
        let raw =
            khor_gui_core::api::answer_on(rt.handle(), &caller.0, Some(&owner.node), command, args)
                .unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        match command {
            "journal_report" => {
                assert!(std::path::Path::new(value.as_str().unwrap()).starts_with(&owner.root.0))
            }
            "doctor_fix" => assert!(!value.as_str().unwrap().is_empty()),
            "machine_log" => assert!(value["messages"].as_array().unwrap().is_empty()),
            _ => assert!(value.is_array()),
        }
    }
    assert!(!caller.0.join(".khor").exists());
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(fence);
}
async fn refuse(client: &Client) -> Vec<bool> {
    vec![
        client.quota_board().await.is_err(),
        client.import_candidates().await.is_err(),
        client.import_sessions(Vec::new()).await.is_err(),
        client.journal_report(37).await.is_err(),
        client.machine_log("wide/all").await.is_err(),
        client.doctor().await.is_err(),
        client.doctor_fix("identity").await.is_err(),
    ]
}
#[test]
fn starting_failed_and_stopped_maintenance_commands_create_no_identity_or_report() {
    let rt = runtime();
    let root = fixture::Scratch::new("maintenance-unavailable");
    let (client, startup) = Client::starting(root.0.clone());
    let began = Instant::now();
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    startup.finished(Err("fixture startup failed".into()));
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    let (stopped, finished) = Client::starting(root.0.clone());
    finished.finished(Ok(()));
    assert!(rt.block_on(refuse(&stopped)).iter().all(|v| *v));
    assert!(began.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
}
fn replacement(root: &std::path::Path) -> std::net::TcpListener {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-maintenance-replacement","face_read_version":255}).to_string()).unwrap();
    listener
}
#[test]
fn retired_maintenance_arc_refuses_all_commands_without_contacting_replacement() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "maintenance-retired");
    owner.close();
    let replacement = replacement(&owner.root.0);
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let began = Instant::now();
    assert!(rt.block_on(refuse(&owner.client)).iter().all(|v| *v));
    for (command, args) in api_calls() {
        assert!(
            khor_gui_core::api::answer_on(
                rt.handle(),
                &owner.root.0,
                Some(&owner.node),
                command,
                args
            )
            .is_err()
        );
    }
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/reports").exists());
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
fn serving_maintenance_owner_ignores_a_reachable_replacement_publication() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "maintenance-replacement");
    let replacement = replacement(&owner.root.0);
    let fence = owner.fence();
    rt.block_on(exercise(&owner.client, &owner.node));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(fence);
}

#[test]
fn external_maintenance_without_an_owner_creates_no_identity_or_report() {
    let rt = runtime();
    let root = fixture::Scratch::new("maintenance-external-absent");
    let client = fixture::external(&root);
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    assert!(!root.0.join(".khor").exists());
}

#[test]
fn external_maintenance_without_capabilities_never_opens_or_contacts_a_replacement() {
    let rt = runtime();
    let root = fixture::Scratch::new("maintenance-external-old");
    root.no_relays();
    let client = fixture::external(&root);
    let listener = replacement(&root.0);
    let original = fs::read(root.0.join(".khor/endpoint.json")).unwrap();
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        original
    );
    for name in [
        "identity.key",
        "root.key",
        "reports",
        "trust-mutation",
        "subs-adopted.json",
    ] {
        assert!(!root.0.join(".khor").join(name).exists(), "created {name}");
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn oversized_external_import_is_refused_before_dispatch_without_a_cold_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "maintenance-external-large-import");
    let client = fixture::external(&owner.root);
    let fence = owner.fence();
    let why = rt
        .block_on(client.import_sessions(vec!["x".repeat(khor_node::proto::MAX_FRAME)]))
        .unwrap_err();
    assert_eq!(why, khor_catalog::msg::app_node_stopped());
    assert!(owner.node.import_candidates().unwrap().is_empty());
    drop(fence);
}

#[test]
fn external_import_overflow_and_lost_write_receipt_never_authorize_a_fallback_or_replay() {
    use std::io::{Read, Write};
    #[derive(serde::Deserialize)]
    struct Request {
        cookie: String,
        op: khor_node::ipc::Op,
    }
    let rt = runtime();
    for read in [true, false] {
        let root = fixture::Scratch::new("maintenance-external-import-receipt");
        root.no_relays();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(
            root.0.join(".khor/endpoint.json"),
            json!({
                "id":"09".repeat(32), "addrs":[], "pid":std::process::id(),
                "ipc_port":listener.local_addr().unwrap().port(),
                "ipc_cookie":"fixture-only-external-import", "ipc_max_version":2,
                "face_imports":true
            })
            .to_string(),
        )
        .unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let began = Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(began.elapsed() < Duration::from_secs(5));
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("import listener: {error}"),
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
            assert_eq!(request.cookie, "fixture-only-external-import");
            match request.op {
                khor_node::ipc::Op::FaceImportCandidates => assert!(read),
                khor_node::ipc::Op::FaceImportSessions { ids } => {
                    assert!(!read);
                    assert_eq!(ids, ["fixture-existing-candidate"]);
                }
                _ => panic!("unexpected maintenance operation"),
            }
            if read {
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
        let why = if read {
            rt.block_on(client.import_candidates()).unwrap_err()
        } else {
            rt.block_on(client.import_sessions(vec!["fixture-existing-candidate".into()]))
                .unwrap_err()
        };
        done.send(()).unwrap();
        worker.join().unwrap();
        if read {
            assert_eq!(why, "import candidate list exceeds the response size limit");
        }
        for name in ["identity.key", "root.key", "trust-mutation", "reports"] {
            assert!(!root.0.join(".khor").join(name).exists(), "created {name}");
        }
    }
}
