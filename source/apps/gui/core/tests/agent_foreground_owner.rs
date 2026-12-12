//! Verify Agent reads, file receipts and control through foreground and desktop clients.
use khor_node::{NetworkPolicy, Node};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CHILD: &str = "KHOR_AGENT_FOREGROUND_CHILD";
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
        "khor-agent-foreground-{}-{}",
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
        eprintln!("AGENT_FOREGROUND {v}");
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

fn run(name: &str, action: &str, alternate_root: bool) {
    isolated(name, |root| {
        let rt = runtime();
        let n = node(root);
        let identity = fs::read(n.root().join(".khor/identity.key")).unwrap();
        let config = n.khor_agent_config_in(khor_node::wide::BROADCAST).unwrap();
        let accounts = n.khor_agent_accounts_view().unwrap();
        let expected = json!({"config":config,"accounts":accounts,"run":null,
            "data":if action == "catalog" {Some(khor_node::khor_agent::providers())} else {None}});
        let api_root = if alternate_root {
            root.join("unopened-api-root")
        } else {
            n.root().to_owned()
        };
        let held = gate(&n);
        let answer = khor_gui_core::api::answer_on(
            rt.handle(),
            &api_root,
            Some(&n),
            "khor_agent",
            json!({"machine":"","action":action,"payload":{}}),
        );
        let value = answer
            .as_ref()
            .ok()
            .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok());
        let matched = value.as_ref() == Some(&expected);
        let alternate_untouched = !alternate_root || !api_root.exists();
        let identity_unchanged = fs::read(n.root().join(".khor/identity.key")).unwrap() == identity;
        let fence_held = Node::try_open(n.root().to_owned()).is_err();
        observe(
            root,
            json!({"case":name,"action":action,"alternateRoot":alternate_root,
            "actualAnswer":answer,"actualParsed":value,"expectedOriginalNode":expected,
            "originalBackendMatched":matched,"alternateRootUntouched":alternate_untouched,
            "identityBytesUnchanged":identity_unchanged,"constructorFenceHeld":fence_held,
            "endpointAbsent":!n.root().join(".khor/endpoint.json").exists(),
            "providerExecutionOrRealAcpQualified":false}),
        );
        drop(held);
        assert!(
            matched && alternate_untouched && identity_unchanged && fence_held,
            "supplied Arc agent read used another constructor/root"
        );
    });
}
#[test]
fn supplied_arc_catalog_keeps_original_fields_under_the_constructor_fence() {
    run(
        "supplied_arc_catalog_keeps_original_fields_under_the_constructor_fence",
        "catalog",
        false,
    );
}
#[test]
fn supplied_arc_local_read_keeps_original_fields_under_the_constructor_fence() {
    run(
        "supplied_arc_local_read_keeps_original_fields_under_the_constructor_fence",
        "read",
        false,
    );
}
#[test]
fn supplied_arc_catalog_never_initializes_an_unrelated_api_root() {
    run(
        "supplied_arc_catalog_never_initializes_an_unrelated_api_root",
        "catalog",
        true,
    );
}

#[test]
fn foreground_agent_catalog_uses_the_ready_node_and_refuses_after_finish() {
    let name = "foreground_agent_catalog_uses_the_ready_node_and_refuses_after_finish";
    isolated(name, |root| {
        let rt = runtime();
        let n = node(root);
        let (client, startup) = khor_gui_core::client::Client::starting(n.root().to_owned());
        startup.ready(&n).unwrap();
        let expected = json!({
            "data": khor_node::khor_agent::providers(),
            "config": n.khor_agent_config_in(khor_node::wide::BROADCAST).unwrap(),
            "accounts": n.khor_agent_accounts_view().unwrap(),
            "run": null
        });
        let _gate = gate(&n);
        let actual = rt
            .block_on(client.khor_agent("", "catalog", &json!({})))
            .and_then(|view| serde_json::to_value(view).map_err(|err| err.to_string()));
        startup.finished(Ok(()));
        let stopped = rt
            .block_on(client.khor_agent("", "catalog", &json!({})))
            .unwrap_err();
        observe(
            root,
            json!({"case":name,"actual":actual,"expected":expected,"stopped":stopped}),
        );
        assert_eq!(actual.unwrap(), expected);
        assert_eq!(stopped, khor_catalog::msg::app_node_stopped());
    });
}

