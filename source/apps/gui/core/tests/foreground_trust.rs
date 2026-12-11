//! Actual selected-owner trust, synchronization and replicated editor state.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_gui_core::{DraftRevision, client::Client};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant},
};

async fn exercise(client: &Client, root: &Path) {
    let identity = fs::read(root.join(".khor/identity.key")).unwrap();
    let key = fs::read(root.join(".khor/root.key")).unwrap();
    let revision = DraftRevision {
        id: "native-trust-revision-one".into(),
        key: "gui:owned-draft".into(),
        text: "first unsent editor snapshot".into(),
        at_ms: 1,
    };
    let next = DraftRevision {
        id: "native-trust-revision-two".into(),
        text: "replacement unsent snapshot".into(),
        at_ms: 2,
        ..revision.clone()
    };
    client
        .edit_session_draft(revision.clone(), Vec::new())
        .await
        .unwrap();
    client
        .edit_session_draft(next.clone(), vec![revision.id.clone()])
        .await
        .unwrap();
    // A repeated old delivery cannot resurrect a replaced editor revision.
    client
        .edit_session_draft(revision.clone(), Vec::new())
        .await
        .unwrap();
    let listed = client.session_drafts().await.unwrap();
    assert!(listed.iter().any(|r| r == &next));
    assert!(!listed.iter().any(|r| r.id == revision.id));
    let ticket = client.invite().await.unwrap();
    assert!(!ticket.token.is_empty());
    assert_eq!(ticket.minutes, khor_node::link::invite_window_minutes());
    assert!(client.waiting().await.unwrap().holds);
    assert!(
        client
            .approve("missing-private-fixture-machine")
            .await
            .is_err()
    );
    let words = client.root_words().await.unwrap();
    assert_eq!(words.split_whitespace().count(), 24);
    assert!(!root.join(".khor/root.unshown").exists());
    assert!(
        client
            .leave("missing-private-fixture-machine")
            .await
            .is_err()
    );
    assert!(client.sync_now().await.unwrap().is_empty());
    khor_gui_core::set_paused(root, true).unwrap();
    assert_eq!(
        client.pair("not-a-ticket").await.unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    assert!(
        client.invite().await.err().as_deref() == Some(khor_catalog::msg::paired_while_paused())
    );
    khor_gui_core::set_paused(root, false).unwrap();
    assert!(client.pair("not-a-ticket").await.is_err());
    assert!(fs::read(root.join(".khor/identity.key")).unwrap() == identity);
    assert!(fs::read(root.join(".khor/root.key")).unwrap() == key);
}

#[test]
fn nine_native_operations_use_actual_owner_without_discovery_or_a_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "trust-actual-owner");
    fs::write(owner.root.0.join(".khor/root.unshown"), b"").unwrap();
    let fence = owner.fence_without_metadata();
    rt.block_on(exercise(&owner.client, &owner.root.0));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    owner.root.observe(json!({"case":"trust-actual-owner","actualArcKept":true,"endpointRecordAbsent":true,"constructorFenceProved":true,"allNineCommandFamiliesExercised":true,"originalDraftReceiptAndReplacementKept":true,"keysKept":true,"pausedRefusedBeforeMalformedTicket":true,"credentialsOmittedFromObservation":true}));
    drop(fence);
}

#[test]
fn external_owner_keeps_original_commands_and_refusals_with_constructor_fenced() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "trust-external-owner");
    fs::write(owner.root.0.join(".khor/root.unshown"), b"").unwrap();
    let external = fixture::external(&owner.root);
    let fence = owner.fence();
    rt.block_on(exercise(&external, &owner.root.0));
    assert!(external.node().unwrap().is_none());
    owner.root.observe(json!({"case":"trust-external-owner","constructorFenceProved":true,"allNineCommandFamiliesExercised":true,"originalRepliesAndRefusalsKept":true,"credentialsOmittedFromObservation":true}));
    drop(fence);
}

