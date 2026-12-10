//! The published execution owner must not reconstruct a Node for terminal IO.
mod util;

use khor_node::{Node, SessionId, execution, host, ipc, live, terminal_control as terminal};
use serde_json::{Value, json};
use std::{fs, net::TcpListener, path::PathBuf, sync::Arc, time::Duration};

struct Fixture {
    root: PathBuf,
    id: SessionId,
    owner: Arc<Node>,
    serving: tokio::task::JoinHandle<Result<(), String>>,
    stop: Option<std::sync::mpsc::Sender<()>>,
    peer: Option<std::thread::JoinHandle<()>>,
    requests: Arc<std::sync::Mutex<Vec<terminal::HostRequest>>>,
}

impl Fixture {
    async fn new(hosts: bool, refuse: bool) -> Self {
        let root = tempfile::tempdir().unwrap().keep();
        util::hermetic(&root);
        let node = Node::open_hosting(root.clone(), "execution-owner", hosts).unwrap();
        let id = SessionId(format!("shell/{}", khor_node::link::fresh_hex().unwrap()));
        let ledger = live::LiveKind::new(root.clone(), node.device());
        ledger
            .register(&id, "shell", "owned control fixture", None, None)
            .unwrap();
        let directory = ledger.dir_of(&id).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(
            host::host_file_path(&directory),
            serde_json::to_vec(&host::HostFile {
                port: listener.local_addr().unwrap().port(),
                cookie: "owned-execution-fixture".into(),
                host_pid: std::process::id(),
                child_pid: std::process::id(),
            })
            .unwrap(),
        )
        .unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let received = requests.clone();
        let (stop, wait) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            loop {
                if wait.try_recv().is_ok() {
                    break;
                }
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) => panic!("owned execution accept: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let hello: host::Hello = host::read_frame(&mut stream).unwrap();
                assert_eq!(hello.cookie, "owned-execution-fixture");
                assert!(hello.control);
                assert_eq!((hello.cols, hello.rows), (0, 0));
                host::write_frame(
                    &mut stream,
                    &host::Welcome {
                        ok: true,
                        why: format!("khor-host/{}", host::CONTROL_VERSION),
                    },
                )
                .unwrap();
                assert!(matches!(
                    host::read_frame::<host::ClientOp>(&mut stream).unwrap(),
                    host::ClientOp::Version(host::CONTROL_VERSION)
                ));
                let request: terminal::HostRequest = host::read_frame(&mut stream).unwrap();
                let reply = if refuse {
                    terminal::HostReply::Refused {
                        why: "owned host refusal".into(),
                    }
                } else {
                    match &request {
                        terminal::HostRequest::Read { .. } => {
                            terminal::HostReply::Output(terminal::HostOutput {
                                bytes: b"same owner output\r\n".to_vec(),
                                generation: "a".repeat(64),
                                cursor: 18,
                                end: 27,
                                reset: true,
                                input_revision: 7,
                                shell_ready: true,
                                startup_released: false,
                            })
                        }
                        terminal::HostRequest::Input {
                            generation,
                            revision,
                            ..
                        } => terminal::HostReply::Input {
                            generation: generation.clone(),
                            revision: revision + 1,
                        },
                    }
                };
                received.lock().unwrap().push(request);
                host::write_frame(&mut stream, &reply).unwrap();
            }
        });
        let (send, receive) = tokio::sync::oneshot::channel();
        let serving = tokio::spawn(async move {
            Box::pin(node.serve_resumable_with_ready(
                None::<fn(&Arc<Node>) -> khor_node::face::WebStatus>,
                move |owner| {
                    let _ = send.send(owner.clone());
                },
            ))
            .await
        });
        let owner = tokio::time::timeout(Duration::from_secs(20), receive)
            .await
            .unwrap()
            .unwrap();
        Self {
            root,
            id,
            owner,
            serving,
            stop: Some(stop),
            peer: Some(peer),
            requests,
        }
    }

    fn fence(&self) -> fs::File {
        let file = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.try_lock().unwrap();
        assert!(Node::try_open(self.root.clone()).is_err());
        file
    }

    async fn request(&self, request: terminal::Request) -> Result<terminal::Reply, String> {
        let endpoint: Value =
            serde_json::from_slice(&fs::read(self.root.join(".khor/endpoint.json")).unwrap())
                .unwrap();
        let reply = tokio::time::timeout(
            Duration::from_secs(8),
            ipc::call(
                endpoint["ipc_port"].as_u64().unwrap() as u16,
                endpoint["ipc_cookie"].as_str().unwrap(),
                ipc::Op::ExecutionOn {
                    machine: self.owner.device_str().into(),
                    action: execution::Action::Terminal(request),
                },
            ),
        )
        .await
        .expect("the original execution operation must answer")
        .unwrap();
        match reply {
            ipc::Reply::Execution {
                value: execution::Reply::Terminal(value),
            } => Ok(value),
            ipc::Reply::Refused { why } => Err(why),
            other => panic!("unexpected execution reply: {other:?}"),
        }
    }

    async fn finish(&self) {
        assert_eq!(
            khor_node::link::stop_serving(&self.root).await.unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // The host marker names this fixture process. Never close its session.
        self.serving.abort();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(peer) = self.peer.take() {
            if let Err(error) = peer.join() {
                if !std::thread::panicking() {
                    std::panic::resume_unwind(error);
                }
            }
        }
        eprintln!("retained execution owner fixture: {}", self.root.display());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_ended_reuses_the_owner_under_the_constructor_fence() {
    let f = Fixture::new(true, false).await;
    let request = terminal::Request::Ended {
        session: f.id.0.clone(),
    };
    let expected = serde_json::to_value(f.request(request.clone()).await.unwrap()).unwrap();
    let identity = fs::read(f.root.join(".khor/identity.key")).unwrap();
    let endpoint = fs::read(f.root.join(".khor/endpoint.json")).unwrap();
    let _gate = f.fence();
    assert_eq!(
        serde_json::to_value(f.request(request).await.unwrap()).unwrap(),
        expected
    );
    assert_eq!(
        fs::read(f.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fs::read(f.root.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    assert!(f.requests.lock().unwrap().is_empty());
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_read_keeps_the_host_control_frame_and_all_output_fields() {
    let f = Fixture::new(true, false).await;
    let _gate = f.fence();
    let reply = f
        .request(terminal::Request::Read {
            session: f.id.0.clone(),
            cursor: Some(9),
            limit: 4096,
            wait_ms: 3,
        })
        .await
        .unwrap();
    let terminal::Reply::Read { session, output } = reply else {
        panic!("read reply")
    };
    assert_eq!(session.id, f.id);
    assert_eq!(session.home, f.owner.device());
    assert_eq!(
        serde_json::to_value(output).unwrap(),
        json!({
            "bytes": b"same owner output\r\n".to_vec(), "generation": "a".repeat(64),
            "cursor":18,"end":27,"reset":true,"input_revision":7,
            "shell_ready":true,"startup_released":false,
        })
    );
    let received = f.requests.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(matches!(
        received[0],
        terminal::HostRequest::Read {
            cursor: Some(9),
            limit: 4096,
            wait_ms: 3
        }
    ));
    drop(received);
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_input_preserves_the_token_generation_revision_and_enter_bytes() {
    let f = Fixture::new(true, false).await;
    f.owner.require_interactive_owner(&f.id).unwrap();
    let _gate = f.fence();
    let reply = f
        .request(terminal::Request::Input {
            session: f.id.0.clone(),
            token: "execution-owner-input-01".into(),
            generation: "a".repeat(64),
            revision: 7,
            text: "echo owned".into(),
            enter: true,
        })
        .await
        .unwrap();
    assert!(
        matches!(reply, terminal::Reply::Input { generation, revision: 8 } if generation == "a".repeat(64))
    );
    let received = f.requests.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(
        matches!(&received[0], terminal::HostRequest::Input { token, generation, revision: 7, bytes }
        if token == "execution-owner-input-01" && generation == &"a".repeat(64) && bytes == b"echo owned\r")
    );
    drop(received);
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_receipt_reads_the_existing_record_without_replaying_input() {
    let f = Fixture::new(true, false).await;
    let token = "execution-owner-receipt-01";
    let generation = "b".repeat(64);
    let directory = f.owner.session_dir(&f.id).unwrap().join("terminal-input");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{}.json", blake3::hash(token.as_bytes()).to_hex()));
    let bytes = serde_json::to_vec(&json!({"generation":generation,"fingerprint":vec![0;32],"status":{"state":"applied","revision":11}})).unwrap();
    fs::write(&path, &bytes).unwrap();
    fs::File::open(&path).unwrap().sync_all().unwrap();
    let _gate = f.fence();
    let reply = f
        .request(terminal::Request::Receipt {
            session: f.id.0.clone(),
            generation: generation.clone(),
            token: token.into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(reply, terminal::Reply::Receipt { generation: got, status: terminal::InputStatus::Applied { revision:11 } } if got == generation)
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert!(f.requests.lock().unwrap().is_empty());
    f.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn published_host_refusal_is_final_and_the_no_hosts_boundary_is_preserved() {
    let f = Fixture::new(true, true).await;
    let _gate = f.fence();
    let request = terminal::Request::Read {
        session: f.id.0.clone(),
        cursor: None,
        limit: 1,
        wait_ms: 0,
    };
    assert_eq!(f.request(request).await.unwrap_err(), "owned host refusal");
    assert_eq!(f.requests.lock().unwrap().len(), 1);
    f.finish().await;
    let phone = Fixture::new(false, false).await;
    let expected = phone
        .owner
        .terminal_on(
            phone.owner.device_str(),
            terminal::Request::Ended {
                session: phone.id.0.clone(),
            },
        )
        .await
        .unwrap_err();
    let _phone_gate = phone.fence();
    assert_eq!(
        phone
            .request(terminal::Request::Ended {
                session: phone.id.0.clone()
            })
            .await
            .unwrap_err(),
        expected
    );
    assert!(phone.requests.lock().unwrap().is_empty());
    phone.finish().await;
}

#[test]
fn resident_execution_completes_with_one_blocking_worker() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let f = Fixture::new(true, false).await;
        let _gate = f.fence();
        let reply = f
            .request(terminal::Request::Read {
                session: f.id.0.clone(),
                cursor: None,
                limit: 1024,
                wait_ms: 0,
            })
            .await
            .unwrap();
        assert!(matches!(reply, terminal::Reply::Read { .. }));
        assert_eq!(f.requests.lock().unwrap().len(), 1);
        f.finish().await;
    });
}

struct HeldHost {
    release: Option<std::sync::mpsc::Sender<()>>,
    peer: Option<std::thread::JoinHandle<()>>,
}

impl Drop for HeldHost {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        if let Some(peer) = self.peer.take() {
            if let Err(error) = peer.join() {
                if !std::thread::panicking() {
                    std::panic::resume_unwind(error);
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelled_waiter_retains_the_owner_until_actual_host_io_returns() {
    let f = Fixture::new(true, false).await;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let directory = f.owner.session_dir(&f.id).unwrap();
    fs::write(
        host::host_file_path(&directory),
        serde_json::to_vec(&host::HostFile {
            port: listener.local_addr().unwrap().port(),
            cookie: "held-execution-fixture".into(),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
        })
        .unwrap(),
    )
    .unwrap();
    let (started, ready) = tokio::sync::oneshot::channel();
    let (release, hold) = std::sync::mpsc::channel();
    let mut held = HeldHost {
        release: Some(release),
        peer: Some(std::thread::spawn(move || {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("held host accept: {e}"),
                }
                assert!(std::time::Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let hello: host::Hello = host::read_frame(&mut stream).unwrap();
            assert_eq!(hello.cookie, "held-execution-fixture");
            assert!(hello.control);
            host::write_frame(
                &mut stream,
                &host::Welcome {
                    ok: true,
                    why: format!("khor-host/{}", host::CONTROL_VERSION),
                },
            )
            .unwrap();
            assert!(matches!(
                host::read_frame::<host::ClientOp>(&mut stream).unwrap(),
                host::ClientOp::Version(host::CONTROL_VERSION)
            ));
            assert!(matches!(
                host::read_frame::<terminal::HostRequest>(&mut stream).unwrap(),
                terminal::HostRequest::Read { .. }
            ));
            started.send(()).unwrap();
            hold.recv_timeout(Duration::from_secs(22)).unwrap();
            host::write_frame(
                &mut stream,
                &terminal::HostReply::Output(terminal::HostOutput {
                    bytes: vec![],
                    generation: "c".repeat(64),
                    cursor: 0,
                    end: 0,
                    reset: false,
                    input_revision: 0,
                    shell_ready: true,
                    startup_released: true,
                }),
            )
            .unwrap();
        })),
    };
    let _gate = f.fence();
    let owner = f.owner.clone();
    let id = f.id.clone();
    let asking = tokio::spawn(async move {
        owner
            .terminal_on(
                owner.device_str(),
                terminal::Request::Read {
                    session: id.0,
                    cursor: None,
                    limit: 1,
                    wait_ms: 0,
                },
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(10), ready)
        .await
        .unwrap()
        .unwrap();
    asking.abort();
    assert!(asking.await.unwrap_err().is_cancelled());
    let close = khor_node::link::stop_serving(&f.root).await.unwrap();
    assert!(
        close == khor_node::khor_agent::RuntimeClose::Busy,
        "actual host IO must retain the generation: {close:?}"
    );
    held.release.take().unwrap().send(()).unwrap();
    held.peer.take().unwrap().join().unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if khor_node::link::stop_serving(&f.root).await.unwrap()
                == khor_node::khor_agent::RuntimeClose::Closed
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        f.requests.lock().unwrap().is_empty(),
        "no replay to the other host"
    );
}