#[test]
fn supplied_agent_file_uses_its_own_root_and_deduplicates_the_receipt() {
    let name = "supplied_agent_file_uses_its_own_root_and_deduplicates_the_receipt";
    isolated(name, |root| {
        let rt = runtime();
        let n = node(root);
        let api_root = root.join("unrelated");
        let src = root.join("sample.txt");
        fs::write(&src, b"foreground attachment").unwrap();
        let (digest, size) = khor_node::transfer::digest_file(&src).unwrap();
        let destination = n.root().join("khor-drop/sample.txt");
        let request = json!({"action":"put_paths","machine":"",
            "payload":{"paths":[src],"into":""}});
        let send = || {
            khor_gui_core::api::answer_on(
                rt.handle(),
                &api_root,
                Some(&n),
                "khor_agent",
                request.clone(),
            )
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).map_err(|e| e.to_string()))
        };
        let _gate = gate(&n);
        let first = send();
        let second = send();
        let receipt = khor_node::road::receipt(n.root(), &digest);
        let correct = receipt
            .as_ref()
            .is_some_and(|r| r.path == destination && r.from == n.device_str() && r.size == size);
        observe(
            root,
            json!({"case":name, "first":first,"second":second,
            "receiptMatches":correct,"alternateRootUntouched":!api_root.exists()}),
        );
        assert_eq!(first.as_ref().unwrap()["data"], json!([destination]));
        assert_eq!(first, second);
        assert!(correct && !api_root.exists());
        assert_eq!(fs::read(&destination).unwrap(), fs::read(src).unwrap());
        assert_eq!(
            fs::read_dir(destination.parent().unwrap()).unwrap().count(),
            1
        );
    });
}

#[test]
fn served_agent_stop_reaches_its_own_handler_under_the_constructor_fence() {
    let name = "served_agent_stop_reaches_its_own_handler_under_the_constructor_fence";
    isolated(name, |root| {
        let rt = runtime();
        let n = Arc::try_unwrap(node(root)).ok().unwrap();
        let store = n.root().to_owned();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let task = rt.spawn(async move {
            Box::pin(n.serve_resumable_with_ready(
                None::<fn(&Arc<Node>) -> khor_node::face::WebStatus>,
                move |node| {
                    let _ = tx.send(node.clone());
                },
            ))
            .await
        });
        let n = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), rx)
                .await
                .unwrap()
                .unwrap()
        });
        let lock = gate(&n);
        let result = khor_gui_core::api::answer_on(
            rt.handle(),
            &store,
            Some(&n),
            "khor_agent",
            json!({"machine":n.device_str(),"action":"stop","payload":{"run":"absent-fixture-run"}}),
        );
        drop(lock);
        let closed = rt.block_on(khor_node::link::stop_serving(&store)).unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), task)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        });
        observe(
            root,
            json!({"case":name,"response":result,"cleanClose":closed == khor_node::khor_agent::RuntimeClose::Closed}),
        );
        assert_eq!(result.unwrap_err(), khor_catalog::msg::agent_not_running());
        assert_eq!(closed, khor_node::khor_agent::RuntimeClose::Closed);
    });
}

const DESKTOP_RESIDENT: &str = "KHOR_TEST_DESKTOP_AGENT_RESIDENT";

