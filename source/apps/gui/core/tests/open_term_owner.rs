//! Legacy machine-card shell creation must reach a published owner before init.
//! These wire controls do not prove supplied-Arc reuse or actual host creation.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{Node, ipc, proto};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COOKIE: &str = "fixture-only-open-term-cookie";
const MACHINE: &str = "remote-machine-row";
const TITLE: &str = "  requested 文 terminal  ";
const CWD: &str = "  ~/remote directory  ";
const TOKEN: &str = "original-open-term-token";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-open-term-owner-{}-{}",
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
        eprintln!("retained open-term fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn run_case(warm: bool, api: bool, refusal: bool) {
    let root = Scratch::new();
    let rt = runtime();
    let node =
        warm.then(|| Arc::new(Node::open_hosting(root.0.clone(), "local-row", false).unwrap()));
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let held = warm.then(|| {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.0.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.try_lock().unwrap();
        assert!(Node::try_open(root.0.clone()).is_err());
        file
    });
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
        let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(handoff.cookie, COOKIE);
        match handoff.op {
            ipc::Op::OpenOn {
                machine,
                kind,
                title,
                cwd,
                cmd,
                cols,
                rows,
                token,
            } => {
                assert_eq!(machine, MACHINE);
                assert_eq!(kind, khor_node::kind::SHELL);
                assert_eq!(title, TITLE.trim());
                assert_eq!(cwd, CWD.trim());
                assert!(cmd.is_empty());
                assert_eq!((cols, rows), (500, 5));
                assert_eq!(token.as_deref(), Some(TOKEN));
            }
            other => panic!("wrong legacy shell operation: {other:?}"),
        }
        let reply = if refusal {
            ipc::Reply::Refused {
                why: "fixture definitive open refusal".into(),
            }
        } else {
            ipc::Reply::OpenedOn {
                session: "shell/resident-only".into(),
            }
        };
        write
            .write_all(&proto::encode(&reply).unwrap())
            .await
            .unwrap();
        write.shutdown().await.unwrap();
        drop(write);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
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
            "open_on",
            json!({"machine":MACHINE,"title":TITLE,"cwd":CWD,"cols":700,"rows":0,"token":TOKEN}),
        )
    } else {
        rt.block_on(khor_gui_core::open_term_on(
            &root.0,
            MACHINE,
            TITLE,
            CWD,
            Some((700, 0)),
            Some(TOKEN),
        ))
    };
    let delivered = rt.block_on(owner).unwrap();
    assert_eq!(
        fs::read_to_string(root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    let identity_unchanged = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let gate_held = !warm || Node::try_open(root.0.clone()).is_err();
    let expected_result = if refusal {
        result
            .as_ref()
            .err()
            .is_some_and(|why| why == "fixture definitive open refusal")
    } else {
        result.as_ref().is_ok_and(|id| {
            id == if api {
                "\"shell/resident-only\""
            } else {
                "shell/resident-only"
            }
        })
    };
    let observed = json!({"warm":warm,"api":api,"suppliedNode":node.is_some(),"refusal":refusal,
        "delivered":delivered,"expectedResult":expected_result,"error":result.as_ref().err(),
        "identityUnchanged":identity_unchanged,"endpointBytesUnchanged":true,"constructorGateHeld":gate_held});
    fs::write(root.0.join("observed.json"), observed.to_string()).unwrap();
    eprintln!("OPEN_TERM_OWNER {observed}");
    drop(held);
    assert!(delivered && expected_result && identity_unchanged && gate_held);
}
#[test]
fn remote_machine_card_reaches_existing_owner_before_constructor() {
    run_case(true, false, false);
}
#[test]
fn supplied_node_api_reaches_existing_owner_without_another_constructor() {
    run_case(true, true, false);
}
#[test]
fn definitive_owner_refusal_does_not_initialize_a_fresh_identity() {
    run_case(false, false, true);
}

// Without any published endpoint, the supplied Arc is the only existing owner.
// A different API root makes a root-only reimplementation observable as a new
// identity, even when an unknown machine happens to produce the same words.
fn original_arc_without_endpoint(local: bool) {
    let root = Scratch::new();
    let alternate = Scratch::new();
    let rt = runtime();
    let node = Arc::new(Node::open_hosting(root.0.clone(), "actual-arc", false).unwrap());
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    held.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    assert!(!root.0.join(".khor/endpoint.json").exists());
    let machine = if local { "" } else { MACHINE };
    let title = if local { "local literal" } else { TITLE.trim() };
    let cwd = if local { "" } else { CWD.trim() };
    let size = if local { (80, 24) } else { (500, 5) };
    let original = if local {
        node.open_persistent(
            khor_node::kind::SHELL,
            title,
            &["never-started-shell".into()],
            size,
        )
    } else {
        rt.block_on(node.open_on(
            machine,
            khor_node::kind::SHELL,
            title,
            cwd,
            &[],
            size,
            Some(TOKEN),
        ))
    }
    .unwrap_err();
    let api_root = if local { &root.0 } else { &alternate.0 };
    let result = khor_gui_core::api::answer_on(
        rt.handle(),
        api_root,
        Some(&node),
        "open_on",
        json!({"machine":machine,"title":title,"cwd":cwd,"cols":size.0,"rows":size.1,"token":TOKEN}),
    );
    let same_error = result.as_ref().err() == Some(&original);
    let untouched = !alternate.0.join(".khor/identity.key").exists();
    let same_identity = fs::read(root.0.join(".khor/identity.key")).unwrap() == identity;
    let gate_held = Node::try_open(root.0.clone()).is_err();
    let observed = json!({"local":local,"originalBackendError":original,"actualApiError":result.as_ref().err(),
        "originalBackendReturned":same_error,"alternateApiRootUntouched":untouched,"originalIdentityUnchanged":same_identity,
        "constructorGateHeld":gate_held,"originalEndpointAbsent":!root.0.join(".khor/endpoint.json").exists()});
    fs::write(root.0.join("arc-observed.json"), observed.to_string()).unwrap();
    eprintln!("OPEN_TERM_ARC {observed}");
    drop(held);
    assert!(same_error && untouched && same_identity && gate_held);
}
#[test]
fn supplied_arc_remote_without_endpoint_keeps_original_backend_and_api_root_untouched() {
    original_arc_without_endpoint(false);
}
#[test]
fn supplied_arc_local_without_endpoint_keeps_original_nonhosting_refusal() {
    original_arc_without_endpoint(true);
}

/// Exercise the packaged window rather than the root-only compatibility API.
/// An endpoint may advertise its own local channel even when the window has
/// never opened a store. The reply-loss case must not start another host.
fn packaged_local_terminal(explicit_directory: bool, lose_reply: bool) {
    use std::ffi::OsString;
    let root = Scratch::new();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let record = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,
        "local_terminal_channel":"published-channel"});
    fs::write(root.0.join(".khor/endpoint.json"), record.to_string()).unwrap();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let (machine, title, cwd) = if explicit_directory {
        ("published-channel", "  本地终端  ", "~")
    } else {
        ("", "", "")
    };
    let expected_place = if explicit_directory {
        std::env::home_dir()
    } else {
        khor_node::cwd::standing()
    };
    let expected_launch = if explicit_directory {
        std::env::home_dir().unwrap()
    } else {
        std::env::current_dir().unwrap()
    };
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let expected_title = if explicit_directory {
        title.trim().to_string()
    } else {
        std::path::Path::new(&shell)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| shell.clone())
    };
    let owner = rt.spawn(async move {
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let (reader, mut writer) = stream.into_split();
        let mut frame = Vec::new();
        reader
            .take(64 * 1024)
            .read_to_end(&mut frame)
            .await
            .unwrap();
        let handoff: ipc::Handoff = proto::decode(&frame).unwrap();
        assert_eq!(handoff.cookie, COOKIE);
        let ipc::Op::OpenLocalTerminal { terminal } = handoff.op else {
            panic!("unexpected local terminal operation")
        };
        let wire = serde_json::to_value(terminal).unwrap();
        assert_eq!(wire["title"], expected_title);
        assert_eq!(wire["shell"], shell);
        assert_eq!(wire["size"], json!([500, 5]));
        assert_eq!(
            serde_json::from_value::<Option<OsString>>(wire["place"].clone()).unwrap(),
            expected_place.map(PathBuf::into_os_string)
        );
        assert_eq!(
            serde_json::from_value::<OsString>(wire["launch_dir"].clone()).unwrap(),
            expected_launch.into_os_string()
        );
        if !lose_reply {
            writer
                .write_all(
                    &proto::encode(&ipc::Reply::OpenedOn {
                        session: "shell/packaged-window".into(),
                    })
                    .unwrap(),
                )
                .await
                .unwrap();
        }
        drop(writer);
        let repeated = tokio::time::timeout(Duration::from_millis(200), listener.accept())
            .await
            .is_ok();
        (wire, repeated)
    });
    let result = rt.block_on(client.open_term_on(machine, title, cwd, Some((700, 0)), Some(TOKEN)));
    let (wire, repeated) = rt.block_on(owner).unwrap();
    let identity = root.0.join(".khor/identity.key").exists();
    eprintln!(
        "PACKAGED_LOCAL_TERMINAL {}",
        json!({"wire":wire,"response":result,"repeated":repeated,"createdIdentity":identity})
    );
    assert!(!repeated && !identity);
    if lose_reply {
        assert!(result.is_err());
    } else {
        assert_eq!(result.unwrap(), "shell/packaged-window");
    }
}