async fn refuse(client: &Client) -> Vec<bool> {
    vec![
        client.session_drafts().await.is_err(),
        client
            .edit_session_draft(
                DraftRevision {
                    id: "late".into(),
                    key: "gui:late".into(),
                    text: "late".into(),
                    at_ms: 1,
                },
                Vec::new(),
            )
            .await
            .is_err(),
        client.invite().await.is_err(),
        client.pair("not-a-ticket").await.is_err(),
        client.sync_now().await.is_err(),
        client.waiting().await.is_err(),
        client.approve("fixture").await.is_err(),
        client.root_words().await.is_err(),
        client.leave("fixture").await.is_err(),
    ]
}
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let kind = e.file_type().unwrap();
            if kind.is_dir() {
                walk(base, &p, out);
            } else if kind.is_file() {
                out.insert(
                    p.strip_prefix(base).unwrap().display().to_string(),
                    fs::read(p).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, &root.join(".khor"), &mut out);
    out
}

#[test]
fn retired_actual_owner_refuses_all_nine_without_contacting_a_replacement_or_mutating_keys() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "trust-retired");
    owner.close();
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"),json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-replacement"}).to_string()).unwrap();
    let before = files(&owner.root.0);
    let start = Instant::now();
    let refused = rt.block_on(refuse(&owner.client));
    let mut api_refused = Vec::new();
    for (command, args) in [
        ("session_drafts", json!({})),
        (
            "session_draft_edit",
            json!({"revision":{"id":"late","key":"gui:late","text":"late","at_ms":1},"parents":[]}),
        ),
        ("sync_now", json!({})),
        ("pair", json!({"ticket":"not-a-ticket"})),
        ("invite", json!({})),
        ("pending_list", json!({})),
        ("approve", json!({"machine":"fixture"})),
        ("leave", json!({"machine":"fixture"})),
    ] {
        api_refused.push(
            khor_gui_core::api::answer_on(
                rt.handle(),
                &owner.root.0,
                Some(&owner.node),
                command,
                args,
            )
            .is_err(),
        );
    }
    assert!(api_refused.iter().all(|refused| *refused));
    assert!(refused.iter().all(|x| *x));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(
        files(&owner.root.0) == before,
        "retired operations changed private metadata"
    );
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    owner.root.observe(json!({"case":"trust-retired","allNineRefused":refused,"allEightSharedApiOperationsRefused":api_refused,"sameActualArcKept":true,"noReplacementContact":true,"allMetadataBytesKept":true}));
}

#[test]
fn starting_and_stopped_trust_sync_and_draft_commands_create_no_metadata() {
    let rt = runtime();
    let root = fixture::Scratch::new("trust-unavailable");
    let (client, startup) = Client::starting(root.0.clone());
    let start = Instant::now();
    let starting = rt.block_on(refuse(&client));
    startup.finished(Ok(()));
    let stopped = rt.block_on(refuse(&client));
    assert!(starting.iter().chain(&stopped).all(|x| *x));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert!(!root.0.join(".khor").exists());
    root.observe(json!({"case":"trust-unavailable","starting":starting,"stopped":stopped}));
}

