//! Basic composer/transfer calls select their owner before opening another Node.
//! Wire contracts here complement, rather than replace, real producer/exit tests.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{Node, ipc, proto};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-basic-control-cookie";
const TEXT: &str = "@not-a-machine /not-a-command\n literal 文本 ";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-basic-control-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&root, &root.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            root.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        // Preserve all observations for the remote evidence collector.
        eprintln!("retained basic-control fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn seed(root: &Scratch) -> Arc<Node> {
    Arc::new(Node::open_hosting(root.0.clone(), "basic-control", false).unwrap())
}
fn gate(root: &Scratch) -> fs::File {
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    f
}
fn files() -> Vec<String> {
    vec![
        "/not opened by the client/文.txt".into(),
        "../same name.bin".into(),
    ]
}
fn args(command: &str) -> Value {
    if command == "post" {
        json!({"typed":TEXT,"files":files()})
    } else {
        json!({"msg":"fixture-message"})
    }
}
fn execute(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
) -> Result<String, String> {
    match node {
        Some(node) => {
            khor_gui_core::api::answer_on(rt.handle(), &root.0, Some(node), command, args(command))
        }
        None => match command {
            "post" => rt.block_on(khor_gui_core::post(&root.0, TEXT, &files())),
            "retry_transfer" => rt
                .block_on(khor_gui_core::retry_transfer(&root.0, "fixture-message"))
                .map(|v| serde_json::to_string(&v).unwrap()),
            "stop_transfer" => rt
                .block_on(khor_gui_core::stop_transfer(&root.0, "fixture-message"))
                .map(|_| "null".into()),
            _ => unreachable!(),
        },
    }
}
fn endpoint(root: &Scratch, port: u16) -> Vec<u8> {
    let bytes = json!({
        "id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":port,"ipc_cookie":COOKIE
    })
    .to_string()
    .into_bytes();
    fs::write(root.0.join(".khor/endpoint.json"), &bytes).unwrap();
    bytes
}
fn exchange(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
    reply: Option<ipc::Reply>,
) -> (Result<String, String>, bool) {
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let original = endpoint(root, listener.local_addr().unwrap().port());
    let wanted = command.to_owned();
    let owner = rt.spawn(async move {
        let Ok(Ok((stream, _))) =
            tokio::time::timeout(Duration::from_secs(2), listener.accept()).await
        else {
            return false;
        };
        let (read, mut write) = stream.into_split();
        let mut bytes = Vec::new();
        read.take(64 * 1024).read_to_end(&mut bytes).await.unwrap();
        let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(handoff.cookie, COOKIE);
        match handoff.op {
            ipc::Op::Note { text, files: got } => {
                assert_eq!(wanted, "post");
                assert_eq!(text, TEXT);
                assert_eq!(got, files());
            }
            ipc::Op::Take { session, action } => {
                assert_ne!(wanted, "post");
                assert_eq!(session, "transfer/fixture-message");
                assert_eq!(
                    action,
                    if wanted == "retry_transfer" {
                        "take"
                    } else {
                        "stop"
                    }
                );
            }
            other => panic!("wrong basic-control operation: {other:?}"),
        }
        if let Some(reply) = reply {
            write
                .write_all(&proto::encode(&reply).unwrap())
                .await
                .unwrap();
            write.shutdown().await.unwrap();
        }
        drop(write);
        // Retain the listener after the actual reply EOF: no replay is allowed.
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
        true
    });
    let result = execute(rt, root, node, command);
    let delivered = rt.block_on(owner).unwrap();
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        original
    );
    let observed = json!({"command":command,"delivered":delivered,
        "replyOk":result.is_ok(),"error":result.as_ref().err(),
        "identityExists":root.0.join(".khor/identity.key").exists(),
        "endpointBytesUnchanged":true,"suppliedNode":node.is_some()});
    fs::write(root.0.join("observed.json"), observed.to_string()).unwrap();
    eprintln!("BASIC_CONTROL_OWNER {observed}");
    (result, delivered)
}
fn success(command: &str) -> ipc::Reply {
    if command == "post" {
        ipc::Reply::Posted {
            id: "actual-owner-message".into(),
        }
    } else {
        ipc::Reply::Accepted {
            moved: 71,
            landed: vec!["/receiver/α file".into()],
        }
    }
}
fn before_constructor(command: &str, supplied: bool) -> bool {
    let root = Scratch::new();
    let rt = runtime();
    let node = seed(&root);
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let held = gate(&root);
    let (result, delivered) = exchange(
        &rt,
        &root,
        supplied.then_some(&node),
        command,
        Some(success(command)),
    );
    assert!(
        Node::try_open(root.0.clone()).is_err(),
        "the actual constructor fence stayed held"
    );
    drop(held);
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    let expected = match command {
        "post" if supplied => "\"actual-owner-message\"",
        "post" => "actual-owner-message",
        "retry_transfer" => "[\"/receiver/α file\"]",
        _ => "null",
    };
    delivered && result.is_ok_and(|got| got == expected)
}

