//! Terminal entry points borrow the supplied Node and keep attachment fencing.
use khor_gui_core::{api, term};
use khor_node::{Node, SessionId, host, ipc, proto};
use serde_json::{Value, json};
use std::{fs, io::Write, path::PathBuf, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Fixture {
    root: PathBuf,
    node: Arc<Node>,
    id: SessionId,
    lease: String,
    stop: Option<std::sync::mpsc::Sender<()>>,
    peer: Option<std::thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-terminal-operations-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
            fs::set_permissions(root.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(
            root.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        let node = Arc::new(Node::open_hosting(root.clone(), "terminal-owner", false).unwrap());
        khor_node::config::set(&root, "lang", "en").unwrap();
        khor_node::config::apply_lang(&root);
        let id = SessionId(format!(
            "shell/{}",
            khor_node::live::clean_leaf(&format!(
                "terminal-owner-{}",
                khor_node::link::fresh_hex().unwrap()
            ))
        ));
        let live = khor_node::live::LiveKind::new(root.clone(), node.device());
        live.register(&id, "shell", "owned TCP terminal", None, None)
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let record = host::HostFile {
            port: listener.local_addr().unwrap().port(),
            cookie: "fixture-terminal-cookie".into(),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
        };
        fs::write(
            host::host_file_path(&live.dir_of(&id).unwrap()),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        let (stop, wait) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("fixture accept: {e}"),
                }
                assert!(std::time::Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let hello: host::Hello = host::read_frame(&mut stream).unwrap();
            assert_eq!(hello.cookie, "fixture-terminal-cookie");
            host::write_frame(
                &mut stream,
                &host::Welcome {
                    ok: true,
                    why: "khor-host/5".into(),
                },
            )
            .unwrap();
            assert!(matches!(
                host::read_frame::<host::ClientOp>(&mut stream).unwrap(),
                host::ClientOp::Version(5)
            ));
            stream.write_all(b"owner attachment ready\r\n").unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(120));
        });
        let lease =
            khor_gui_core::attachment_begin(&root, &id.0, khor_gui_core::AttachmentKind::Terminal)
                .unwrap();
        term::term_open(&root, &id.0, &lease, 80, 24, 0).unwrap();
        Self {
            root,
            node,
            id,
            lease,
            stop: Some(stop),
            peer: Some(peer),
        }
    }
    fn fence(&self) -> fs::File {
        let f = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        f.try_lock().unwrap();
        assert!(Node::try_open(self.root.clone()).is_err());
        f
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = term::term_leave(&self.root, &self.id.0, &self.lease);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(peer) = self.peer.take() {
            if let Err(e) = peer.join() {
                if !std::thread::panicking() {
                    std::panic::resume_unwind(e);
                }
            }
        }
        eprintln!(
            "retained terminal operation fixture: {}",
            self.root.display()
        );
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn answer(
    f: &Fixture,
    rt: &tokio::runtime::Runtime,
    method: &str,
    args: Value,
) -> Result<Value, String> {
    api::answer_on(rt.handle(), &f.root, Some(&f.node), method, args)
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
}
fn compare_supplied(method: &str) {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let expected: Result<Value, String> = match method {
        "term_ended" => rt
            .block_on(
                f.node
                    .ended_anywhere(&SessionId("shell/missing-ended".into())),
            )
            .map(|v| serde_json::to_value(v).unwrap()),
        "term_prompt" => rt
            .block_on(f.node.jump_prompt_anywhere(&f.id, true))
            .map(|_| Value::Null),
        "term_scroll" => rt
            .block_on(f.node.tmux_wheel_anywhere(&f.id, 1000))
            .map(|v| json!(v)),
        "term_pane_history" => rt
            .block_on(f.node.pane_history("", &f.id.0, None))
            .map(|v| serde_json::to_value(v).unwrap()),
        _ => unreachable!(),
    };
    let id = if method == "term_ended" {
        "shell/missing-ended"
    } else {
        &f.id.0
    };
    let actual = answer(
        &f,
        &rt,
        method,
        json!({"id":id,"lease":f.lease,"up":true,"rows":1700,"since":null}),
    );
    let kept = fs::read(f.root.join(".khor/identity.key")).unwrap() == identity;
    let observation = json!({"method":method,"expected":expected,"actual":actual,"identityKept":kept,"endpointAbsent":!f.root.join(".khor/endpoint.json").exists()});
    fs::write(f.root.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("TERMINAL_OPERATION_OWNER {observation}");
    assert_eq!(actual, expected);
    assert!(kept);
    assert!(!f.root.join(".khor/endpoint.json").exists());
}
#[test]
fn supplied_arc_ended_keeps_the_original_backend() {
    compare_supplied("term_ended");
}
#[test]
fn supplied_arc_prompt_keeps_the_original_backend() {
    compare_supplied("term_prompt");
}
#[test]
fn supplied_arc_scroll_keeps_false_and_the_original_rows_clamp() {
    compare_supplied("term_scroll");
}
#[test]
fn supplied_arc_pane_history_keeps_the_original_backend() {
    compare_supplied("term_pane_history");
}

fn pane_wire(refused: bool) {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let record=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"pane-fixture-cookie"}).to_string();
    fs::write(f.root.join(".khor/endpoint.json"), &record).unwrap();
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let id = f.id.0.clone();
    let owner = rt.spawn(async move {
        let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(2), listener.accept()).await
        else {
            return false;
        };
        let mut bytes = Vec::new();
        (&mut stream)
            .take(65536)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let h: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(h.cookie, "pane-fixture-cookie");
        match h.op {
            ipc::Op::PaneHistoryOn {
                machine,
                session,
                since,
            } => {
                assert_eq!(machine, "");
                assert_eq!(session, id);
                let a = since.unwrap();
                assert_eq!(a.pane, "%fixture");
                assert_eq!(a.size, 17);
                assert_eq!(a.tail, ["tail 资料"]);
            }
            other => panic!("wrong operation: {other:?}"),
        }
        let reply = if refused {
            ipc::Reply::Refused {
                why: "fixture pane refusal".into(),
            }
        } else {
            ipc::Reply::PaneHistory {
                history: khor_node::adaptor::tmux::PaneHistory {
                    pane: "%fixture".into(),
                    alternate: true,
                    refill: false,
                    lead: "\u{1b}[31m".into(),
                    lines: vec!["历史".into()],
                    screen: vec!["screen".into()],
                    anchor: khor_node::adaptor::tmux::HistoryAnchor {
                        pane: "%fixture".into(),
                        size: 19,
                        tail: vec!["tail".into()],
                    },
                    top: 2,
                    left: 7,
                    mouse: true,
                    window: "120x40".into(),
                },
            }
        };
        stream
            .write_all(&proto::encode(&reply).unwrap())
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        true
    });
    let actual = rt.block_on(term::pane_history(
        &f.root,
        &f.id.0,
        &f.lease,
        Some(term::PaneAnchor {
            pane: "%fixture".into(),
            size: 17,
            tail: vec!["tail 资料".into()],
        }),
    ));
    let delivered = rt.block_on(owner).unwrap();
    let matches = if refused {
        actual
            .as_ref()
            .err()
            .is_some_and(|e| e == "fixture pane refusal")
    } else {
        actual.as_ref().is_ok_and(|v| {
            v.pane == "%fixture"
                && v.alternate
                && !v.refill
                && v.mouse
                && v.top == 2
                && v.left == 7
                && v.window == "120x40"
                && v.lead == "\u{1b}[31m"
                && v.lines == ["历史"]
                && v.screen == ["screen"]
                && v.anchor.size == 19
                && v.anchor.pane == "%fixture"
                && v.anchor.tail == ["tail"]
        })
    };
    eprintln!(
        "PANE_OPERATION_OWNER {}",
        json!({"refused":refused,"delivered":delivered,"matches":matches,"error":actual.as_ref().err()})
    );
    assert!(delivered && matches);
    assert_eq!(
        fs::read(f.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
        record
    );
}
#[test]
fn pane_history_reaches_published_owner_before_constructor() {
    pane_wire(false);
}
#[test]
fn definitive_pane_refusal_does_not_try_a_new_node() {
    pane_wire(true);
}
#[test]
fn invalid_attachment_refuses_prompt_scroll_and_pane_before_node_construction() {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let busy = Node::try_open(f.root.clone()).err().unwrap();
    for method in ["term_prompt", "term_scroll", "term_pane_history"] {
        let error = answer(
            &f,
            &rt,
            method,
            json!({"id":f.id.0,"lease":"not-the-attachment-lease","up":true,"rows":1,"since":null}),
        )
        .unwrap_err();
        assert_ne!(error, busy);
        assert!(!f.root.join(".khor/endpoint.json").exists());
    }
}

async fn client_errors(
    client: &khor_gui_core::client::Client,
    id: &str,
    lease: &str,
) -> Vec<String> {
    vec![
        client.ended(id).await.unwrap_err(),
        client.prompt(id, lease, true).await.unwrap_err(),
        client.scroll(id, lease, -3).await.unwrap_err(),
        client.pane_history(id, lease, None).await.unwrap_err(),
    ]
}

#[test]
fn foreground_states_refuse_all_four_doors_without_creating_a_root() {
    use khor_gui_core::client::Client;
    let rt = runtime();
    for phase in ["starting", "failed", "stopped"] {
        let root = std::env::temp_dir().join(format!(
            "khor-terminal-state-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        let (client, startup) = Client::starting(root.clone());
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
        let errors = rt.block_on(client_errors(&client, "shell/missing", "missing"));
        assert!(errors.iter().all(|v| *v == expected));
        assert!(before.elapsed() < Duration::from_secs(1));
        assert!(!root.exists());
    }
}

#[test]
fn foreground_external_without_an_owner_never_takes_the_cold_constructor() {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let (client, startup) = khor_gui_core::client::Client::starting(f.root.clone());
    startup.external_ready();
    let errors = rt.block_on(client_errors(&client, &f.id.0, &f.lease));
    assert!(
        errors
            .iter()
            .all(|v| v == khor_catalog::msg::app_node_stopped())
    );
    assert!(!f.root.join(".khor/endpoint.json").exists());
}

#[test]
fn foreground_owned_uses_the_actual_arc_then_refuses_all_four_after_stop() {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let (client, startup) = khor_gui_core::client::Client::starting(f.root.clone());
    startup.ready(&f.node).unwrap();
    assert!(Arc::ptr_eq(&f.node, &client.node().unwrap().unwrap()));
    assert_eq!(
        rt.block_on(client.ended("shell/missing")).unwrap_err(),
        rt.block_on(f.node.ended_anywhere(&SessionId("shell/missing".into())))
            .unwrap_err()
    );
    assert_eq!(
        rt.block_on(client.prompt(&f.id.0, &f.lease, false)),
        rt.block_on(f.node.jump_prompt_anywhere(&f.id, false))
    );
    assert_eq!(
        rt.block_on(client.scroll(&f.id.0, &f.lease, -3)),
        rt.block_on(f.node.tmux_wheel_anywhere(&f.id, -3))
    );
    assert_eq!(
        rt.block_on(client.pane_history(&f.id.0, &f.lease, None))
            .unwrap_err(),
        rt.block_on(f.node.pane_history("", &f.id.0, None))
            .unwrap_err()
    );
    startup.finished(Ok(()));
    assert!(
        rt.block_on(client_errors(&client, &f.id.0, &f.lease))
            .iter()
            .all(|v| v == khor_catalog::msg::app_node_stopped())
    );
    assert!(!f.root.join(".khor/endpoint.json").exists());
}

#[test]
fn local_owner_controls_complete_with_one_blocking_worker() {
    use khor_node::face_terminal::{Action, ActionReply};
    let f = Fixture::new();
    let _held = f.fence();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let result = rt.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(3),
            khor_node::face_terminal::resident_action(
                f.node.clone(),
                Action::Wheel {
                    id: f.id.clone(),
                    rows: 0,
                },
            ),
        )
        .await
    });
    rt.shutdown_timeout(Duration::from_millis(250));
    assert!(matches!(
        result,
        Ok(Ok(ActionReply::Wheel { moved: false }))
    ));
}

