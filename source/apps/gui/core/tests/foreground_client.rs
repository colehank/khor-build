//! Actual foreground owner identity, startup refusal and served lifetime.
//! These controls do not qualify a Tauri window or a mobile device.
use khor_gui_core::client::Client;
use khor_node::{NetworkPolicy, Node, khor_agent::RuntimeClose};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CHILD: &str = "KHOR_FOREGROUND_CLIENT_CHILD";
fn private(path: &Path) {
    fs::create_dir(path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
fn isolated(name: &str, body: impl FnOnce(&Path)) {
    if let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) {
        assert_eq!(
            PathBuf::from(std::env::var_os("HOME").unwrap()),
            root.join("home")
        );
        assert_eq!(
            PathBuf::from(std::env::var_os("KHOR_RUNTIME_DIR").unwrap()),
            root.join("runtime")
        );
        body(&root);
        return;
    }
    let root = std::env::temp_dir().join(format!(
        "khor-foreground-client-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    ));
    private(&root);
    private(&root.join("home"));
    private(&root.join("runtime"));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env(CHILD, &root)
        .env("HOME", root.join("home"))
        .env("KHOR_HOME", root.join("home/.khor"))
        .env("KHOR_RUNTIME_DIR", root.join("runtime"))
        .stdout(fs::File::create(root.join("child.stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("child.stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let by = Instant::now() + Duration::from_secs(45);
    let (status, forced) = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break (status, false);
        }
        if Instant::now() >= by {
            let _ = child.kill();
            break (child.wait().unwrap(), true);
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    fs::write(
        root.join("child-status.json"),
        json!({"test":name,"pid":child.id(),
        "exit":status.code(),"forced":forced,"childReaped":true})
        .to_string(),
    )
    .unwrap();
    eprintln!("retained foreground fixture: {}", root.display());
    if let Ok(v) = fs::read_to_string(root.join("observed.json")) {
        eprintln!("FOREGROUND_CLIENT {v}");
    }
    assert!(
        !forced && status.success(),
        "foreground child failed: {}",
        root.display()
    );
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn node(root: &Path) -> Arc<Node> {
    private(&root.join("store"));
    private(&root.join("store/.khor"));
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.join("store/.khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    Arc::new(Node::open_hosting(root.join("store"), "actual-foreground", false).unwrap())
}
fn gate(node: &Node) -> fs::File {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(node.root().join(".khor/trust-mutation/gate"))
        .unwrap();
    file.try_lock().unwrap();
    assert!(Node::try_open(node.root().to_owned()).is_err());
    file
}
fn observe(root: &Path, value: serde_json::Value) {
    fs::write(root.join("observed.json"), value.to_string()).unwrap();
}

#[test]
fn startup_refuses_all_five_commands_without_creating_an_identity() {
    isolated(
        "startup_refuses_all_five_commands_without_creating_an_identity",
        |root| {
            let rt = runtime();
            let store = root.join("not-created");
            let (client, _startup) = Client::starting(store.clone());
            let now = Instant::now();
            let errors = rt.block_on(async {
                vec![
                    client.post("literal", &[]).await.unwrap_err(),
                    client.retry_transfer("message").await.unwrap_err(),
                    client.stop_transfer("message").await.unwrap_err(),
                    client
                        .open_term_on("", "", "", None, None)
                        .await
                        .unwrap_err(),
                    client
                        .open_shell("", "", "", "", None, "token", None)
                        .await
                        .unwrap_err(),
                ]
            });
            assert!(
                errors
                    .iter()
                    .all(|v| v.as_str() == khor_catalog::msg::app_node_starting())
            );
            assert!(now.elapsed() < Duration::from_secs(1));
            assert!(!store.exists());
            observe(
                root,
                json!({"case":"startup","fiveErrors":errors,"storeAbsent":true,
            "elapsedMs":now.elapsed().as_millis()}),
            );
        },
    );
}

#[test]
fn ready_commands_use_the_actual_arc_under_the_constructor_fence() {
    isolated(
        "ready_commands_use_the_actual_arc_under_the_constructor_fence",
        |root| {
            let rt = runtime();
            let n = node(root);
            let identity = fs::read(n.root().join(".khor/identity.key")).unwrap();
            let (client, startup) = Client::starting(n.root().to_owned());
            startup.ready(&n).unwrap();
            assert!(Arc::ptr_eq(&n, &client.node().unwrap().unwrap()));
            let events = n.watch();
            let held = gate(&n);
            let id = rt
                .block_on(client.post("literal foreground 文本", &[]))
                .unwrap();
            assert!(
                n.log("wide/all")
                    .unwrap()
                    .messages
                    .iter()
                    .any(|m| m.id == id
                        && m.body
                            == khor_sync::chat::MsgBody::Text("literal foreground 文本".into()))
            );
            assert!(events.try_recv().is_ok());
            let transfer =
                khor_node::SessionId(khor_node::transfer::TransferKind::session_id("missing").0);
            let expected_take = rt.block_on(n.take(&transfer)).unwrap_err();
            let expected_stop = rt.block_on(n.stop_take(&transfer)).unwrap_err();
            assert_eq!(
                rt.block_on(client.retry_transfer("missing")).unwrap_err(),
                expected_take
            );
            assert_eq!(
                rt.block_on(client.stop_transfer("missing")).unwrap_err(),
                expected_stop
            );
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            let expected_term = n
                .open_persistent(khor_node::kind::SHELL, "same", &[shell], (80, 24))
                .unwrap_err();
            assert_eq!(
                rt.block_on(client.open_term_on("", "same", "", None, None))
                    .unwrap_err(),
                expected_term
            );
            let start = khor_node::shell_start::ShellStart {
                argv: None,
                shell: None,
                token: "token".into(),
                title: "same".into(),
                cwd: "".into(),
                command: "".into(),
                cols: 80,
                rows: 24,
                headless: false,
            };
            let expected_shell = rt.block_on(n.open_shell_resident("", start)).unwrap_err();
            assert_eq!(
                rt.block_on(client.open_shell("", "", "", "same", None, "token", None))
                    .unwrap_err(),
                expected_shell
            );
            assert!(Node::try_open(n.root().to_owned()).is_err());
            assert_eq!(
                fs::read(n.root().join(".khor/identity.key")).unwrap(),
                identity
            );
            assert!(!n.root().join(".khor/endpoint.json").exists());
            drop(held);
            observe(
                root,
                json!({"case":"actual-arc","messageId":id,"originalNodeMessageAndEvent":true,
            "fourOriginalBackendErrors":true,"constructorFenceHeld":true,"identityUnchanged":true,
            "actualHostCreationQualified":false}),
            );
        },
    );
}

#[test]
fn a_client_never_keeps_an_old_node_alive() {
    isolated("a_client_never_keeps_an_old_node_alive", |root| {
        let n = node(root);
        let weak = Arc::downgrade(&n);
        let (client, startup) = Client::starting(n.root().to_owned());
        startup.ready(&n).unwrap();
        drop(n);
        assert!(weak.upgrade().is_none());
        assert!(client.node().is_err());
        observe(
            root,
            json!({"case":"weak-lifetime","oldNodeReleased":true,"clientRefused":true}),
        );
    });
}

#[test]
fn an_ended_publisher_refuses_even_a_still_held_old_arc() {
    isolated(
        "an_ended_publisher_refuses_even_a_still_held_old_arc",
        |root| {
            let n = node(root);
            let (client, startup) = Client::starting(n.root().to_owned());
            startup.ready(&n).unwrap();
            drop(startup);
            let _held = gate(&n);
            assert_eq!(
                runtime()
                    .block_on(client.post("never written", &[]))
                    .unwrap_err(),
                khor_catalog::msg::app_node_stopped()
            );
            assert!(n.log("wide/all").unwrap().messages.is_empty());
            observe(
                root,
                json!({"case":"ended-owner","oldArcStillHeld":true,"noPost":true}),
            );
        },
    );
}

#[test]
fn a_different_root_cannot_be_published_into_the_window() {
    isolated(
        "a_different_root_cannot_be_published_into_the_window",
        |root| {
            let n = node(root);
            let other = root.join("unopened");
            let (client, startup) = Client::starting(other.clone());
            assert_eq!(
                startup.ready(&n).unwrap_err(),
                khor_catalog::msg::app_node_wrong_root()
            );
            assert_eq!(
                client.node().err().unwrap(),
                khor_catalog::msg::app_node_starting()
            );
            assert!(!other.exists());
            observe(
                root,
                json!({"case":"different-root","rejected":true,"otherRootAbsent":true}),
            );
        },
    );
}

#[test]
fn external_readiness_and_original_startup_errors_survive_task_exit() {
    isolated(
        "external_readiness_and_original_startup_errors_survive_task_exit",
        |root| {
            let (external, startup) = Client::starting(root.join("external"));
            startup.external_ready();
            drop(startup);
            assert!(external.node().unwrap().is_none());
            let (failed, startup) = Client::starting(root.join("failed"));
            startup.finished(Err("original startup reason 文".into()));
            drop(startup);
            assert_eq!(failed.node().err().unwrap(), "original startup reason 文");
            let (stopped, startup) = Client::starting(root.join("cancelled"));
            drop(startup);
            assert_eq!(
                stopped.node().err().unwrap(),
                khor_catalog::msg::app_node_stopped()
            );
            observe(
                root,
                json!({"case":"external-and-errors","externalUsesIndependentResident":true,
            "originalErrorPreserved":true,"cancelledStartupRefused":true}),
            );
        },
    );
}

#[test]
fn actual_resumable_ready_hook_preserves_absent_web_and_stops_the_client() {
    isolated(
        "actual_resumable_ready_hook_preserves_absent_web_and_stops_the_client",
        |root| {
            let rt = runtime();
            let n = node(root);
            let store = n.root().to_owned();
            let n = Arc::try_unwrap(n).ok().unwrap();
            let (client, startup) = Client::starting(store.clone());
            let startup = Arc::new(startup);
            let (tx, rx) = tokio::sync::oneshot::channel();
            let owner = startup.clone();
            let task = rt.spawn(async move {
                let result = Box::pin(n.serve_resumable_with_ready(
                    None::<fn(&Arc<Node>) -> khor_node::face::WebStatus>,
                    move |node| {
                        owner.ready(node).unwrap();
                        let _ = tx.send(node.clone());
                    },
                ))
                .await;
                startup.finished(result.clone());
                result
            });
            let n = rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(15), rx)
                    .await
                    .unwrap()
                    .unwrap()
            });
            assert!(Arc::ptr_eq(&n, &client.node().unwrap().unwrap()));
            let endpoint: serde_json::Value =
                serde_json::from_slice(&fs::read(store.join(".khor/endpoint.json")).unwrap())
                    .unwrap();
            assert!(endpoint.get("web").is_none_or(|v| v.is_null()));
            assert_eq!(
                endpoint["pid"].as_u64(),
                Some(u64::from(std::process::id()))
            );
            assert!(endpoint["ipc_port"].as_u64().is_some_and(|n| n > 0));
            assert_eq!(
                rt.block_on(khor_node::link::stop_serving(&store)).unwrap(),
                RuntimeClose::Closed
            );
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(15), task)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap()
            });
            assert_eq!(
                client.node().err().unwrap(),
                khor_catalog::msg::app_node_stopped()
            );
            observe(
                root,
                json!({"case":"actual-resumable","readyArcMatches":true,"webAbsent":true,
            "publishedPid":endpoint["pid"],"publishedIpcPort":endpoint["ipc_port"],
            "cleanClose":true,"oldArcStillHeld":true,"endedClientRefused":true}),
            );
        },
    );
}

/// Once packaged startup has selected an external owner, its disappearance
/// must be visible without initializing a second store for a window action.
fn after_desktop_owner_exit(name: &str, action: &str) {
    isolated(name, |root| {
        let store = root.join("missing-desktop-store");
        let (client, startup) = Client::starting(store.clone());
        startup.external_ready();
        let result = runtime().block_on(async {
            match action {
                "post" => client.post("desktop owner check", &[]).await.map(|_| ()),
                "retry" => client.retry_transfer("fixture-message").await.map(|_| ()),
                "stop" => client.stop_transfer("fixture-message").await,
                "terminal" | "local-terminal" => client
                    .open_term_on(
                        if action == "terminal" {
                            "fixture-peer"
                        } else {
                            ""
                        },
                        "",
                        "",
                        None,
                        None,
                    )
                    .await
                    .map(|_| ()),
                "shell" => client
                    .open_shell(
                        "fixture-peer",
                        "",
                        "",
                        "",
                        None,
                        "desktop-shell-test-0001",
                        None,
                    )
                    .await
                    .map(|_| ()),
                _ => unreachable!(),
            }
        });
        let created = store.exists();
        observe(
            root,
            json!({"case":name,"action":action,"response":result,"createdStore":created}),
        );
        assert_eq!(result.unwrap_err(), khor_catalog::msg::app_node_stopped());
        assert!(!created);
    });
}

#[test]
fn departed_desktop_owner_refuses_post() {
    after_desktop_owner_exit("departed_desktop_owner_refuses_post", "post")
}
#[test]
fn departed_desktop_owner_refuses_transfer_retry() {
    after_desktop_owner_exit("departed_desktop_owner_refuses_transfer_retry", "retry")
}
#[test]
fn departed_desktop_owner_refuses_transfer_stop() {
    after_desktop_owner_exit("departed_desktop_owner_refuses_transfer_stop", "stop")
}
#[test]
fn departed_desktop_owner_refuses_open_term() {
    after_desktop_owner_exit("departed_desktop_owner_refuses_open_term", "terminal")
}
#[test]
fn departed_desktop_owner_refuses_open_shell() {
    after_desktop_owner_exit("departed_desktop_owner_refuses_open_shell", "shell")
}

#[test]
fn departed_desktop_owner_refuses_local_terminal() {
    after_desktop_owner_exit(
        "departed_desktop_owner_refuses_local_terminal",
        "local-terminal",
    )
}