#[test]
fn literal_post_reaches_the_owner_before_any_node_constructor() {
    assert!(before_constructor("post", false));
}
#[test]
fn retry_transfer_preserves_the_receiver_paths_before_initialization() {
    assert!(before_constructor("retry_transfer", false));
}
#[test]
fn stop_transfer_reaches_the_receiver_before_initialization() {
    assert!(before_constructor("stop_transfer", false));
}
#[test]
fn supplied_node_api_keeps_basic_controls_out_of_initialization() {
    let all: Vec<_> = ["post", "retry_transfer", "stop_transfer"]
        .into_iter()
        .map(|command| before_constructor(command, true))
        .collect();
    assert!(all.into_iter().all(|ok| ok));
}
fn fresh_observations(reply: impl Fn(&str) -> Option<ipc::Reply>, exact_refusal: bool) {
    let rt = runtime();
    let mut all = Vec::new();
    for command in ["post", "retry_transfer", "stop_transfer"] {
        let root = Scratch::new();
        let (result, delivered) = exchange(&rt, &root, None, command, reply(command));
        let refused = if exact_refusal {
            result
                .as_ref()
                .err()
                .is_some_and(|why| why == "fixture definitive refusal")
        } else {
            result.is_err()
        };
        all.push(
            json!({"command":command,"delivered":delivered,"refused":refused,
            "identityUntouched":!root.0.join(".khor/identity.key").exists()}),
        );
    }
    eprintln!("BASIC_CONTROL_FRESH {}", json!(all));
    assert!(
        all.iter().all(|v| v["delivered"] == true
            && v["refused"] == true
            && v["identityUntouched"] == true)
    );
}
#[test]
fn delivered_basic_controls_with_lost_replies_never_initialize_or_replay() {
    fresh_observations(|_| None, false);
}
#[test]
fn definitive_basic_control_refusals_keep_the_reason_without_initializing() {
    fresh_observations(
        |_| {
            Some(ipc::Reply::Refused {
                why: "fixture definitive refusal".into(),
            })
        },
        true,
    );
}
#[test]
fn another_basic_control_reply_never_initializes_or_replays() {
    fresh_observations(|_| Some(ipc::Reply::Noted), false);
}
fn rejected_metadata(malformed: bool) {
    let rt = runtime();
    let mut all = Vec::new();
    for command in ["post", "retry_transfer", "stop_transfer"] {
        let root = Scratch::new();
        if malformed {
            fs::write(root.0.join(".khor/endpoint.json"), b"{incomplete").unwrap();
        } else {
            endpoint(&root, 0);
        }
        let result = execute(&rt, &root, None, command);
        let observed = json!({"command":command,"malformed":malformed,"refused":result.is_err(),
            "identityUntouched":!root.0.join(".khor/identity.key").exists()});
        fs::write(root.0.join("observed.json"), observed.to_string()).unwrap();
        all.push(observed);
    }
    eprintln!("BASIC_CONTROL_REJECTED {}", json!(all));
    assert!(
        all.iter()
            .all(|v| v["refused"] == true && v["identityUntouched"] == true)
    );
}
#[test]
fn malformed_owner_metadata_prevents_all_basic_control_initialization() {
    rejected_metadata(true);
}
#[test]
fn a_published_owner_without_a_handoff_port_prevents_basic_control_initialization() {
    rejected_metadata(false);
}
#[test]
fn standalone_post_preserves_literal_text_and_explicit_file_offers() {
    let root = Scratch::new();
    let rt = runtime();
    let file = root.0.join("explicit 文 file.bin");
    let bytes = b"original explicit payload";
    fs::write(&file, bytes).unwrap();
    let first = rt
        .block_on(khor_gui_core::post(&root.0, TEXT, &[]))
        .unwrap();
    let second = rt
        .block_on(khor_gui_core::post(
            &root.0,
            TEXT,
            &[file.display().to_string()],
        ))
        .unwrap();
    let node = seed(&root);
    let log = node.log("wide/all").unwrap();
    assert_eq!(log.broken, 0);
    assert_eq!(log.messages.len(), 2);
    let text = log.messages.iter().find(|m| m.id == first).unwrap();
    assert_eq!(text.body, khor_sync::chat::MsgBody::Text(TEXT.into()));
    assert!(text.to.is_empty());
    let offered = log.messages.iter().find(|m| m.id == second).unwrap();
    assert_eq!(offered.note, TEXT);
    assert!(offered.to.is_empty());
    let khor_sync::chat::MsgBody::Files(files) = &offered.body else {
        panic!("missing original file offer")
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "explicit 文 file.bin");
    assert_eq!(files[0].size, bytes.len() as i64);
    assert_eq!(files[0].digest.len(), 64);
    assert!(files[0].digest.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(files[0].holder.is_empty());
    assert_eq!(fs::read(file).unwrap(), bytes);
    assert!(!root.0.join(".khor/endpoint.json").exists());
}
#[test]
fn standalone_empty_post_keeps_the_original_refusal() {
    let root = Scratch::new();
    let rt = runtime();
    assert_eq!(
        rt.block_on(khor_gui_core::post(&root.0, " \n ", &[]))
            .unwrap_err(),
        khor_catalog::msg::post_nothing()
    );
    assert!(seed(&root).log("wide/all").unwrap().messages.is_empty());
}

fn arc_child(name: &str, body: impl FnOnce(&Scratch)) {
    const CHILD: &str = "KHOR_BASIC_ARC_CHILD_ROOT";
    if let Some(path) = std::env::var_os(CHILD).map(PathBuf::from) {
        assert!(path.starts_with(std::env::temp_dir()));
        assert_eq!(
            PathBuf::from(std::env::var_os("HOME").unwrap()),
            path.join("home")
        );
        assert_eq!(
            PathBuf::from(std::env::var_os("KHOR_RUNTIME_DIR").unwrap()),
            path.join("runtime")
        );
        body(&Scratch(path));
        return;
    }
    let root = Scratch::new();
    for name in ["home", "runtime"] {
        let p = root.0.join(name);
        fs::create_dir(&p).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env(CHILD, &root.0)
        .env("HOME", root.0.join("home"))
        .env("KHOR_HOME", root.0.join("home/.khor"))
        .env("KHOR_RUNTIME_DIR", root.0.join("runtime"))
        .stdout(fs::File::create(root.0.join("arc-child.stdout.log")).unwrap())
        .stderr(fs::File::create(root.0.join("arc-child.stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let pid = child.id();
    let until = std::time::Instant::now() + Duration::from_secs(30);
    let (status, forced) = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break (status, false);
        }
        if std::time::Instant::now() >= until {
            let _ = child.kill();
            break (child.wait().unwrap(), true);
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    fs::write(
        root.0.join("arc-child-status.json"),
        json!({
            "test":name,"pid":pid,"exit":status.code(),"status":format!("{status:?}"),
            "forced":forced,"childReaped":true
        })
        .to_string(),
    )
    .unwrap();
    if let Ok(text) = fs::read_to_string(root.0.join("observed-arc.json")) {
        eprintln!("BASIC_CONTROL_ARC {text}");
    }
    assert!(
        !forced && status.success(),
        "actual Arc child failed; original logs: {}",
        root.0.display()
    );
}

#[test]
fn in_process_post_uses_the_supplied_arc_under_the_constructor_fence() {
    arc_child(
        "in_process_post_uses_the_supplied_arc_under_the_constructor_fence",
        |root| {
            let rt = runtime();
            let node = seed(root);
            let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
            let events = node.watch();
            let held = gate(root);
            let result = khor_gui_core::api::answer_on(
                rt.handle(),
                &root.0,
                Some(&node),
                "post",
                json!({"typed":TEXT,"files":[]}),
            );
            let id = result
                .as_ref()
                .ok()
                .and_then(|v| serde_json::from_str::<String>(v).ok());
            let messages = node.log("wide/all").unwrap().messages;
            let message = id.as_ref().is_some_and(|id| {
                messages.iter().any(|m| {
                    &m.id == id
                        && m.body == khor_sync::chat::MsgBody::Text(TEXT.into())
                        && m.to.is_empty()
                })
            });
            let own_events = std::iter::from_fn(|| events.try_recv().ok()).count();
            let constructor_fence = Node::try_open(root.0.clone()).is_err();
            drop(held);
            let observed = json!({"case":"supplied-arc-post","apiOk":result.is_ok(),
            "apiError":result.as_ref().err(),"actualMessageId":id,"actualMessageInOriginalNode":message,
            "originalArcEventCount":own_events,"constructorFence":constructor_fence,
            "endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),
            "identityBytesUnchanged":fs::read(root.0.join(".khor/identity.key")).unwrap()==identity});
            fs::write(root.0.join("observed-arc.json"), observed.to_string()).unwrap();
            assert!(result.is_ok() && message && own_events > 0 && constructor_fence);
            assert_eq!(observed["endpointAbsent"], true);
            assert_eq!(observed["identityBytesUnchanged"], true);
        },
    );
}

#[test]
fn in_process_transfers_use_the_supplied_arc_and_original_backend_errors() {
    arc_child(
        "in_process_transfers_use_the_supplied_arc_and_original_backend_errors",
        |root| {
            let rt = runtime();
            let node = seed(root);
            let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
            let held = gate(root);
            let constructor_error = Node::try_open(root.0.clone()).err().unwrap();
            let id = khor_node::SessionId("transfer/fixture-message".into());
            let mut rows = Vec::new();
            for command in ["retry_transfer", "stop_transfer"] {
                let expected = if command == "retry_transfer" {
                    rt.block_on(node.take(&id))
                        .map(|v| serde_json::to_string(&v.1).unwrap())
                } else {
                    rt.block_on(node.stop_take(&id)).map(|_| "null".into())
                };
                let actual = execute(&rt, root, Some(&node), command);
                rows.push(json!({"command":command,"expectedError":expected.as_ref().err(),
                "actualError":actual.as_ref().err(),"backendRefused":expected.is_err(),
                "backendErrorDiffersFromConstructor":expected.as_ref().err()!=Some(&constructor_error),
                "actualMatchesOriginalBackend":actual==expected}));
            }
            let constructor_fence = Node::try_open(root.0.clone()).is_err();
            drop(held);
            let observed = json!({"case":"supplied-arc-transfers","rows":rows,
            "constructorFence":constructor_fence,"constructorError":constructor_error,
            "endpointAbsent":!root.0.join(".khor/endpoint.json").exists(),
            "identityBytesUnchanged":fs::read(root.0.join(".khor/identity.key")).unwrap()==identity});
            fs::write(root.0.join("observed-arc.json"), observed.to_string()).unwrap();
            assert!(rows.iter().all(|v| v["backendRefused"] == true
                && v["backendErrorDiffersFromConstructor"] == true
                && v["actualMatchesOriginalBackend"] == true));
            assert!(constructor_fence);
            assert_eq!(observed["endpointAbsent"], true);
            assert_eq!(observed["identityBytesUnchanged"], true);
        },
    );
}
