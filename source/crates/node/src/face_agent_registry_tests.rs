use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{fs, io::Write, time::Duration};

#[path = "agent_runtime_test_util.rs"]
mod util;

fn known() -> &'static str {
    crate::agent_registry::KNOWN
        .iter()
        .find(|entry| entry.argv.is_some() && !Node::RESERVED_AGENT_NAMES.contains(&entry.id))
        .unwrap()
        .id
}
fn save(node: &Node, name: &str, answer: &AgentAnswer) {
    let loaded = node.agents_loaded().unwrap();
    loaded.doc.set_seen(name, answer).unwrap();
    let mut store = loaded.store;
    store.flush(&loaded.doc).unwrap();
}
fn seen(rt: &tokio::runtime::Runtime, node: &Arc<Node>, name: &str) -> Option<AgentAnswer> {
    rt.block_on(resident(node.clone(), Request::Seen { name: name.into() }))
        .unwrap()
        .seen()
        .unwrap()
}

#[test]
fn the_actual_owner_keeps_known_registration_and_all_four_recorded_answer_states() {
    assert_eq!(crate::proto::encode(&ipc::Op::Hops).unwrap(), b"\xa4Hops");
    let rt = runtime("registry-actual-owner", 2);
    let (root, node, server) = util::serve(&rt);
    let publication = fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    fs::remove_file(root.path().join(".khor/endpoint.json")).unwrap();
    let id = known();
    let original = node.known_argv(id).unwrap();
    rt.block_on(resident(
        node.clone(),
        Request::RegisterKnown { id: id.into() },
    ))
    .unwrap()
    .registered()
    .unwrap();
    assert_eq!(
        node.agent(id).unwrap().unwrap(),
        crate::AgentSpec::from_argv(&original).unwrap()
    );
    assert_eq!(seen(&rt, &node, id), None);
    for answer in [
        AgentAnswer::Cannot { home: None },
        AgentAnswer::Sessions {
            home: Some(node.device().0),
            rows: vec![],
        },
        AgentAnswer::Sessions {
            home: None,
            rows: vec![crate::AgentSeen {
                id: "opaque native/id".into(),
                cwd: "/original/provider/cwd".into(),
                title: None,
                updated_at: Some("original-provider-time".into()),
            }],
        },
    ] {
        save(&node, id, &answer);
        assert_eq!(seen(&rt, &node, id), Some(answer));
    }
    assert!(!root.path().join("methods.jsonl").exists());
    assert!(!root.path().join(".khor/import-actions").exists());
    fs::write(root.path().join(".khor/endpoint.json"), publication).unwrap();
    close(&rt, root.path(), server);
    drop(node);
    assert!(
        Node::open(root.path().to_owned())
            .unwrap()
            .agent(id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn legacy_resume_uses_the_original_provider_qualified_opaque_id_cwd_and_home() {
    let rt = runtime("registry-native-resume", 2);
    let (root, node, server) = util::serve(&rt);
    let native = "tui/looks-like-a-khor-row/opaque native id";
    // Resolve a real program so the original missing-cwd refusal is reached.
    // The nonexistent directory must prevent this test image from launching.
    let program = std::env::current_exe().unwrap().display().to_string();
    for provider in ["original-provider-a", "original-provider-b"] {
        node.register_agent(provider, &[program.clone()]).unwrap();
        let cwd = root.path().join(provider).join("missing-original-cwd");
        save(
            &node,
            provider,
            &AgentAnswer::Sessions {
                home: Some(node.device().0),
                rows: vec![crate::AgentSeen {
                    id: native.into(),
                    cwd: cwd.display().to_string(),
                    title: Some("original native title".into()),
                    updated_at: None,
                }],
            },
        );
        let why = rt
            .block_on(resident(
                node.clone(),
                Request::Resume {
                    agent: provider.into(),
                    session: native.into(),
                },
            ))
            .unwrap_err();
        assert_eq!(why, msg::no_such_dir(cwd.display().to_string()));
        save(
            &node,
            provider,
            &AgentAnswer::Sessions {
                home: Some([71; 32]),
                rows: vec![crate::AgentSeen {
                    id: native.into(),
                    cwd: cwd.display().to_string(),
                    title: None,
                    updated_at: None,
                }],
            },
        );
        assert_eq!(
            rt.block_on(resident(
                node.clone(),
                Request::Resume {
                    agent: provider.into(),
                    session: native.into()
                }
            ))
            .unwrap_err(),
            msg::resume_unknown_session(native, provider)
        );
    }
    assert!(!root.path().join(".khor/import-actions").exists());
    assert!(!root.path().join(".khor/agent-opened").exists());
    close(&rt, root.path(), server);
}

#[test]
fn a_real_authenticated_resident_stream_returns_the_complete_answer_beyond_the_old_frame_limit() {
    let rt = runtime("registry-full-stream", 2);
    let (root, node, server) = util::serve(&rt);
    let name = "complete-original-answer";
    node.register_agent(name, &["must-never-launch".into()])
        .unwrap();
    let answer = AgentAnswer::Sessions {
        home: Some(node.device().0),
        rows: vec![crate::AgentSeen {
            id: "opaque/native/session".into(),
            cwd: root.path().display().to_string(),
            title: Some("x".repeat(crate::proto::MAX_FRAME + 64 * 1024)),
            updated_at: None,
        }],
    };
    assert!(crate::proto::encode(&answer).unwrap().len() > crate::proto::MAX_FRAME);
    save(&node, name, &answer);
    let actual = rt
        .block_on(on_resident(
            root.path(),
            Request::Seen { name: name.into() },
        ))
        .unwrap()
        .unwrap()
        .seen()
        .unwrap();
    assert_eq!(actual, Some(answer));
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert!(!node.current_ears().unwrap().is_closed());
    close(&rt, root.path(), server);
    eprintln!(
        "REGISTRY_FULL_STREAM actual_authenticated_resident=true original_answer_beyond_frame_limit=true no_truncation_or_cold_constructor=true generation_and_stream_seats_released=true"
    );
}

struct Fifo {
    file: Option<fs::File>,
}
impl Fifo {
    fn new(path: &Path) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        assert!(
            std::process::Command::new("mkfifo")
                .arg(path)
                .status()
                .unwrap()
                .success()
        );
        Self {
            file: Some(
                fs::File::options()
                    .read(true)
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(path)
                    .unwrap(),
            ),
        }
    }
    fn release(&mut self) {
        if let Some(mut file) = self.file.take() {
            file.write_all(b"release original session/list").unwrap();
        }
    }
}
impl Drop for Fifo {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn an_admitted_real_legacy_provider_ask_finishes_and_flushes_after_the_callers_runtime_ends() {
    let rt = runtime("registry-provider-owner", 1);
    let caller = runtime("registry-provider-caller", 1);
    let (root, node, server) = util::serve(&rt);
    let executable =
        std::env::var("KHOR_TEST_IMPORT_STUB").expect("same-source private ACP fixture required");
    node.register_agent(
        "original-provider",
        &[
            executable,
            "wait-list".into(),
            root.path().display().to_string(),
        ],
    )
    .unwrap();
    let mut fifo = Fifo::new(&root.path().join("catalog-release"));
    let owned = node.clone();
    let request = caller.spawn(resident(
        owned,
        Request::Ask {
            name: "original-provider".into(),
        },
    ));
    until(|| root.path().join("catalog-entered").is_file());
    let child = fs::read_to_string(root.path().join("catalog-entered")).unwrap();
    assert!(Path::new(&format!("/proc/{}", child.trim())).exists());
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(seen(&rt, &node, "original-provider"), None);
    fifo.release();
    until(|| {
        node.agent_seen("original-provider").unwrap().is_some()
            && crate::khor_agent::runtime::idle(root.path())
    });
    let Some(AgentAnswer::Sessions { home, rows }) = node.agent_seen("original-provider").unwrap()
    else {
        panic!("original provider list was not recorded")
    };
    assert_eq!(home, Some(node.device().0));
    assert!(
        rows.iter()
            .any(|row| row.id == "original-a" && row.cwd == root.path().display().to_string())
    );
    let methods: Vec<serde_json::Value> = fs::read_to_string(root.path().join("methods.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        methods
            .iter()
            .filter(|row| row["method"] == "initialize")
            .count(),
        1
    );
    assert!(methods.iter().any(|row| row["method"] == "session/list"));
    assert!(
        methods
            .iter()
            .all(|row| row["method"] == "initialize" || row["method"] == "session/list")
    );
    close(&rt, root.path(), server);
    drop(node);
    assert!(
        Node::open(root.path().to_owned())
            .unwrap()
            .agent_seen("original-provider")
            .unwrap()
            .is_some()
    );
    eprintln!(
        "REGISTRY_PROVIDER actual_original_session_list=true actual_fixture_child=true caller_runtime_ended=true node_and_generation_retained=true original_agents_store_flushed=true no_fork_or_load_or_replay=true"
    );
}

#[test]
fn an_explicit_unserved_supplied_node_keeps_the_original_wait_beyond_five_seconds() {
    let rt = runtime("registry-explicit-cold", 1);
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let node = Arc::new(
        Node::open_hosting(root.path().to_owned(), "explicit-cold-registry", false).unwrap(),
    );
    let (send, receive) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let held = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = receive.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let supplied = node.clone();
    let caller_root = other.path().to_owned();
    let request = rt.spawn(async move {
        on(
            &caller_root,
            Some(&supplied),
            Request::Seen {
                name: "never-asked".into(),
            },
        )
        .await
    });
    std::thread::sleep(Duration::from_millis(5300));
    let waited = !request.is_finished();
    send.send(()).unwrap();
    rt.block_on(held).unwrap();
    assert_eq!(
        rt.block_on(async { tokio::time::timeout(Duration::from_secs(5), request).await })
            .unwrap()
            .unwrap()
            .unwrap()
            .seen()
            .unwrap(),
        None
    );
    assert!(waited);
    assert!(!other.path().join(".khor").exists());
}

#[test]
fn wrong_cookie_is_refused_before_any_known_provider_registration() {
    let rt = runtime("registry-cookie-owner", 2);
    let (root, node, server) = util::serve(&rt);
    let publication: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let id = known();
    let before = node.agent(id).unwrap();
    let reply = rt
        .block_on(ipc::call_target_async(
            ipc::Target {
                port: publication["ipc_port"].as_u64().unwrap() as u16,
                cookie: "fixture-wrong-registry-cookie".into(),
                max_version: ipc::lease::VERSION,
            },
            ipc::Op::FaceAgentRegistry {
                request: Request::RegisterKnown { id: id.into() },
            },
            || async { None },
        ))
        .unwrap();
    assert!(matches!(reply, ipc::Reply::Refused { .. }));
    assert_eq!(node.agent(id).unwrap(), before);
    close(&rt, root.path(), server);
}

#[test]
fn a_decodable_reply_without_its_terminator_or_with_trailing_bytes_never_looks_complete() {
    use std::io::Read;
    let rt = runtime("registry-incomplete-stream", 2);
    for trailing in [false, true] {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let by = std::time::Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            std::time::Instant::now() < by,
                            "registry request was not delivered"
                        );
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("registry listener: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header[..9], b"\xffKHORIPC2");
            let size = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(size < 64 * 1024);
            let mut bytes = vec![0; size];
            stream.read_exact(&mut bytes).unwrap();
            let request: ipc::Handoff = crate::proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "fixture-only-incomplete-registry");
            assert!(matches!(
                request.op,
                ipc::Op::FaceAgentRegistry {
                    request: Request::Seen { .. }
                }
            ));
            let reply = ipc::Reply::FaceAgentRegistry {
                reply: Reply::Seen { answer: None },
            };
            let data = rmp_serde::to_vec_named(&reply).unwrap();
            stream.write_all(ipc::reply_stream::REGISTRY).unwrap();
            stream
                .write_all(&(data.len() as u32).to_be_bytes())
                .unwrap();
            stream.write_all(&data).unwrap();
            if trailing {
                stream.write_all(&0u32.to_be_bytes()).unwrap();
                stream.write_all(b"unexpected trailing frame").unwrap();
            }
        });
        assert!(
            rt.block_on(ipc::call_target_async(
                ipc::Target {
                    port,
                    cookie: "fixture-only-incomplete-registry".into(),
                    max_version: ipc::lease::VERSION
                },
                ipc::Op::FaceAgentRegistry {
                    request: Request::Seen {
                        name: "never-asked".into()
                    }
                },
                || async { None }
            ))
            .is_err()
        );
        worker.join().unwrap();
    }
}
