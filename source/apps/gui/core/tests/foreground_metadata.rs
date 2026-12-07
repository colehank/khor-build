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
            .any(|r| r["name"] == "metadata-sphinx" && r["command"] == "/original agent two words")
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
// An External client is already in the packaged-desktop state. Losing its
// publication is different from Starting/Stopped and must not open a Node.
struct MissingExternalOwner {
    root: fixture::Scratch,
    rt: tokio::runtime::Runtime,
    client: Client,
    _startup: khor_gui_core::client::Startup,
    fence: khor_node::acceptance_test::ConstructorFence,
}

impl MissingExternalOwner {
    fn new(label: &str) -> Self {
        let root = fixture::Scratch::new(label);
        let rt = runtime();
        let (client, startup) = Client::starting(root.0.clone());
        startup.external_ready();
        assert!(client.node().unwrap().is_none());
        assert!(!root.0.join(".khor").exists());
        let fence = khor_node::acceptance_test::ConstructorFence::new(&root.0);
        Self {
            root,
            rt,
            client,
            _startup: startup,
            fence,
        }
    }

    fn refused_without_construction<T>(&self, operation: &str, reply: Result<T, String>) {
        let error = reply.err().expect("an absent published owner must refuse");
        let denied = self.fence.denied();
        self.root.observe(json!({
            "case": "external-missing-owner", "operation": operation,
            "error": error, "deniedConstructors": denied,
            "externalStateKept": self.client.node().unwrap().is_none(),
            "metadataAbsent": !self.root.0.join(".khor").exists(),
        }));
        assert_eq!(
            denied, 0,
            "{operation} attempted a replacement Node: {error}"
        );
        assert_eq!(error, khor_catalog::msg::app_node_stopped());
        assert!(!self.root.0.join(".khor").exists());
    }
}

#[test]
fn external_missing_owner_constructor_fence_control_counts_a_real_denial() {
    let f = MissingExternalOwner::new("external-missing-fence-control");
    let reply = khor_node::Node::try_open(f.root.0.clone());
    assert_eq!(
        reply.err().as_deref(),
        Some(khor_node::acceptance_test::CONSTRUCTION_FENCED)
    );
    assert_eq!(f.fence.denied(), 1);
    assert!(!f.root.0.join(".khor").exists());
    f.root.observe(json!({"case":"external-missing-constructor-control", "deniedConstructors":1, "metadataAbsent":true}));
}

#[test]
fn external_missing_owner_strict_history_control_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-history-control");
    let reply = f.rt.block_on(f.client.history("", "sphinx", "", false));
    f.refused_without_construction("history", reply);
}

#[test]
fn external_missing_owner_load_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-load");
    let reply =
        f.rt.block_on(f.client.load("", 2, khor_core::TopBy::Pid, false));
    f.refused_without_construction("load", reply);
}

#[test]
fn external_missing_owner_session_drafts_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-drafts");
    let reply = f.rt.block_on(f.client.session_drafts());
    f.refused_without_construction("session_drafts", reply);
}

#[test]
fn external_missing_owner_sessions_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-sessions");
    let reply =
        f.rt.block_on(f.client.sessions(khor_node::list::Arrange::Recent.key()));
    f.refused_without_construction("sessions", reply);
}

#[test]
fn external_missing_owner_devices_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-devices");
    let reply = f.rt.block_on(f.client.devices());
    f.refused_without_construction("devices", reply);
}

#[test]
fn external_missing_owner_usage_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-usage");
    let reply = f.rt.block_on(f.client.usage());
    f.refused_without_construction("usage", reply);
}

#[test]
fn external_missing_owner_journal_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-journal");
    let reply = f.rt.block_on(f.client.journal("", 1));
    f.refused_without_construction("journal", reply);
}

#[test]
fn external_missing_owner_agents_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-agents");
    let reply = f.rt.block_on(f.client.agents());
    f.refused_without_construction("agents", reply);
}

#[test]
fn external_missing_owner_face_choices_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-face-choices");
    let reply = f.rt.block_on(f.client.face_choices(""));
    f.refused_without_construction("face_choices", reply);
}

#[test]
fn external_missing_owner_find_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-find");
    let reply = f.rt.block_on(f.client.find("sphinx"));
    f.refused_without_construction("find", reply);
}

#[test]
fn external_missing_owner_day_strips_never_attempts_a_constructor() {
    let f = MissingExternalOwner::new("external-missing-day-strips");
    let reply = f.rt.block_on(f.client.day_strips(37));
    f.refused_without_construction("day_strips", reply);
}
#[test]
fn external_missing_owner_scope_preserves_a_different_explicit_root_cold_api() {
    let f = MissingExternalOwner::new("published-scope-selected-root");
    let other = fixture::Scratch::new("published-scope-explicit-root");
    let other_fence = khor_node::acceptance_test::ConstructorFence::new(&other.0);
    let reply = f.rt.block_on(khor_node::face_reads::with_published_owner(
        &f.root.0,
        khor_gui_core::session_drafts(&other.0),
    ));
    assert_eq!(
        reply.err().as_deref(),
        Some(khor_node::acceptance_test::CONSTRUCTION_FENCED)
    );
    assert_eq!(
        other_fence.denied(),
        1,
        "the explicit other-root API retains its cold path"
    );
    assert_eq!(f.fence.denied(), 0);
    assert!(!f.root.0.join(".khor").exists());
    assert!(!other.0.join(".khor").exists());
    f.root.observe(json!({"case":"external-published-scope-other-root", "selectedRootDenied":0, "explicitOtherRootDenied":1, "metadataAbsent":true}));
}

