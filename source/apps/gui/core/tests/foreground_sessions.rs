//! List snapshots and their update channel must share the selected owner.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::{SessionRow, client::Client};
use khor_node::face_reads::SessionUpdate;
use serde_json::json;
use std::time::{Duration, Instant};

async fn snapshot(client: &Client) -> Result<Vec<SessionRow>, String> {
    client
        .sessions(khor_node::list::Arrange::Recent.key())
        .await
}
async fn update(client: &Client) -> Result<Option<SessionUpdate>, String> {
    client
        .sessions_next(khor_node::list::Arrange::Recent.key(), None)
        .await
}
fn contains(rows: &[SessionRow], id: &str) -> bool {
    rows.iter()
        .any(|row| row.id == id && row.title == "original owned list row")
}

#[test]
fn actual_owner_provides_list_and_updates_without_discovery_or_a_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "sessions-owner");
    let id = owner
        .node
        .open_ephemeral("shell", "original owned list row")
        .unwrap()
        .0;
    assert!(contains(
        &rt.block_on(snapshot(&owner.client)).unwrap(),
        &id
    ));
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let fence = owner.fence_without_metadata();
    let rows = rt.block_on(snapshot(&owner.client));
    let updates = rt.block_on(update(&owner.client));
    owner.root.observe(json!({"case":"actual-session-list-owner","constructorFenceProved":true,"endpointAbsent":!owner.root.0.join(".khor/endpoint.json").exists(),"sameActualArc":std::sync::Arc::ptr_eq(&owner.node,&owner.client.node().unwrap().unwrap()),"identityKept":std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity,"snapshot":rows,"updates":updates}));
    assert!(contains(&rows.unwrap(), &id));
    let update = updates
        .unwrap()
        .expect("actual owner supplies its update channel");
    assert!(contains(&update.rows, &id));
    assert_eq!(update.cursor.split(':').count(), 2);
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert_eq!(
        std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    drop(fence);
}

#[test]
fn retained_actual_owner_refuses_list_and_updates_without_contacting_a_replacement() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "sessions-retired");
    assert!(rt.block_on(snapshot(&owner.client)).is_ok());
    owner.close();
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    assert!(owner.node.require_serving().is_err());
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    std::fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string()).unwrap();
    let start = Instant::now();
    let rows = rt.block_on(snapshot(&owner.client));
    let updates = rt.block_on(update(&owner.client));
    owner.root.observe(json!({"case":"session-list-retired","snapshot":rows,"updates":updates,"elapsedMs":start.elapsed().as_millis(),"sameActualArcRetained":true}));
    assert!(rows.is_err() && updates.is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn starting_and_stopped_list_reads_refuse_without_creating_a_root() {
    let rt = runtime();
    let root = fixture::Scratch::new("sessions-starting-stopped");
    let (client, startup) = Client::starting(root.0.clone());
    let start = Instant::now();
    let first = (rt.block_on(snapshot(&client)), rt.block_on(update(&client)));
    startup.finished(Ok(()));
    let second = (rt.block_on(snapshot(&client)), rt.block_on(update(&client)));
    assert!(first.0.is_err() && first.1.is_err() && second.0.is_err() && second.1.is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
    root.observe(json!({"case":"session-list-unavailable","starting":first,"stopped":second}));
}

#[test]
fn external_owner_provides_list_and_updates_while_the_constructor_is_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, "sessions-external");
    let id = owner
        .node
        .open_ephemeral("shell", "original owned list row")
        .unwrap()
        .0;
    let external = fixture::external(&owner.root);
    let fence = owner.fence();
    let rows = rt.block_on(snapshot(&external));
    let updates = rt.block_on(update(&external));
    owner.root.observe(json!({"case":"session-list-external","constructorFenceProved":true,"snapshot":rows,"updates":updates}));
    assert!(contains(&rows.unwrap(), &id));
    assert!(contains(&updates.unwrap().unwrap().rows, &id));
    assert!(external.node().unwrap().is_none());
    drop(fence);
}
