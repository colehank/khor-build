//! The resident serve holds this key's only endpoint; one-shot verbs
//! hand their job over a loopback socket instead of being refused — the
//! exact scenario the transfer batch could only reject by name. Real
//! UDP between two live serves, real hand-offs, controls included.

//!
//! # The clock here is issue #73's, not this file's subject
//!
//! Every deadline below is sized to swallow one full first-touch stall
//! (#73: 20-40s per process on this machine — the comment in
//! `wait_for_endpoint_file` has the mechanism). **Uniformly**, because
//! which call pays it is not deterministic: measured 2026-08-21, a bind
//! cost 21ms and a dial 1.1s while the first real sync cost 37s. The
//! runtime is multi-thread for the other half of #73: that stall is
//! *synchronous*, and on a current-thread runtime it freezes tokio's
//! clock, so every timeout in the file silently stretches with it and a
//! real hang stops looking like one.

mod util;

use std::fs;
use std::path::Path;
use std::time::Duration;

use khor_node::{MsgBody, Node, ipc};
use tokio::time::timeout;

/// A scratch tree that **takes itself away however the test leaves**
/// (`crates/node/src/tests.rs::Scratch` has the whole reasoning: a
/// cleanup written at the end of a test is skipped by the assertion
/// that fails, so a red run leaks a directory every time it is red).
/// A copy per file, which is this repo's convention for test helpers —
/// it costs no dev-dependency.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

