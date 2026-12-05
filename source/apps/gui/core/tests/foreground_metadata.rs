//! Actual serving-owner reads, with discovery and construction unavailable.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

fn value<T: serde::Serialize>(result: Result<T, String>) -> Result<Value, String> {
    result.map(|v| serde_json::to_value(v).unwrap())
}

async fn reads(client: &Client) -> BTreeMap<&'static str, Result<Value, String>> {
    BTreeMap::from([
        ("devices", value(client.devices().await)),
        ("usage", value(client.usage().await)),
        ("journal", value(client.journal("", u64::MAX).await)),
        ("agents", value(client.agents().await)),
        ("face_choices", value(client.face_choices("").await)),
        ("find", value(client.find("sphinx").await)),
        ("day_strips", value(client.day_strips(37).await)),
    ])
}

fn seed(owner: &Served<'_>) {
    owner
        .node
        .register_agent(
            "metadata-sphinx",
            &["/original agent".into(), "two words".into()],
        )
        .unwrap();
    owner
        .node
        .open_ephemeral("shell", "sphinx original session")
        .unwrap();
    let dir = owner.root.0.join(".claude/projects/p");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("history.jsonl"), concat!(
        "{\"type\":\"assistant\",\"timestamp\":\"1999-01-02T06:00:00Z\",\"message\":{\"id\":\"old\",\"model\":\"fixture-model\",\"usage\":{\"input_tokens\":1,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":7}}}\n",
        "{\"type\":\"assistant\",\"timestamp\":\"2001-05-06T06:00:00Z\",\"message\":{\"id\":\"later\",\"usage\":{\"input_tokens\":2,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":11}}}\n"
    )).unwrap();
}

#[test]
fn seven_metadata_reads_use_actual_owner_without_discovery_or_a_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "metadata-actual-owner");
    seed(&owner);
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let before = rt.block_on(reads(&owner.client));
    assert!(before.values().all(Result::is_ok), "{before:?}");
    assert_eq!(
        before["usage"].as_ref().unwrap()["days"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        !before["find"]
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        before["agents"]
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "metadata-sphinx"
                && r["command"] == "/original agent two words")
    );
    let fence = owner.fence_without_metadata();
    let after = rt.block_on(reads(&owner.client));
    owner.root.observe(json!({"case":"seven-metadata-owner", "actualConstructorFenceHeld":true, "endpointWithdrawn":true, "reads":after, "sameActualArc":std::sync::Arc::ptr_eq(&owner.node,&owner.client.node().unwrap().unwrap())}));
    assert!(after.values().all(Result::is_ok), "{after:?}");
    for name in ["usage", "agents", "face_choices", "find", "day_strips"] {
        assert_eq!(after[name], before[name], "{name}");
    }
    let rows = after["devices"].as_ref().unwrap().as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["id"] == owner.node.device_str() && r["me"] == true)
    );
    assert_eq!(
        std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(fence);
}

#[test]
fn retained_actual_owner_refuses_all_seven_metadata_reads_after_serve_ends() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "metadata-retained-owner");
    assert!(
        rt.block_on(reads(&owner.client))
            .values()
            .all(Result::is_ok)
    );
    owner.close();
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    assert!(owner.node.require_serving().is_err());
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    std::fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string()).unwrap();
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let start = Instant::now();
    let result = rt.block_on(reads(&owner.client));
    owner.root.observe(json!({"case":"seven-metadata-retired", "sameActualArcRetained":true,"reads":result,"elapsedMs":start.elapsed().as_millis()}));
    assert!(result.values().all(Result::is_err), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
}

#[test]
fn starting_and_stopped_metadata_reads_refuse_without_initializing_a_root() {
    let rt = runtime();
    let root = fixture::Scratch::new("metadata-starting-stopped");
    let (client, startup) = Client::starting(root.0.clone());
    let start = Instant::now();
    let starting = rt.block_on(reads(&client));
    startup.finished(Ok(()));
    let stopped = rt.block_on(reads(&client));
    root.observe(json!({"case":"seven-metadata-unavailable","starting":starting,"stopped":stopped,"elapsedMs":start.elapsed().as_millis()}));
    assert!(starting.values().all(Result::is_err));
    assert!(stopped.values().all(Result::is_err));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
}

#[test]
fn external_metadata_reads_reuse_published_owner_with_the_constructor_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "metadata-external");
    seed(&owner);
    let external = fixture::external(&owner.root);
    let expected = rt.block_on(reads(&owner.client));
    assert!(expected.values().all(Result::is_ok));
    let fence = owner.fence();
    let result = rt.block_on(reads(&external));
    owner.root.observe(
        json!({"case":"seven-metadata-external","actualConstructorFenceHeld":true,"reads":result}),
    );
    assert!(result.values().all(Result::is_ok), "{result:?}");
    for name in ["usage", "agents", "face_choices", "find", "day_strips"] {
        assert_eq!(result[name], expected[name], "{name}");
    }
    assert!(external.node().unwrap().is_none());
    drop(fence);
}