#[test]
fn three_actual_nodes_pair_approve_and_sync_titles_and_drafts_without_endpoint_rediscovery() {
    let rt = runtime();
    let alpha = Served::start_named_hosting(&rt, "trust-alpha", "trust-alpha");
    let beta = Served::start_named_hosting(&rt, "trust-beta", "trust-beta");
    let gamma = Served::start_named(&rt, "trust-gamma", "trust-gamma");
    for node in [&alpha, &beta, &gamma] {
        fs::remove_file(node.root.0.join(".khor/endpoint.json")).unwrap();
    }
    rt.block_on(async {
        let invitation = alpha.client.invite().await.unwrap();
        beta.client.pair(&invitation.token).await.unwrap();
        let (holder, member) = if alpha.node.holds_root() {
            (&alpha, &beta)
        } else {
            (&beta, &alpha)
        };
        assert!(holder.node.holds_root());
        assert!(!member.node.holds_root());
        let invitation = member.client.invite().await.unwrap();
        gamma.client.pair(&invitation.token).await.unwrap();
        let by = Instant::now() + Duration::from_secs(40);
        loop {
            member.client.sync_now().await.unwrap();
            gamma.client.sync_now().await.unwrap();
            holder.client.sync_now().await.unwrap();
            if holder
                .client
                .waiting()
                .await
                .unwrap()
                .rows
                .iter()
                .any(|r| r.id == gamma.node.device_str())
            {
                break;
            }
            assert!(
                Instant::now() < by,
                "actual non-holder invitation never reached root approval"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        holder.client.approve(gamma.node.name()).await.unwrap();
        let id = holder
            .node
            .open_ephemeral("shell", "original sync title")
            .unwrap();
        holder
            .client
            .session_edit(
                &id.0,
                khor_node::face_edits::SessionEdit::Rename("actual owner sync title".into()),
            )
            .await
            .unwrap();
        let revision = DraftRevision {
            id: "three-node-owned-draft".into(),
            key: format!("gui:{}", id.0),
            text: "unsent replicated draft".into(),
            at_ms: 3,
        };
        holder
            .client
            .edit_session_draft(revision.clone(), Vec::new())
            .await
            .unwrap();
        let by = Instant::now() + Duration::from_secs(40);
        loop {
            for node in [&alpha, &beta, &gamma] {
                node.client.sync_now().await.unwrap();
            }
            let complete = [&alpha, &beta, &gamma].iter().all(|n| {
                n.node
                    .sessions()
                    .unwrap()
                    .iter()
                    .any(|r| r.session.id == id && r.session.title == "actual owner sync title")
                    && n.node
                        .session_drafts()
                        .unwrap()
                        .iter()
                        .any(|r| r == &revision)
            });
            if complete {
                break;
            }
            assert!(
                Instant::now() < by,
                "actual title or draft propagation did not complete"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    });
    for node in [&alpha, &beta, &gamma] {
        assert!(node.node.require_serving().is_ok());
        assert!(std::sync::Arc::ptr_eq(
            &node.node,
            &node.client.node().unwrap().unwrap()
        ));
        assert!(!node.root.0.join(".khor/endpoint.json").exists());
    }
    alpha.root.observe(json!({"case":"trust-three-actual-nodes","realPairing":true,"nonHolderInvitationAndRootApproval":true,"actualForcedSync":true,"titleAndDraftReachedAllThree":true,"allOriginalArcIdentitiesKept":true,"endpointRecordsAbsentThroughout":true,"credentialsOmittedFromObservation":true}));
}

#[test]
fn shared_api_sync_uses_the_supplied_actual_owner_without_creating_a_different_caller_root() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "trust-shared-api");
    let caller = fixture::Scratch::new("trust-api-caller");
    let fence = owner.fence_without_metadata();
    let reply = khor_gui_core::api::answer_on(
        rt.handle(),
        &caller.0,
        Some(&owner.node),
        "sync_now",
        json!({}),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&reply).unwrap(),
        json!([])
    );
    assert!(!caller.0.join(".khor").exists());
    khor_gui_core::set_paused(&owner.root.0, true).unwrap();
    assert_eq!(
        khor_gui_core::api::answer_on(
            rt.handle(),
            &caller.0,
            Some(&owner.node),
            "pair",
            json!({"ticket":"not-a-ticket"})
        )
        .unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    khor_gui_core::set_paused(&owner.root.0, false).unwrap();
    assert!(!caller.0.join(".khor").exists());
    owner.root.observe(json!({"case":"trust-shared-api","suppliedActualOwnerKept":true,"differentCallerRootUntouched":true,"endpointRecordAbsent":true,"constructorFenceProved":true,"pairPausedBeforeTicketDecode":true}));
    drop(fence);
}