fn root(tag: &str) -> Scratch {
    let p = std::env::temp_dir().join(format!("khor-ipc-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    util::hermetic(&p);
    Scratch(p)
}

async fn wait_for_endpoint_file(root: &Path) {
    // 90s, not 10 (issue #73, sampled 2026-08-20; every real-connection
    // test in this directory timed out for it on 2026-08-21). On a Mac
    // operated over ssh, a freshly compiled test binary is a new face to
    // macOS: its first network-stack touch (interface enumeration,
    // SystemConfiguration) hangs **20-40s per process**, waiting on an
    // authorization prompt nobody can ever click.
    //
    // What the budgets in this file are distinguishing themselves from:
    // a real hang, which is unbounded. 90s against a measured 40s
    // ceiling is more than double, deliberately — a timeout that never
    // fires costs nothing when the test passes, and a flaky red costs a
    // person a trip to find out it was the machine.
    let path = root.join(".khor").join("endpoint.json");
    timeout(Duration::from_secs(90), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("serve should write endpoint.json");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_updates_wake_on_edits_and_reconcile_other_writers() {
    use khor_node::{
        SessionId,
        face_edits::{self, SessionEdit},
        face_reads,
        list::Arrange,
        wide::BROADCAST,
    };

    let root = root("session-updates");
    let mode = Arrange::Recent;
    assert!(
        face_reads::sessions_next(&root, mode, None)
            .await
            .unwrap()
            .is_none()
    );
    let node = Node::open_as(root.to_path_buf(), "updates").unwrap();
    let resident = tokio::spawn(async move { node.serve().await });
    wait_for_endpoint_file(&root).await;

    let first = face_reads::sessions_next(&root, mode, None)
        .await
        .unwrap()
        .unwrap();
    let started = tokio::time::Instant::now();
    let pending = face_reads::sessions_next(&root, mode, Some(first.cursor.clone()));
    tokio::pin!(pending);
    tokio::select! {
        _ = &mut pending => panic!("a current cursor should wait"),
        _ = tokio::time::sleep(Duration::from_millis(100)) => {}
    }
    let board = SessionId(BROADCAST.into());
    face_edits::session(
        &root,
        board.clone(),
        SessionEdit::Rename("Resident edit".into()),
    )
    .await
    .unwrap();
    let edited = pending.await.unwrap().unwrap();
    assert_ne!(edited.cursor, first.cursor);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the edit wakes the waiter"
    );
    assert!(
        edited
            .rows
            .iter()
            .any(|row| row.id == BROADCAST && row.title == "Resident edit")
    );

    // This writer bypasses the resident and cannot advance its watch.
    let external = Node::open(root.to_path_buf()).unwrap();
    external.rename_session(&board, "Direct edit").unwrap();
    let started = tokio::time::Instant::now();
    let reconciled = face_reads::sessions_next(&root, mode, Some(edited.cursor.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reconciled.cursor, edited.cursor);
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert!(
        reconciled
            .rows
            .iter()
            .any(|row| row.id == BROADCAST && row.title == "Direct edit")
    );

    // A resident advertising the previous capability still serves snapshots.
    let endpoint = root.join(".khor/endpoint.json");
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&endpoint).unwrap()).unwrap();
    legacy["face_read_version"] = 3.into();
    fs::write(&endpoint, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert!(
        face_reads::sessions_next(&root, mode, None)
            .await
            .unwrap()
            .is_none()
    );
    let rows = face_reads::sessions(&root, mode).await.unwrap();
    assert!(
        rows.iter()
            .any(|row| row.id == BROADCAST && row.title == "Direct edit")
    );
    resident.abort();
}

fn draft(id: &str, text: &str) -> khor_node::DraftRevision {
    khor_node::DraftRevision {
        id: id.into(),
        key: "khor:wide/all".into(),
        text: text.into(),
        at_ms: 1,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_drafts_use_the_resident_with_compatible_revisions() {
    use khor_node::{face_reads, list::Arrange, session_drafts};

    let home = root("session-drafts");
    let base = draft("base", "base");
    assert_eq!(
        session_drafts::edit(&home, base.clone(), vec![])
            .await
            .unwrap(),
        vec![base.clone()],
        "a standalone write still persists through the legacy route"
    );
    let node = Node::open_as(home.to_path_buf(), "drafts").unwrap();
    let resident = tokio::spawn(async move { node.serve().await });
    wait_for_endpoint_file(&home).await;
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert_eq!(session_drafts::list(&home).await.unwrap(), vec![base]);

    let mode = Arrange::Recent;
    let initial = face_reads::sessions_next(&home, mode, None)
        .await
        .unwrap()
        .unwrap();
    let (desktop, phone) = (draft("desktop", "local"), draft("phone", "remote"));
    let (a, b) = tokio::join!(
        session_drafts::edit(&home, desktop.clone(), vec!["base".into()]),
        session_drafts::edit(&home, phone.clone(), vec!["base".into()]),
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(
        session_drafts::list(&home).await.unwrap(),
        vec![desktop.clone(), phone.clone()]
    );
    let updated = face_reads::sessions_next(&home, mode, Some(initial.cursor.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_ne!(updated.cursor, initial.cursor);

    let cleared = draft("clear-desktop", "");
    assert_eq!(
        session_drafts::edit(&home, cleared, vec![desktop.id.clone()])
            .await
            .unwrap(),
        vec![phone.clone()]
    );
    assert_eq!(
        session_drafts::edit(&home, desktop, vec!["base".into()])
            .await
            .unwrap(),
        vec![phone.clone()],
        "a replay cannot resurrect a superseded draft"
    );
    drop(gate);

    let endpoint = home.join(".khor/endpoint.json");
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&endpoint).unwrap()).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("face_session_drafts");
    fs::write(&endpoint, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(session_drafts::list(&home).await.unwrap(), vec![phone]);
    assert_eq!(
        session_drafts::edit(&home, draft("clear-phone", ""), vec!["phone".into()])
            .await
            .unwrap(),
        vec![]
    );
    resident.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_shot_verbs_ride_the_resident_serve() {
    let ra = root("a");
    let rb = root("b");
    let sa = Node::open_as(ra.to_path_buf(), "alpha").unwrap();
    let serve_a = tokio::spawn(async move { sa.serve().await });
    wait_for_endpoint_file(&ra).await;
    let sb = Node::open_as(rb.to_path_buf(), "beta").unwrap();
    let serve_b = tokio::spawn(async move { sb.serve().await });
    wait_for_endpoint_file(&rb).await;

    let a = Node::open_as(ra.to_path_buf(), "alpha").unwrap();
    let b = Node::open_as(rb.to_path_buf(), "beta").unwrap();

    // endpoint.json now carries a capability — it must be owner-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(rb.join(".khor").join("endpoint.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "endpoint.json must not be readable by others");
    }

    // Pairing while beta's own serve holds the key: routed, works, and
    // both tables know both machines.
    let ticket = a.invite().unwrap();
    let name = timeout(Duration::from_secs(60), b.pair(&ticket))
        .await
        .expect("routed pairing must not hang")
        .unwrap();
    assert_eq!(name, "alpha");
    let names: Vec<String> = b.devices().unwrap().into_iter().map(|d| d.name).collect();
    assert_eq!(
        names,
        vec!["alpha", "beta"],
        "beta's table should hold both"
    );

    let devices = khor_node::face_reads::devices(&rb).await.unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0].name, "alpha");
    assert!(!devices[0].here);
    assert_ne!(
        devices[0].link.as_ref().unwrap().hop,
        khor_core::Hop::NoServe,
        "a capable resident reports the live road"
    );
    assert_eq!(devices[1].name, "beta");
    assert!(devices[1].here && devices[1].link.is_none());

    // A push end to end with BOTH serves alive (STORE-BRIEF phase 5):
    // the post rides alpha's serve, which dials beta, writes the message
    // and pushes; beta's serve pulls the payload off alpha's and it lands
    // in beta's receive location — nobody asks.
    let payload: Vec<u8> = (0..600_000u32).map(|i| (i % 253) as u8).collect();
    let src = ra.join("bundle.bin");
    fs::write(&src, &payload).unwrap();
    let id = timeout(
        Duration::from_secs(60),
        a.post("@beta", std::slice::from_ref(&src)),
    )
    .await
    .expect("a routed post must not hang")
    .unwrap();
    let landed = rb.join("khor-drop").join("bundle.bin");
    timeout(Duration::from_secs(60), async {
        while fs::read(&landed).ok().as_deref() != Some(&payload[..]) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("beta's resident lands the file by itself, verbatim");
    let m = b
        .log(khor_node::wide::BROADCAST)
        .unwrap()
        .messages
        .into_iter()
        .find(|m| m.id == id)
        .expect("the message reached beta");
    assert!(matches!(m.body, MsgBody::Files(_)));
    assert_eq!(m.to.len(), 1, "pushed to beta, by id");

    let mode = khor_node::list::Arrange::Recent;
    let sessions = khor_node::face_reads::sessions(&rb, mode).await.unwrap();
    let broadcast = sessions
        .iter()
        .find(|session| session.id == khor_node::wide::BROADCAST)
        .expect("the resident provides the broadcast row");
    assert!(broadcast.draft.is_none());
    assert!(broadcast.face.is_none());
    assert!(broadcast.attention_order.is_some());

    use khor_node::face_edits::{self, SessionEdit};
    let board = khor_node::SessionId(khor_node::wide::BROADCAST.into());
    face_edits::session(&rb, board.clone(), SessionEdit::Pin(true))
        .await
        .unwrap();
    face_edits::session(
        &rb,
        board.clone(),
        SessionEdit::Rename("Shared board rename".into()),
    )
    .await
    .unwrap();
    face_edits::session(
        &rb,
        board.clone(),
        SessionEdit::SeenSnapshot(vec![khor_node::SeenMessage {
            id: m.id,
            at_ms: m.at,
        }]),
    )
    .await
    .unwrap();
    let edited = khor_node::face_reads::sessions(&rb, mode)
        .await
        .unwrap()
        .into_iter()
        .find(|session| session.id == board.0)
        .unwrap();
    assert!(edited.pinned);
    assert_eq!(edited.title, "Shared board rename");

    // ── control groups ─────────────────────────────────────
    // A wrong cookie is refused by name: the port alone opens nothing.
    let text = fs::read_to_string(rb.join(".khor").join("endpoint.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let port = v["ipc_port"]
        .as_u64()
        .expect("the file should carry the hand-off port") as u16;
    let reply = timeout(
        Duration::from_secs(10),
        ipc::call(port, "not-the-cookie", ipc::Op::FaceDevices),
    )
    .await
    .expect("a refused hand-off must not hang")
    .unwrap();
    match reply {
        ipc::Reply::Refused { why } => assert_eq!(why, khor_catalog::msg::handoff_wrong_cookie()),
        other => panic!("a wrong cookie must be refused, got {other:?}"),
    }

    // Serve gone → the direct path takes over. The in-process serve task
    // shares our pid, so fake its death: a pid that just exited.
    serve_b.abort();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let dead = {
        let mut c = std::process::Command::new("true").spawn().unwrap();
        let pid = c.id();
        c.wait().unwrap();
        pid
    };
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["pid"] = serde_json::json!(dead);
    fs::write(rb.join(".khor").join("endpoint.json"), v.to_string()).unwrap();
    let without_resident = khor_node::face_reads::devices(&rb).await.unwrap();
    assert_eq!(without_resident[0].id, devices[0].id);
    assert_eq!(
        without_resident[0].link.as_ref().unwrap().hop,
        khor_core::Hop::NoServe,
        "without a resident the face can still read the last device table"
    );

    let outcomes = timeout(Duration::from_secs(60), b.sync_now())
        .await
        .expect("the direct path must not hang")
        .unwrap();
    let (_, verdict) = outcomes
        .iter()
        .find(|(n, _)| n == "alpha")
        .expect("there should be an alpha entry");
    verdict
        .as_ref()
        .expect("with the key free again, the direct path should work");

    serve_a.abort();
}

#[tokio::test]
async fn a_lost_edit_reply_does_not_fall_back_to_a_direct_write() {
    use khor_node::face_edits::{self, SessionEdit};

    let home = root("lost-edit");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(
            op,
            ipc::Op::FaceSessionEdit {
                edit: SessionEdit::Pin(true),
                ..
            }
        ));
    })
    .await;
    let result = face_edits::session(
        &home,
        khor_node::SessionId("wide/all".into()),
        SessionEdit::Pin(true),
    )
    .await;
    resident.await.unwrap();
    assert!(result.is_err());
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test]
async fn a_lost_legacy_import_reply_never_replays_or_initializes_the_client() {
    let home = root("lost-legacy-import");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(op, ipc::Op::FaceImportSessions { ids }
            if ids == ["first-candidate", "second-candidate"]));
    })
    .await;
    let error = khor_node::face_import::import(
        &home,
        vec!["first-candidate".into(), "second-candidate".into()],
    )
    .await
    .unwrap_err();
    resident.await.unwrap();
    assert!(error.starts_with(&khor_catalog::msg::import_edit_unconfirmed("")));
    assert!(!home.join(".khor/identity.key").exists());
    assert!(!home.join(".khor/observations").exists());
}

#[tokio::test]
async fn a_lost_import_action_reply_never_initializes_or_replays_in_the_client() {
    use khor_node::session_import::{ImportIntent, SessionImportAction};

    let home = root("lost-import-action");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(op, ipc::Op::SessionImport {
            home, action: SessionImportAction::Apply { agent, native_id, intent, token }
        } if home.hex() == "00".repeat(32)
            && agent == "provider" && native_id == "original"
            && intent == ImportIntent::Fork && token == "1234567890abcdef1234567890abcdef"));
    })
    .await;
    assert!(
        khor_node::NodeClient::new(&home)
            .session_import_on_resident(
                &"00".repeat(32),
                SessionImportAction::Apply {
                    agent: "provider".into(),
                    native_id: "original".into(),
                    intent: ImportIntent::Fork,
                    token: "1234567890abcdef1234567890abcdef".into(),
                },
            )
            .await
            .is_err()
    );
    resident.await.unwrap();
    assert!(!home.join(".khor/identity.key").exists());
    assert!(!home.join(".khor/import-actions").exists());
}

