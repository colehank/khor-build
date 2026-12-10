//! Shared JSON uses the existing Client cache lane without a cold Node.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, runtime};
use khor_gui_core::client::Client;
use serde_json::{Value, json};
use std::{fs, net::TcpListener, path::Path};

fn call(rt: &tokio::runtime::Runtime, client: &Client, command: &str, args: Value) -> Value {
    serde_json::from_str(
        &khor_gui_core::api::answer_resident_on(rt.handle(), client, command, args).unwrap(),
    )
    .unwrap()
}
fn cache_roundtrip(rt: &tokio::runtime::Runtime, client: &Client) {
    let id = call(rt, client, "tabs_open", json!({"kind":"page","device":"","url":"","session":"cache-session","request":"shared-cache-open"})).as_str().unwrap().to_owned();
    let rows = call(rt, client, "tabs_list", json!({"kind":"page"}));
    assert_eq!(rows["tabs"].as_array().unwrap().len(), 1);
    assert_eq!(rows["tabs"][0]["id"], id);
    call(
        rt,
        client,
        "tabs_go",
        json!({"kind":"page","id":id,"device":"","url":"https://example.invalid/cache","title":"cached title"}),
    );
    call(rt, client, "tabs_focus", json!({"kind":"page","id":id}));
    let pinned = call(
        rt,
        client,
        "tabs_pin",
        json!({"kind":"page","id":id,"on":true}),
    );
    assert_eq!(pinned["tabs"][0]["pinned"], true);
    let reordered = call(
        rt,
        client,
        "tabs_reorder",
        json!({"kind":"page","session":"cache-session","ids":[id]}),
    );
    assert_eq!(reordered["tabs"][0]["id"], id);
    let saved = call(
        rt,
        client,
        "tabs_save",
        json!({"kind":"page","open":reordered}),
    );
    assert_eq!(saved["tabs"][0]["title"], "cached title");
    assert_eq!(saved["tabs"][0]["pinned"], true);
    assert_eq!(saved["tabs"][0]["request"], "shared-cache-open");
    call(
        rt,
        client,
        "tabs_pin",
        json!({"kind":"page","id":id,"on":false}),
    );
    let closed = call(rt, client, "tabs_close", json!({"kind":"page","id":id}));
    assert!(closed["tabs"].as_array().unwrap().is_empty());
    let config = call(rt, client, "config", json!({}));
    let entry = config
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] != "lang")
        .unwrap();
    let updated = call(
        rt,
        client,
        "set_config",
        json!({"name":entry["name"],"value":entry["value"]}),
    );
    assert_eq!(updated, config);
    assert!(call(rt, client, "about", json!({})).is_object());
    assert!(call(rt, client, "lock_state", json!({})).is_object());
    call(rt, client, "set_lock_pin", json!({"pin":""}));
    call(rt, client, "set_lock", json!({"on":false}));
    call(rt, client, "set_lock_timeout", json!({"minutes":15}));
    assert_eq!(call(rt, client, "unlock", json!({"pin":"unused"})), false);
}
fn no_identity(root: &Path) {
    assert!(!root.join(".khor/identity.key").exists());
    assert!(!root.join(".khor/devices").exists());
}

#[test]
fn starting_shared_cache_keeps_all_eight_tab_operations_and_preferences_without_identity() {
    let rt = runtime();
    let root = Scratch::new("shared-cache-starting");
    let (client, _startup) = Client::starting(root.0.clone());
    cache_roundtrip(&rt, &client);
    no_identity(&root.0);
    eprintln!(
        "SHARED_CACHE starting=true eight_original_tab_operations=true original_acknowledged_rows=true preferences_available=true identity_created=false"
    );
}

#[test]
fn owned_shared_cache_and_device_reads_keep_the_actual_node_with_no_publication_or_constructor() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "shared-cache-owned");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let gate = owner.fence_without_metadata();
    cache_roundtrip(&rt, &owner.client);
    let devices = call(&rt, &owner.client, "devices", json!({}));
    assert!(
        devices
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == owner.node.device_str())
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(gate);
    owner.close();
    eprintln!(
        "SHARED_CACHE owned=true original_constructor_fence=true endpoint_withdrawn=true actual_device_result=true original_identity_unchanged=true"
    );
}

#[test]
fn retired_shared_owner_keeps_local_cache_but_refuses_devices_before_any_replacement_contact() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "shared-cache-retired");
    owner.close();
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = json!({"id":"af".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string();
    fs::write(owner.root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    cache_roundtrip(&rt, &owner.client);
    let error =
        khor_gui_core::api::answer_resident_on(rt.handle(), &owner.client, "devices", json!({}))
            .unwrap_err();
    assert_eq!(error, owner.node.require_serving().unwrap_err());
    assert!(listener.accept().is_err());
    assert_eq!(
        fs::read(owner.root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint.as_bytes()
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    eprintln!(
        "SHARED_CACHE actual_retired_owner=true local_cache_available=true original_refusal_preserved=true replacement_contacted=false"
    );
}

#[test]
fn starting_and_external_shared_node_requests_never_construct_or_contact_a_published_stub() {
    let rt = runtime();
    let root = Scratch::new("shared-cache-unavailable");
    fs::create_dir(root.0.join(".khor")).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"af".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"stub"}).to_string()).unwrap();
    let (client, startup) = Client::starting(root.0.clone());
    assert!(
        khor_gui_core::api::answer_resident_on(rt.handle(), &client, "devices", json!({})).is_err()
    );
    no_identity(&root.0);
    startup.external_ready();
    assert!(
        khor_gui_core::api::answer_resident_on(rt.handle(), &client, "devices", json!({})).is_err()
    );
    no_identity(&root.0);
    assert!(listener.accept().is_err());
}
