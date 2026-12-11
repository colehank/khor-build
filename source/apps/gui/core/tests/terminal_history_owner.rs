//! Existing history entry points must select their owner before opening a Node.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{Node, commands, ipc, proto};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-history-cookie";
const MACHINE: &str = "remote-history-row";
const TEXT: &str = "  查询 QUERY  ";
const DIR: &str = "/fixture/资料 with spaces ";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-terminal-history-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&root, &root.join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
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
        eprintln!("retained terminal history fixture: {}", self.0.display());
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
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    file.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    file
}
fn hits() -> Vec<commands::HistoryHit> {
    vec![
        commands::HistoryHit {
            session: "shell/history-owner".into(),
            text: "echo 历史".into(),
            cwd: Some("/actual/资料".into()),
            started_ms: 9123456789012,
            ended_ms: None,
            exit: Some(-2),
            runs: 7,
        },
        commands::HistoryHit {
            session: "shell/older".into(),
            text: "false".into(),
            cwd: None,
            started_ms: 8,
            ended_ms: Some(13),
            exit: None,
            runs: 1,
        },
    ]
}
fn wire_case(warm: bool, api: bool, refuse: bool) {
    let root = Scratch::new();
    let rt = runtime();
    let node =
        warm.then(|| Arc::new(Node::open_hosting(root.0.clone(), "history-owner", false).unwrap()));
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let held = warm.then(|| fence(&root));
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE})
    .to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let owner = rt.spawn(async move {
        let Ok(Ok((stream, _))) =
            tokio::time::timeout(Duration::from_secs(2), listener.accept()).await
        else {
            return false;
        };
        let (read, mut write) = stream.into_split();
        let mut bytes = Vec::new();
        read.take(64 * 1024).read_to_end(&mut bytes).await.unwrap();
        let request: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(request.cookie, COOKIE);
        match request.op {
            ipc::Op::HistoryOn { machine, ask } => {
                assert_eq!(machine, MACHINE);
                assert_eq!(
                    ask,
                    commands::HistoryAsk {
                        text: TEXT.into(),
                        dir: DIR.into(),
                        failed: true
                    }
                );
            }
            other => panic!("unexpected history operation: {other:?}"),
        }
        let reply = if refuse {
            ipc::Reply::Refused {
                why: "fixture definitive history refusal".into(),
            }
        } else {
            ipc::Reply::History { hits: hits() }
        };
        write
            .write_all(&proto::encode(&reply).unwrap())
            .await
            .unwrap();
        write.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        true
    });
    let result = if api {
        khor_gui_core::api::answer_on(
            rt.handle(),
            &root.0,
            node.as_ref(),
            "term_history",
            json!({"machine":MACHINE,"text":TEXT,"dir":DIR,"failed":true}),
        )
        .and_then(|text| {
            serde_json::from_str::<serde_json::Value>(&text).map_err(|e| e.to_string())
        })
    } else {
        rt.block_on(khor_gui_core::term::history(
            &root.0, MACHINE, TEXT, DIR, true,
        ))
        .map(|rows| serde_json::to_value(rows).unwrap())
    };
    let delivered = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    let result_matches = if refuse {
        result
            .as_ref()
            .err()
            .is_some_and(|e| e == "fixture definitive history refusal")
    } else {
        result
            .as_ref()
            .is_ok_and(|rows| *rows == serde_json::to_value(hits()).unwrap())
    };
    let observation = json!({"warm":warm,"api":api,"refusal":refuse,"delivered":delivered,
        "identityKept":identity_kept,"endpointKept":endpoint_kept,"resultMatches":result_matches,
        "error":result.as_ref().err()});
    fs::write(root.0.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("TERMINAL_HISTORY_OWNER {observation}");
    drop(held);
    assert!(delivered && identity_kept && endpoint_kept && result_matches);
}

#[test]
fn warm_root_history_uses_the_published_owner_before_constructor() {
    wire_case(true, false, false);
}
#[test]
fn supplied_node_history_api_does_not_construct_another_node() {
    wire_case(true, true, false);
}
#[test]
fn fresh_api_history_does_not_initialize_a_second_identity() {
    wire_case(false, true, false);
}
#[test]
fn definitive_history_refusal_does_not_initialize_identity() {
    wire_case(false, false, true);
}

#[test]
fn unreadable_endpoint_is_not_replaced_by_constructor_busy() {
    let root = Scratch::new();
    let _node = Node::open_hosting(root.0.clone(), "history-owner", false).unwrap();
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let _held = fence(&root);
    fs::create_dir(root.0.join(".khor/endpoint.json")).unwrap();
    let error = runtime()
        .block_on(khor_gui_core::term::history(&root.0, "", "", "", false))
        .unwrap_err();
    assert!(error.contains("endpoint.json"), "wrong failure: {error}");
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
}