#[tokio::test]
async fn a_lost_timestamp_reply_never_constructs_another_node() {
    let home = root("lost-touched");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(op, ipc::Op::TouchedOn { machine, path }
            if machine == "chosen-device" && path == "/chosen-directory"));
    })
    .await;
    assert!(
        khor_node::NodeClient::new(&home)
            .touched_on_resident("chosen-device", "/chosen-directory")
            .await
            .is_err()
    );
    resident.await.unwrap();
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test]
async fn a_lost_place_edit_reply_never_constructs_or_replays_a_client_write() {
    use khor_node::face_edits::{self, PlaceEdit};
    let home = root("lost-place-edit");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(op, ipc::Op::FacePlaceEdit {
            edit: PlaceEdit::Visit { kind, machine, place, session }
        } if kind == "page" && machine == "resident" && place == "https://example.test" && session.as_deref() == Some("shell/source")));
    }).await;
    let error = face_edits::place(
        &home,
        PlaceEdit::Visit {
            kind: "page".into(),
            machine: "resident".into(),
            place: "https://example.test".into(),
            session: Some("shell/source".into()),
        },
    )
    .await
    .unwrap_err();
    resident.await.unwrap();
    assert!(error.starts_with(&khor_catalog::msg::place_edit_unconfirmed("")));
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test]
async fn a_lost_device_edit_reply_never_constructs_a_client_node() {
    use khor_node::face_edits::{self, DeviceEdit};

    let home = root("lost-device-edit");
    let resident = drop_face_reply(&home, |op| {
        assert!(matches!(op, ipc::Op::FaceDeviceEdit {
            edit: DeviceEdit::Rename { id, name }
        } if id == "chosen-device" && name == "Changed once"));
    })
    .await;
    let error = face_edits::device(
        &home,
        DeviceEdit::Rename {
            id: "chosen-device".into(),
            name: "Changed once".into(),
        },
    )
    .await
    .unwrap_err();
    resident.await.unwrap();
    assert!(error.starts_with(&khor_catalog::msg::device_edit_unconfirmed("")));
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn device_edits_use_the_resident_and_wake_readers_without_reopening_the_store() {
    use khor_node::{
        face_edits::{self, DeviceEdit},
        face_reads,
        list::Arrange,
    };

    let ra = root("device-edits-alpha");
    let rb = root("device-edits-beta");
    let server = Node::open_as(rb.to_path_buf(), "beta").unwrap();
    let resident = tokio::spawn(async move { server.serve().await });
    wait_for_endpoint_file(&rb).await;
    let alpha = Node::open_as(ra.to_path_buf(), "alpha").unwrap();
    let beta = Node::open(rb.to_path_buf()).unwrap();
    timeout(Duration::from_secs(90), alpha.pair(&beta.invite().unwrap()))
        .await
        .unwrap()
        .unwrap();
    let beta_id = beta.device_str().to_owned();
    let alpha_id = alpha.device_str().to_owned();
    let first = face_reads::sessions_next(&rb, Arrange::Recent, None)
        .await
        .unwrap()
        .unwrap();

    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(rb.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(
        Node::try_open(rb.to_path_buf()).is_err(),
        "the client construction path must really be blocked"
    );
    let waiting = face_reads::sessions_next(&rb, Arrange::Recent, Some(first.cursor.clone()));
    tokio::pin!(waiting);
    tokio::select! {
        _ = &mut waiting => panic!("a current session cursor must wait"),
        _ = tokio::time::sleep(Duration::from_millis(100)) => {},
    }
    face_edits::device(
        &rb,
        DeviceEdit::Pin {
            machine: "beta".into(),
            on: true,
        },
    )
    .await
    .unwrap()
    .into_changed()
    .unwrap();
    let update = timeout(Duration::from_secs(1), waiting)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_ne!(
        update.cursor, first.cursor,
        "the resident writer wakes its existing readers"
    );
    let shown = face_edits::device(
        &rb,
        DeviceEdit::Rename {
            id: beta_id.clone(),
            name: "Resident beta".into(),
        },
    )
    .await
    .unwrap()
    .into_text()
    .unwrap();
    assert_eq!(shown, "Resident beta");
    let path = rb.join("watched");
    fs::create_dir(&path).unwrap();
    let paths = face_edits::device(
        &rb,
        DeviceEdit::Watch {
            machine: "Resident beta".into(),
            paths: vec![path.display().to_string()],
        },
    )
    .await
    .unwrap()
    .into_paths()
    .unwrap();
    assert_eq!(paths, [path.display().to_string()]);
    let receive = rb.join("received");
    face_edits::device(
        &rb,
        DeviceEdit::ReceiveDir {
            machine: "Resident beta".into(),
            dir: receive.display().to_string(),
        },
    )
    .await
    .unwrap()
    .into_text()
    .unwrap();
    face_edits::device(
        &rb,
        DeviceEdit::Pause {
            machine: "alpha".into(),
            on: true,
        },
    )
    .await
    .unwrap()
    .into_text()
    .unwrap();
    let rows = face_reads::devices(&rb).await.unwrap();
    let own = rows.iter().find(|row| row.id == beta_id).unwrap();
    assert!(own.pinned);
    assert_eq!(own.shown, "Resident beta");
    assert_eq!(own.watch, paths);
    assert_eq!(own.receive_dir.as_deref(), Some(receive.to_str().unwrap()));
    assert!(rows.iter().find(|row| row.id == alpha_id).unwrap().paused);

    let endpoint: serde_json::Value =
        serde_json::from_slice(&fs::read(rb.join(".khor/endpoint.json")).unwrap()).unwrap();
    let reply = ipc::call(
        endpoint["ipc_port"].as_u64().unwrap() as u16,
        "wrong-cookie",
        ipc::Op::FaceDeviceEdit {
            edit: DeviceEdit::Pin {
                machine: "Resident beta".into(),
                on: false,
            },
        },
    )
    .await
    .unwrap();
    assert!(
        matches!(reply, ipc::Reply::Refused { why } if why == khor_catalog::msg::handoff_wrong_cookie())
    );
    assert!(
        face_reads::devices(&rb)
            .await
            .unwrap()
            .iter()
            .find(|row| row.id == beta_id)
            .unwrap()
            .pinned
    );

    // Revocation itself needs the trust mutation gate; retain that rule.
    drop(gate);
    face_edits::device(
        &rb,
        DeviceEdit::Forget {
            machine: "alpha".into(),
        },
    )
    .await
    .unwrap()
    .into_text()
    .unwrap();
    assert!(
        !face_reads::devices(&rb)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == alpha_id)
    );
    resident.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_resident_is_never_sent_an_unsupported_device_edit() {
    use khor_node::face_edits::{self, DeviceEdit};

    let home = root("legacy-device-edit");
    let node = Node::open_as(home.to_path_buf(), "legacy").unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let endpoint = serde_json::json!({
        "id": node.device_str(), "addrs": [], "pid": std::process::id(),
        "ipc_port": listener.local_addr().unwrap().port(), "ipc_cookie": "legacy-cookie",
        "face_session_edits": true
    });
    fs::write(home.join(".khor/endpoint.json"), endpoint.to_string()).unwrap();
    face_edits::device(
        &home,
        DeviceEdit::Pin {
            machine: "legacy".into(),
            on: true,
        },
    )
    .await
    .unwrap()
    .into_changed()
    .unwrap();
    assert!(
        timeout(Duration::from_millis(100), listener.accept())
            .await
            .is_err(),
        "capability absence must select compatibility before opening a connection"
    );
    assert!(
        node.devices()
            .unwrap()
            .iter()
            .find(|row| row.id == node.device_str())
            .unwrap()
            .pinned
    );
}

#[tokio::test]
async fn a_lost_close_reply_does_not_open_the_store_or_retry() {
    let home = root("lost-close");
    let session = khor_node::SessionId("shell/already-closed".into());
    let id = session.clone();
    let resident = drop_face_reply(&home, move |op| {
        assert!(matches!(op, ipc::Op::FaceSessionClose { id: request } if request == id));
    })
    .await;
    let error = khor_node::face_control::close(&home, &session)
        .await
        .unwrap_err();
    assert!(error.starts_with(&khor_catalog::msg::session_edit_unconfirmed("")));
    resident.await.unwrap();
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test]
async fn a_lost_context_open_reply_does_not_open_the_store_or_retry() {
    let home = root("lost-acp-context");
    let request = serde_json::json!({"operation": "acp_open", "token": "acp-context-token-123"});
    let expected = request.clone();
    let resident = drop_face_reply(&home, move |op| {
        assert!(matches!(
            op,
            ipc::Op::FaceAcpContextOpen { machine, request }
                if machine == "execution-home" && request == expected
        ));
    })
    .await;
    let error =
        khor_node::face_control::open_acp_context_on_resident(&home, "execution-home", &request)
            .await
            .unwrap_err();
    assert!(error.starts_with(&khor_catalog::msg::session_open_unconfirmed("")));
    resident.await.unwrap();
    assert!(!home.join(".khor/identity.key").exists());
}

#[tokio::test]
async fn a_lost_draft_reply_does_not_open_the_store_or_retry_in_the_client() {
    let home = root("lost-draft");
    let edit = draft("lost", "kept");
    let want = edit.clone();
    let resident = drop_face_reply(&home, move |op| {
        assert!(matches!(
            op,
            ipc::Op::FaceSessionDraftEdit { revision, parents }
                if revision == want && parents == ["previous"]
        ));
    })
    .await;
    let error = khor_node::session_drafts::edit(&home, edit, vec!["previous".into()])
        .await
        .unwrap_err();
    assert!(error.starts_with(&khor_catalog::msg::session_edit_unconfirmed("")));
    resident.await.unwrap();
    assert!(!home.join(".khor/identity.key").exists());
}

async fn drop_face_reply(
    home: &Path,
    check: impl FnOnce(ipc::Op) + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    use tokio::io::AsyncReadExt;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let endpoint = serde_json::json!({
        "id": "fixture",
        "addrs": [],
        "pid": std::process::id(),
        "ipc_port": listener.local_addr().unwrap().port(),
        "ipc_cookie": "fixture-cookie",
        "face_session_edits": true,
        "face_device_edits": true,
        "face_place_edits": true,
        "face_imports": true,
        "face_session_drafts": true,
        "face_session_control": true,
        "face_acp_context_open": true,
    });
    let dot = home.join(".khor");
    fs::create_dir_all(&dot).unwrap();
    fs::write(dot.join("endpoint.json"), endpoint.to_string()).unwrap();

    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        (&mut stream)
            .take(4096)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let call: ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
        assert_eq!(call.cookie, "fixture-cookie");
        check(call.op);
        // Drop the response after reading the edit, as if the resident died.
        drop(stream);
        assert!(
            timeout(Duration::from_millis(500), listener.accept())
                .await
                .is_err(),
            "the client sent a second request after losing the reply"
        );
    })
}
