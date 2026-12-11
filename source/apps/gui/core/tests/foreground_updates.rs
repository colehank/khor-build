//! Update requests use the chosen owner and never replay an uncertain install.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, external, runtime};
use khor_gui_core::{client::Client, updates::UpdateChannel};
use khor_node::{Node, ipc, proto};
use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

fn legacy_endpoint(root: &Scratch, listener: &TcpListener) {
    root.no_relays();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":"09".repeat(32),"addrs":[],"pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-update-owner"
        })
        .to_string(),
    )
    .unwrap();
}
fn one_request(listener: &TcpListener) -> (std::net::TcpStream, ipc::Handoff) {
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    (&mut stream).take(65536).read_to_end(&mut bytes).unwrap();
    let request: ipc::Handoff = proto::decode(&bytes).unwrap();
    assert_eq!(request.cookie, "fixture-update-owner");
    (stream, request)
}
fn no_second_request(listener: &TcpListener) {
    listener.set_nonblocking(true).unwrap();
    let by = Instant::now() + Duration::from_millis(150);
    while Instant::now() < by {
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn owned_update_inspection_keeps_the_actual_node_without_publication_or_a_constructor() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "updates-owned");
    let id = owner.node.device_str();
    let expected = rt.block_on(owner.client.machine_installation(id)).unwrap();
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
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
    assert!(Node::try_open(owner.root.0.clone()).is_err());
    fs::remove_file(owner.root.0.join(".khor/endpoint.json")).unwrap();
    let legacy = rt.block_on(khor_gui_core::updates::machine_installation(
        &owner.root.0,
        id,
    ));
    assert!(
        legacy
            .err()
            .unwrap()
            .contains("document transfer state busy")
    );
    let actual = rt.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            owner.client.machine_installation(id),
        )
        .await
        .unwrap()
        .unwrap()
    });
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(gate);
    owner.close();
}

#[test]
fn external_update_inspection_keeps_the_original_typed_operation_without_capability_hints() {
    let rt = runtime();
    let root = Scratch::new("updates-legacy-query");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    legacy_endpoint(&root, &listener);
    let info = khor_node::updates::InstallationInfo {
        source: khor_node::updates::InstallationSource::Development,
        running: khor_node::updates::program_info().unwrap(),
        selected: None,
        current: None,
        channel: None,
        service_ready: true,
        failed: None,
    };
    let worker = std::thread::spawn(move || {
        let (mut stream, request) = one_request(&listener);
        assert!(
            matches!(request.op, ipc::Op::InspectMachineInstallation { machine } if machine=="original-machine")
        );
        stream
            .write_all(
                &proto::encode(&ipc::Reply::MachineInstallation { installation: info }).unwrap(),
            )
            .unwrap();
        drop(stream);
        no_second_request(&listener);
    });
    let answer = rt
        .block_on(external(&root).machine_installation("original-machine"))
        .unwrap();
    assert!(matches!(
        answer.source,
        khor_gui_core::updates::MachineUpdateSource::Development
    ));
    assert!(answer.service_ready);
    assert!(answer.selected.is_none() && answer.failed.is_none());
    worker.join().unwrap();
    assert!(!root.0.join(".khor/identity.key").exists());
}

#[test]
fn uncertain_or_refused_installs_never_replay_or_initialize_an_external_identity() {
    let rt = runtime();
    for kind in 0..3 {
        let root = Scratch::new("updates-uncertain");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        legacy_endpoint(&root, &listener);
        let worker = std::thread::spawn(move || {
            let (mut stream, request) = one_request(&listener);
            let ipc::Op::UpgradeMachine { machine, request } = request.op else {
                panic!("original upgrade operation")
            };
            assert_eq!(machine, "original-machine");
            assert!(!request.check_only);
            assert!(matches!(
                request.channel,
                Some(khor_node::updates::Channel::Beta)
            ));
            assert!(request.version.is_none());
            if kind == 1 {
                stream
                    .write_all(&proto::encode(&ipc::Reply::FaceRecents { rows: vec![] }).unwrap())
                    .unwrap();
            } else if kind == 2 {
                stream
                    .write_all(
                        &proto::encode(&ipc::Reply::Refused {
                            why: "original install refusal".into(),
                        })
                        .unwrap(),
                    )
                    .unwrap();
            }
            drop(stream);
            no_second_request(&listener);
        });
        let answer = rt.block_on(external(&root).machine_update(
            "original-machine",
            false,
            Some(UpdateChannel::Beta),
        ));
        assert!(answer.is_err());
        if kind == 2 {
            assert_eq!(answer.err().as_deref(), Some("original install refusal"));
        }
        worker.join().unwrap();
        assert!(!root.0.join(".khor/identity.key").exists());
    }
}

#[test]
fn retired_update_owner_refuses_inspection_and_install_before_contacting_a_replacement() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "updates-retired");
    let client = owner.client.clone();
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    owner.close();
    let refused = owner.node.require_serving().unwrap_err();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"replacement-update-owner"})
    .to_string();
    fs::write(owner.root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    assert_eq!(
        rt.block_on(client.machine_installation(""))
            .err()
            .as_deref(),
        Some(refused.as_str())
    );
    assert_eq!(
        rt.block_on(client.machine_update("", false, None))
            .err()
            .as_deref(),
        Some(refused.as_str())
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read_to_string(owner.root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
}

#[test]
fn starting_and_absent_external_update_clients_never_initialize_or_wait_for_a_node() {
    let rt = runtime();
    let root = Scratch::new("updates-starting-absent");
    let (client, _startup) = Client::starting(root.0.clone());
    rt.block_on(async {
        let query =
            tokio::time::timeout(Duration::from_millis(100), client.machine_installation(""))
                .await
                .unwrap();
        assert_eq!(
            query.err().as_deref(),
            Some(khor_catalog::msg::app_node_starting())
        );
        assert!(client.machine_update("", false, None).await.is_err());
        let external = external(&root);
        assert!(external.machine_installation("").await.is_err());
        assert!(external.machine_update("", false, None).await.is_err());
    });
    assert!(!root.0.join(".khor").exists());
}

#[test]
fn explicit_root_update_inspection_keeps_the_original_cold_path() {
    let rt = runtime();
    let root = Scratch::new("updates-explicit-cold");
    fs::create_dir(root.0.join(".khor")).unwrap();
    let mut policy = khor_node::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.0.join(".khor/relays.json"),
        json!({"version":1,"policy":policy,"relays":[]}).to_string(),
    )
    .unwrap();
    let answer = rt
        .block_on(khor_gui_core::updates::machine_installation(&root.0, ""))
        .unwrap();
    assert!(matches!(
        answer.source,
        khor_gui_core::updates::MachineUpdateSource::Development
    ));
    assert!(root.0.join(".khor/identity.key").exists());
    assert!(!root.0.join(".khor/endpoint.json").exists());
}