#[test]
fn actual_local_ended_read_keeps_the_owner_and_nonhosting_boundary() {
    let f = Fixture::new();
    let hosting = Arc::new(Node::open_hosting(f.root.clone(), "terminal-owner", true).unwrap());
    let _held = f.fence();
    let rt = runtime();
    assert!(hosting.ended(&f.id).is_none());
    assert!(
        rt.block_on(term::ended_in(&f.root, Some(&hosting), &f.id.0))
            .unwrap()
            .is_none()
    );
    let original = rt.block_on(f.node.ended_anywhere(&f.id)).unwrap_err();
    let actual = rt
        .block_on(term::ended_in(&f.root, Some(&f.node), &f.id.0))
        .unwrap_err();
    assert_eq!(actual, original);
    assert!(!f.root.join(".khor/endpoint.json").exists());
}

#[test]
fn actual_published_owner_serves_all_four_doors_under_the_constructor_fence() {
    let f = Fixture::new();
    let rt = runtime();
    let node = Node::open_hosting(f.root.clone(), "terminal-owner", false).unwrap();
    let root = f.root.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    let serving = rt.spawn(async move {
        Box::pin(node.serve_resumable_with_ready(
            None::<fn(&Arc<Node>) -> khor_node::face::WebStatus>,
            move |node| {
                let _ = send.send(node.clone());
            },
        ))
        .await
    });
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let _held = f.fence();
    let endpoint = fs::read(root.join(".khor/endpoint.json")).unwrap();
    let published: Value = serde_json::from_slice(&endpoint).unwrap();
    assert_eq!(published["face_terminal_actions"], true);
    assert_eq!(published["pid"], std::process::id());
    let expected_ended = rt
        .block_on(owner.ended_anywhere(&SessionId("shell/missing-ended".into())))
        .unwrap_err();
    assert_eq!(
        term::ended(&root, "shell/missing-ended").unwrap_err(),
        expected_ended
    );
    let expected_prompt = rt.block_on(owner.jump_prompt_anywhere(&f.id, true));
    assert_eq!(
        rt.block_on(term::prompt(&root, &f.id.0, &f.lease, true)),
        expected_prompt
    );
    assert!(
        !rt.block_on(term::scroll(&root, &f.id.0, &f.lease, 0))
            .unwrap()
    );
    let expected_pane = rt
        .block_on(owner.pane_history("", &f.id.0, None))
        .unwrap_err();
    assert_eq!(
        rt.block_on(term::pane_history(&root, &f.id.0, &f.lease, None))
            .unwrap_err(),
        expected_pane
    );
    assert_eq!(
        fs::read(root.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    assert_eq!(
        rt.block_on(khor_node::link::stop_serving(&root)).unwrap(),
        khor_node::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), serving)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
}

fn ended_fixture() -> khor_node::live::Ended {
    fn command(text: Option<&str>, n: u64) -> khor_node::commands::Command {
        khor_node::commands::Command {
            n,
            text: text.map(str::to_owned),
            cwd: Some("/fixture/资料".into()),
            started_ms: 100 + n,
            ended_ms: Some(200 + n),
            exit: Some(-2),
            at: 0,
            end_at: Some(7),
            pane: None,
            last_line: None,
        }
    }
    khor_node::live::Ended {
        ending: khor_node::live::Ending::Exit(17),
        startup_error: Some("fixture startup detail".into()),
        screen: Some(host::RingFile {
            form: host::RING_FORM_REPLAY,
            cols: 80,
            rows: 24,
            at_ms: 1234,
            bytes: b"\x1b[31mfixture\r\n".to_vec(),
        }),
        recent: vec![
            command(Some("older"), 1),
            command(None, 2),
            command(Some("newer"), 3),
        ],
    }
}
fn publish_action_endpoint(f: &Fixture, port: u16) -> String {
    let record=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":"terminal-action-cookie","face_terminal_actions":true}).to_string();
    fs::write(f.root.join(".khor/endpoint.json"), &record).unwrap();
    record
}

#[test]
fn published_actions_keep_ended_fields_prompt_direction_signed_rows_and_false() {
    use khor_node::face_terminal::{Action, ActionReply};
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let record = publish_action_endpoint(&f, listener.local_addr().unwrap().port());
    let id = f.id.0.clone();
    let owner = rt.spawn(async move {
        for step in 0..5 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, "terminal-action-cookie");
            let ipc::Op::FaceTerminalAction { action } = h.op else {
                panic!("wrong operation")
            };
            let value = match action {
                Action::Ended { id: sid } => {
                    assert_eq!(step, 0);
                    assert_eq!(sid.0, id);
                    ActionReply::Ended {
                        value: Some(ended_fixture()),
                    }
                }
                Action::Prompt { id: sid, up } => {
                    assert!([1, 2].contains(&step));
                    assert_eq!(sid.0, id);
                    assert_eq!(up, step == 1);
                    ActionReply::Prompt
                }
                Action::Wheel { id: sid, rows } => {
                    assert!([3, 4].contains(&step));
                    assert_eq!(sid.0, id);
                    assert_eq!(rows, if step == 3 { -1700 } else { 1000 });
                    ActionReply::Wheel { moved: false }
                }
            };
            stream
                .write_all(&proto::encode(&ipc::Reply::FaceTerminalAction { value }).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
    });
    let page = term::ended(&f.root, &f.id.0).unwrap().unwrap();
    let value = serde_json::to_value(&page).unwrap();
    assert_eq!(value["recent"][0]["text"], "newer");
    assert_eq!(value["recent"][1]["text"], "older");
    assert_eq!(page.recent.len(), 2);
    assert_eq!(page.recent[0].cwd.as_deref(), Some("/fixture/资料"));
    assert_eq!(page.recent[0].exit, Some(-2));
    assert_eq!(page.recent[0].started_ms, 103);
    assert_eq!(page.recent[0].ended_ms, Some(203));
    assert_eq!(
        page.startup_error.as_deref(),
        Some("fixture startup detail")
    );
    assert_eq!(
        serde_json::to_value(page.ended).unwrap(),
        serde_json::to_value(khor_gui_core::RowEnding::from(
            khor_node::live::Ending::Exit(17)
        ))
        .unwrap()
    );
    let screen = page.screen.unwrap();
    assert_eq!((screen.cols, screen.rows, screen.at_ms), (80, 24, 1234));
    use base64::Engine;
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(screen.bytes)
            .unwrap(),
        b"\x1b[31mfixture\r\n"
    );
    rt.block_on(term::prompt(&f.root, &f.id.0, &f.lease, true))
        .unwrap();
    rt.block_on(term::prompt(&f.root, &f.id.0, &f.lease, false))
        .unwrap();
    assert!(
        !rt.block_on(term::scroll(&f.root, &f.id.0, &f.lease, -1700))
            .unwrap()
    );
    let clamped = api::answer_on(
        rt.handle(),
        &f.root,
        None,
        "term_scroll",
        json!({"id":f.id.0,"lease":f.lease,"rows":1700}),
    )
    .unwrap();
    assert_eq!(clamped, "false");
    rt.block_on(owner).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
        record
    );
}

