//! Recent metadata follows the selected Node; the local tab cache stays independent.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::client::Client;
use khor_node::PlaceKind;
use serde_json::{Value, json};
// Frozen legacy wire capability; the current implementation constant is private.
const LEGACY_PLACES_VERSION: u8 = 6;

use std::{
    fs,
    time::{Duration, Instant},
};

fn fence(owner: &Served<'_>, remove: bool) -> fs::File {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(owner.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    let by = Instant::now() + Duration::from_secs(8);
    loop {
        match file.try_lock() {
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
    file
}

async fn controls(client: &Client, owner: &Served<'_>) {
    let page = "https://original.test/visited";
    for kind in ["dir", "page", "file"] {
        let place = if kind == "page" {
            page.to_owned()
        } else {
            owner.root.0.join(kind).display().to_string()
        };
        client
            .recent_visit(
                kind,
                owner.node.name(),
                &place,
                Some("shell/original-origin"),
            )
            .await
            .unwrap();
        let rows = client.recents(kind, 10).await.unwrap();
        let row = rows.iter().find(|row| row.place == place).unwrap();
        assert_eq!(row.device, owner.node.device_str());
        assert_eq!(row.name, owner.node.name());
        assert_eq!(row.session.as_deref(), Some("shell/original-origin"));
        assert!(row.at_ms > 0);
        assert!(client.recents(kind, 0).await.unwrap().is_empty());
        client
            .forget_recent(kind, owner.node.name(), &place)
            .await
            .unwrap();
        assert!(client.recents(kind, 10).await.unwrap().is_empty());
        client
            .recent_visit(kind, owner.node.name(), &place, None)
            .await
            .unwrap();
        assert!(
            client
                .recents(kind, 10)
                .await
                .unwrap()
                .iter()
                .any(|row| row.place == place)
        );
        client
            .forget_recent_by_device(kind, owner.node.device_str(), &place)
            .await
            .unwrap();
        assert!(client.recents(kind, 10).await.unwrap().is_empty());
    }
    let orphan = "12".repeat(32);
    client
        .forget_recent_by_device("page", &orphan, page)
        .await
        .unwrap();
    for bad in ["", "deadbeef", "not-a-device-id"] {
        assert!(
            client
                .forget_recent_by_device("page", bad, page)
                .await
                .is_err()
        );
    }
    assert!(
        client
            .recent_visit("dir", owner.node.name(), "relative", None)
            .await
            .is_err()
    );
    assert_eq!(
        client.recents("Page", 10).await.unwrap_err(),
        "no such place kind: Page"
    );
}

#[test]
fn owned_recent_reads_and_edits_use_the_actual_node_without_endpoint_or_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recents-owned");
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
fn external_recent_reads_and_edits_reach_the_real_resident_with_original_tombstones() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recents-external");
    let client = fixture::external(&owner.root);
    let gate = fence(&owner, false);
    rt.block_on(controls(&client, &owner));
    assert!(client.node().unwrap().is_none());
    drop(gate);
}

async fn unavailable(client: &Client) {
    assert!(client.recents("page", 10).await.is_err());
    assert!(
        client
            .recent_visit(
                "page",
                "original-machine",
                "https://original.test/late",
                None
            )
            .await
            .is_err()
    );
    assert!(
        client
            .forget_recent("page", "original-machine", "https://original.test/late")
            .await
            .is_err()
    );
    assert!(
        client
            .forget_recent_by_device("page", &"12".repeat(32), "https://original.test/late")
            .await
            .is_err()
    );
}

fn recent_state(node: &khor_node::Node) -> Vec<(String, String, i64, Option<String>)> {
    node.recents(PlaceKind::Page, 10)
        .unwrap()
        .into_iter()
        .map(|row| (row.machine, row.place, row.at_ms, row.session))
        .collect()
}

#[test]
fn unready_and_absent_recent_owners_never_initialize_identity_or_gate_the_local_tab_cache() {
    let rt = runtime();
    for state in ["starting", "stopped", "failed", "external"] {
        let root = fixture::Scratch::new(state);
        let (client, startup) = Client::starting(root.0.clone());
        match state {
            "stopped" => startup.finished(Ok(())),
            "failed" => startup.finished(Err("fixture failed".into())),
            "external" => startup.external_ready(),
            _ => {}
        }
        rt.block_on(unavailable(&client));
        assert!(rt.block_on(client.tabs_list("page")).is_ok());
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
    }
}

#[test]
fn a_retired_actual_recent_owner_does_not_follow_replacement_publication_or_mutate_rows() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "recents-retired");
    owner
        .node
        .recent_visit(
            PlaceKind::Page,
            owner.node.name(),
            "https://original.test/kept",
        )
        .unwrap();
    let before = recent_state(&owner.node);
    owner.close();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-new-places-owner","ipc_max_version":2,"face_places_stream":true}).to_string()).unwrap();
    rt.block_on(unavailable(&owner.client));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(recent_state(&owner.node), before);
    assert!(rt.block_on(owner.client.tabs_list("page")).is_ok());
}