fn write_history(root: &Scratch) {
    commands::append_history(
        &commands::history_file(&root.0),
        "shell/actual-history",
        &[commands::Command {
            n: 1,
            text: Some("actual-owner-history".into()),
            cwd: Some("/actual/project".into()),
            started_ms: 100,
            ended_ms: Some(200),
            exit: Some(17),
            at: 0,
            end_at: Some(30),
            pane: None,
            last_line: None,
        }],
    );
    assert!(commands::history_file(&root.0).is_file());
}
#[test]
fn supplied_arc_reads_its_actual_history_without_endpoint_or_alternate_identity() {
    let root = Scratch::new();
    let alternate = Scratch::new();
    let node = Arc::new(Node::open_hosting(root.0.clone(), "actual-history", false).unwrap());
    write_history(&root);
    let _held = fence(&root);
    let rt = runtime();
    let result = khor_gui_core::api::answer_on(
        rt.handle(),
        &alternate.0,
        Some(&node),
        "term_history",
        json!({"machine":"","text":"actual-owner-history","dir":"/actual","failed":true}),
    )
    .unwrap();
    let rows: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(rows[0]["session"], "shell/actual-history");
    assert_eq!(rows[0]["exit"], 17);
    assert_eq!(rows[0]["runs"], 1);
    assert!(!root.0.join(".khor/endpoint.json").exists());
    assert!(!alternate.0.join(".khor/identity.key").exists());
}
#[test]
fn legacy_cold_history_without_endpoint_keeps_standalone_behavior() {
    let root = Scratch::new();
    write_history(&root);
    let rows = runtime()
        .block_on(khor_gui_core::term::history(
            &root.0,
            "",
            "actual-owner-history",
            "/actual",
            true,
        ))
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session, "shell/actual-history");
    assert!(root.0.join(".khor/identity.key").is_file());
}

#[test]
fn foreground_starting_failed_and_stopped_history_never_creates_identity() {
    use khor_gui_core::client::Client;
    let rt = runtime();
    for phase in ["starting", "failed", "stopped"] {
        let root = Scratch::new();
        let (client, startup) = Client::starting(root.0.clone());
        let expected = match phase {
            "starting" => khor_catalog::msg::app_node_starting().to_owned(),
            "failed" => {
                startup.finished(Err("fixture startup failure".into()));
                "fixture startup failure".into()
            }
            _ => {
                startup.finished(Ok(()));
                khor_catalog::msg::app_node_stopped().to_owned()
            }
        };
        let before = std::time::Instant::now();
        assert_eq!(
            rt.block_on(client.history("", "", "", false)).unwrap_err(),
            expected
        );
        assert!(before.elapsed() < Duration::from_secs(1));
        assert!(!root.0.join(".khor/identity.key").exists());
        assert!(!root.0.join(".khor/endpoint.json").exists());
    }
}

#[test]
fn foreground_external_history_without_owner_refuses_the_cold_fallback() {
    use khor_gui_core::client::Client;
    let root = Scratch::new();
    write_history(&root);
    let (client, startup) = Client::starting(root.0.clone());
    startup.external_ready();
    assert_eq!(
        runtime()
            .block_on(client.history("", "actual-owner-history", "", false))
            .unwrap_err(),
        khor_catalog::msg::app_node_stopped()
    );
    assert!(!root.0.join(".khor/identity.key").exists());
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn foreground_owned_history_uses_the_ready_arc_and_refuses_after_stop() {
    use khor_gui_core::client::Client;
    let root = Scratch::new();
    let node = Arc::new(Node::open_hosting(root.0.clone(), "history-owner", false).unwrap());
    write_history(&root);
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let _held = fence(&root);
    let (client, startup) = Client::starting(root.0.clone());
    startup.ready(&node).unwrap();
    assert!(Arc::ptr_eq(&node, &client.node().unwrap().unwrap()));
    let rt = runtime();
    let rows = rt
        .block_on(client.history("", "actual-owner-history", "/actual", true))
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session, "shell/actual-history");
    assert_eq!(rows[0].exit, Some(17));
    startup.finished(Ok(()));
    assert_eq!(
        rt.block_on(client.history("", "", "", false)).unwrap_err(),
        khor_catalog::msg::app_node_stopped()
    );
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

#[test]
fn foreground_external_history_uses_the_published_owner_and_keeps_all_fields() {
    use khor_gui_core::client::Client;
    let root = Scratch::new();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE})
    .to_string();
    fs::write(root.0.join(".khor/endpoint.json"), &endpoint).unwrap();
    let owner = rt.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        let request: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(request.cookie, COOKIE);
        match request.op {
            ipc::Op::HistoryOn { machine, ask } => {
                assert_eq!(machine, MACHINE);
                assert_eq!(ask.text, TEXT);
                assert_eq!(ask.dir, DIR);
                assert!(ask.failed);
            }
            other => panic!("unexpected history operation: {other:?}"),
        }
        stream
            .write_all(&proto::encode(&ipc::Reply::History { hits: hits() }).unwrap())
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
    });
    let (client, startup) = Client::starting(root.0.clone());
    startup.external_ready();
    let rows = rt
        .block_on(client.history(MACHINE, TEXT, DIR, true))
        .unwrap();
    rt.block_on(owner).unwrap();
    assert_eq!(
        serde_json::to_value(rows).unwrap(),
        serde_json::to_value(hits()).unwrap()
    );
    assert!(!root.0.join(".khor/identity.key").exists());
    assert_eq!(
        fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
}
