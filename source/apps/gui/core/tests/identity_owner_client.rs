#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use serde_json::json;
use std::fs;

#[test]
fn shared_reset_moves_the_existing_client_to_the_new_owner_and_keeps_its_local_tab_cache() {
    let rt = runtime();
    let mut served = Served::start_isolated(&rt, "identity-shared-client");
    let before = served.node.device_str().to_owned();
    let id = rt
        .block_on(served.client.tabs_open(
            "page".into(),
            "".into(),
            "".into(),
            "identity-client".into(),
            "".into(),
            None,
            None,
        ))
        .unwrap();
    let reply = khor_gui_core::api::answer_resident_on(
        rt.handle(),
        &served.client,
        "reset_identity",
        json!({"name":served.node.name()}),
    )
    .unwrap();
    assert_eq!(reply, "null");
    let current = served.client.node().unwrap().unwrap();
    assert_ne!(current.device_str(), before);
    assert!(served.node.require_serving().is_err());
    let gate = served.fence_without_metadata();
    let rows = rt.block_on(served.client.tabs_list("page")).unwrap();
    assert_eq!(rows.tabs.len(), 1);
    assert_eq!(rows.tabs[0].id, id);
    let devices: serde_json::Value = serde_json::from_str(
        &khor_gui_core::api::answer_resident_on(rt.handle(), &served.client, "devices", json!({}))
            .unwrap(),
    )
    .unwrap();
    assert!(
        devices
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == current.device_str())
    );
    assert!(!served.root.0.join(".khor/endpoint.json").exists());
    drop(gate);
    served.close();
}

#[test]
fn an_external_client_resets_only_its_published_owner_and_the_original_owned_client_follows_it() {
    let rt = runtime();
    let mut served = Served::start_isolated(&rt, "identity-external-client");
    let key = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let external = fixture::external(&served.root);
    rt.block_on(external.reset_identity(served.node.name()))
        .unwrap();
    assert!(external.node().unwrap().is_none());
    let current = served.client.node().unwrap().unwrap();
    assert_ne!(current.device_str(), served.node.device_str());
    assert_ne!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        key
    );
    assert!(current.require_serving().is_ok());
    served.close();
}
