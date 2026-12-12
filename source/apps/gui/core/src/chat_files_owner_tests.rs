use super::*;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const ID: &str = "gui/chat-files-owner-control";

struct Fixture {
    root: PathBuf,
    runtime: tokio::runtime::Runtime,
    node: Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
    lease: String,
    _peer: TcpStream,
}

fn until(check: impl Fn() -> bool) {
    let by = Instant::now() + Duration::from_secs(8);
    while !check() {
        assert!(
            Instant::now() < by,
            "the original physical operation did not advance"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-chat-files-{}",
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
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let node = Node::open_hosting(root.clone(), "chat-files-owner-control", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = runtime.spawn(node.serve_with(move |node| {
            send.send(node.clone()).ok();
            khor_node::face::WebStatus::Disabled
        }));
        let node = runtime.block_on(async {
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
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (peer, _) = listener.accept().unwrap();
        open_chat_with(crate::rejoin::Owner::client(&root), ID, &lease, || {
            Ok((khor_node::gui_host::Attached { stream }, None))
        })
        .unwrap();
        Self {
            root,
            runtime,
            node,
            server: Some(server),
            lease,
            _peer: peer,
        }
    }
    fn transfer(&self) -> crate::term::ResidentTransfer<'_> {
        crate::term::ResidentTransfer::new(&self.node, self.runtime.handle())
    }
    fn stop_node(&mut self) {
        if let Some(server) = self.server.take() {
            assert_eq!(
                self.runtime
                    .block_on(khor_node::link::stop_serving(&self.root))
                    .unwrap(),
                khor_node::khor_agent::RuntimeClose::Closed
            );
            self.runtime.block_on(server).unwrap().unwrap();
        }
    }
    fn finish(mut self) {
        let _ = chat_leave(&self.root, ID, &self.lease);
        self.stop_node();
        fs::remove_dir_all(&self.root).unwrap();
    }
}

struct AtEof {
    bytes: std::io::Cursor<Vec<u8>>,
    then: Option<Box<dyn FnOnce() + Send>>,
}
impl Read for AtEof {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let count = self.bytes.read(out)?;
        if count == 0
            && let Some(then) = self.then.take()
        {
            then();
        }
        Ok(count)
    }
}

#[test]
fn raw_upload_checks_the_original_lease_before_and_after_staging_and_cleans_a_revoked_stage() {
    let fixture = Fixture::new();
    struct UnexpectedRead(Arc<AtomicBool>);
    impl Read for UnexpectedRead {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            self.0.store(true, Ordering::SeqCst);
            Err(std::io::Error::other(
                "an invalid lease must not read the body",
            ))
        }
    }
    let read = Arc::new(AtomicBool::new(false));
    assert!(
        chat_put_in(
            &fixture.root,
            Some(fixture.transfer()),
            ID,
            "invalid-lease",
            "ignored.txt",
            "",
            &mut UnexpectedRead(read.clone())
        )
        .is_err()
    );
    assert!(!read.load(Ordering::SeqCst));
    assert!(!fixture.root.join(".khor/uploads/chat").exists());
    let root = fixture.root.clone();
    let lease = fixture.lease.clone();
    let mut body = AtEof {
        bytes: std::io::Cursor::new(b"original staged bytes".to_vec()),
        then: Some(Box::new(move || chat_leave(&root, ID, &lease).unwrap())),
    };
    assert!(
        chat_put_in(
            &fixture.root,
            Some(fixture.transfer()),
            ID,
            &fixture.lease,
            "ignored.txt",
            "",
            &mut body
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
    let source = fixture.root.join("cold-control.txt");
    fs::write(&source, b"explicit cold facade").unwrap();
    let cold = fixture.root.join("explicit-cold");
    fs::create_dir(&cold).unwrap();
    let landed = put_paths_on(&cold, None, &[source.display().to_string()], "").unwrap();
    assert_eq!(fs::read(&landed[0]).unwrap(), b"explicit cold facade");
    fixture.finish();
}

struct StageStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    bytes: Vec<u8>,
}
impl StageStall {
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|e| fs::read_link(e.path()).is_ok_and(|path| path == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.bytes).unwrap();
            file.write_all(&self.bytes).unwrap();
        }
    }
}
impl Drop for StageStall {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn a_real_raw_stage_stays_until_the_actual_copy_finishes_after_the_caller_runtime_exits() {
    let fixture = Fixture::new();
    let caller = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (staged, stage) = mpsc::channel();
    let (done, result) = mpsc::channel();
    let root = fixture.root.clone();
    let node = fixture.node.clone();
    let runtime = fixture.runtime.handle().clone();
    let lease = fixture.lease.clone();
    let uploads = root.join(".khor/uploads/chat");
    let upload = caller.spawn_blocking(move || {
        let mut body = AtEof {
            bytes: std::io::Cursor::new(b"original raw body".to_vec()),
            then: Some(Box::new(move || {
                let dir = fs::read_dir(uploads)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                let path = dir.join("original.txt");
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
                        bytes: b"original raw body".to_vec(),
                    })
                    .unwrap();
            })),
        };
        let placed = chat_put_in(
            &root,
            Some(crate::term::ResidentTransfer::new(&node, &runtime)),
            ID,
            &lease,
            "original.txt",
            "",
            &mut body,
        );
        done.send(placed).unwrap();
    });
    let mut stalled = stage.recv_timeout(Duration::from_secs(8)).unwrap();
    until(|| stalled.reading());
    upload.abort();
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(stalled.path.exists());
    assert!(result.try_recv().is_err());
    assert!(!fixture.root.join("khor-drop/original.txt").exists());
    let directory = stalled.path.parent().unwrap().to_owned();
    stalled.release();
    let placed = result
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(&placed).unwrap(), b"original raw body");
    assert!(!directory.exists());
    fixture.finish();
}

#[test]
fn an_independent_chat_attachment_does_not_let_a_retired_node_copy_new_files() {
    let mut fixture = Fixture::new();
    let source = fixture.root.join("after-retirement.txt");
    fs::write(&source, b"the original source stays").unwrap();
    fixture.stop_node();
    assert!(chat_of(&fixture.root, ID, &fixture.lease).is_ok());
    let placed = chat_put_paths_in(
        &fixture.root,
        Some(fixture.transfer()),
        ID,
        &fixture.lease,
        &[source.display().to_string()],
        "",
    );
    let copied = fixture.root.join("khor-drop/after-retirement.txt").exists();
    assert_eq!(fs::read(&source).unwrap(), b"the original source stays");
    fixture.finish();
    // Keep cleanup before the original-product negative assertion.
    assert!(
        placed.is_err(),
        "the retired supplied Node copied a new file: {placed:?}"
    );
    assert!(!copied);
}
