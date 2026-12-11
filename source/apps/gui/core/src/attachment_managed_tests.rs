//! Real Node routing and original socket handshakes against controlled hosts.
use super::*;
use crate::{AttachmentKind, attachment_begin, chat, term};
use khor_node::{SessionId, gui_host, host};
use std::{
    fs,
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn runtime(name: &str) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_name(name)
        .enable_all()
        .build()
        .unwrap()
}
fn until(mut predicate: impl FnMut() -> bool) {
    let by = Instant::now() + Duration::from_secs(8);
    while !predicate() {
        assert!(Instant::now() < by, "attachment did not advance");
        std::thread::sleep(Duration::from_millis(5));
    }
}
struct Peer {
    port: u16,
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<TcpStream>>>,
    hellos: Arc<Mutex<Vec<(u16, u16)>>>,
    history: Arc<AtomicUsize>,
    accepts: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Peer {
    fn new(chat: bool) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stream = Arc::new(Mutex::new(None));
        let hellos = Arc::new(Mutex::new(Vec::new()));
        let history = Arc::new(AtomicUsize::new(0));
        let accepts = Arc::new(AtomicUsize::new(0));
        let (done, kept, greeted, kept_history, connected) = (
            stop.clone(),
            stream.clone(),
            hellos.clone(),
            history.clone(),
            accepts.clone(),
        );
        let thread = std::thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let mut socket = match listener.accept() {
                    Ok((socket, _)) => socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(3));
                        continue;
                    }
                    Err(error) => panic!("controlled host accept: {error}"),
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let hello: host::Hello = host::read_frame(&mut socket).unwrap();
                assert_eq!(hello.cookie, "attachment-host-cookie");
                assert!(!hello.control);
                greeted.lock().unwrap().push((hello.cols, hello.rows));
                host::write_frame(
                    &mut socket,
                    &host::Welcome {
                        ok: true,
                        why: if chat {
                            "khor-gui/2".into()
                        } else {
                            format!("khor-host/{}", host::HOST_VERSION)
                        },
                    },
                )
                .unwrap();
                if !chat {
                    assert!(
                        matches!(host::read_frame::<host::ClientOp>(&mut socket).unwrap(), host::ClientOp::Version(v) if v == host::HOST_VERSION)
                    );
                }
                *kept.lock().unwrap() = Some(socket.try_clone().unwrap());
                connected.fetch_add(1, Ordering::Release);
                if chat {
                    host::write_frame(&mut socket, &gui_host::GuiNote::Turning).unwrap();
                } else {
                    socket.write_all(b"controlled terminal ready\r\n").unwrap();
                }
                socket.set_read_timeout(None).unwrap();
                loop {
                    if chat {
                        if host::read_frame::<gui_host::GuiOp>(&mut socket).is_err() {
                            break;
                        }
                    } else {
                        match host::read_frame::<host::ClientOp>(&mut socket) {
                            Ok(host::ClientOp::Scrollback(lines)) => {
                                kept_history.fetch_max(lines as usize, Ordering::Release);
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        });
        Self {
            port,
            stop,
            stream,
            hellos,
            history,
            accepts,
            thread: Some(thread),
        }
    }
    fn note(&self) {
        host::write_frame(
            self.stream.lock().unwrap().as_mut().unwrap(),
            &gui_host::GuiNote::Turning,
        )
        .unwrap();
    }
    fn bytes(&self) {
        self.stream
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .write_all(b"after owner stopped\r\n")
            .unwrap();
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(socket) = self.stream.lock().unwrap().as_ref() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

struct Fixture {
    root: PathBuf,
    owner: Option<tokio::runtime::Runtime>,
    gui: Option<tokio::runtime::Runtime>,
    node: Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
    publication: Vec<u8>,
    peers: Vec<Peer>,
    views: Vec<(String, String, bool)>,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-managed-attachment-{}",
            khor_node::live::clean_leaf(&khor_node::link::fresh_hex().unwrap())
        ));
        fs::create_dir_all(root.join(".khor")).unwrap();
        let mut policy = khor_node::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]}))
                .unwrap(),
        )
        .unwrap();
        let owner = runtime("attachment-node");
        let gui = runtime("attachment-face");
        let node = Node::open_hosting(root.clone(), "managed-attachment-owner", true).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = owner.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        }));
        let node = owner.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let mut publication = Vec::new();
        until(|| {
            publication = fs::read(root.join(".khor/endpoint.json")).unwrap_or_default();
            serde_json::from_slice::<serde_json::Value>(&publication)
                .is_ok_and(|v| v["web"]["state"] == "disabled")
        });
        Self {
            root,
            owner: Some(owner),
            gui: Some(gui),
            node,
            server: Some(server),
            publication,
            peers: Vec::new(),
            views: Vec::new(),
        }
    }
    fn gui(&self) -> &tokio::runtime::Runtime {
        self.gui.as_ref().unwrap()
    }
    fn client(&self, external: bool) -> (Client, Startup) {
        let (client, startup) =
            Client::starting_with_transport(self.root.clone(), self.gui().handle().clone());
        if external {
            startup.external_ready();
        } else {
            startup.ready(&self.node).unwrap();
        }
        (client, startup)
    }
    fn session(&mut self, chat: bool) -> (String, String, usize) {
        let id = SessionId(format!(
            "{}/{}",
            if chat { "gui" } else { "shell" },
            khor_node::live::clean_leaf(&khor_node::link::fresh_hex().unwrap())
        ));
        let live = khor_node::live::LiveKind::new(self.root.clone(), self.node.device());
        live.register(
            &id,
            if chat { "gui" } else { "shell" },
            "controlled live attachment",
            Some(std::process::id()),
            None,
        )
        .unwrap();
        let peer = Peer::new(chat);
        fs::write(
            host::host_file_path(&live.dir_of(&id).unwrap()),
            serde_json::to_vec(&host::HostFile {
                port: peer.port,
                cookie: "attachment-host-cookie".into(),
                host_pid: std::process::id(),
                child_pid: std::process::id(),
            })
            .unwrap(),
        )
        .unwrap();
        let index = self.peers.len();
        self.peers.push(peer);
        let lease = self.view(&id.0, chat);
        (id.0, lease, index)
    }
    fn view(&mut self, id: &str, chat: bool) -> String {
        let lease = attachment_begin(
            &self.root,
            id,
            if chat {
                AttachmentKind::Chat
            } else {
                AttachmentKind::Terminal
            },
        )
        .unwrap();
        self.views.push((id.to_owned(), lease.clone(), chat));
        lease
    }
    fn fence(&self, withdraw: bool) -> fs::File {
        let fence = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        fence.try_lock().unwrap();
        assert!(Node::try_open(self.root.clone()).is_err());
        if withdraw {
            fs::remove_file(self.root.join(".khor/endpoint.json")).unwrap();
        }
        fence
    }
    fn stop_node(&mut self) {
        if let Some(server) = self.server.take() {
            fs::write(self.root.join(".khor/endpoint.json"), &self.publication).unwrap();
            assert_eq!(
                self.owner
                    .as_ref()
                    .unwrap()
                    .block_on(khor_node::link::stop_serving(&self.root))
                    .unwrap(),
                khor_node::khor_agent::RuntimeClose::Closed
            );
            self.owner
                .as_ref()
                .unwrap()
                .block_on(server)
                .unwrap()
                .unwrap();
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for (id, lease, chat) in self.views.drain(..) {
            if chat {
                let _ = chat::chat_leave(&self.root, &id, &lease);
            } else {
                let _ = term::term_leave(&self.root, &id, &lease);
            }
        }
        crate::rejoin::kick();
        self.peers.clear();
        self.stop_node();
        if let Some(gui) = self.gui.take() {
            gui.shutdown_timeout(Duration::from_millis(100));
        }
        if let Some(owner) = self.owner.take() {
            owner.shutdown_timeout(Duration::from_millis(100));
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn owned_open_uses_actual_node_without_discovery_or_constructor_and_preserves_original_handshakes()
{
    let mut fixture = Fixture::new();
    let (chat, chat_lease, cp) = fixture.session(true);
    let (term, term_lease, tp) = fixture.session(false);
    let (client, _startup) = fixture.client(false);
    let identity = fs::read(fixture.root.join(".khor/identity.key")).unwrap();
    let fence = fixture.fence(true);
    let chat_result = fixture.gui().block_on(client.chat_open(&chat, &chat_lease));
    let term_result = fixture
        .gui()
        .block_on(client.term_open(&term, &term_lease, 91, 32, 73));
    eprintln!(
        "MANAGED_ATTACHMENT constructor_fence=true endpoint_withdrawn=true chat={chat_result:?} terminal={term_result:?}"
    );
    assert!(chat_result.unwrap());
    assert!(term_result.unwrap().is_none());
    until(|| fixture.peers[tp].history.load(Ordering::Acquire) == 73);
    assert_eq!(*fixture.peers[cp].hellos.lock().unwrap(), vec![(0, 0)]);
    assert_eq!(*fixture.peers[tp].hellos.lock().unwrap(), vec![(91, 32)]);
    assert_eq!(
        fs::read(fixture.root.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!fixture.root.join(".khor/endpoint.json").exists());
    drop(fence);
}

#[test]
fn external_open_reuses_published_owner_with_original_legacy_framing_and_shared_resource_results() {
    let mut fixture = Fixture::new();
    let (chat, lease, cp) = fixture.session(true);
    let (term, tl, tp) = fixture.session(false);
    let mut file: serde_json::Value = serde_json::from_slice(&fixture.publication).unwrap();
    file["ipc_max_version"] = 0.into();
    fs::write(fixture.root.join(".khor/endpoint.json"), file.to_string()).unwrap();
    let (client, _startup) = fixture.client(true);
    let fence = fixture.fence(false);
    assert!(
        fixture
            .gui()
            .block_on(client.chat_open(&chat, &lease))
            .unwrap()
    );
    assert!(
        fixture
            .gui()
            .block_on(client.term_open(&term, &tl, 83, 29, 19))
            .unwrap()
            .is_none()
    );
    let next = fixture.view(&chat, true);
    let next_term = fixture.view(&term, false);
    assert!(
        !fixture
            .gui()
            .block_on(client.chat_open(&chat, &next))
            .unwrap()
    );
    assert!(
        fixture
            .gui()
            .block_on(client.term_open(&term, &next_term, 84, 30, 23))
            .unwrap()
            .is_none()
    );
    until(|| fixture.peers[tp].history.load(Ordering::Acquire) == 23);
    assert_eq!(fixture.peers[cp].accepts.load(Ordering::Acquire), 1);
    assert_eq!(fixture.peers[tp].accepts.load(Ordering::Acquire), 1);
    drop(fence);
}

#[test]
fn existing_views_share_poll_and_stream_through_starting_stopped_failed_and_retired_node_states() {
    let mut fixture = Fixture::new();
    let (chat, lease, cp) = fixture.session(true);
    let (term, tl, tp) = fixture.session(false);
    let (client, _startup) = fixture.client(false);
    assert!(
        fixture
            .gui()
            .block_on(client.chat_open(&chat, &lease))
            .unwrap()
    );
    assert!(
        fixture
            .gui()
            .block_on(client.term_open(&term, &tl, 80, 24, 0))
            .unwrap()
            .is_none()
    );
    until(|| chat::chat_poll(&fixture.root, &chat, &lease, 0).is_ok_and(|v| v.next > 0));
    for state in 0..3 {
        let (unavailable, startup) = Client::starting(fixture.root.clone());
        if state == 1 {
            startup.finished(Ok(()));
        } else if state == 2 {
            startup.finished(Err("actual startup failure".into()));
        }
        let cl = fixture.view(&chat, true);
        let tv = fixture.view(&term, false);
        assert!(
            !fixture
                .gui()
                .block_on(unavailable.chat_open(&chat, &cl))
                .unwrap()
        );
        assert!(
            fixture
                .gui()
                .block_on(unavailable.term_open(&term, &tv, 80, 24, 0))
                .unwrap()
                .is_none()
        );
    }
    fixture.stop_node();
    let cl = fixture.view(&chat, true);
    let tv = fixture.view(&term, false);
    assert!(
        !fixture
            .gui()
            .block_on(client.chat_open(&chat, &cl))
            .unwrap()
    );
    assert!(
        fixture
            .gui()
            .block_on(client.term_open(&term, &tv, 80, 24, 0))
            .unwrap()
            .is_none()
    );
    let chat_cursor = chat::chat_poll(&fixture.root, &chat, &cl, 0).unwrap().next;
    let term_cursor = term::term_stream(&fixture.root, &term, &tv, 0).unwrap().seq;
    fixture.peers[cp].note();
    fixture.peers[tp].bytes();
    until(|| {
        chat::chat_poll(&fixture.root, &chat, &cl, chat_cursor)
            .is_ok_and(|v| !v.gone && v.next > chat_cursor)
    });
    until(|| {
        term::term_stream(&fixture.root, &term, &tv, term_cursor)
            .is_ok_and(|v| !v.gone && v.seq > term_cursor)
    });
    assert_eq!(fixture.peers[cp].accepts.load(Ordering::Acquire), 1);
    assert_eq!(fixture.peers[tp].accepts.load(Ordering::Acquire), 1);
}

#[test]
fn new_views_refuse_unavailable_owners_without_creating_an_identity() {
    let gui = runtime("unavailable-attachment-face");
    for state in 0..3 {
        let root = std::env::temp_dir().join(format!(
            "khor-unavailable-attachment-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let (client, startup) = Client::starting_with_transport(root.clone(), gui.handle().clone());
        if state == 1 {
            startup.finished(Ok(()));
        } else if state == 2 {
            startup.finished(Err("failed".into()));
        }
        let chat = attachment_begin(&root, "gui/unavailable", AttachmentKind::Chat).unwrap();
        let term = attachment_begin(&root, "shell/unavailable", AttachmentKind::Terminal).unwrap();
        assert!(
            gui.block_on(client.chat_open("gui/unavailable", &chat))
                .is_err()
        );
        assert!(
            gui.block_on(client.term_open("shell/unavailable", &term, 80, 24, 0))
                .is_err()
        );
        let created = root.join(".khor/identity.key").exists();
        eprintln!(
            "MANAGED_ATTACHMENT unavailable_state={state} root={root:?} identity_created={created}"
        );
        let _ = chat::chat_leave(&root, "gui/unavailable", &chat);
        let _ = term::term_leave(&root, "shell/unavailable", &term);
        fs::remove_dir_all(root).unwrap();
        assert!(!created);
    }
}

#[test]
fn a_new_view_on_a_retained_retired_owner_never_contacts_a_replacement() {
    let mut fixture = Fixture::new();
    let (chat, lease, _) = fixture.session(true);
    let (term, tl, _) = fixture.session(false);
    let (client, _startup) = fixture.client(false);
    fixture.stop_node();
    let replacement = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    fs::write(fixture.root.join(".khor/endpoint.json"), serde_json::json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"replacement","face_chat_route":true,"face_terminal_route":true}).to_string()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let contact = Arc::new(AtomicBool::new(false));
    let (done, seen) = (stop.clone(), contact.clone());
    let listener = std::thread::spawn(move || {
        while !done.load(Ordering::Acquire) {
            match replacement.accept() {
                Ok((socket, _)) => {
                    seen.store(true, Ordering::Release);
                    let _ = socket.shutdown(Shutdown::Both);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(3))
                }
                Err(error) => panic!("replacement listener: {error}"),
            }
        }
    });
    let chat_result = fixture.gui().block_on(client.chat_open(&chat, &lease));
    let term_result = fixture
        .gui()
        .block_on(client.term_open(&term, &tl, 80, 24, 0));
    stop.store(true, Ordering::Release);
    listener.join().unwrap();
    let contacted = contact.load(Ordering::Acquire);
    eprintln!(
        "MANAGED_ATTACHMENT actual_node_retired=true replacement_contacted={contacted} chat={chat_result:?} terminal={term_result:?}"
    );
    assert!(chat_result.is_err());
    assert!(term_result.is_err());
    assert!(!contacted);
}

#[test]
fn streaming_native_chat_reader_uses_selected_owner_and_original_staging_without_an_extra_body_copy()
 {
    let mut fixture = Fixture::new();
    let (id, lease, _) = fixture.session(true);
    let (client, _startup) = fixture.client(false);
    fixture
        .gui()
        .block_on(client.chat_open(&id, &lease))
        .unwrap();
    struct Stream {
        left: usize,
    }
    impl Read for Stream {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.left.min(buffer.len()).min(8191);
            buffer[..count].fill(b'x');
            self.left -= count;
            Ok(count)
        }
    }
    let fence = fixture.fence(true);
    let path = client
        .chat_put_reader(
            &id,
            &lease,
            "streamed.txt",
            "",
            Stream {
                left: 7 * 1024 * 1024 + 13,
            },
        )
        .unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), 7 * 1024 * 1024 + 13);
    let bytes = fs::read(path).unwrap();
    assert!(bytes.iter().all(|byte| *byte == b'x'));
    assert!(!fixture.root.join(".khor/endpoint.json").exists());
    drop(fence);
}