#[test]
fn lost_action_reply_and_explicit_refusal_never_replay_through_a_new_node() {
    let f = Fixture::new();
    let rt = runtime();
    let _held = f.fence();
    for refusal in [false, true] {
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let record = publish_action_endpoint(&f, listener.local_addr().unwrap().port());
        let owner = rt.spawn(async move {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert!(matches!(h.op, ipc::Op::FaceTerminalAction { .. }));
            if refusal {
                stream
                    .write_all(
                        &proto::encode(&ipc::Reply::Refused {
                            why: "fixture terminal refusal".into(),
                        })
                        .unwrap(),
                    )
                    .await
                    .unwrap();
            }
            stream.shutdown().await.unwrap();
            drop(stream);
            assert!(
                tokio::time::timeout(Duration::from_millis(150), listener.accept())
                    .await
                    .is_err()
            );
        });
        let error = rt
            .block_on(term::prompt(&f.root, &f.id.0, &f.lease, true))
            .unwrap_err();
        if refusal {
            assert_eq!(error, "fixture terminal refusal");
        } else {
            assert_ne!(error, Node::try_open(f.root.clone()).err().unwrap());
        }
        rt.block_on(owner).unwrap();
        assert_eq!(
            fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
            record
        );
    }
}

#[test]
fn absent_old_capability_retains_the_original_legacy_ended_backend() {
    let f = Fixture::new();
    let rt = runtime();
    let id = SessionId("shell/missing-ended".into());
    let expected = rt.block_on(f.node.ended_anywhere(&id)).unwrap_err();
    let record=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"old-owner"}).to_string();
    fs::write(f.root.join(".khor/endpoint.json"), &record).unwrap();
    assert_eq!(term::ended(&f.root, &id.0).unwrap_err(), expected);
    assert_eq!(
        fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
        record
    );
}

