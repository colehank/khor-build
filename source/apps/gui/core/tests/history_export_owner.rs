//! Original-byte exports must use their ready content owner without opening another Node.
use khor_node::{
    Node, SessionId,
    adaptor::{
        claude::Utterance,
        transcript_page::{Cursor, Position, RecordChunk, read_page},
        transcript_window::INLINE_RECORD_BYTES,
    },
    ipc, proto,
    session_content::{
        ContentReference, ReadBinding,
        remote::{Action, Reply},
    },
};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-export-cookie";
const ID: &str = "observe/export-owner";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-history-export-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&path, &path.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            path.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained history export fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn fence(root: &Scratch) -> fs::File {
    let f = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    f
}
struct Original {
    binding: ReadBinding,
    cursor: Cursor,
    bytes: Vec<u8>,
}
fn original(root: &Scratch, node: &Node) -> Original {
    let native = "01a17c1a-a542-7822-b01d-82a832a158e6";
    let path = root.0.join(format!(
        ".codex/sessions/2026/10/30/rollout-2026-10-30T12-00-00-{native}.jsonl"
    ));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = format!("not-json:{}\n", "中🙂".repeat(30000)).into_bytes();
    fs::write(&path, &bytes).unwrap();
    let binding = ReadBinding::new(
        SessionId(ID.into()),
        ContentReference {
            home: node.device(),
            namespace: khor_core::ObservationNamespace::Native,
            agent: "codex".into(),
            native_id: native.into(),
        },
    )
    .unwrap();
    let page = read_page(
        &mut fs::File::open(path).unwrap(),
        &binding.source_id(),
        None,
        |_| Vec::<Utterance>::new(),
        &|| false,
    )
    .unwrap();
    let cursor = page.cursor_before(Position {
        start: 0,
        end: bytes.len() as u64,
        item: 0,
    });
    Original {
        binding,
        cursor,
        bytes,
    }
}
fn start(
    root: &Scratch,
    transfer: &str,
    source: &Original,
) -> Result<khor_gui_core::file_handoff::FileHandoff, String> {
    khor_gui_core::history_export::start(
        &root.0,
        transfer,
        ID,
        &source.binding.encode().unwrap(),
        &serde_json::to_string(&source.cursor).unwrap(),
        0,
        source.bytes.len() as u64,
    )
}
fn wait(root: &Scratch, transfer: &str) -> khor_gui_core::file_handoff::FileHandoff {
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        let s = khor_gui_core::file_handoff::state(&root.0, transfer).unwrap();
        if s.ready || s.error.is_some() || s.cancelled {
            return s;
        }
        assert!(
            Instant::now() < until,
            "export failed to reach a terminal observation"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn wire_case(warm: bool, refuse: bool) {
    let root = Scratch::new();
    let remote = Scratch::new();
    let rt = runtime();
    let owner_root = if warm { &root } else { &remote };
    let node = Node::open_hosting(owner_root.0.clone(), "export-owner", false).unwrap();
    let source = original(owner_root, &node);
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let held = warm.then(|| fence(&root));
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"face_content_reads":true}).to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let bytes = source.bytes.clone();
    let binding = source.binding.clone();
    let owner = rt.spawn(async move {
        let chunks = bytes.len().div_ceil(INLINE_RECORD_BYTES);
        let expected = if refuse { 2 } else { chunks * 3 };
        let mut actions = Vec::new();
        let mut key = String::new();
        let mut from = 0;
        for _ in 0..expected {
            let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return actions;
            };
            let mut request = Vec::new();
            (&mut stream)
                .take(64 * 1024)
                .read_to_end(&mut request)
                .await
                .unwrap();
            let h: ipc::Handoff = proto::decode(&request).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let ipc::Op::ContentRead { action } = h.op else {
                panic!("unexpected export operation");
            };
            let reply = match &action {
                Action::Begin {
                    binding: sent,
                    request,
                } => {
                    assert_eq!(sent, &binding);
                    key = request.clone();
                    actions.push("begin");
                    if refuse {
                        ipc::Reply::Refused {
                            why: "fixture definitive export refusal".into(),
                        }
                    } else {
                        ipc::Reply::ContentRead {
                            reply: Reply::Accepted,
                        }
                    }
                }
                Action::Record {
                    binding: sent,
                    request,
                    from: offset,
                    ..
                } => {
                    assert!(!refuse);
                    assert_eq!(sent, &binding);
                    assert_eq!(request, &key);
                    assert_eq!(*offset, from as u64);
                    actions.push("record");
                    let next = (from + INLINE_RECORD_BYTES).min(bytes.len());
                    let chunk = RecordChunk {
                        offset: from as u64,
                        bytes: bytes[from..next].to_vec(),
                        next: (next < bytes.len()).then_some(next as u64),
                    };
                    from = next;
                    ipc::Reply::ContentRead {
                        reply: Reply::Record {
                            source: binding.source_id(),
                            chunk,
                        },
                    }
                }
                Action::Cancel { home, request } => {
                    assert_eq!(*home, binding.home());
                    assert_eq!(request, &key);
                    actions.push("cancel");
                    ipc::Reply::ContentRead {
                        reply: Reply::Accepted,
                    }
                }
                _ => panic!("export must not resolve or parse its original record"),
            };
            stream
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        actions
    });
    start(&root, "wire-export", &source).unwrap();
    let state = wait(&root, "wire-export");
    let actions = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    let output = if state.ready {
        Some(
            fs::read(khor_gui_core::file_handoff::ready_path(&root.0, "wire-export").unwrap())
                .unwrap(),
        )
    } else {
        None
    };
    let matched = if refuse {
        state.error.as_deref() == Some("fixture definitive export refusal")
            && actions == ["begin", "cancel"]
            && output.is_none()
    } else {
        output.as_deref() == Some(source.bytes.as_slice())
            && state.total == source.bytes.len() as u64
            && state.moved == state.total
            && actions.len() == source.bytes.len().div_ceil(INLINE_RECORD_BYTES) * 3
    };
    let observation = json!({"warm":warm,"refusal":refuse,"actions":actions,"identityKept":identity_kept,"endpointKept":endpoint_kept,"matched":matched,"state":state});
    fs::write(root.0.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("HISTORY_EXPORT_OWNER {observation}");
    drop(held);
    assert!(identity_kept && endpoint_kept && matched);
}
#[test]
fn warm_original_export_uses_the_published_reader_before_constructor() {
    wire_case(true, false)
}
#[test]
fn fresh_original_export_preserves_a_definitive_refusal_without_identity() {
    wire_case(false, true)
}
#[test]
fn api_original_export_uses_its_supplied_arc_without_endpoint() {
    let root = Scratch::new();
    let rt = runtime();
    let node = Arc::new(Node::open_hosting(root.0.clone(), "export-owner", false).unwrap());
    let source = original(&root, &node);
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let held = fence(&root);
    let result = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        Some(&node),
        "history_export_start",
        json!({"transfer":"arc-export","id":ID,"binding":source.binding.encode().unwrap(),"cursor":serde_json::to_string(&source.cursor).unwrap(),"start":0,"end":source.bytes.len()}),
    );
    assert!(result.is_ok(), "{result:?}");
    let state = wait(&root, "arc-export");
    let matched = state.ready
        && fs::read(khor_gui_core::file_handoff::ready_path(&root.0, "arc-export").unwrap())
            .unwrap()
            == source.bytes;
    let observation = json!({"state":state,"bytesMatch":matched,"identityKept":fs::read(root.0.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!root.0.join(".khor/endpoint.json").exists()});
    fs::write(root.0.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("HISTORY_EXPORT_OWNER {observation}");
    drop(held);
    assert!(
        matched && observation["identityKept"] == true && observation["endpointAbsent"] == true
    );
}
#[test]
fn malformed_export_request_is_rejected_before_identity_or_job() {
    let root = Scratch::new();
    let error = khor_gui_core::history_export::start(
        &root.0,
        "invalid-export",
        ID,
        "invalid",
        &"x".repeat(4097),
        0,
        1,
    )
    .unwrap_err();
    assert_eq!(error, "history cursor exceeds its byte budget");
    assert!(!root.0.join(".khor/identity.key").exists());
    assert!(khor_gui_core::file_handoff::state(&root.0, "invalid-export").is_err());
}

#[test]
fn foreground_export_refuses_starting_and_stopped_owners_before_creating_a_job() {
    let root = Scratch::new();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    assert_eq!(
        client
            .history_export_start("not-started", ID, "invalid", "invalid", 0, 1)
            .unwrap_err(),
        khor_catalog::msg::app_node_starting()
    );
    startup.finished(Ok(()));
    assert_eq!(
        client
            .history_export_start("not-stopped", ID, "invalid", "invalid", 0, 1)
            .unwrap_err(),
        khor_catalog::msg::app_node_stopped()
    );
    assert!(khor_gui_core::file_handoff::state(&root.0, "not-started").is_err());
    assert!(khor_gui_core::file_handoff::state(&root.0, "not-stopped").is_err());
    assert!(!root.0.join(".khor/identity.key").exists());
}

#[test]
fn external_export_without_a_published_owner_cannot_create_an_identity() {
    let root = Scratch::new();
    let remote = Scratch::new();
    let node = Node::open_hosting(remote.0.clone(), "export-source", false).unwrap();
    let source = original(&remote, &node);
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    client
        .history_export_start(
            "absent-owner",
            ID,
            &source.binding.encode().unwrap(),
            &serde_json::to_string(&source.cursor).unwrap(),
            0,
            source.bytes.len() as u64,
        )
        .unwrap();
    let state = wait(&root, "absent-owner");
    assert!(
        !state.ready
            && state.error.as_deref()
                == Some(
                    "content resident is not available; content cancellation failed: content resident is not available"
                ),
        "{state:?}"
    );
    assert_eq!(state.moved, 0);
    assert_eq!(state.total, source.bytes.len() as u64);
    assert!(!state.cancelled);
    assert!(!root.0.join(".khor/identity.key").exists());
    assert!(!root.0.join(".khor/endpoint.json").exists());
    assert!(khor_gui_core::file_handoff::ready_path(&root.0, "absent-owner").is_err());
    eprintln!(
        "HISTORY_EXPORT_OWNER {}",
        json!({"absentPublishedOwner":true,"originalBeginAndCancellationRefusal":true,"noIdentity":true,"noEndpoint":true,"noReadyFile":true,"state":state})
    );
}