#[test]
fn shared_recent_calls_keep_the_supplied_node_and_the_other_callers_root_untouched() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recents-shared");
    let caller = fixture::Scratch::new("recents-other-root");
    let gate = fence(&owner, true);
    let answer = |command, args| {
        khor_gui_core::api::answer_on(rt.handle(), &caller.0, Some(&owner.node), command, args)
    };
    let page = "https://original.test/shared";
    assert_eq!(answer("recent_visit", json!({"kind":"page","machine":owner.node.name(),"place":page,"session":"shell/shared-origin"})).unwrap(), "null");
    let rows: Value =
        serde_json::from_str(&answer("recents", json!({"kind":"page","limit":10})).unwrap())
            .unwrap();
    assert_eq!(rows[0]["device"], owner.node.device_str());
    assert_eq!(rows[0]["session"], "shell/shared-origin");
    assert_eq!(
        answer(
            "forget_recent",
            json!({"kind":"page","device":owner.node.device_str(),"place":page})
        )
        .unwrap(),
        "null"
    );
    assert!(owner.node.recents(PlaceKind::Page, 10).unwrap().is_empty());
    assert!(!caller.0.join(".khor").exists());
    drop(gate);
}

#[test]
fn wrong_or_incomplete_streams_and_old_large_replies_never_become_cold_reads_or_replays() {
    use std::io::{Read, Write};
    let rt = runtime();
    for case in 0..4 {
        let root = fixture::Scratch::new("recents-bad-reply");
        root.no_relays();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-places-reply","ipc_max_version":2,"face_read_version":LEGACY_PLACES_VERSION,"face_places_stream":case!=3}).to_string()).unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let by = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < by);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("places listener: {e}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(count < 65536);
            let mut bytes = vec![0; count];
            stream.read_exact(&mut bytes).unwrap();
            let request: khor_node::ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "fixture-only-places-reply");
            if case == 3 {
                assert!(
                    matches!(request.op, khor_node::ipc::Op::FaceRecents { kind, limit: 10 } if kind == "page")
                );
                stream
                    .write_all(
                        &khor_node::proto::encode(&khor_node::ipc::Reply::FaceReadTooLarge)
                            .unwrap(),
                    )
                    .unwrap();
            } else {
                assert!(
                    matches!(request.op, khor_node::ipc::Op::FacePlacesRead { request: khor_node::face_places::Request::Recents { kind, limit: 10 } } if kind == "page")
                );
                let reply = if case == 0 {
                    khor_node::ipc::Reply::FaceWorkspaces { rows: vec![] }
                } else {
                    khor_node::ipc::Reply::FaceRecents { rows: vec![] }
                };
                let bytes = khor_node::proto::encode(&reply).unwrap();
                stream.write_all(b"\xffKHORPLC1").unwrap();
                stream
                    .write_all(&(bytes.len() as u32).to_be_bytes())
                    .unwrap();
                stream.write_all(&bytes).unwrap();
                if case != 1 {
                    stream.write_all(&0u32.to_be_bytes()).unwrap();
                }
                if case == 2 {
                    stream.write_all(b"unexpected trailing frame").unwrap();
                }
            }
            drop(stream);
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
        });
        let client = fixture::external(&root);
        assert!(rt.block_on(client.recents("page", 10)).is_err());
        done.send(()).unwrap();
        worker.join().unwrap();
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/trust-mutation").exists());
    }
}