#[cfg(target_os = "linux")]
#[test]
fn lease_is_rechecked_after_a_constructor_blocked_in_a_real_identity_fifo() {
    let f = Fixture::new();
    let rt = runtime();
    let key = f.root.join(".khor/identity.key");
    let saved = f.root.join("identity.saved");
    fs::rename(&key, &saved).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&key)
            .status()
            .unwrap()
            .success()
    );
    let ready = f.root.join("fifo-reader-paired");
    let release = f.root.join("fifo-release");
    let script = r#"import os,sys,time,errno
fifo,ready,release,saved=sys.argv[1:];end=time.monotonic()+8
while True:
 try:fd=os.open(fifo,os.O_WRONLY|os.O_NONBLOCK);break
 except OSError as e:
  assert e.errno==errno.ENXIO
  assert time.monotonic()<end
  time.sleep(.005)
open(ready,'wb').close()
while not os.path.exists(release):
 assert time.monotonic()<end
 time.sleep(.005)
data=open(saved,'rb').read();assert len(data)==32;assert os.write(fd,data)==32;os.close(fd)
"#;
    let mut writer = std::process::Command::new("python3")
        .args(["-B", "-S", "-c", script])
        .arg(&key)
        .arg(&ready)
        .arg(&release)
        .arg(&saved)
        .spawn()
        .unwrap();
    let (root, id, lease) = (f.root.clone(), f.id.0.clone(), f.lease.clone());
    let task = rt.spawn(async move { term::prompt(&root, &id, &lease, true).await });
    let end = std::time::Instant::now() + Duration::from_secs(9);
    while !ready.exists() {
        assert!(
            std::time::Instant::now() < end,
            "identity reader never paired"
        );
        assert!(
            !task.is_finished(),
            "constructor returned before reaching the FIFO"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!task.is_finished());
    term::term_leave(&f.root, &f.id.0, &f.lease).unwrap();
    let expected = term::term_ready(&f.root, &f.id.0, &f.lease).unwrap_err();
    fs::write(&release, []).unwrap();
    let result = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .unwrap()
            .unwrap()
    });
    assert_eq!(result.unwrap_err(), expected);
    assert!(writer.wait().unwrap().success());
    fs::remove_file(&key).unwrap();
    fs::rename(&saved, &key).unwrap();
    assert!(term::term_attach(&f.root, &f.id.0, &f.lease).is_err());
}

