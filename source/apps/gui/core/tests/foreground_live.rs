//! Actual selected-owner observations and activity, including caller/root boundaries.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use serde_json::json;
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;

async fn exercise(client: &Client, node: &Arc<khor_node::Node>) {
    let identity = fs::read(node.root().join(".khor/identity.key")).unwrap();
    let key = fs::read(node.root().join(".khor/root.key")).unwrap();
    let load = client
        .load("", 2, khor_core::TopBy::Pid, false)
        .await
        .unwrap();
    assert!(load.top.len() <= 2);
    assert!(load.top.windows(2).all(|rows| rows[0].pid <= rows[1].pid));
    let roads = client.road_share().await.unwrap();
    assert_eq!(roads.unread, None);
    assert!(roads.direct <= roads.settled);
    let connections = client.connections().await.unwrap();
    assert_eq!(connections.unread, None);
    assert!(connections.peers.is_empty());
    client.face_here(true).await.unwrap();
    client.face_here(false).await.unwrap();
    // These are intentionally best-effort notifications, including a bad name.
    client.visit("no-such-private-machine").await.unwrap();
    client.rejoin_now("no-such-private-machine").await.unwrap();
    node.rename_machine(node.device_str(), "live name before TCP")
        .unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let writer_node = node.clone();
    let writer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        tokio::task::spawn_blocking(move || {
            writer_node
                .rename_machine(writer_node.device_str(), "live name during TCP")
                .unwrap()
        })
        .await
        .unwrap();
        stream
            .write_all(b"SSH-2.0-selected-live-owner\r\n")
            .await
            .unwrap();
    });
    let report = client
        .reach_probe("127.0.0.1".into(), Some(port))
        .await
        .unwrap();
    writer.await.unwrap();
    assert_eq!(report.host, "127.0.0.1");
    assert_eq!(report.port, port);
    assert_eq!(report.rows.len(), 1);
    let here = &report.rows[0];
    assert_eq!(here.id, node.device_str());
    assert!(here.here);
    assert_eq!(here.shown, "live name before TCP");
    assert_eq!(here.banner.as_deref(), Some("SSH-2.0-selected-live-owner"));
    assert!(fs::read(node.root().join(".khor/identity.key")).unwrap() == identity);
    assert!(fs::read(node.root().join(".khor/root.key")).unwrap() == key);
}

#[test]
fn all_seven_live_commands_use_actual_owner_without_endpoint_or_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "live-owned");
    let fence = owner.fence_without_metadata();
    rt.block_on(exercise(&owner.client, &owner.node));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert!(Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    owner.root.observe(json!({"case":"live-owned","allSevenCommands":true,"actualArcKept":true,"endpointAbsent":true,"constructorFenced":true,"appNamesReadBeforeRealTcp":true,"keysKept":true}));
    drop(fence);
}

#[test]
fn external_live_commands_keep_real_resident_semantics_with_constructor_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "live-external");
    let external = fixture::external(&owner.root);
    let fence = owner.fence();
    rt.block_on(exercise(&external, &owner.node));
    assert!(external.node().unwrap().is_none());
    owner.root.observe(json!({"case":"live-external","allSevenCommands":true,"constructorFenced":true,"appNamesReadBeforeRealTcp":true,"roadsDoNotConstructClientNode":true}));
    drop(fence);
}

fn api_calls() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        (
            "load",
            json!({"machine":"","top":2,"by":"pid","desc":false}),
        ),
        ("road_share", json!({})),
        ("connections", json!({})),
        ("face_here", json!({"visible":false})),
        ("visit", json!({"machine":"no-such-private-machine"})),
        ("rejoin_now", json!({"machine":"no-such-private-machine"})),
    ]
}
#[test]
fn shared_api_live_commands_use_supplied_node_and_create_no_different_caller_root() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "live-shared-api");
    let caller = fixture::Scratch::new("live-shared-caller");
    let fence = owner.fence_without_metadata();
    for (command, args) in api_calls() {
        let raw =
            khor_gui_core::api::answer_on(rt.handle(), &caller.0, Some(&owner.node), command, args)
                .unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        match command {
            "load" => assert!(value["top"].as_array().unwrap().len() <= 2),
            "road_share" | "connections" => assert!(value["unread"].is_null()),
            _ => assert!(value.is_null()),
        }
    }
    assert!(!caller.0.join(".khor").exists());
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    caller.observe(json!({"case":"live-shared-api","allSixExistingApiCommands":true,"differentCallerRootUntouched":true,"actualOwnerEndpointAbsent":true}));
    drop(fence);
}
async fn refuse(client: &Client) -> Vec<bool> {
    vec![
        client
            .load("", 1, khor_core::TopBy::Pid, false)
            .await
            .is_err(),
        client.road_share().await.is_err(),
        client.connections().await.is_err(),
        client
            .reach_probe("127.0.0.1".into(), Some(9))
            .await
            .is_err(),
        client.face_here(true).await.is_err(),
        client.visit("fixture").await.is_err(),
        client.rejoin_now("fixture").await.is_err(),
    ]
}
fn metadata(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let k = e.file_type().unwrap();
            if k.is_dir() {
                walk(root, &p, out);
            } else if k.is_file() {
                out.insert(
                    p.strip_prefix(root).unwrap().display().to_string(),
                    fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(root, &root.join(".khor"), &mut out);
    out
}
#[test]
fn retained_retired_arc_refuses_all_live_commands_and_shared_api_without_replacement_contact() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "live-retired");
    owner.close();
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"),json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-live-replacement"}).to_string()).unwrap();
    let before = metadata(&owner.root.0);
    let start = Instant::now();
    let refused = rt.block_on(refuse(&owner.client));
    assert!(refused.iter().all(|v| *v));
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
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(
        metadata(&owner.root.0) == before,
        "retired live calls changed metadata"
    );
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    owner.root.observe(json!({"case":"live-retired","allSevenNativeAndSixApiRefused":true,"sameRetainedActualArc":true,"noReplacementContact":true,"metadataKept":true}));
}
#[test]
fn starting_and_stopped_live_commands_create_no_metadata() {
    let rt = runtime();
    let root = fixture::Scratch::new("live-unavailable");
    let (client, startup) = Client::starting(root.0.clone());
    let start = Instant::now();
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    startup.finished(Ok(()));
    assert!(rt.block_on(refuse(&client)).iter().all(|v| *v));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
    root.observe(json!({"case":"live-unavailable","startingAndStoppedAllSevenRefused":true,"noMetadata":true}));
}
#[test]
fn live_owner_ignores_a_reachable_replacement_publication() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "live-replacement");
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"),json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-live-replacement","face_read_version":255}).to_string()).unwrap();
    let fence = owner.fence();
    rt.block_on(exercise(&owner.client, &owner.node));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    owner.root.observe(json!({"case":"live-replacement","actualOwnerStillAnswersAllSeven":true,"reachableReplacementNotContacted":true}));
    drop(fence);
}
