//! Real loopback framing across independent tasks, without a second endpoint
//! or an implicit operation replay when negotiation or the reply fails.

use super::{Op, Reply, Target, call_target, lease};
use crate::{deadline, proto};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::Instant,
};

#[test]
fn load_replies_keep_the_wire_format_and_bound_oversized_tables() {
    let mut load = khor_core::Load {
        top: Vec::new(),
        cpu_day: khor_core::CpuDay {
            bucket_ms: 300_000,
            now_ms: 0,
            buckets: vec![None, Some(22.0)],
            mem: Vec::new(),
            gpu: Vec::new(),
            disk: Vec::new(),
            vram: Vec::new(),
        },
    };
    let small = Reply::Load { load: load.clone() };
    assert_eq!(
        super::encode_reply(&small).unwrap(),
        proto::encode(&small).unwrap()
    );
    // Both positional and named encoders must stop at the local frame limit.
    load.cpu_day.buckets = vec![Some(22.0); proto::MAX_FRAME / 5 + 1];
    let large = super::encode_reply(&Reply::Load { load }).unwrap();
    assert_eq!(large, proto::encode(&Reply::FaceReadTooLarge).unwrap());
}

fn target(listener: &TcpListener, max_version: u8, cookie: &str) -> Target {
    Target {
        port: listener.local_addr().unwrap().port(),
        cookie: cookie.into(),
        max_version,
    }
}

async fn respond(listener: TcpListener, leased: bool, cookie: &str, budget: Option<Duration>) {
    assert!(
        deadline::current().is_none(),
        "the receiver must not inherit the callers task local"
    );
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = lease::read(&mut stream).await.unwrap();
    assert_eq!(request.handoff.cookie, cookie);
    assert_eq!(request.by.is_some(), leased);
    if let Some(budget) = budget {
        assert!(request.by.unwrap() <= Instant::now() + budget);
    }
    if leased {
        assert!(
            tokio::time::timeout(Duration::from_millis(20), stream.read_u8())
                .await
                .is_err(),
            "a leased caller keeps its sending direction open after the payload"
        );
    }
    let frame = proto::encode(&Reply::Refused {
        why: "fixture reply".into(),
    })
    .unwrap();
    stream.write_all(&frame).await.unwrap();
    stream.shutdown().await.unwrap();
}

#[tokio::test]
async fn old_capabilities_keep_legacy_half_close_and_new_capabilities_hold_the_lease() {
    for version in [0, 1, lease::VERSION, lease::VERSION + 1] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let target = target(&listener, version, "cookie");
        let server = tokio::spawn(respond(listener, version >= lease::VERSION, "cookie", None));
        let reply = call_target(target, Op::Hops, || None).await.unwrap();
        assert!(matches!(reply, Reply::Refused { why } if why == "fixture reply"));
        server.await.unwrap();
    }
}

#[tokio::test]
async fn a_refused_connect_refreshes_port_cookie_and_framing_together() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let next_port = listener.local_addr().unwrap().port();
    let old = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let initial = target(&old, 0, "old-cookie");
    drop(old);
    let server = tokio::spawn(respond(listener, true, "new-cookie", None));
    let mut refreshes = 0;
    let reply = call_target(initial, Op::Hops, || {
        refreshes += 1;
        Some(Target {
            port: next_port,
            cookie: "new-cookie".into(),
            max_version: lease::VERSION,
        })
    })
    .await
    .unwrap();
    assert!(matches!(reply, Reply::Refused { .. }));
    assert_eq!(refreshes, 1);
    server.await.unwrap();
}

#[tokio::test]
async fn a_lost_leased_reply_never_refreshes_or_replays_the_operation() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = target(&listener, lease::VERSION, "cookie");
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(lease::read(&mut stream).await.unwrap().by.is_some());
        drop(stream);
    });
    let mut refreshes = 0;
    let result = call_target(target, Op::Hops, || {
        refreshes += 1;
        None
    })
    .await;
    assert!(result.is_err());
    assert_eq!(refreshes, 0);
    server.await.unwrap();
}

#[tokio::test]
async fn the_received_lease_uses_remaining_budget_without_inheriting_the_callers_scope() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = target(&listener, lease::VERSION, "cookie");
    let budget = Duration::from_millis(500);
    let server = tokio::spawn(respond(listener, true, "cookie", Some(budget)));
    let result = deadline::scope(
        Instant::now() + budget,
        call_target(target, Op::Hops, || None),
    )
    .await;
    assert!(matches!(result.unwrap(), Reply::Refused { .. }));
    server.await.unwrap();
}

fn place_replies(text: String) -> [Reply; 2] {
    [
        Reply::FaceRecents {
            rows: vec![crate::face_places::RecentRow {
                device: "device".into(),
                name: "name".into(),
                place: text.clone(),
                at_ms: -42,
                session: Some("shell/fixture".into()),
            }],
        },
        Reply::FaceWorkspaces {
            rows: vec![crate::face_places::WorkspaceRow {
                device: "device".into(),
                machine: "name".into(),
                path: text,
                name: "workspace".into(),
                pinned: true,
                branch: None,
                changed: None,
                changed_capped: false,
                changed_ms: None,
                git: None,
                newest: None,
            }],
        },
    ]
}

#[test]
fn place_reply_rows_round_trip_with_the_published_field_names() {
    for reply in place_replies("/workspace".into()) {
        let encoded = super::encode_reply(&reply).unwrap();
        let decoded: Reply = proto::decode(&encoded).unwrap();
        assert_eq!(
            serde_json::to_value(decoded).unwrap(),
            serde_json::to_value(reply).unwrap()
        );
    }
}

#[test]
fn oversized_place_replies_use_the_existing_bounded_read_fallback() {
    for reply in place_replies("x".repeat(proto::MAX_FRAME)) {
        let encoded = super::encode_reply(&reply).unwrap();
        assert!(encoded.len() <= proto::MAX_FRAME);
        let decoded: Reply = proto::decode(&encoded).unwrap();
        assert!(matches!(decoded, Reply::FaceReadTooLarge));
    }
}
