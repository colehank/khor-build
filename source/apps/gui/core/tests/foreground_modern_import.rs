//! Selected-source catalogs never initialize a second identity or replay actions.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::{
    client::Client,
    import::{SessionImportAction, SessionImportReply},
};
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};
async fn read(client: &Client, owner: &khor_node::Node) {
    let identity = fs::read(owner.root().join(".khor/identity.key")).unwrap();
    let SessionImportReply::Catalog { value } = client
        .session_import(owner.device_str(), SessionImportAction::Read)
        .await
        .unwrap()
    else {
        panic!("catalog");
    };
    assert_eq!(value.home, owner.device_str());
    assert!(value.rows.is_empty());
    assert!(!value.agents.is_empty());
    assert!(
        client
            .session_import(
                owner.device_str(),
                SessionImportAction::Refresh {
                    agent: "not-a-private-provider".into()
                }
            )
            .await
            .is_err()
    );
    assert_eq!(
        fs::read(owner.root().join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root().join(".khor/import-actions").exists());
    assert!(!owner.root().join(".khor/import-catalog").exists());
}
#[test]
fn modern_import_uses_the_selected_actual_node_without_endpoint_or_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "modern-import-owned");
    let fence = owner.fence_without_metadata();
    rt.block_on(read(&owner.client, &owner.node));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(fence);
}
#[test]
fn modern_import_external_uses_the_real_published_source_with_constructor_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "modern-import-external");
    let client = fixture::external(&owner.root);
    let fence = owner.fence();
    rt.block_on(read(&client, &owner.node));
    assert!(client.node().unwrap().is_none());
    drop(fence);
}
#[test]
fn modern_import_shared_api_uses_the_supplied_node_and_leaves_another_caller_root_untouched() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "modern-import-api");
    let caller = fixture::Scratch::new("modern-import-api-caller");
    let fence = owner.fence_without_metadata();
    let raw = khor_gui_core::api::answer_on(
        rt.handle(),
        &caller.0,
        Some(&owner.node),
        "session_import",
        json!({"home":owner.node.device_str(),"action":{"kind":"read"}}),
    )
    .unwrap();
    let value: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["kind"], "catalog");
    assert_eq!(value["value"]["home"], owner.node.device_str());
    assert!(!caller.0.join(".khor").exists());
    drop(fence);
}
fn replacement(root: &std::path::Path) -> std::net::TcpListener {
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    socket.set_nonblocking(true).unwrap();
    fs::write(root.join(".khor/endpoint.json"),json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":socket.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-modern-import-replacement"}).to_string()).unwrap();
    socket
}
#[test]
fn retired_modern_import_refuses_native_shared_and_direct_calls_without_replacement_contact() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "modern-import-retired");
    owner.close();
    let replacement = replacement(&owner.root.0);
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let began = Instant::now();
    assert!(
        rt.block_on(
            owner
                .client
                .session_import(owner.node.device_str(), SessionImportAction::Read)
        )
        .is_err()
    );
    assert!(
        rt.block_on(
            owner
                .node
                .session_import_on(owner.node.device_str(), SessionImportAction::Read)
        )
        .is_err()
    );
    assert!(
        khor_gui_core::api::answer_on(
            rt.handle(),
            &owner.root.0,
            Some(&owner.node),
            "session_import",
            json!({"home":owner.node.device_str(),"action":{"kind":"read"}})
        )
        .is_err()
    );
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
fn modern_import_starting_failed_stopped_and_external_without_owner_create_no_metadata() {
    let rt = runtime();
    let root = fixture::Scratch::new("modern-import-unavailable");
    let home = "09".repeat(32);
    let (client, startup) = Client::starting(root.0.clone());
    assert!(
        rt.block_on(client.session_import(&home, SessionImportAction::Read))
            .is_err()
    );
    startup.finished(Err("fixture startup failed".into()));
    assert!(
        rt.block_on(client.session_import(&home, SessionImportAction::Read))
            .is_err()
    );
    let (client, stopped) = Client::starting(root.0.clone());
    stopped.finished(Ok(()));
    assert!(
        rt.block_on(client.session_import(&home, SessionImportAction::Read))
            .is_err()
    );
    let external = fixture::external(&root);
    assert!(
        rt.block_on(external.session_import(&home, SessionImportAction::Read))
            .is_err()
    );
    assert!(!root.0.join(".khor").exists());
}
#[test]
fn serving_modern_import_ignores_a_reachable_replacement_publication() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "modern-import-replacement");
    let replacement = replacement(&owner.root.0);
    let fence = owner.fence();
    rt.block_on(read(&owner.client, &owner.node));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(fence);
}