#[test]
fn external_missing_owner_scope_restores_the_explicit_root_path_after_error() {
    let f = MissingExternalOwner::new("published-scope-error");
    let reply = f.rt.block_on(khor_node::face_reads::with_published_owner(
        &f.root.0,
        async { Err::<(), String>("selected-root read refusal".into()) },
    ));
    assert_eq!(reply.err().as_deref(), Some("selected-root read refusal"));
    let standalone = f.rt.block_on(khor_gui_core::session_drafts(&f.root.0));
    assert_eq!(
        standalone.err().as_deref(),
        Some(khor_node::acceptance_test::CONSTRUCTION_FENCED)
    );
    assert_eq!(
        f.fence.denied(),
        1,
        "scope must not leak into the next standalone call"
    );
    assert!(!f.root.0.join(".khor").exists());
    f.root.observe(json!({"case":"external-published-scope-error", "followingStandaloneDenied":1, "metadataAbsent":true}));
}

#[test]
fn external_missing_owner_scope_restores_the_explicit_root_path_after_cancel() {
    use std::future::Future;
    let f = MissingExternalOwner::new("published-scope-cancel");
    let mut pending = Box::pin(khor_node::face_reads::with_published_owner(
        &f.root.0,
        std::future::pending::<Result<(), String>>(),
    ));
    f.rt.block_on(std::future::poll_fn(|cx| {
        assert!(pending.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    }));
    drop(pending);
    let standalone = f.rt.block_on(khor_gui_core::session_drafts(&f.root.0));
    assert_eq!(
        standalone.err().as_deref(),
        Some(khor_node::acceptance_test::CONSTRUCTION_FENCED)
    );
    assert_eq!(
        f.fence.denied(),
        1,
        "a cancelled scope must release its publication requirement"
    );
    assert!(!f.root.0.join(".khor").exists());
    f.root.observe(json!({"case":"external-published-scope-cancel", "followingStandaloneDenied":1, "metadataAbsent":true}));
}

// These cases start a real selected owner first. They then withdraw its
// publication or change only the advertised capability, without ending it.
// The packaged client must not become a second owner at either boundary.
#[derive(Clone, Copy, Debug)]
enum PublicationBoundary {
    Missing,
    UnsupportedRead,
    LargeDraftRead,
    Present,
}
#[derive(Clone, Copy, Debug)]
enum PublicationExpected {
    Refusal,
    Completed,
    FenceControl,
}
struct PublicationInputs {
    client: Client,
    session: String,
    account: String,
    machine: String,
    ticket: String,
}
type PublicationFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + 'a>>;
struct PublicationRestore {
    path: std::path::PathBuf,
    original: Vec<u8>,
}
impl Drop for PublicationRestore {
    fn drop(&mut self) {
        std::fs::write(&self.path, &self.original).unwrap();
    }
}
const PUBLICATION_LEGAL_DRAFT_BYTES: usize = 512 * 1024;

fn publication_large_draft() -> khor_gui_core::DraftRevision {
    khor_gui_core::DraftRevision {
        id: "external-boundary-large-revision".into(),
        key: "gui:external-boundary-large-draft".into(),
        text: "d".repeat(PUBLICATION_LEGAL_DRAFT_BYTES),
        at_ms: 2,
    }
}

fn publication_invalid_large_draft() -> khor_gui_core::DraftRevision {
    khor_gui_core::DraftRevision {
        id: "external-boundary-invalid-large-revision".into(),
        text: "d".repeat(khor_node::proto::MAX_FRAME + 4096),
        ..publication_large_draft()
    }
}

fn publication_seed_large_reply(
    rt: &tokio::runtime::Runtime,
    owner: &Served<'_>,
) -> Vec<khor_gui_core::DraftRevision> {
    // The existing editor contract limits each text to 512 KiB. A legal
    // aggregate reply can still exceed the independent six-MiB frame limit.
    for index in 0..13 {
        let revision = khor_gui_core::DraftRevision {
            id: format!("external-boundary-seed-{index:02}"),
            key: format!("gui:external-boundary-seed-{index:02}"),
            text: "s".repeat(PUBLICATION_LEGAL_DRAFT_BYTES),
            at_ms: 10 + index as u64,
        };
        assert!(
            owner
                .node
                .edit_session_draft(&revision, &[])
                .unwrap()
                .contains(&revision)
        );
    }
    let expected = owner.node.session_drafts().unwrap();
    assert_eq!(expected.len(), 13);
    assert!(
        expected
            .iter()
            .all(|row| row.text.len() <= PUBLICATION_LEGAL_DRAFT_BYTES)
    );
    assert!(serde_json::to_vec(&expected).unwrap().len() > khor_node::proto::MAX_FRAME + 4096);
    assert_eq!(
        rt.block_on(owner.client.session_drafts()).unwrap(),
        expected
    );
    // Keep the original logical input limit, including no mutation on refusal.
    let error = owner
        .node
        .edit_session_draft(&publication_invalid_large_draft(), &[])
        .unwrap_err();
    assert!(error.contains("invalid editor revision"));
    assert_eq!(owner.node.session_drafts().unwrap(), expected);
    expected
}
fn publication_case(
    label: &str,
    boundary: PublicationBoundary,
    expected: PublicationExpected,
    action: for<'a> fn(&'a PublicationInputs) -> PublicationFuture<'a>,
) {
    let rt = runtime();
    let owner = Served::start_isolated_hosting(&rt, label);
    let session = owner
        .node
        .open_ephemeral("shell", "publication boundary row")
        .unwrap()
        .0;
    let account = owner
        .node
        .register_account(
            "publication boundary account",
            khor_node::Provider::Deepseek,
            khor_node::AccountKind::Bill,
            None,
            "private-publication-boundary-fixture-only",
            None,
        )
        .unwrap()
        .id;
    let ticket = rt.block_on(owner.client.invite()).unwrap().token;
    let input = PublicationInputs {
        client: fixture::external(&owner.root),
        session,
        account,
        machine: owner.node.name().to_owned(),
        ticket,
    };
    assert!(input.client.node().unwrap().is_none());
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let large_reply_fixture =
        matches!(boundary, PublicationBoundary::LargeDraftRead) || label == "oversized_draft_write";
    let large_reply_fixture_bytes = if large_reply_fixture {
        let seeded = publication_seed_large_reply(&rt, &owner);
        serde_json::to_vec(&seeded).unwrap().len()
    } else {
        0
    };
    if matches!(boundary, PublicationBoundary::LargeDraftRead) {
        let revision = publication_large_draft();
        let saved = owner.node.edit_session_draft(&revision, &[]).unwrap();
        assert!(saved.iter().any(|row| row == &revision));
        // Prove the same value is a legitimate original owner read, without
        // interpreting the transport's frame limit as an input-size contract.
        assert!(
            rt.block_on(owner.client.session_drafts())
                .unwrap()
                .iter()
                .any(|row| row == &revision)
        );
    }
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    assert!(record["ipc_port"].as_u64().unwrap() > 0);
    assert!(record["face_session_drafts"].as_bool().unwrap());
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original,
    };
    match boundary {
        PublicationBoundary::Missing => std::fs::remove_file(&endpoint).unwrap(),
        PublicationBoundary::UnsupportedRead => {
            record["face_read_version"] = json!(0);
            // This case models an old publisher, which has no new stream capability.
            record
                .as_object_mut()
                .unwrap()
                .remove("face_published_version");
            std::fs::write(&endpoint, serde_json::to_vec(&record).unwrap()).unwrap();
        }
        PublicationBoundary::LargeDraftRead | PublicationBoundary::Present => {}
    }
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let result = rt.block_on(action(&input));
    let denied = fence.denied();
    let publication_kept = match boundary {
        PublicationBoundary::Missing => !endpoint.exists(),
        PublicationBoundary::UnsupportedRead => {
            let after: Value = serde_json::from_slice(&std::fs::read(&endpoint).unwrap()).unwrap();
            after == record
        }
        _ => std::fs::read(&endpoint).unwrap() == _restore.original,
    };
    let identity_kept = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap() == identity;
    let fence_error = result
        .as_ref()
        .err()
        .is_some_and(|error| error.contains(khor_node::acceptance_test::CONSTRUCTION_FENCED));
    owner.root.observe(json!({
        "case":"external-publication-boundary", "operation":label,
        "boundary":format!("{boundary:?}"), "expected":format!("{expected:?}"),
        "realOriginalOwnerWasStarted":true,
        "originalOwnerStillServing":owner.node.require_serving().is_ok(),
        "externalStateKept":input.client.node().unwrap().is_none(),
        "deniedConstructors":denied,"returnedOk":result.is_ok(),
        "errorContainsConstructorFence":fence_error,
        "publicationBoundaryKept":publication_kept,"identityKept":identity_kept,
        "largeDraftFixtureCommittedAndOwnedReadProved":matches!(boundary,PublicationBoundary::LargeDraftRead),
        "legalAggregateReplyFixture":large_reply_fixture,
        "largeReplyFixtureSerializedBytes":large_reply_fixture_bytes,
        "originalSingleDraftInputLimitKept":true,
        "credentialsAndReplyValuesOmitted":true,
    }));
    assert!(
        publication_kept,
        "publication changed during the controlled case"
    );
    assert!(identity_kept);
    assert!(owner.node.require_serving().is_ok());
    if matches!(expected, PublicationExpected::FenceControl) {
        assert_eq!(denied, 1);
        assert!(result.is_err() && fence_error);
    } else {
        assert_eq!(
            denied, 0,
            "{label} attempted to construct a replacement Node"
        );
        match expected {
            PublicationExpected::Refusal => assert!(result.is_err() && !fence_error),
            PublicationExpected::Completed => assert!(result.is_ok()),
            PublicationExpected::FenceControl => unreachable!(),
        }
    }
}

