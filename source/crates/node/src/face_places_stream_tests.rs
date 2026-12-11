use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::fs;

#[path = "agent_runtime_test_util.rs"]
mod util;

#[test]
fn an_abandoned_queued_place_read_keeps_its_actual_generation_until_it_is_discarded() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Duration;
    let rt = runtime("places-actual-queue", 1);
    let caller = runtime("places-foreign-caller", 1);
    let (root, node, server) = util::serve(&rt);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    let (release, held) = mpsc::channel();
    let (started, ready) = mpsc::channel();
    let work = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = held.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let entered = Arc::new(AtomicUsize::new(0));
    let observed = entered.clone();
    let owned = node.clone();
    let read = caller.spawn(collect_for_node(owned, move |_| {
        observed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    until(|| !crate::khor_agent::runtime::idle(root.path()));
    read.abort();
    assert!(caller.block_on(read).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    release.send(()).unwrap();
    rt.block_on(work).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(entered.load(Ordering::SeqCst), 0);
    close(&rt, root.path(), server);
}

#[test]
fn current_residents_stream_complete_original_recent_rows_beyond_the_framed_limit() {
    let rt = runtime("places-full-stream", 2);
    let (root, node, server) = util::serve(&rt);
    let loaded = node.recents_loaded().unwrap();
    for index in 0..3200 {
        let place = format!("https://original.test/{index:04}/{}", "x".repeat(2048));
        loaded
            .doc
            .visit_from(
                &khor_sync::recents::key(PlaceKind::Page, node.device_str(), &place),
                index + 1,
                Some("shell/original-origin"),
            )
            .unwrap();
    }
    let mut store = loaded.store;
    store.flush(&loaded.doc).unwrap();
    drop(store);
    drop(loaded.doc);
    let expected = recent_rows(&node, PlaceKind::Page, 3200).unwrap();
    assert_eq!(expected.len(), 3200);
    assert!(
        crate::proto::encode(&crate::ipc::Reply::FaceRecents {
            rows: expected.clone()
        })
        .unwrap()
        .len()
            > crate::proto::MAX_FRAME
    );
    let client = crate::NodeClient::new(root.path());
    let actual = rt.block_on(client.recents(PlaceKind::Page, 3200)).unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(&expected).unwrap()
    );
    assert!(
        actual
            .iter()
            .all(|row| row.session.as_deref() == Some("shell/original-origin"))
    );
    assert_eq!(
        rt.block_on(client.recents(PlaceKind::Page, 10))
            .unwrap()
            .len(),
        10
    );
    assert!(
        rt.block_on(client.recents(PlaceKind::Page, 0))
            .unwrap()
            .is_empty()
    );
    node.ws_pin(node.device_str(), root.path().to_str().unwrap(), true)
        .unwrap();
    assert_eq!(
        serde_json::to_value(rt.block_on(client.workspaces()).unwrap()).unwrap(),
        serde_json::to_value(workspace_rows(&node).unwrap()).unwrap()
    );
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
    eprintln!(
        "PLACES_STREAM actual_authenticated_resident=true rows=3200 original_order_cap_origin_and_all_fields=true reply_beyond_old_frame=true workspace_shape_kept=true physical_generation_idle_after_completion=true"
    );
}

#[test]
fn a_resident_without_the_new_marker_keeps_its_original_framed_place_operations() {
    let rt = runtime("places-old-wire", 2);
    let (root, node, server) = util::serve(&rt);
    node.recent_visit_from(
        PlaceKind::Page,
        node.name(),
        "https://original.test/small",
        Some("shell/old-wire"),
    )
    .unwrap();
    node.ws_pin(node.device_str(), root.path().to_str().unwrap(), true)
        .unwrap();
    let path = root.path().join(".khor/endpoint.json");
    let original = fs::read(&path).unwrap();
    let mut published: serde_json::Value = serde_json::from_slice(&original).unwrap();
    published
        .as_object_mut()
        .unwrap()
        .remove("face_places_stream");
    fs::write(&path, serde_json::to_vec(&published).unwrap()).unwrap();
    let client = crate::NodeClient::new(root.path());
    assert_eq!(
        serde_json::to_value(rt.block_on(client.recents(PlaceKind::Page, 10)).unwrap()).unwrap(),
        serde_json::to_value(recent_rows(&node, PlaceKind::Page, 10).unwrap()).unwrap()
    );
    assert_eq!(
        serde_json::to_value(rt.block_on(client.workspaces()).unwrap()).unwrap(),
        serde_json::to_value(workspace_rows(&node).unwrap()).unwrap()
    );
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    fs::write(path, original).unwrap();
    close(&rt, root.path(), server);
}

#[test]
fn streamed_place_reads_require_the_original_cookie_and_refuse_unknown_kinds() {
    let rt = runtime("places-cookie", 2);
    let (root, node, server) = util::serve(&rt);
    let publication: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let wrong = rt
        .block_on(crate::ipc::call_target_async(
            crate::ipc::Target {
                port: publication["ipc_port"].as_u64().unwrap() as u16,
                cookie: "fixture-wrong-places-cookie".into(),
                max_version: crate::ipc::lease::VERSION,
            },
            crate::ipc::Op::FacePlacesRead {
                request: Request::Recents {
                    kind: "page".into(),
                    limit: 10,
                },
            },
            || async { None },
        ))
        .unwrap();
    assert!(
        matches!(wrong, crate::ipc::Reply::Refused { why } if why == khor_catalog::msg::handoff_wrong_cookie())
    );
    let bad = rt
        .block_on(on_resident(
            root.path(),
            Request::Recents {
                kind: "Page".into(),
                limit: 10,
            },
        ))
        .unwrap()
        .unwrap();
    assert!(matches!(bad, crate::ipc::Reply::Refused { why } if why == "no such place kind: Page"));
    assert!(node.recents(PlaceKind::Page, 10).unwrap().is_empty());
    close(&rt, root.path(), server);
}
