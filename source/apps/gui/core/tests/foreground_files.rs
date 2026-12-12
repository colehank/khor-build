//! Actual foreground file consumers keep one owner and the original file roads.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, external, get, runtime};
use khor_gui_core::{client::Client, files::DirWatchScope};
use serde_json::json;
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn actual_foreground_reads_keep_the_original_slices_digest_and_preview_under_fence() {
    use base64::Engine as _;
    let rt = runtime();
    let mut owner = Served::start(&rt, "read");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let text = "foreground 中文🙂\r\n".repeat(30_000);
    let path = owner.root.0.join("original.txt");
    fs::write(&path, text.as_bytes()).unwrap();
    assert!(text.len() as u64 > 2 * khor_node::proto::SLICE);
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><text>original</text></svg>";
    let picture = owner.root.0.join("original.svg");
    fs::write(&picture, svg).unwrap();
    let held = owner.fence_without_metadata();
    let reference = rt.block_on(khor_gui_core::files::read_text(
        &owner.root.0,
        "",
        path.to_str().unwrap(),
    ));
    assert_eq!(
        reference.err().as_deref(),
        Some("document transfer state busy")
    );
    let stat = rt
        .block_on(owner.client.stat_text("", path.to_str().unwrap()))
        .unwrap();
    let read = rt
        .block_on(owner.client.read_text("", path.to_str().unwrap()))
        .unwrap();
    assert_eq!(read.total, text.len() as u64);
    assert_eq!(read.total, stat.total);
    assert_eq!(read.at_ms, stat.at_ms);
    assert_eq!(read.text, text);
    assert_eq!(
        read.digest,
        blake3::hash(text.as_bytes()).to_hex().to_string()
    );
    assert!(!read.cut && !read.binary);
    let preview = rt
        .block_on(owner.client.preview("", picture.to_str().unwrap(), false))
        .unwrap();
    assert_eq!(preview.kind, "svg");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&preview.data)
            .unwrap(),
        svg
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    owner.root.observe(json!({"actualServeReady":true,"actualNonhostingOwner":!owner.node.hosts(),"constructorFenceProved":true,"endpointAbsent":true,"referenceRootReadBusy":true,"originalBytes":text.len(),"fullDigestMatched":true,"originalSvgMatched":true,"identityKept":true,"nativeAppExecuted":false}));
    drop(held);
    owner.close();
}

#[test]
fn foreground_file_starting_and_stopped_refuse_all_seven_consumers_before_io() {
    let rt = runtime();
    let root = Scratch::new("states");
    let (client, startup) = Client::starting(root.0.clone());
    for expected in [
        khor_catalog::msg::app_node_starting(),
        khor_catalog::msg::app_node_stopped(),
    ] {
        rt.block_on(async {
            assert_eq!(
                client.stat_text("", "bad").await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client.read_text("", "bad").await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client.preview("", "bad", false).await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .file_resource_open("", "bad", None)
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .dirs_begin(
                        "",
                        vec![DirWatchScope::Entries {
                            path: root.0.display().to_string()
                        }]
                    )
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .dirs_wait("invalid", "unknown", None, 20_000)
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .dirs_leave("invalid", "unknown")
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
        });
        assert!(!root.0.join(".khor").exists());
        startup.finished(Ok(()));
    }
    root.observe(json!({"sevenStartingRefusals":true,"sevenStoppedRefusals":true,"noMetadataOrIdentity":true}));
}

#[test]
fn ended_actual_file_owner_never_uses_a_replacement_identity_for_any_consumer() {
    let rt = runtime();
    let mut owner = Served::start(&rt, "ended");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    owner.close();
    let held = owner.fence();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"other-owner"}).to_string()).unwrap();
    let expected = khor_catalog::msg::reach_needs_serve();
    rt.block_on(async {
        assert_eq!(
            owner.client.stat_text("", "/absent").await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner.client.read_text("", "/absent").await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner
                .client
                .preview("", "/absent", false)
                .await
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner
                .client
                .file_resource_open("", "/absent", None)
                .await
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner.client.dirs_begin("", vec![]).await.err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner
                .client
                .dirs_wait(&"ab".repeat(32), "old", None, 0)
                .await
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            owner
                .client
                .dirs_leave(&"ab".repeat(32), "old")
                .await
                .err()
                .as_deref(),
            Some(expected)
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(750), listener.accept())
                .await
                .is_err()
        );
    });
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    owner.root.observe(json!({"endedActualOwner":true,"sevenConsumersRefused":true,"replacementNeverContacted":true,"identityKept":true}));
    drop(held);
}