#[test]
fn packaged_local_terminal_preserves_window_shell_and_default_directories() {
    packaged_local_terminal(false, false);
}

#[test]
fn packaged_named_local_terminal_preserves_trimmed_title_and_expanded_home() {
    packaged_local_terminal(true, false);
}

#[test]
fn packaged_local_terminal_does_not_replay_a_lost_reply() {
    packaged_local_terminal(false, true);
}

#[test]
fn previous_disconnected_local_resident_does_not_create_a_store() {
    let root = Scratch::new();
    let rt = runtime();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let record = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE});
    fs::write(root.0.join(".khor/endpoint.json"), record.to_string()).unwrap();
    drop(listener);
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let result = rt.block_on(client.open_term_on("", "local", "", None, None));
    let identity = root.0.join(".khor/identity.key").exists();
    eprintln!(
        "PREVIOUS_LOCAL_TERMINAL {}",
        json!({"response":result,"createdIdentity":identity})
    );
    assert!(result.is_err() && !identity);
}

#[test]
fn previous_live_local_resident_preserves_the_directory_error() {
    let root = Scratch::new();
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let record = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE});
    fs::write(root.0.join(".khor/endpoint.json"), record.to_string()).unwrap();
    let owner = rt.spawn(async move {
        let (stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let (reader, mut writer) = stream.into_split();
        let mut frame = Vec::new();
        reader
            .take(64 * 1024)
            .read_to_end(&mut frame)
            .await
            .unwrap();
        let handoff: ipc::Handoff = proto::decode(&frame).unwrap();
        assert_eq!(handoff.cookie, COOKIE);
        assert!(matches!(handoff.op, ipc::Op::Hops));
        writer
            .write_all(&proto::encode(&ipc::Reply::Hops { by_device: vec![] }).unwrap())
            .await
            .unwrap();
        writer.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
    });
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    let cwd = root.0.join("missing-directory").display().to_string();
    let result = rt.block_on(client.open_term_on("", "local", &cwd, None, None));
    rt.block_on(owner).unwrap();
    assert_eq!(result.unwrap_err(), khor_catalog::msg::no_such_dir(cwd));
    assert!(!root.0.join(".khor/identity.key").exists());
}