fn old_owner_probe(
    f: &Fixture,
    rt: &tokio::runtime::Runtime,
    count: usize,
    refusal: bool,
    replace: bool,
) -> (tokio::task::JoinHandle<()>, String) {
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let mut endpoint: Value = serde_json::from_str(&publish_action_endpoint(
        f,
        listener.local_addr().unwrap().port(),
    ))
    .unwrap();
    endpoint["face_terminal_actions"] = json!(false);
    let original = endpoint.to_string();
    fs::write(f.root.join(".khor/endpoint.json"), &original).unwrap();
    let root = f.root.clone();
    let task = rt.spawn(async move {
        for _ in 0..count {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let handoff: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(handoff.cookie, "terminal-action-cookie");
            assert!(matches!(handoff.op, ipc::Op::Hops));
            if replace {
                endpoint["ipc_cookie"] = json!("replacement-owner-cookie");
                fs::write(root.join(".khor/endpoint.json"), endpoint.to_string()).unwrap();
            }
            let reply = if refusal {
                ipc::Reply::Refused {
                    why: "old owner read refused".into(),
                }
            } else {
                ipc::Reply::Hops { by_device: vec![] }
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
                .is_err(),
            "a read probe must not replay an action"
        );
    });
    (task, original)
}

#[test]
fn foreground_old_endpoint_keeps_ended_prompt_and_wheel_compatibility_after_a_read_probe() {
    let f = Fixture::new();
    let rt = runtime();
    let missing = SessionId("shell/missing-legacy-ended".into());
    let expected_ended = rt.block_on(f.node.ended_anywhere(&missing)).unwrap_err();
    let expected_prompt = rt.block_on(f.node.jump_prompt_anywhere(&f.id, false));
    let expected_wheel = rt.block_on(f.node.tmux_wheel_anywhere(&f.id, 0));
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let (probe, original) = old_owner_probe(&f, &rt, 3, false, false);
    let (client, startup) = khor_gui_core::client::Client::starting(f.root.clone());
    startup.external_ready();
    assert_eq!(
        rt.block_on(client.ended(&missing.0)).unwrap_err(),
        expected_ended
    );
    assert_eq!(
        rt.block_on(client.prompt(&f.id.0, &f.lease, false)),
        expected_prompt
    );
    assert_eq!(
        rt.block_on(client.scroll(&f.id.0, &f.lease, 0)),
        expected_wheel
    );
    rt.block_on(probe).unwrap();
    assert_eq!(
        fs::read(f.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
        original
    );
}

#[test]
fn refused_old_owner_probe_never_authorizes_a_constructor_or_action() {
    let f = Fixture::new();
    let rt = runtime();
    let _gate = f.fence();
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let (probe, original) = old_owner_probe(&f, &rt, 1, true, false);
    let (client, startup) = khor_gui_core::client::Client::starting(f.root.clone());
    startup.external_ready();
    assert_eq!(
        rt.block_on(client.prompt(&f.id.0, &f.lease, true))
            .unwrap_err(),
        "old owner read refused"
    );
    rt.block_on(probe).unwrap();
    assert_eq!(
        fs::read(f.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read_to_string(f.root.join(".khor/endpoint.json")).unwrap(),
        original
    );
}

#[test]
fn replacement_after_the_old_owner_probe_refuses_before_any_terminal_action() {
    let f = Fixture::new();
    let rt = runtime();
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let (probe, _) = old_owner_probe(&f, &rt, 1, false, true);
    let (client, startup) = khor_gui_core::client::Client::starting(f.root.clone());
    startup.external_ready();
    assert_eq!(
        rt.block_on(client.scroll(&f.id.0, &f.lease, 0))
            .unwrap_err(),
        "Terminal owner changed; retry the operation"
    );
    rt.block_on(probe).unwrap();
    assert_eq!(
        fs::read(f.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    let endpoint: Value =
        serde_json::from_slice(&fs::read(f.root.join(".khor/endpoint.json")).unwrap()).unwrap();
    assert_eq!(endpoint["ipc_cookie"], "replacement-owner-cookie");
}