#[test]
fn actual_watch_survives_its_foreign_opener_and_cancelled_waiter_then_leaves() {
    use khor_gui_core::files::{DirWatchBatch, DirWatchCoverageMode};
    use std::{future::Future, task::Poll};
    let rt = runtime();
    let mut owner = Served::start(&rt, "watch");
    let path = owner.root.0.join("watched");
    fs::create_dir(&path).unwrap();
    let held = owner.fence_without_metadata();
    let foreign = runtime();
    let opened = foreign
        .block_on(owner.client.dirs_begin(
            "",
            vec![DirWatchScope::Entries {
                path: path.display().to_string(),
            }],
        ))
        .unwrap();
    drop(foreign);
    let by = Instant::now() + Duration::from_secs(10);
    let mut batch = opened.batch;
    loop {
        if batch
            .coverage
            .iter()
            .any(|r| matches!(r.mode, DirWatchCoverageMode::Native))
        {
            break;
        }
        assert!(
            Instant::now() < by,
            "native initialization lost with foreign opener: {:?}",
            batch
        );
        batch = rt
            .block_on(owner.client.dirs_wait(
                &opened.machine_id,
                &opened.id,
                Some(&batch.cursor),
                200,
            ))
            .unwrap();
    }
    // Drain initial reconciliation before establishing a genuinely held wait.
    let quiet_by = Instant::now() + Duration::from_secs(5);
    loop {
        let next = rt
            .block_on(owner.client.dirs_wait(
                &opened.machine_id,
                &opened.id,
                Some(&batch.cursor),
                0,
            ))
            .unwrap();
        let quiet = !next.reset && next.dirs.is_empty();
        batch = next;
        if quiet {
            break;
        }
        assert!(
            Instant::now() < quiet_by,
            "initial watch reconciliation did not settle"
        );
    }
    let waiter = runtime();
    waiter.block_on(async {
        let work =
            owner
                .client
                .dirs_wait(&opened.machine_id, &opened.id, Some(&batch.cursor), 20_000);
        tokio::pin!(work);
        std::future::poll_fn(|cx| match work.as_mut().poll(cx) {
            Poll::Pending => Poll::Ready(()),
            Poll::Ready(v) => panic!("wait was not held: {v:?}"),
        })
        .await;
        // Dropping this polled future cancels the wait, not the subscription.
    });
    drop(waiter);
    fs::write(
        path.join("after-caller-runtime.txt"),
        b"physical native event",
    )
    .unwrap();
    let by = Instant::now() + Duration::from_secs(10);
    let changed: DirWatchBatch = loop {
        let next = rt
            .block_on(owner.client.dirs_wait(
                &opened.machine_id,
                &opened.id,
                Some(&batch.cursor),
                500,
            ))
            .unwrap();
        let found = next.dirs.iter().any(|d| d == path.to_str().unwrap());
        batch = next;
        if found {
            break batch;
        }
        assert!(
            Instant::now() < by,
            "native changes disappeared after caller exit"
        );
    };
    rt.block_on(owner.client.dirs_leave(&opened.machine_id, &opened.id))
        .unwrap();
    assert!(
        rt.block_on(owner.client.dirs_wait(
            &opened.machine_id,
            &opened.id,
            Some(&changed.cursor),
            0
        ))
        .is_err()
    );
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    owner.root.observe(json!({"actualServeReady":true,"constructorFenceProved":true,"endpointAbsent":true,"foreignOpenerRuntimeDropped":true,"polledPendingWaitCancelledAndRuntimeDropped":true,"nativeChangeAfterBothCallersExited":serde_json::to_value(changed).unwrap(),"originalLeaveRemovedLease":true}));
    drop(held);
    owner.close();
}

