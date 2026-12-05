use super::*;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

const ID: &str = "gui/managed-chat-file-control";

struct Fixture {
    root: PathBuf,
    rt: tokio::runtime::Runtime,
    node: Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
    lease: String,
    _peer: TcpStream,
}
fn until(check: impl Fn() -> bool) {
    let by = Instant::now() + Duration::from_secs(8);
    while !check() {
        assert!(Instant::now() < by, "actual managed upload did not advance");
        std::thread::sleep(Duration::from_millis(5));
    }
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-managed-chat-files-{}",
            khor_node::link::fresh_hex().unwrap()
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
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let node = Node::open_hosting(root.clone(), "managed-chat-files-owner", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            send.send(node.clone()).ok();
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        until(|| {
            fs::read(root.join(".khor/endpoint.json"))
                .ok()
                .is_some_and(|bytes| {
                    serde_json::from_slice::<serde_json::Value>(&bytes)
                        .is_ok_and(|v| v["web"]["state"] == "disabled")
                })
        });
        let lease = begin_view(&root, ID).unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (peer, _) = listener.accept().unwrap();
        open_chat_with(crate::rejoin::Owner::client(&root), ID, &lease, || {
            Ok((khor_node::gui_host::Attached { stream }, None))
        })
        .unwrap();
        Self {
            root,
            rt,
            node,
            server: Some(server),
            lease,
            _peer: peer,
        }
    }
    fn stop_node(&mut self) {
        if let Some(server) = self.server.take() {
            assert_eq!(
                self.rt
                    .block_on(khor_node::link::stop_serving(&self.root))
                    .unwrap(),
                khor_node::khor_agent::RuntimeClose::Closed
            );
            self.rt.block_on(server).unwrap().unwrap();
        }
    }
    fn finish(mut self) {
        let _ = chat_leave(&self.root, ID, &self.lease);
        self.stop_node();
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn owned_and_external_clients_keep_original_whole_batch_destinations_and_raw_bytes_beyond_control_frames()
 {
    let fixture = Fixture::new();
    for (mode, external) in [("owned", false), ("external", true)] {
        let (client, startup) = crate::client::Client::starting(fixture.root.clone());
        if external {
            startup.external_ready();
        } else {
            startup.ready(&fixture.node).unwrap();
        }
        let path = fixture.root.join(format!("picked-{mode}.txt"));
        let bytes = format!("original picked {mode}");
        fs::write(&path, &bytes).unwrap();
        let placed = fixture
            .rt
            .block_on(client.chat_put_paths(
                ID,
                &fixture.lease,
                vec![path.display().to_string(); 2],
                "",
            ))
            .unwrap();
        assert_eq!(placed[0], placed[1]);
        assert_eq!(fs::read(&placed[0]).unwrap(), bytes.as_bytes());
        let into = fixture.root.join(format!("chosen-{mode}"));
        fs::create_dir(&into).unwrap();
        let custom = fixture
            .rt
            .block_on(client.chat_put_paths(
                ID,
                &fixture.lease,
                vec![path.display().to_string()],
                into.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(Path::new(&custom[0]).parent(), Some(into.as_path()));
        let mut raw = vec![0x81; khor_node::proto::MAX_FRAME + 4096];
        raw[0] = u8::from(external);
        let saved = fixture
            .rt
            .block_on(client.chat_put(
                ID,
                &fixture.lease,
                &format!("raw-{mode}.bin"),
                "",
                raw.clone(),
            ))
            .unwrap();
        assert_eq!(fs::read(saved).unwrap(), raw);
        assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        assert_eq!(
            fs::read_dir(fixture.root.join(".khor/uploads/chat"))
                .unwrap()
                .count(),
            0
        );
    }
    fixture.finish();
}

#[test]
fn unavailable_and_retired_owners_never_stage_or_copy_files_for_a_still_live_chat_attachment() {
    let mut fixture = Fixture::new();
    for state in 0..3 {
        let (client, startup) = crate::client::Client::starting(fixture.root.clone());
        if state == 1 {
            startup.finished(Ok(()));
        }
        if state == 2 {
            startup.finished(Err("original startup failure".into()));
        }
        assert!(
            fixture
                .rt
                .block_on(client.chat_put(
                    ID,
                    &fixture.lease,
                    "never-staged.txt",
                    "",
                    b"never staged".to_vec()
                ))
                .is_err()
        );
        assert!(!fixture.root.join(".khor/uploads/chat").exists());
    }
    let (client, startup) = crate::client::Client::starting(fixture.root.clone());
    startup.ready(&fixture.node).unwrap();
    let source = fixture.root.join("retained-after-stop.txt");
    fs::write(&source, b"the original source").unwrap();
    fixture.stop_node();
    assert!(file_target(&fixture.root, ID, &fixture.lease).is_ok());
    assert!(
        fixture
            .rt
            .block_on(client.chat_put_paths(
                ID,
                &fixture.lease,
                vec![source.display().to_string()],
                ""
            ))
            .is_err()
    );
    assert!(
        !fixture
            .root
            .join("khor-drop/retained-after-stop.txt")
            .exists()
    );
    assert_eq!(fs::read(source).unwrap(), b"the original source");
    fixture.finish();
}

struct AtEof {
    bytes: std::io::Cursor<Vec<u8>>,
    then: Option<Box<dyn FnOnce() + Send>>,
}
impl Read for AtEof {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.bytes.read(out)?;
        if n == 0
            && let Some(then) = self.then.take()
        {
            then();
        }
        Ok(n)
    }
}

#[test]
fn the_managed_raw_path_keeps_both_original_lease_checks_and_cleans_a_revoked_stage() {
    let fixture = Fixture::new();
    struct NeverRead;
    impl Read for NeverRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("an invalid attachment lease read the body")
        }
    }
    assert!(
        put_with(
            &fixture.root,
            ID,
            "wrong original lease",
            "ignored.txt",
            String::new(),
            true,
            &mut NeverRead,
            |_, _, _, _| panic!("an invalid lease dispatched files")
        )
        .is_err()
    );
    assert!(!fixture.root.join(".khor/uploads/chat").exists());
    let root = fixture.root.clone();
    let lease = fixture.lease.clone();
    let mut body = AtEof {
        bytes: std::io::Cursor::new(b"original staged body".to_vec()),
        then: Some(Box::new(move || chat_leave(&root, ID, &lease).unwrap())),
    };
    assert!(
        put_with(
            &fixture.root,
            ID,
            &fixture.lease,
            "ignored.txt",
            String::new(),
            true,
            &mut body,
            |_, _, _, _| panic!("a revoked post-stage lease dispatched files")
        )
        .is_err()
    );
    assert_eq!(
        fs::read_dir(fixture.root.join(".khor/uploads/chat"))
            .unwrap()
            .count(),
        0
    );
    assert!(!fixture.root.join("khor-drop/ignored.txt").exists());
    fixture.finish();
}

#[derive(Debug)]
struct StageStall {
    path: PathBuf,
    guardian: Option<fs::File>,
}
impl StageStall {
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|f| fs::read_link(f.path()).is_ok_and(|p| p == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, b"original external staged body").unwrap();
            file.write_all(b"original external staged body").unwrap();
        }
    }
}
impl Drop for StageStall {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn an_external_managed_raw_upload_keeps_its_stage_until_physical_return_after_the_callers_runtime_exits()
 {
    let fixture = Fixture::new();
    let caller = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let root = fixture.root.clone();
    let lease = fixture.lease.clone();
    let uploads = root.join(".khor/uploads/chat");
    let (staged, stage) = mpsc::channel();
    let (done, result) = mpsc::channel();
    let upload = caller.spawn_blocking(move || {
        let mut body = AtEof {
            bytes: std::io::Cursor::new(b"original external staged body".to_vec()),
            then: Some(Box::new(move || {
                let directory = fs::read_dir(uploads)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                let path = directory.join("external.txt");
                fs::remove_file(&path).unwrap();
                assert!(
                    std::process::Command::new("mkfifo")
                        .arg(&path)
                        .status()
                        .unwrap()
                        .success()
                );
                let guardian = fs::File::options()
                    .read(true)
                    .write(true)
                    .open(&path)
                    .unwrap();
                staged
                    .send(StageStall {
                        path,
                        guardian: Some(guardian),
                    })
                    .unwrap();
            })),
        };
        let published = root.clone();
        let saved = put_with(
            &root,
            ID,
            &lease,
            "external.txt",
            String::new(),
            true,
            &mut body,
            move |machine, paths, into, stage| {
                khor_node::face_chat_files::on_published(
                    &published,
                    khor_node::face_chat_files::Request {
                        machine,
                        into,
                        stage,
                    },
                    paths,
                )
            },
        );
        done.send(saved).unwrap();
    });
    let mut blocked = stage.recv_timeout(Duration::from_secs(8)).unwrap();
    until(|| blocked.reading());
    upload.abort();
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(blocked.path.exists());
    assert!(matches!(result.try_recv(), Err(mpsc::TryRecvError::Empty)));
    let directory = blocked.path.parent().unwrap().to_owned();
    blocked.release();
    let saved = result
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(saved).unwrap(), b"original external staged body");
    assert!(!directory.exists());
    fixture.finish();
}
