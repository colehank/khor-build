//! Controlled published IPC proves generation pinning, never real peer qualification.
use super::*;
use khor_node::{face_terminal::Route, ipc, proto};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicUsize,
};

#[derive(serde::Deserialize)]
struct Handoff {
    cookie: String,
    op: ipc::Op,
}
fn handoff(stream: &mut TcpStream) -> Handoff {
    let mut first = [0];
    stream.read_exact(&mut first).unwrap();
    let bytes = if first[0] == 255 {
        let mut rest = [0; 20];
        stream.read_exact(&mut rest).unwrap();
        assert_eq!(&rest[..8], b"KHORIPC2");
        let length = u32::from_be_bytes(rest[8..12].try_into().unwrap()) as usize;
        assert!(length > 0 && length <= proto::MAX_FRAME);
        let mut bytes = vec![0; length];
        stream.read_exact(&mut bytes).unwrap();
        bytes
    } else {
        let mut bytes = vec![first[0]];
        stream
            .take(proto::MAX_FRAME as u64)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    };
    proto::decode(&bytes).unwrap()
}
#[derive(Clone, Copy)]
enum Mode {
    Reaching,
    Unreached,
    WrongKind,
}
struct Rpc {
    port: u16,
    count: Arc<AtomicUsize>,
    ops: Arc<Mutex<Vec<String>>>,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Rpc {
    fn new(mode: Mode) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let ops = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let (seen, names, stop) = (count.clone(), ops.clone(), done.clone());
        let thread = std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(3));
                        continue;
                    }
                    Err(error) => panic!("controlled IPC accept: {error}"),
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let request = handoff(&mut stream);
                assert_eq!(request.cookie, "pinned-attachment-cookie");
                seen.fetch_add(1, Ordering::Release);
                let reply = match request.op {
                    ipc::Op::FaceChatRoute { .. } => {
                        names.lock().unwrap().push("chat-route".into());
                        if matches!(mode, Mode::WrongKind) {
                            ipc::Reply::FaceTerminalRoute {
                                route: Route::Remote {
                                    machine: "peer".into(),
                                },
                            }
                        } else {
                            ipc::Reply::FaceChatRoute {
                                route: Route::Remote {
                                    machine: "peer".into(),
                                },
                            }
                        }
                    }
                    ipc::Op::FaceTerminalRoute { .. } => {
                        names.lock().unwrap().push("term-route".into());
                        ipc::Reply::FaceTerminalRoute {
                            route: Route::Remote {
                                machine: "peer".into(),
                            },
                        }
                    }
                    ipc::Op::ReachOn { machine, session } => {
                        assert_eq!(machine, "peer");
                        assert_eq!(session, "gui/pinned");
                        names.lock().unwrap().push("reach".into());
                        ipc::Reply::Reaching {
                            addr: "127.0.0.1:49220".into(),
                            cookie: "original-host-cookie".into(),
                        }
                    }
                    ipc::Op::Rejoin { machine, .. } => {
                        assert_eq!(machine, "peer");
                        names.lock().unwrap().push("rejoin".into());
                        if matches!(mode, Mode::Unreached) {
                            ipc::Reply::Unreached {
                                why: "original remote did not answer".into(),
                            }
                        } else {
                            ipc::Reply::Reaching {
                                addr: "127.0.0.1:49220".into(),
                                cookie: "original-host-cookie".into(),
                            }
                        }
                    }
                    other => panic!("unexpected published operation: {other:?}"),
                };
                stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
            }
        });
        Self {
            port,
            count,
            ops,
            done,
            thread: Some(thread),
        }
    }
}
impl Drop for Rpc {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}
struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-pinned-attachment-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir_all(path.join(".khor")).unwrap();
        Self(path)
    }
    fn publish(&self, rpc: &Rpc, version: u8, changed: bool, capability: bool) {
        fs::write(self.0.join(".khor/endpoint.json"),serde_json::json!({"id":if changed {"08".repeat(32)} else {"09".repeat(32)},"addrs":[],"pid":std::process::id(),"ipc_port":rpc.port,"ipc_cookie":"pinned-attachment-cookie","ipc_max_version":version,"face_chat_route":capability,"face_terminal_route":capability}).to_string()).unwrap();
    }
    fn client(
        &self,
        rt: &tokio::runtime::Runtime,
    ) -> (crate::client::Client, crate::client::Startup) {
        let (client, startup) =
            crate::client::Client::starting_with_transport(self.0.clone(), rt.handle().clone());
        startup.external_ready();
        (client, startup)
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn runtime(name: &str) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name(name)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn a_pinned_external_reader_uses_its_existing_face_runtime_after_the_calling_runtime_ends() {
    let face = runtime("attachment-face-driver");
    for version in [0, 2] {
        let root = Root::new();
        let rpc = Rpc::new(Mode::Reaching);
        root.publish(&rpc, version, false, true);
        let (client, _startup) = root.client(&face);
        let owner = Owner::managed(&client);
        let first = owner.clone();
        let caller = runtime("attachment-foreign-caller");
        let selected = caller
            .block_on(
                caller.spawn_blocking(move || first.route(&SessionId("gui/pinned".into()), true)),
            )
            .unwrap()
            .unwrap();
        assert!(matches!(selected,Route::Remote {machine}if machine=="peer"));
        caller.shutdown_timeout(Duration::from_millis(100));
        assert_eq!(
            owner
                .reach("peer", &SessionId("gui/pinned".into()), false)
                .unwrap(),
            ("127.0.0.1:49220".into(), "original-host-cookie".into())
        );
        assert_eq!(
            owner
                .reconnect("peer", &SessionId("gui/pinned".into()))
                .unwrap()
                .1,
            "original-host-cookie"
        );
        assert_eq!(
            *rpc.ops.lock().unwrap(),
            vec!["chat-route", "reach", "rejoin"]
        );
        assert!(!root.0.join(".khor/identity.key").exists());
    }
}

#[test]
fn published_reconnect_allows_same_generation_port_repair_but_never_contacts_a_replacement() {
    let face = runtime("attachment-face-driver");
    let root = Root::new();
    let first = Rpc::new(Mode::Reaching);
    root.publish(&first, 2, false, true);
    let (client, _startup) = root.client(&face);
    let owner = Owner::managed(&client);
    owner.route(&SessionId("gui/pinned".into()), true).unwrap();
    let repaired = Rpc::new(Mode::Reaching);
    root.publish(&repaired, 2, false, true);
    owner
        .reconnect("peer", &SessionId("gui/pinned".into()))
        .unwrap();
    assert_eq!(first.count.load(Ordering::Acquire), 1);
    assert_eq!(repaired.count.load(Ordering::Acquire), 1);
    let replacement = Rpc::new(Mode::Reaching);
    root.publish(&replacement, 2, true, true);
    assert!(matches!(
        owner.reconnect("peer", &SessionId("gui/pinned".into())),
        Err(Rejoin::Gone(_))
    ));
    assert_eq!(replacement.count.load(Ordering::Acquire), 0);
    assert!(!root.0.join(".khor/identity.key").exists());
}

#[test]
fn wrong_route_kinds_absence_and_unsupported_markers_never_construct_or_replay() {
    let face = runtime("attachment-face-driver");
    for supported in [false, true] {
        let root = Root::new();
        let rpc = Rpc::new(Mode::WrongKind);
        root.publish(&rpc, 2, false, supported);
        let (client, _startup) = root.client(&face);
        let owner = Owner::managed(&client);
        assert!(owner.route(&SessionId("gui/pinned".into()), true).is_err());
        assert_eq!(rpc.count.load(Ordering::Acquire), usize::from(supported));
        assert!(!root.0.join(".khor/identity.key").exists());
    }
    let root = Root::new();
    let (client, _startup) = root.client(&face);
    let owner = Owner::managed(&client);
    assert!(owner.route(&SessionId("gui/pinned".into()), true).is_err());
    assert!(!root.0.join(".khor/identity.key").exists());
}

#[test]
fn remote_terminal_unreached_keeps_the_original_optional_miss_instead_of_a_new_error_projection() {
    let face = runtime("attachment-face-driver");
    let root = Root::new();
    let rpc = Rpc::new(Mode::Unreached);
    root.publish(&rpc, 2, false, true);
    let (client, _startup) = root.client(&face);
    let lease =
        crate::attachment_begin(&root.0, "shell/pinned", crate::AttachmentKind::Terminal).unwrap();
    let miss = face
        .block_on(client.term_open("shell/pinned", &lease, 80, 24, 0))
        .unwrap()
        .unwrap();
    assert!(matches!(miss.kind, MissKind::Unreached));
    assert_eq!(miss.raw, "original remote did not answer");
    assert_eq!(*rpc.ops.lock().unwrap(), vec!["term-route", "rejoin"]);
    assert!(!root.0.join(".khor/identity.key").exists());
    let _ = crate::term::term_leave(&root.0, "shell/pinned", &lease);
}