#[test]
fn actual_foreground_resource_origin_keeps_bytes_ranges_and_only_a_weak_node() {
    let rt = runtime();
    let mut owner = Served::start(&rt, "resource");
    let html = b"<html><body>original resource bytes</body></html>";
    let path = owner.root.0.join("index.html");
    fs::write(&path, html).unwrap();
    let held = owner.fence_without_metadata();
    let preview = rt
        .block_on(
            owner
                .client
                .file_resource_open("", path.to_str().unwrap(), None),
        )
        .unwrap();
    let port = url::Url::parse(&preview.url).unwrap().port().unwrap();
    let (head, body) = rt.block_on(get(&preview.url, ""));
    assert!(head.starts_with("http/1.1 200"));
    assert_eq!(body, html);
    let (head, body) = rt.block_on(get(&preview.url, "Range: bytes=3-10\r\n"));
    assert!(head.starts_with("http/1.1 206"));
    assert_eq!(body, &html[3..11]);
    owner.root.observe(json!({"actualServeReady":true,"constructorFenceProved":true,"endpointAbsent":true,"actualHttpOriginalBytes":true,"actualRangeMatched":true,"nativeAppExecuted":false}));
    drop(held);
    owner.close();
    let (head, _) = rt.block_on(get(&preview.url, ""));
    assert!(!head.starts_with("http/1.1 200"));
    let weak = Arc::downgrade(&owner.node);
    let retained = owner.client.clone();
    drop(owner);
    let by = Instant::now() + Duration::from_secs(4);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "live preview and idle client must not retain the ended actual Node"
    );
    khor_gui_core::resource_preview::close(&preview.id);
    rt.block_on(async {
        let by = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_err()
            {
                break;
            }
            assert!(tokio::time::Instant::now() < by);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    drop(retained);
}

#[test]
fn external_file_refusal_eof_missing_and_published_save_never_construct_or_replay() {
    #[derive(serde::Deserialize)]
    struct Handoff {
        cookie: String,
        op: Operation,
    }
    #[derive(serde::Deserialize)]
    enum Operation {
        StatOn {
            machine: String,
            path: String,
        },
        ReadAt {
            machine: String,
            path: String,
            offset: u64,
        },
        FileResource {
            machine: String,
            anchor: String,
            resource: String,
            offset: Option<u64>,
            limit: u64,
        },
    }
    let rt = runtime();
    let root = Scratch::new("external");
    fs::create_dir(root.0.join(".khor")).unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let target = root.0.join("original.txt");
    fs::write(&target, b"original").unwrap();
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"private-file-fixture"}).to_string()).unwrap();
    let before = fs::read(root.0.join(".khor/endpoint.json")).unwrap();
    let server = rt.spawn(async move {
        let mut names = Vec::new();
        for n in 0..3 {
            let (mut s, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut s).take(65536).read_to_end(&mut bytes).await.unwrap();
            let h: Handoff = khor_node::proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, "private-file-fixture");
            match h.op {
                Operation::StatOn { machine, path } => {
                    assert_eq!(n, 0);
                    assert_eq!((machine.as_str(), path.as_str()), ("peer", "original"));
                    names.push("StatOn");
                }
                Operation::ReadAt {
                    machine,
                    path,
                    offset,
                } => {
                    assert_eq!(n, 1);
                    assert_eq!(
                        (machine.as_str(), path.as_str(), offset),
                        ("peer", "original", 0)
                    );
                    names.push("ReadAt");
                }
                Operation::FileResource {
                    machine,
                    anchor,
                    resource,
                    offset,
                    limit,
                } => {
                    assert_eq!(n, 2);
                    assert_eq!(
                        (
                            machine.as_str(),
                            anchor.as_str(),
                            resource.as_str(),
                            offset,
                            limit
                        ),
                        ("peer", "original", "", None, 0)
                    );
                    names.push("FileResource");
                }
            }
            if n != 1 {
                s.write_all(
                    &khor_node::proto::encode(&khor_node::ipc::Reply::Refused {
                        why: "original file refused".into(),
                    })
                    .unwrap(),
                )
                .await
                .unwrap();
                s.shutdown().await.unwrap();
            }
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(750), listener.accept())
                .await
                .is_err()
        );
        names
    });
    let client = external(&root);
    assert_eq!(
        rt.block_on(client.stat_text("peer", "original"))
            .err()
            .as_deref(),
        Some("original file refused")
    );
    assert!(rt.block_on(client.read_text("peer", "original")).is_err());
    assert_eq!(
        rt.block_on(client.file_resource_open("peer", "original", None))
            .err()
            .as_deref(),
        Some("original file refused")
    );
    let save = rt.block_on(khor_node::FileClient::published(&root.0).save(
        "",
        target.to_str().unwrap(),
        &blake3::hash(b"original").to_hex().to_string(),
        b"changed",
    ));
    assert!(save.is_err());
    assert_eq!(fs::read(&target).unwrap(), b"original");
    let names = rt.block_on(server).unwrap();
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        before
    );
    assert!(!root.0.join(".khor/identity.key").exists());
    fs::remove_file(root.0.join(".khor/endpoint.json")).unwrap();
    assert!(rt.block_on(client.preview("", "original", false)).is_err());
    assert!(!root.0.join(".khor/identity.key").exists());
    root.observe(json!({"legacyCapabilitiesOmitted":true,"originalOperations":names,"refusalAndEofNeverReplayed":true,"publishedSaveDidNotColdFallback":true,"missingExternalDidNotConstruct":true,"identityNeverCreated":true,"actualOldBinary":false}));
}

#[test]
fn explicit_root_file_reads_and_save_keep_their_original_cold_compatibility() {
    let rt = runtime();
    let root = Scratch::new("cold");
    root.no_relays();
    let path = root.0.join("original.txt");
    fs::write(&path, b"explicit original").unwrap();
    assert!(!root.0.join(".khor/identity.key").exists());
    let original = rt
        .block_on(khor_gui_core::files::read_text(
            &root.0,
            "",
            path.to_str().unwrap(),
        ))
        .unwrap();
    assert_eq!(original.text, "explicit original");
    assert!(!original.cut && !original.binary);
    let stat = rt
        .block_on(khor_gui_core::files::stat_text(
            &root.0,
            "",
            path.to_str().unwrap(),
        ))
        .unwrap();
    assert_eq!(stat.total, 17);
    let client = rt.block_on(khor_node::FileClient::open(&root.0)).unwrap();
    let saved = rt
        .block_on(client.save(
            "",
            path.to_str().unwrap(),
            &original.digest,
            b"explicit saved",
        ))
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"explicit saved");
    assert_eq!(
        saved.1,
        blake3::hash(b"explicit saved").to_hex().to_string()
    );
    assert!(root.0.join(".khor/identity.key").is_file());
    root.observe(json!({"explicitRootColdCompatibility":true,"originalBytesRead":true,"originalWriteAcknowledged":true,"originalDigestMatched":true}));
}
