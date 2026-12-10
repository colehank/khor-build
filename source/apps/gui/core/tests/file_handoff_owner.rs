//! Original whole-file handoffs keep the supplied owner and the caller's cache.
#![cfg(not(any(target_os = "android", target_os = "ios")))]
use khor_node::Node;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

fn isolated(body: impl FnOnce(&Path)) {
    let case = std::thread::current().name().unwrap().to_owned();
    if std::env::var("KHOR_HANDOFF_OWNER_CHILD").ok().as_deref() == Some(case.as_str()) {
        let root = PathBuf::from(std::env::var_os("KHOR_HANDOFF_OWNER_ROOT").unwrap());
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("khor-handoff-owner-")
        );
        assert_eq!(std::env::home_dir().unwrap(), root.join("home"));
        body(&root);
        return;
    }
    let root = std::env::temp_dir().join(format!(
        "khor-handoff-owner-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["home", "tmp", "runtime"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &case, "--nocapture", "--test-threads=1"])
        .env("KHOR_HANDOFF_OWNER_CHILD", &case)
        .env("KHOR_HANDOFF_OWNER_ROOT", &root)
        .env("HOME", root.join("home"))
        .env("TMPDIR", root.join("tmp"))
        .env("KHOR_HOME", root.join("home/.khor"))
        .env("KHOR_RUNTIME_DIR", root.join("runtime"))
        .env_remove("RUST_MIN_STACK")
        .env_remove("TOKIO_WORKER_THREADS")
        .env_remove("KHOR_SESSION")
        .output()
        .unwrap();
    fs::write(root.join("child.stdout.log"), &output.stdout).unwrap();
    fs::write(root.join("child.stderr.log"), &output.stderr).unwrap();
    fs::write(
        root.join("child-result.json"),
        json!({"case":case,"exit":output.status.code(),"success":output.status.success()})
            .to_string(),
    )
    .unwrap();
    eprintln!("retained handoff owner fixture: {}", root.display());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn store(root: &Path, name: &str) -> PathBuf {
    let p = root.join(name);
    fs::create_dir(&p).unwrap();
    fs::create_dir(p.join(".khor")).unwrap();
    fs::write(
        p.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    p
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn original(root: &Path) -> (PathBuf, Vec<u8>) {
    let p = root.join("完整 原始🙂.bin");
    let bytes = "whole original 中🙂\0".repeat(65536).into_bytes();
    fs::write(&p, &bytes).unwrap();
    (p, bytes)
}
fn wait(root: &Path, id: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let state =
            serde_json::to_value(khor_gui_core::file_handoff::state(root, id).unwrap()).unwrap();
        if state["ready"] == true || state["error"].is_string() || Instant::now() >= end {
            return state;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn provided(root: &Path, other_root: bool) {
    let actual = store(root, "actual");
    let caller = if other_root {
        store(root, "caller")
    } else {
        actual.clone()
    };
    let rt = runtime();
    let node = Arc::new(Node::open_hosting(actual.clone(), "handoff-actual-owner", false).unwrap());
    let before = Arc::strong_count(&node);
    let identity = fs::read(actual.join(".khor/identity.key")).unwrap();
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(actual.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(actual.clone()).is_err());
    let (path, bytes) = original(root);
    let id = "original-handoff";
    khor_gui_core::api::answer_on(
        rt.handle(),
        &caller,
        Some(&node),
        "file_handoff_start",
        json!({"id":id,"machine":node.name(),"path":path}),
    )
    .unwrap();
    let state = wait(&caller, id);
    let ready = khor_gui_core::file_handoff::ready_path(&caller, id);
    let copied = ready.as_ref().is_ok_and(|p| fs::read(p).unwrap() == bytes);
    let end = Instant::now() + Duration::from_secs(2);
    while Arc::strong_count(&node) != before && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    let actual_identity_kept = fs::read(actual.join(".khor/identity.key")).unwrap() == identity;
    let no_other_identity = !other_root || !caller.join(".khor/identity.key").exists();
    let observation = json!({"otherRoot":other_root,"state":state,"readyPath":ready,"actualOriginalBytesCopied":copied,"actualIdentityKept":actual_identity_kept,"callerDidNotInitializeIdentity":no_other_identity,"actualNodeArcReleasedAfterWork":Arc::strong_count(&node)==before,"actualNodeNonhosting":!node.hosts(),"noActualEndpoint":!actual.join(".khor/endpoint.json").exists()});
    fs::write(root.join("observed.json"), observation.to_string()).unwrap();
    drop(gate);
    assert!(
        copied
            && actual_identity_kept
            && no_other_identity
            && observation["actualNodeArcReleasedAfterWork"] == true,
        "{observation}"
    );
    assert!(
        state["ready"] == true
            && state["moved"] == bytes.len() as u64
            && state["total"] == bytes.len() as u64
    );
}
#[test]
fn original_api_handoff_reuses_its_supplied_nonhosting_arc_without_an_endpoint() {
    isolated(|root| provided(root, false));
}
#[test]
fn original_api_handoff_reads_the_actual_arc_but_keeps_the_callers_job_and_cache() {
    isolated(|root| provided(root, true));
}
#[test]
fn root_only_handoff_without_a_resident_keeps_its_original_complete_copy() {
    isolated(|root| {
        let caller = store(root, "standalone");
        let (path, bytes) = original(root);
        let id = "legacy-original";
        khor_gui_core::file_handoff::start(&caller, id, "", path.to_str().unwrap()).unwrap();
        let state = wait(&caller, id);
        let ready = khor_gui_core::file_handoff::ready_path(&caller, id).unwrap();
        assert_eq!(fs::read(&ready).unwrap(), bytes);
        assert_eq!(state["ready"], true);
        assert!(caller.join(".khor/identity.key").is_file());
        assert!(!caller.join(".khor/endpoint.json").exists());
        fs::write(root.join("observed.json"),json!({"state":state,"originalBytesCopied":true,"legacyCreatedIdentity":true,"readyPath":ready}).to_string()).unwrap();
    });
}

#[test]
fn foreground_handoffs_refuse_starting_and_stopped_without_constructing_a_node() {
    isolated(|root| {
        let caller = store(root, "caller");
        let (client, startup) = khor_gui_core::client::Client::starting(caller.clone());
        let starting = client.file_handoff_start("starting", "", "/not-needed");
        assert_eq!(
            starting.err().as_deref(),
            Some(khor_catalog::msg::app_node_starting())
        );
        startup.finished(Ok(()));
        let stopped = client.file_handoff_start("stopped", "", "/not-needed");
        assert_eq!(
            stopped.err().as_deref(),
            Some(khor_catalog::msg::app_node_stopped())
        );
        assert!(!caller.join(".khor/identity.key").exists());
        assert!(khor_gui_core::file_handoff::state(&caller, "starting").is_err());
        assert!(khor_gui_core::file_handoff::state(&caller, "stopped").is_err());
    });
}

#[test]
fn an_external_handoff_without_a_published_owner_never_initializes_identity() {
    isolated(|root| {
        let caller = store(root, "caller");
        let (client, startup) = khor_gui_core::client::Client::starting(caller.clone());
        startup.external_ready();
        client
            .file_handoff_start("external", "", "/not-needed")
            .unwrap();
        let state = wait(&caller, "external");
        assert_eq!(state["error"], khor_catalog::msg::app_node_stopped());
        assert_eq!(state["ready"], false);
        assert!(!caller.join(".khor/identity.key").exists());
    });
}

#[test]
fn a_published_nonhosting_node_runs_the_original_whole_file_road() {
    isolated(|root| {
        let caller = store(root, "published");
        let mut policy = khor_node::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            caller.join(".khor/relays.json"),
            json!({"version":1,"policy":policy,"relays":[]}).to_string(),
        )
        .unwrap();
        let node = Node::open_hosting(caller.clone(), "actual-published-phone", false).unwrap();
        let rt = runtime();
        let (send, receive) = tokio::sync::oneshot::channel();
        let task = rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            let published = fs::read(caller.join(".khor/endpoint.json"))
                .ok()
                .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
            if published.is_some_and(|v| {
                v["file_pull"]["progress"] == true && v["ipc_port"].as_u64().is_some_and(|p| p > 0)
            }) {
                break;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        let identity = fs::read(caller.join(".khor/identity.key")).unwrap();
        let gate = fs::File::options()
            .read(true)
            .write(true)
            .open(caller.join(".khor/trust-mutation/gate"))
            .unwrap();
        gate.try_lock().unwrap();
        assert!(Node::try_open(caller.clone()).is_err());
        let (path, bytes) = original(root);
        let (client, startup) = khor_gui_core::client::Client::starting(caller.clone());
        startup.external_ready();
        client
            .file_handoff_start("actual-road", "", path.to_str().unwrap())
            .unwrap();
        let state = wait(&caller, "actual-road");
        let ready = khor_gui_core::file_handoff::ready_path(&caller, "actual-road");
        let copied = ready.as_ref().is_ok_and(|p| fs::read(p).unwrap() == bytes);
        let kept = fs::read(caller.join(".khor/identity.key")).unwrap() == identity;
        fs::write(root.join("observed.json"),json!({"state":state,"originalBytesCopied":copied,"identityKept":kept,"nonhosting":!node.hosts(),"actualNodeDevice":node.device_str(),"selectedPid":std::process::id()}).to_string()).unwrap();
        drop(gate);
        assert_eq!(
            rt.block_on(khor_node::link::stop_serving(&caller)).unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        rt.block_on(task).unwrap().unwrap();
        assert!(copied && kept, "{state:?}");
        assert_eq!(state["moved"], bytes.len() as u64);
        assert_eq!(state["total"], bytes.len() as u64);
    });
}

async fn leased_request(stream: &mut tokio::net::TcpStream) -> khor_node::ipc::Handoff {
    use tokio::io::AsyncReadExt;
    let mut header = [0; 21];
    stream.read_exact(&mut header).await.unwrap();
    assert_eq!(&header[..9], b"\xffKHORIPC2");
    let length = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
    assert!(length > 0 && length < 65536);
    assert!(u64::from_be_bytes(header[13..].try_into().unwrap()) > 0);
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await.unwrap();
    let request: khor_node::ipc::Handoff = khor_node::proto::decode(&bytes).unwrap();
    assert_eq!(request.cookie, "private-handoff-wire-cookie");
    request
}
async fn progress_reply(stream: &mut tokio::net::TcpStream, reply: khor_node::ipc::Reply) {
    use tokio::io::AsyncWriteExt;
    let bytes = khor_node::proto::encode(&reply).unwrap();
    stream.write_u32(bytes.len() as u32).await.unwrap();
    stream.write_all(&bytes).await.unwrap();
}
fn published_wire(root: &Path, port: u16) -> PathBuf {
    let caller = store(root, "wire-caller");
    fs::write(caller.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":"private-handoff-wire-cookie","ipc_max_version":2,"face_read_version":3,"file_pull":{"name":"selected-phone","hosts":false,"progress":true}}).to_string()).unwrap();
    caller
}

#[test]
fn four_quiet_progress_jobs_are_bounded_and_cancel_close_their_caller_leases() {
    isolated(|root| {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let rt = runtime();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let caller = published_wire(root, listener.local_addr().unwrap().port());
        let (send, receive) = std::sync::mpsc::channel();
        let server = rt.spawn(async move {
            let mut handlers = tokio::task::JoinSet::new();
            for _ in 0..8 {
                let (mut stream, _) =
                    tokio::time::timeout(Duration::from_secs(5), listener.accept())
                        .await
                        .unwrap()
                        .unwrap();
                let send = send.clone();
                handlers.spawn(async move {
                    match leased_request(&mut stream).await.op {
                        khor_node::ipc::Op::StatOn { .. } => {
                            stream
                                .write_all(
                                    &khor_node::proto::encode(&khor_node::ipc::Reply::Stat {
                                        total: 1000,
                                        at_ms: 123,
                                        digest: "wire-only".into(),
                                    })
                                    .unwrap(),
                                )
                                .await
                                .unwrap();
                            stream.shutdown().await.unwrap();
                        }
                        khor_node::ipc::Op::PullProgress { machine, .. } => {
                            assert_eq!(machine, "selected-phone");
                            progress_reply(
                                &mut stream,
                                khor_node::ipc::Reply::PullProgress {
                                    moved: 7,
                                    total: 1000,
                                },
                            )
                            .await;
                            let mut byte = [0];
                            let eof = tokio::time::timeout(
                                Duration::from_secs(5),
                                stream.read(&mut byte),
                            )
                            .await
                            .unwrap()
                            .unwrap();
                            assert_eq!(eof, 0);
                            send.send(true).unwrap();
                        }
                        other => panic!("unexpected original-road control {other:?}"),
                    }
                });
            }
            while let Some(done) = handlers.join_next().await {
                done.unwrap();
            }
            assert!(
                tokio::time::timeout(Duration::from_millis(150), listener.accept())
                    .await
                    .is_err()
            );
        });
        for i in 0..4 {
            khor_gui_core::file_handoff::start(&caller, &format!("quiet-{i}"), "", "/wire-only")
                .unwrap();
        }
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let progressed = (0..4).all(|i| {
                khor_gui_core::file_handoff::state(&caller, &format!("quiet-{i}"))
                    .unwrap()
                    .moved
                    == 7
            });
            if progressed {
                break;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        let refusal =
            khor_gui_core::file_handoff::start(&caller, "over-capacity", "", "/wire-only")
                .unwrap_err();
        assert_eq!(refusal, khor_catalog::msg::storage_io_busy());
        let began = Instant::now();
        for i in 0..4 {
            khor_gui_core::file_handoff::cancel(&caller, &format!("quiet-{i}")).unwrap();
        }
        for _ in 0..4 {
            assert!(receive.recv_timeout(Duration::from_secs(1)).unwrap());
        }
        let elapsed = began.elapsed();
        rt.block_on(server).unwrap();
        assert!(elapsed < Duration::from_secs(1));
        assert!(!caller.join(".khor/identity.key").exists());
        for i in 0..4 {
            let id = format!("quiet-{i}");
            let state = khor_gui_core::file_handoff::state(&caller, &id).unwrap();
            assert!(state.cancelled && !state.ready);
            assert!(khor_gui_core::file_handoff::ready_path(&caller, &id).is_err());
        }
        fs::write(root.join("observed.json"),json!({"actualPullLeasesClosed":4,"admissionRefusedFifth":true,"cancellationMs":elapsed.as_millis(),"identityAbsent":true,"wireControlOnly":true}).to_string()).unwrap();
    });
}

fn failed_stream(root: &Path, refuse: bool, terminal_without_eof: bool) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let caller = published_wire(root, listener.local_addr().unwrap().port());
    let (send, receive) = std::sync::mpsc::channel();
    let server = rt.spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(matches!(
            leased_request(&mut stream).await.op,
            khor_node::ipc::Op::StatOn { .. }
        ));
        stream
            .write_all(
                &khor_node::proto::encode(&khor_node::ipc::Reply::Stat {
                    total: 123,
                    at_ms: 1,
                    digest: "wire-only".into(),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        drop(stream);
        let (mut stream, _) = listener.accept().await.unwrap();
        assert!(matches!(
            leased_request(&mut stream).await.op,
            khor_node::ipc::Op::PullProgress { .. }
        ));
        if refuse {
            progress_reply(
                &mut stream,
                khor_node::ipc::Reply::Refused {
                    why: "definitive original-road refusal".into(),
                },
            )
            .await;
        } else if terminal_without_eof {
            progress_reply(
                &mut stream,
                khor_node::ipc::Reply::Pulled {
                    moved: 123,
                    dest: "/unconfirmed/wire-only".into(),
                },
            )
            .await;
        } else {
            progress_reply(
                &mut stream,
                khor_node::ipc::Reply::PullProgress {
                    moved: 123,
                    total: 123,
                },
            )
            .await;
        }
        send.send(()).unwrap();
        if terminal_without_eof {
            let mut byte = [0];
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(2), stream.read(&mut byte))
                    .await
                    .unwrap()
                    .unwrap(),
                0
            );
        } else {
            stream.shutdown().await.unwrap();
        }
        drop(stream);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_err()
        );
    });
    khor_gui_core::file_handoff::start(&caller, "failed-stream", "", "/wire-only").unwrap();
    receive.recv_timeout(Duration::from_secs(5)).unwrap();
    if terminal_without_eof {
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !khor_gui_core::file_handoff::state(&caller, "failed-stream")
                .unwrap()
                .ready
        );
        khor_gui_core::file_handoff::cancel(&caller, "failed-stream").unwrap();
    }
    let state = wait(&caller, "failed-stream");
    rt.block_on(server).unwrap();
    assert!(!caller.join(".khor/identity.key").exists());
    assert!(khor_gui_core::file_handoff::ready_path(&caller, "failed-stream").is_err());
    assert_eq!(state["ready"], false);
    if refuse {
        assert_eq!(state["error"], "definitive original-road refusal");
    } else if !terminal_without_eof {
        assert!(state["error"].is_string());
    }
    fs::write(root.join("observed.json"),json!({"state":state,"refused":refuse,"terminalWithoutEof":terminal_without_eof,"identityAbsent":true,"noReplay":true,"wireControlOnly":true}).to_string()).unwrap();
}
#[test]
fn a_definitive_progress_refusal_does_not_create_identity_or_replay() {
    isolated(|root| failed_stream(root, true, false));
}
#[test]
fn progress_without_a_completion_reply_never_exposes_a_ready_original() {
    isolated(|root| failed_stream(root, false, false));
}
#[test]
fn a_completion_frame_without_eof_is_not_ready_and_still_cancels() {
    isolated(|root| failed_stream(root, false, true));
}