#[test]
fn external_boundary_reach_missing() {
    publication_case(
        "reach_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .reach_probe("127.0.0.1".to_owned(), Some(19))
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_draft_edit_missing() {
    publication_case(
        "draft_edit_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .edit_session_draft(
                        khor_gui_core::DraftRevision {
                            id: "external-boundary-small-revision".into(),
                            key: "gui:external-boundary-small".into(),
                            text: "unsent editor state".into(),
                            at_ms: 1,
                        },
                        Vec::new(),
                    )
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_invite_missing() {
    publication_case(
        "invite_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.invite().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_waiting_missing() {
    publication_case(
        "waiting_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.waiting().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_approve_missing() {
    publication_case(
        "approve_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.approve(&i.machine).await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_root_words_missing() {
    publication_case(
        "root_words_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.root_words().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_leave_missing() {
    publication_case(
        "leave_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.leave(&i.machine).await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_pair_missing() {
    publication_case(
        "pair_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.pair(&i.ticket).await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_sync_missing() {
    publication_case(
        "sync_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.sync_now().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_session_edit_missing() {
    publication_case(
        "session_edit_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .session_edit(
                        &i.session,
                        khor_node::face_edits::SessionEdit::Rename(
                            "changed through selected owner".into(),
                        ),
                    )
                    .await
            })
        },
    );
}

#[test]
fn external_boundary_device_edit_missing() {
    publication_case(
        "device_edit_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .device_edit(khor_node::face_edits::DeviceEdit::Pin {
                        machine: i.machine.clone(),
                        on: true,
                    })
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_account_edit_missing() {
    publication_case(
        "account_edit_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .account_edit(khor_node::face_accounts::AccountEdit::Pin {
                        id: i.account.clone(),
                        on: true,
                    })
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_network_read_missing() {
    publication_case(
        "network_read_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .network(khor_node::face_network::Action::Settings)
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_network_write_missing() {
    publication_case(
        "network_write_missing",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .network(khor_node::face_network::Action::Policy {
                        policy: khor_node::NetworkPolicy::self_hosted(),
                    })
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_old_read_capability() {
    publication_case(
        "old_read_capability",
        PublicationBoundary::UnsupportedRead,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.usage().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_oversized_draft_write() {
    publication_case(
        "oversized_draft_write",
        PublicationBoundary::Present,
        PublicationExpected::Completed,
        |i| {
            Box::pin(async move {
                i.client
                    .edit_session_draft(publication_large_draft(), Vec::new())
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_oversized_draft_reply() {
    publication_case(
        "oversized_draft_reply",
        PublicationBoundary::LargeDraftRead,
        PublicationExpected::Completed,
        |i| Box::pin(async move { i.client.session_drafts().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_oversized_pair_before_send() {
    publication_case(
        "oversized_pair_before_send",
        PublicationBoundary::Present,
        PublicationExpected::Refusal,
        |i| {
            Box::pin(async move {
                i.client
                    .pair(&"x".repeat(khor_node::proto::MAX_FRAME + 4096))
                    .await
                    .map(|_| ())
            })
        },
    );
}

#[test]
fn external_boundary_constructor_fence_control() {
    publication_case(
        "constructor_fence_control",
        PublicationBoundary::Missing,
        PublicationExpected::FenceControl,
        |i| {
            Box::pin(
                async move { khor_node::Node::try_open(i.client.root().to_path_buf()).map(|_| ()) },
            )
        },
    );
}

#[test]
fn external_boundary_strict_history_control() {
    publication_case(
        "strict_history_control",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.history("", "fixture", "", false).await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_strict_workspace_control() {
    publication_case(
        "strict_workspace_control",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.workspaces().await.map(|_| ()) }),
    );
}

#[test]
fn external_boundary_patched_usage_missing_control() {
    publication_case(
        "patched_usage_missing_control",
        PublicationBoundary::Missing,
        PublicationExpected::Refusal,
        |i| Box::pin(async move { i.client.usage().await.map(|_| ()) }),
    );
}

#[test]
fn published_stream_large_draft_writes_return_and_persist_the_original_full_value() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-stream-large-write");
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let seeded = publication_seed_large_reply(&rt, &owner);
    let first = publication_large_draft();
    let rows = rt
        .block_on(external.edit_session_draft(first.clone(), Vec::new()))
        .unwrap();
    assert!(rows.iter().any(|row| row == &first));
    assert!(seeded.iter().all(|row| rows.contains(row)));
    assert_eq!(rows, owner.node.session_drafts().unwrap());
    assert!(serde_json::to_vec(&rows).unwrap().len() > khor_node::proto::MAX_FRAME);
    assert!(
        owner
            .node
            .session_drafts()
            .unwrap()
            .iter()
            .any(|row| row == &first)
    );
    let next = khor_gui_core::DraftRevision {
        id: "published-stream-replacement".into(),
        text: "replacement after original large write".into(),
        at_ms: 3,
        ..first.clone()
    };
    let rows = rt
        .block_on(external.edit_session_draft(next.clone(), vec![first.id.clone()]))
        .unwrap();
    assert!(rows.iter().any(|row| row == &next));
    assert!(!rows.iter().any(|row| row.id == first.id));
    assert!(seeded.iter().all(|row| rows.contains(row)));
    assert_eq!(rows, owner.node.session_drafts().unwrap());
    // A retry of the original delivery must retain the original replacement semantics.
    let rows = rt
        .block_on(external.edit_session_draft(first.clone(), Vec::new()))
        .unwrap();
    assert!(rows.iter().any(|row| row == &next));
    assert!(!rows.iter().any(|row| row.id == first.id));
    assert!(seeded.iter().all(|row| rows.contains(row)));
    assert_eq!(rows, owner.node.session_drafts().unwrap());
    assert_eq!(fence.denied(), 0);
    let stored = owner.node.session_drafts().unwrap();
    assert!(stored.iter().any(|row| row == &next));
    assert!(!stored.iter().any(|row| row.id == first.id));
    let before_invalid = stored.clone();
    let invalid = rt
        .block_on(external.edit_session_draft(publication_invalid_large_draft(), Vec::new()))
        .unwrap_err();
    assert!(invalid.contains("invalid editor revision"));
    assert_eq!(owner.node.session_drafts().unwrap(), before_invalid);
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-stream-large-write","fullLargeReplyAndPersistedValueMatched":true,"legalAggregateReplyFixture":true,"invalidSingleDraftRefusedWithoutCommit":true,"replacementAndOldDeliverySemanticsKept":true,"deniedConstructors":fence.denied(),"originalOwnerStillServing":owner.node.require_serving().is_ok()}));
}

#[test]
fn published_stream_large_draft_reads_return_the_exact_original_value() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-stream-large-read");
    let seeded = publication_seed_large_reply(&rt, &owner);
    let revision = publication_large_draft();
    owner.node.edit_session_draft(&revision, &[]).unwrap();
    let expected = rt.block_on(owner.client.session_drafts()).unwrap();
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let actual = rt.block_on(external.session_drafts()).unwrap();
    assert_eq!(actual, expected);
    assert!(actual.iter().any(|row| row == &revision));
    assert!(seeded.iter().all(|row| actual.contains(row)));
    let value_bytes = serde_json::to_vec(&actual).unwrap().len();
    assert!(value_bytes > khor_node::proto::MAX_FRAME);
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-stream-large-read","exactFullOwnedValueMatched":true,"valueBytes":value_bytes,"legalAggregateReplyFixture":true,"deniedConstructors":fence.denied(),"originalOwnerStillServing":owner.node.require_serving().is_ok()}));
}

#[test]
fn published_stream_keeps_small_reads_writes_and_refusals_on_an_old_framed_owner() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-old-framed");
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original: original.clone(),
    };
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    record
        .as_object_mut()
        .unwrap()
        .remove("face_published_version");
    std::fs::write(&endpoint, serde_json::to_vec(&record).unwrap()).unwrap();
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    assert_eq!(
        serde_json::to_value(rt.block_on(external.usage()).unwrap()).unwrap(),
        serde_json::to_value(rt.block_on(owner.client.usage()).unwrap()).unwrap()
    );
    let revision = khor_gui_core::DraftRevision {
        id: "old-framed-small".into(),
        key: "gui:old-framed".into(),
        text: "original small editor state".into(),
        at_ms: 1,
    };
    assert!(
        rt.block_on(external.edit_session_draft(revision.clone(), Vec::new()))
            .unwrap()
            .iter()
            .any(|row| row == &revision)
    );
    assert!(
        owner
            .node
            .session_drafts()
            .unwrap()
            .iter()
            .any(|row| row == &revision)
    );
    khor_node::pause::set_on(owner.node.root(), true).unwrap();
    assert_eq!(
        rt.block_on(external.pair("not-a-ticket")).unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    khor_node::pause::set_on(owner.node.root(), false).unwrap();
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-old-framed","originalSmallReadWritePersistAndPausedRefusalKept":true,"deniedConstructors":fence.denied()}));
}

#[test]
fn published_stream_capability_works_without_the_legacy_read_advertisement() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-new-capability");
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original: original.clone(),
    };
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(record["face_published_version"], 1);
    record["face_read_version"] = json!(0);
    std::fs::write(&endpoint, serde_json::to_vec(&record).unwrap()).unwrap();
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let actual = rt.block_on(external.usage()).unwrap();
    let expected = rt.block_on(owner.client.usage()).unwrap();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-new-capability","newCapabilityIndependentOfLegacyReadFlag":true,"deniedConstructors":fence.denied()}));
}

#[test]
fn published_stream_wrong_cookie_does_not_receive_or_commit_a_draft_body() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-wrong-cookie");
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original: original.clone(),
    };
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    record["ipc_cookie"] = json!("incorrect-private-fixture-cookie");
    std::fs::write(&endpoint, serde_json::to_vec(&record).unwrap()).unwrap();
    let before = owner.node.session_drafts().unwrap();
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let refused = rt
        .block_on(external.edit_session_draft(publication_invalid_large_draft(), Vec::new()))
        .is_err();
    assert!(refused);
    assert_eq!(owner.node.session_drafts().unwrap(), before);
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-wrong-cookie","refusedBeforeBodyCommit":true,"originalDraftsKept":true,"deniedConstructors":fence.denied(),"credentialsAndReplyValuesOmitted":true}));
}

#[derive(Clone, Copy)]
enum PublicationBadBody {
    Budget,
    Trailing,
    Truncated,
    Unleased,
}
fn publication_rejects_bad_body(label: &str, fault: PublicationBadBody) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let owner = Served::start_isolated(&rt, label);
    let before = owner.node.session_drafts().unwrap();
    let record: Value =
        serde_json::from_slice(&std::fs::read(owner.root.0.join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let revision = khor_gui_core::DraftRevision {
        id: "raw-published-body".into(),
        key: "gui:raw-published".into(),
        text: "must not be committed".into(),
        at_ms: 1,
    };
    let request = khor_node::face_published::Request::DraftEdit {
        revision,
        parents: Vec::new(),
    };
    let mut body = khor_node::proto::encode(&request).unwrap();
    if matches!(fault, PublicationBadBody::Trailing) {
        body.push(0xc0);
    }
    let kind = serde_json::from_value(json!({"family":"DraftEdit","budget":if matches!(fault,PublicationBadBody::Budget){"Slow"}else{"Local"}})).unwrap();
    let handoff = khor_node::ipc::Handoff {
        cookie: record["ipc_cookie"].as_str().unwrap().to_owned(),
        op: khor_node::ipc::Op::FacePublished {
            kind,
            bytes: body.len() as u64,
        },
    };
    let frame = khor_node::proto::encode(&handoff).unwrap();
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let reply = rt.block_on(async {
        let mut stream = tokio::net::TcpStream::connect((
            "127.0.0.1",
            record["ipc_port"].as_u64().unwrap() as u16,
        ))
        .await
        .unwrap();
        if !matches!(fault, PublicationBadBody::Unleased) {
            stream.write_all(b"\xffKHORIPC2").await.unwrap();
            stream.write_u32(frame.len() as u32).await.unwrap();
            stream.write_u64(5_000_000).await.unwrap();
        }
        stream.write_all(&frame).await.unwrap();
        if matches!(fault, PublicationBadBody::Unleased) {
            stream.shutdown().await.unwrap();
        }
        let admitted = stream.read_u8().await.unwrap();
        if matches!(fault, PublicationBadBody::Unleased) {
            assert_eq!(admitted, 0);
        } else {
            assert_eq!(admitted, 1);
            let sent = if matches!(fault, PublicationBadBody::Truncated) {
                &body[..body.len() - 1]
            } else {
                &body[..]
            };
            stream.write_all(sent).await.unwrap();
            if matches!(fault, PublicationBadBody::Truncated) {
                stream.shutdown().await.unwrap();
            }
        }
        let mut magic = [0; 9];
        stream.read_exact(&mut magic).await.unwrap();
        assert_eq!(&magic, b"\xffKHORPUB1");
        let mut reply = Vec::new();
        loop {
            let count = stream.read_u32().await.unwrap() as usize;
            if count == 0 {
                break;
            }
            assert!(count <= 64 * 1024);
            let start = reply.len();
            reply.resize(start + count, 0);
            stream.read_exact(&mut reply[start..]).await.unwrap();
        }
        assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
        khor_node::proto::decode::<khor_node::ipc::Reply>(&reply).unwrap()
    });
    assert!(matches!(reply, khor_node::ipc::Reply::Refused { .. }));
    assert_eq!(owner.node.session_drafts().unwrap(), before);
    assert_eq!(fence.denied(), 0);
    assert!(owner.node.require_serving().is_ok());
    owner.root.observe(json!({"case":"published-bad-body","operation":label,"refusedWithoutCommit":true,"originalOwnerStillServing":true,"deniedConstructors":fence.denied(),"credentialsAndReplyValuesOmitted":true}));
}

#[test]
fn published_stream_body_cannot_remint_its_operations_deadline() {
    publication_rejects_bad_body("published-bad-budget", PublicationBadBody::Budget);
}
#[test]
fn published_stream_trailing_body_bytes_never_commit_the_decoded_prefix() {
    publication_rejects_bad_body("published-trailing-body", PublicationBadBody::Trailing);
}
#[test]
fn published_stream_truncated_body_never_commits_a_partial_request() {
    publication_rejects_bad_body("published-truncated-body", PublicationBadBody::Truncated);
}
#[test]
fn published_stream_without_a_lease_is_refused_before_body_admission() {
    publication_rejects_bad_body("published-unleased-body", PublicationBadBody::Unleased);
}

struct PendingPublicationCalls(Vec<tokio::task::JoinHandle<Result<khor_node::ipc::Reply, String>>>);
impl Drop for PendingPublicationCalls {
    fn drop(&mut self) {
        for work in &self.0 {
            work.abort();
        }
    }
}
#[test]
fn published_stream_long_requests_do_not_occupy_local_read_admission() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "published-independent-admission");
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let record: Value = serde_json::from_slice(&original).unwrap();
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original: original.clone(),
    };
    let external = fixture::external(&owner.root);
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    rt.block_on(async {
        // Four caller-side long operations are already sent and wait for a reply.
        // This peer only holds the transport; it executes no business operation.
        let fake=tokio::net::TcpListener::bind(("127.0.0.1",0)).await.unwrap();
        let (accepted,mut held)=tokio::sync::mpsc::channel(4);
        let mut redirected=record.clone();redirected["ipc_port"]=json!(fake.local_addr().unwrap().port());
        std::fs::write(&endpoint,serde_json::to_vec(&redirected).unwrap()).unwrap();
        let peer=tokio::spawn(async move {
            for _ in 0..4 {
                let (mut stream,_)=fake.accept().await.unwrap();
                let mut magic=[0;9];stream.read_exact(&mut magic).await.unwrap();assert_eq!(&magic,b"\xffKHORIPC2");
                let count=stream.read_u32().await.unwrap() as usize;
                let _budget=stream.read_u64().await.unwrap();
                let mut frame=vec![0;count];stream.read_exact(&mut frame).await.unwrap();
                let header=khor_node::proto::decode::<khor_node::ipc::Handoff>(&frame).unwrap();
                let khor_node::ipc::Op::FacePublished{bytes,..}=header.op else {panic!("expected published header")};
                stream.write_u8(1).await.unwrap();
                let mut body=vec![0;usize::try_from(bytes).unwrap()];stream.read_exact(&mut body).await.unwrap();
                accepted.send(stream).await.unwrap();
            }
        });
        let mut pending=PendingPublicationCalls(Vec::new());
        for _ in 0..4 {
            let root=owner.root.0.clone();
            pending.0.push(tokio::spawn(async move {
                khor_node::face_published::call(&root,khor_node::face_published::Request::Load{machine:String::new(),top:1,by:khor_core::TopBy::Pid,desc:false}).await
            }));
        }
        let mut peer_streams=Vec::new();
        for _ in 0..4 {peer_streams.push(tokio::time::timeout(Duration::from_secs(5),held.recv()).await.unwrap().unwrap());}
        peer.await.unwrap();
        assert!(pending.0.iter().all(|work|!work.is_finished()));
        std::fs::write(&endpoint,&original).unwrap();
        // Independently hold all four real server long-body seats after their
        // authenticated readiness byte, before delivering any operation.
        let kind:khor_node::face_published::Kind=serde_json::from_value(json!({"family":"Load","budget":"Far"})).unwrap();
        let mut server_streams=Vec::new();
        for _ in 0..4 {
            let mut stream=tokio::net::TcpStream::connect(("127.0.0.1",record["ipc_port"].as_u64().unwrap() as u16)).await.unwrap();
            let header=khor_node::ipc::Handoff{cookie:record["ipc_cookie"].as_str().unwrap().into(),op:khor_node::ipc::Op::FacePublished{kind,bytes:1}};
            let frame=khor_node::proto::encode(&header).unwrap();
            stream.write_all(b"\xffKHORIPC2").await.unwrap();stream.write_u32(frame.len() as u32).await.unwrap();stream.write_u64(30_000_000).await.unwrap();stream.write_all(&frame).await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(),1);
            server_streams.push(stream);
        }
        let actual=tokio::time::timeout(khor_node::ipc::DEADLINE_LOCAL,external.usage()).await.unwrap().unwrap();
        let expected=owner.client.usage().await.unwrap();
        assert_eq!(serde_json::to_value(actual).unwrap(),serde_json::to_value(expected).unwrap());
        assert!(pending.0.iter().all(|work|!work.is_finished()));
        assert_eq!(fence.denied(),0);
        owner.root.observe(json!({"case":"published-independent-admission","fourSentLongCallsStillPending":true,"fourActualLongBodySeatsHeld":true,"localReadFinishedWithinOriginalBudget":true,"exactOwnedValueMatched":true,"deniedConstructors":fence.denied()}));
        drop(pending);drop(peer_streams);drop(server_streams);
    });
}

#[derive(Clone, Copy)]
enum PublishedConnectionBoundary {
    NewStream,
    OldFramed,
    Missing,
}
fn published_connections_without_a_constructor(label: &str, boundary: PublishedConnectionBoundary) {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, label);
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let original = std::fs::read(&endpoint).unwrap();
    let _restore = PublicationRestore {
        path: endpoint.clone(),
        original: original.clone(),
    };
    let mut record: Value = serde_json::from_slice(&original).unwrap();
    let external = fixture::external(&owner.root);
    let expected = rt.block_on(owner.client.connections()).unwrap();
    assert!(
        expected.unread.is_none(),
        "the original owner must answer the connections query"
    );
    match boundary {
        PublishedConnectionBoundary::Missing => std::fs::remove_file(&endpoint).unwrap(),
        PublishedConnectionBoundary::NewStream | PublishedConnectionBoundary::OldFramed => {
            record["face_read_version"] = json!(0);
            if matches!(boundary, PublishedConnectionBoundary::OldFramed) {
                record
                    .as_object_mut()
                    .unwrap()
                    .remove("face_published_version");
            }
            std::fs::write(&endpoint, serde_json::to_vec(&record).unwrap()).unwrap();
        }
    }
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    let actual = rt.block_on(external.connections()).unwrap();
    assert_eq!(fence.denied(), 0);
    if matches!(boundary, PublishedConnectionBoundary::Missing) {
        assert_eq!(actual.unread.as_deref(), Some("no-serve"));
    } else {
        assert!(actual.unread.is_none());
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
    assert_eq!(
        std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(owner.node.require_serving().is_ok());
    owner.root.observe(json!({"case":"published-connections-boundary","operation":label,"deniedConstructors":fence.denied(),"originalConnectionViewOrNoServeSemanticsKept":true,"identityKept":true,"originalOwnerStillServing":true}));
}
#[test]
fn published_connections_use_new_stream_names_without_legacy_read_capability() {
    published_connections_without_a_constructor(
        "published-connections-new",
        PublishedConnectionBoundary::NewStream,
    );
}
#[test]
fn published_connections_keep_old_framed_view_without_a_cold_name_reader() {
    published_connections_without_a_constructor(
        "published-connections-old",
        PublishedConnectionBoundary::OldFramed,
    );
}
#[test]
fn published_connections_without_a_publication_keep_the_original_no_serve_view() {
    published_connections_without_a_constructor(
        "published-connections-missing",
        PublishedConnectionBoundary::Missing,
    );
}

#[test]
fn published_partial_draft_body_cannot_commit_after_the_actual_owner_stops() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "published-body-stop");
    let before = owner.node.session_drafts().unwrap();
    let record: Value =
        serde_json::from_slice(&std::fs::read(owner.root.0.join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let revision = khor_gui_core::DraftRevision {
        id: "published-body-stop-revision".into(),
        key: "gui:published-body-stop".into(),
        text: "must not appear after stopping".into(),
        at_ms: 1,
    };
    let body = khor_node::proto::encode(&khor_node::face_published::Request::DraftEdit {
        revision,
        parents: Vec::new(),
    })
    .unwrap();
    let kind = serde_json::from_value(json!({"family":"DraftEdit","budget":"Local"})).unwrap();
    let header = khor_node::ipc::Handoff {
        cookie: record["ipc_cookie"].as_str().unwrap().into(),
        op: khor_node::ipc::Op::FacePublished {
            kind,
            bytes: body.len() as u64,
        },
    };
    let frame = khor_node::proto::encode(&header).unwrap();
    let mut stream = rt.block_on(async {
        let mut stream = tokio::net::TcpStream::connect((
            "127.0.0.1",
            record["ipc_port"].as_u64().unwrap() as u16,
        ))
        .await
        .unwrap();
        stream.write_all(b"\xffKHORIPC2").await.unwrap();
        stream.write_u32(frame.len() as u32).await.unwrap();
        stream.write_u64(5_000_000).await.unwrap();
        stream.write_all(&frame).await.unwrap();
        assert_eq!(stream.read_u8().await.unwrap(), 1);
        stream.write_all(&body[..body.len() / 2]).await.unwrap();
        stream
    });
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    owner.close();
    assert!(owner.node.require_serving().is_err());
    rt.block_on(async {
        // Delivery after stop may be refused by TCP or by the stopped owner;
        // either outcome must preserve the original persisted draft set.
        let _ = stream.write_all(&body[body.len() / 2..]).await;
        let _ = stream.shutdown().await;
        let mut reply = Vec::new();
        let _ = tokio::time::timeout(
            khor_node::ipc::DEADLINE_LOCAL,
            stream.read_to_end(&mut reply),
        )
        .await;
        // A complete success message would also be wrong without persistence,
        // even if teardown prevented its final TCP EOF from reaching a client.
        if reply.starts_with(b"\xffKHORPUB1") {
            let mut at = 9;
            let mut payload = Vec::new();
            while at + 4 <= reply.len() {
                let count = u32::from_be_bytes(reply[at..at + 4].try_into().unwrap()) as usize;
                at += 4;
                if count == 0 {
                    if let Ok(decoded) = khor_node::proto::decode::<khor_node::ipc::Reply>(&payload)
                    {
                        assert!(matches!(decoded, khor_node::ipc::Reply::Refused { .. }));
                    }
                    break;
                }
                assert!(count <= 64 * 1024);
                if at + count > reply.len() {
                    break;
                }
                payload.extend_from_slice(&reply[at..at + count]);
                at += count;
            }
        } else if let Ok(decoded) = khor_node::proto::decode::<khor_node::ipc::Reply>(&reply) {
            assert!(matches!(decoded, khor_node::ipc::Reply::Refused { .. }));
        }
    });
    assert_eq!(owner.node.session_drafts().unwrap(), before);
    assert_eq!(fence.denied(), 0);
    owner.root.observe(json!({"case":"published-body-stop","actualOwnerStoppedBeforeRemainingBodyDelivery":true,"originalDraftSetKept":true,"deniedConstructors":fence.denied()}));
}

#[test]
fn desktop_without_helpers_or_a_resident_refuses_without_constructing_a_node() {
    let rt = runtime();
    let root = fixture::Scratch::new("desktop-no-helpers-no-owner");
    let fence = khor_node::acceptance_test::ConstructorFence::new(&root.0);
    let error = rt
        .block_on(khor_node::desktop_start::connect_desktop(&root.0, None))
        .unwrap_err();
    assert_eq!(error, khor_catalog::msg::desktop_node_assets_missing());
    assert_eq!(fence.denied(), 0);
    assert!(!root.0.join(".khor").exists());
    root.observe(json!({"case":"desktop-start-no-owner","missingHelpersReported":true,"deniedConstructors":fence.denied(),"metadataAbsent":true}));
}

fn desktop_connection_keeps_the_actual_owner(label: &str, with_launcher: bool) {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, label);
    let endpoint = owner.root.0.join(".khor/endpoint.json");
    let identity = owner.root.0.join(".khor/identity.key");
    let endpoint_before = std::fs::read(&endpoint).unwrap();
    let identity_before = std::fs::read(&identity).unwrap();
    let launcher = owner.root.0.join("must-not-be-launched");
    assert!(!launcher.exists());
    let fence = khor_node::acceptance_test::ConstructorFence::new(&owner.root.0);
    rt.block_on(khor_node::desktop_start::connect_desktop(
        &owner.root.0,
        with_launcher.then_some(launcher.as_path()),
    ))
    .unwrap();
    assert_eq!(fence.denied(), 0);
    assert_eq!(std::fs::read(&endpoint).unwrap(), endpoint_before);
    assert_eq!(std::fs::read(&identity).unwrap(), identity_before);
    assert!(owner.node.require_serving().is_ok());
    assert!(!launcher.exists());
    owner.root.observe(json!({"case":"desktop-start-published","operation":label,"selectedLauncher":with_launcher,"deniedConstructors":fence.denied(),"originalEndpointAndIdentityKept":true,"actualOwnerStillServing":true}));
}

#[test]
fn desktop_without_helpers_reuses_the_real_published_owner_without_a_constructor() {
    desktop_connection_keeps_the_actual_owner("desktop-published-no-helpers", false);
}

#[test]
fn desktop_with_a_selected_launcher_reuses_the_owner_before_inspecting_or_launching_it() {
    desktop_connection_keeps_the_actual_owner("desktop-published-with-launcher", true);
}

#[test]
fn desktop_without_helpers_preserves_an_unreadable_owner_record_and_refuses() {
    let rt = runtime();
    let root = fixture::Scratch::new("desktop-unreadable-owner");
    let store = root.0.join(".khor");
    std::fs::create_dir(&store).unwrap();
    let endpoint = store.join("endpoint.json");
    std::fs::write(&endpoint, b"{").unwrap();
    let fence = khor_node::acceptance_test::ConstructorFence::new(&root.0);
    assert!(
        rt.block_on(khor_node::desktop_start::connect_desktop(&root.0, None))
            .is_err()
    );
    assert_eq!(fence.denied(), 0);
    assert_eq!(std::fs::read(&endpoint).unwrap(), b"{");
    assert!(!store.join("identity.key").exists());
    root.observe(json!({"case":"desktop-start-unreadable-owner","deniedConstructors":fence.denied(),"originalRecordKept":true,"identityAbsent":true}));
}