/// The packaged desktop passes only a root to its client. Run the ready
/// Node in a different OS process so no process-local Arc can satisfy it.
fn external(name: &str, action: &str) {
    isolated(name, |root| {
        let rt = runtime();
        let store = root.join("store");
        let ready = root.join("desktop-resident.json");
        if std::env::var_os(DESKTOP_RESIDENT).is_some() {
            let n = Arc::try_unwrap(node(root)).ok().unwrap();
            let serve = rt.spawn(Box::pin(n.serve_resumable_with_ready(
                None::<fn(&Arc<Node>) -> khor_node::face::WebStatus>,
                move |n| {
                    let data = json!({"pid":std::process::id(),"device":n.device_str(),"channel":n.name(),
                        "config":n.khor_agent_config_in(khor_node::wide::BROADCAST).unwrap(),
                        "accounts":n.khor_agent_accounts_view().unwrap()});
                    let tmp = ready.with_extension("tmp");
                    fs::write(&tmp, data.to_string()).unwrap();
                    fs::rename(tmp, ready).unwrap();
                },
            )));
            // stop_serving addresses an in-process owner. Ask the process that
            // actually owns this Node to close it, then wait for its serve.
            let mut stop = String::new();
            std::io::stdin().read_line(&mut stop).unwrap();
            assert_eq!(stop, "stop\n");
            let closed = rt.block_on(khor_node::link::stop_serving(&store)).unwrap();
            rt.block_on(async { tokio::time::timeout(Duration::from_secs(15), serve).await })
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(closed, khor_node::khor_agent::RuntimeClose::Closed);
            fs::write(
                root.join("desktop-stopped.json"),
                json!({"pid":std::process::id(),"closed":true}).to_string(),
            )
            .unwrap();
            return;
        }

        struct Resident(std::process::Child);
        impl Drop for Resident {
            fn drop(&mut self) {
                if self.0.try_wait().ok().flatten().is_none() {
                    let _ = self.0.kill();
                    let _ = self.0.wait();
                }
            }
        }
        let mut resident = Resident(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--test-threads=1"])
                .env(DESKTOP_RESIDENT, "1")
                .stdin(std::process::Stdio::piped())
                .stdout(fs::File::create(root.join("resident.stdout.log")).unwrap())
                .stderr(fs::File::create(root.join("resident.stderr.log")).unwrap())
                .spawn()
                .unwrap(),
        );
        let by = Instant::now() + Duration::from_secs(15);
        while !ready.exists() {
            assert!(
                Instant::now() < by && resident.0.try_wait().unwrap().is_none(),
                "resident did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let info: serde_json::Value = serde_json::from_slice(&fs::read(&ready).unwrap()).unwrap();
        assert_eq!(info["pid"], json!(resident.0.id()));
        let (client, startup) = khor_gui_core::client::Client::starting(store.clone());
        startup.external_ready();
        let fence = fs::File::options()
            .read(true)
            .write(true)
            .open(store.join(".khor/trust-mutation/gate"))
            .unwrap();
        let lock_by = Instant::now() + Duration::from_secs(5);
        loop {
            match fence.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < lock_by => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("could not acquire the constructor fence: {e:?}"),
            }
        }
        assert!(Node::try_open(store.clone()).is_err());
        let source = root.join("desktop.txt");
        fs::write(&source, b"external desktop agent attachment").unwrap();
        let payload = match action {
            "put_paths" => json!({"paths":[source],"into":""}),
            "stop" => json!({"run":"absent-desktop-fixture-run"}),
            _ => json!({}),
        };
        let machine = if action == "stop" {
            info["device"].as_str().unwrap()
        } else {
            ""
        };
        let invoke = || {
            if action.starts_with("card-") {
                let channel = if action == "card-local-named" {
                    info["channel"].as_str().unwrap()
                } else {
                    ""
                };
                let path = if action == "card-missing-directory" {
                    root.join("missing-directory").display().to_string()
                } else {
                    String::new()
                };
                return rt
                    .block_on(client.open_term_on(channel, "local card", &path, None, None))
                    .map(serde_json::Value::String);
            }
            rt.block_on(client.khor_agent(machine, action, &payload))
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        };
        let first = invoke();
        let matched = match action {
            "card-local-empty" | "card-local-named" => {
                first.as_ref().err()
                    == Some(&khor_catalog::msg::machine_cannot_host(
                        info["channel"].as_str().unwrap(),
                    ))
            }
            "card-missing-directory" => {
                first.as_ref().err()
                    == Some(&khor_catalog::msg::no_such_dir(
                        root.join("missing-directory").display().to_string(),
                    ))
            }

            "catalog" | "read" => {
                first.as_ref().ok()
                    == Some(&json!({
                        "data":(action=="catalog").then(khor_node::khor_agent::providers),
                        "config":info["config"],"accounts":info["accounts"],"run":null
                    }))
            }
            "stop" => first
                .as_ref()
                .err()
                .is_some_and(|s| s == khor_catalog::msg::agent_not_running()),
            "put_paths" => {
                let landed = store.join("khor-drop/desktop.txt");
                let (digest, size) = khor_node::transfer::digest_file(&source).unwrap();
                let receipt = khor_node::road::receipt(&store, &digest);
                let again = invoke();
                first
                    .as_ref()
                    .ok()
                    .is_some_and(|v| v["data"] == json!([landed]))
                    && again == first
                    && fs::read(&landed).ok().as_deref()
                        == Some(b"external desktop agent attachment".as_slice())
                    && receipt.is_some_and(|r| {
                        r.path == landed
                            && r.from == info["device"].as_str().unwrap()
                            && r.size == size
                    })
            }
            _ => unreachable!(),
        };
        let remained = resident.0.try_wait().unwrap().is_none();
        drop(fence);
        std::io::Write::write_all(&mut resident.0.stdin.take().unwrap(), b"stop\n").unwrap();
        let by = Instant::now() + Duration::from_secs(20);
        let exit = loop {
            if let Some(exit) = resident.0.try_wait().unwrap() {
                break Some(exit);
            }
            if Instant::now() >= by {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let close_receipt = fs::read(root.join("desktop-stopped.json"))
            .ok()
            .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok());
        let finished = close_receipt == Some(json!({"pid":resident.0.id(),"closed":true}))
            && exit.is_some_and(|s| s.success());
        observe(
            root,
            json!({"case":name,"residentPid":resident.0.id(),"clientPid":std::process::id(),
            "residentStillAliveAfterRequest":remained,"matched":matched,"response":first,
            "cleanClose":finished}),
        );
        assert!(matched && remained && finished);
    });
}
#[test]
fn desktop_agent_catalog_uses_the_independent_resident() {
    external(
        "desktop_agent_catalog_uses_the_independent_resident",
        "catalog",
    )
}
#[test]
fn desktop_agent_default_read_uses_the_independent_resident() {
    external(
        "desktop_agent_default_read_uses_the_independent_resident",
        "read",
    )
}
#[test]
fn desktop_agent_file_receipt_belongs_to_the_independent_resident() {
    external(
        "desktop_agent_file_receipt_belongs_to_the_independent_resident",
        "put_paths",
    )
}
#[test]
fn desktop_agent_stop_returns_the_independent_residents_business_error() {
    external(
        "desktop_agent_stop_returns_the_independent_residents_business_error",
        "stop",
    )
}

fn connected_client(store: &Path) -> khor_gui_core::client::Client {
    let (client, startup) = khor_gui_core::client::Client::starting(store.to_owned());
    startup.external_ready();
    client
}

#[test]
fn departed_resident_does_not_initialize_a_store_or_claim_a_write() {
    let case = "departed_resident_does_not_initialize_a_store_or_claim_a_write";
    isolated(case, |root| {
        let store = root.join("absent");
        let client = connected_client(&store);
        let rt = runtime();
        let mut errors = Vec::new();
        for (action, args) in [
            ("catalog", json!({})),
            ("put_paths", json!({"paths":[]})),
            ("manage", json!({"operation":"acp_open"})),
        ] {
            errors.push(
                rt.block_on(client.khor_agent("", action, &args))
                    .unwrap_err(),
            );
        }
        observe(
            root,
            json!({"case":case, "errors":errors, "storeCreated":store.exists()}),
        );
        assert!(
            errors
                .iter()
                .all(|e| e == khor_catalog::msg::app_node_stopped())
        );
        assert!(!store.exists());
    });
}

fn publish_fixture(store: &Path, listener: &std::net::TcpListener, capable: bool) {
    let mut record = json!({"id":"desktop-agent-fixture","addrs":[],"pid":std::process::id(),
        "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"test-only-agent","ipc_max_version":2});
    if capable {
        record["face_agent_view"] = json!(true);
    }
    fs::write(store.join(".khor/endpoint.json"), record.to_string()).unwrap();
}

#[test]
fn desktop_catalog_accepts_the_previous_resident_capabilities() {
    let case = "desktop_catalog_accepts_the_previous_resident_capabilities";
    isolated(case, |root| {
        let n = node(root);
        let store = n.root().to_owned();
        let expected = json!({"data":khor_node::khor_agent::providers(),
            "config":n.khor_agent_config_in(khor_node::wide::BROADCAST).unwrap(),
            "accounts":n.khor_agent_accounts_view().unwrap(),"run":null});
        drop(n);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        publish_fixture(&store, &listener, false);
        let response =
            runtime().block_on(connected_client(&store).khor_agent("", "catalog", &json!({})));
        let matched = response.ok().and_then(|v| serde_json::to_value(v).ok()) == Some(expected);
        let idle = listener.accept().unwrap_err().kind() == std::io::ErrorKind::WouldBlock;
        observe(
            root,
            json!({"case":case,"originalFields":matched,"unknownOpUnsent":idle}),
        );
        assert!(matched && idle);
    });
}

fn streamed_desktop_reply(case: &str, large: bool) {
    use khor_node::ipc::{Handoff, Op, Reply};
    use std::io::{Read, Write};
    isolated(case, |root| {
        let store = root.join("store");
        private(&store);
        private(&store.join(".khor"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        publish_fixture(&store, &listener, true);
        let size = khor_node::proto::MAX_FRAME + 513;
        let (action, payload) = if large {
            ("history", json!({"run":"fixture-history"}))
        } else {
            ("put_paths", json!({"paths":["fixture-file"],"into":""}))
        };
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut header = [0u8; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(count > 0 && count < 16384);
            let mut frame = vec![0; count];
            stream.read_exact(&mut frame).unwrap();
            let handoff = khor_node::proto::decode::<Handoff>(&frame).unwrap();
            assert_eq!(handoff.cookie, "test-only-agent");
            let Op::FaceAgent { request } = handoff.op else {
                panic!("unexpected desktop request")
            };
            assert_eq!(request.action, action);
            if large {
                let view = khor_node::face_agent::KhorAgentView {
                    data: Some(json!({"text":"x".repeat(size)})),
                    config: None,
                    accounts: vec![],
                    run: None,
                };
                let body = khor_node::proto::encode(&Reply::FaceAgentView { view }).unwrap();
                stream.write_all(b"\xffKHORAGT1").unwrap();
                for chunk in body.chunks(65536) {
                    stream
                        .write_all(&(chunk.len() as u32).to_be_bytes())
                        .unwrap();
                    stream.write_all(chunk).unwrap();
                }
                stream.write_all(&0u32.to_be_bytes()).unwrap();
            }
            drop(stream);
            listener
        });
        let response =
            runtime().block_on(connected_client(&store).khor_agent("fixture", action, &payload));
        let listener = worker.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        let once = listener.accept().unwrap_err().kind() == std::io::ErrorKind::WouldBlock;
        let received = response
            .as_ref()
            .ok()
            .and_then(|v| v.data.as_ref()?.get("text")?.as_str());
        let good = if large {
            received.is_some_and(|text| text.len() == size && text.bytes().all(|b| b == b'x'))
        } else {
            response.as_ref().err().is_some_and(|e| {
                let marker = khor_catalog::msg::file_edit_unconfirmed("fixture-detail");
                let prefix = marker.split("fixture-detail").next().unwrap();
                !prefix.is_empty() && e.starts_with(prefix)
            })
        };
        let local = store.join(".khor/identity.key").exists();
        observe(
            root,
            json!({"case":case,"receivedBytes":received.map(str::len),"error":response.as_ref().err(),"once":once,"createdIdentity":local}),
        );
        assert!(good && once && !local);
    });
}

#[test]
fn desktop_history_preserves_a_reply_larger_than_one_frame() {
    streamed_desktop_reply(
        "desktop_history_preserves_a_reply_larger_than_one_frame",
        true,
    );
}

#[test]
fn interrupted_desktop_attachment_ack_is_unconfirmed_and_sent_once() {
    streamed_desktop_reply(
        "interrupted_desktop_attachment_ack_is_unconfirmed_and_sent_once",
        false,
    );
}

#[test]
fn desktop_machine_card_targets_its_local_owner_by_blank() {
    external(
        "desktop_machine_card_targets_its_local_owner_by_blank",
        "card-local-empty",
    );
}

#[test]
fn desktop_machine_card_targets_its_local_owner_by_channel() {
    external(
        "desktop_machine_card_targets_its_local_owner_by_channel",
        "card-local-named",
    );
}

#[test]
fn desktop_machine_card_keeps_the_local_directory_error() {
    external(
        "desktop_machine_card_keeps_the_local_directory_error",
        "card-missing-directory",
    );
}
