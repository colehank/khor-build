use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::mpsc,
};

#[path = "agent_runtime_test_util.rs"]
mod util;

fn request() -> Request {
    Request {
        machine: None,
        into: String::new(),
        stage: None,
    }
}
fn long_directory(root: &Path, name: &str) -> PathBuf {
    let mut path = root.join(name);
    for index in 0..6 {
        path.push(format!("{index}{}", "d".repeat(160)));
    }
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn the_real_authenticated_owner_returns_complete_valid_path_and_result_vectors_beyond_control_frames()
 {
    let rt = runtime("chat-stream-complete-owner", 2);
    let (root, node, server) = util::serve(&rt);
    let picked = long_directory(root.path(), "picked").join("original.txt");
    let into = long_directory(root.path(), "landed");
    fs::write(&picked, b"complete original picked bytes").unwrap();
    let expected = into.join("original.txt").display().to_string();
    let count = crate::proto::MAX_FRAME / expected.len().min(picked.as_os_str().len()) + 16;
    let paths = vec![picked.display().to_string(); count];
    assert!(crate::proto::encode(&paths).unwrap().len() > crate::proto::MAX_FRAME);
    let output = on_published(
        root.path(),
        Request {
            into: into.display().to_string(),
            ..request()
        },
        paths,
    )
    .unwrap();
    assert_eq!(output, vec![expected.clone(); count]);
    assert!(
        crate::proto::encode(&ipc::Reply::FaceChatFiles { paths: output })
            .unwrap()
            .len()
            > crate::proto::MAX_FRAME
    );
    assert_eq!(
        fs::read(expected).unwrap(),
        b"complete original picked bytes"
    );
    assert_eq!(fs::read_dir(into).unwrap().count(), 1);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
    drop(node);
}

struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    bytes: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, bytes: &[u8]) -> Self {
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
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
        Self {
            path,
            guardian: Some(guardian),
            bytes: bytes.to_vec(),
        }
    }
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|f| fs::read_link(f.path()).is_ok_and(|path| path == self.path))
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
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}

fn begin(root: &Path, request: Request) -> TcpStream {
    let target = crate::link::chat_files_target(root).unwrap().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", target.port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let bytes = crate::proto::encode(&ipc::Handoff {
        cookie: target.cookie,
        op: ipc::Op::FaceChatFiles { request },
    })
    .unwrap();
    stream
        .write_all(
            &ipc::lease::header(
                bytes.len(),
                tokio::time::Instant::now() + ipc::DEADLINE_LOCAL,
            )
            .unwrap(),
        )
        .unwrap();
    stream.write_all(&bytes).unwrap();
    let mut prefix = [0; 10];
    stream.read_exact(&mut prefix).unwrap();
    assert_eq!(&prefix[..9], MAGIC);
    assert_eq!(prefix[9], READY);
    stream
}

#[test]
fn disconnected_streams_keep_raw_sources_and_picked_batch_lifetimes_until_original_copy_returns() {
    let rt = runtime("chat-stream-disconnect-owner", 2);
    let (root, _node, server) = util::serve(&rt);
    for raw in [true, false] {
        let name = format!("original-{raw}.txt");
        let bytes = format!("original streamed body {raw}").into_bytes();
        let path = if raw {
            let directory = root.path().join(".khor/uploads/chat/real-disconnect-stage");
            fs::create_dir_all(&directory).unwrap();
            directory.join(&name)
        } else {
            root.path().join(&name)
        };
        fs::write(&path, &bytes).unwrap();
        let source = if raw {
            super::super::stage::Source::new(root.path(), &path).unwrap()
        } else {
            super::super::stage::Source::batch(root.path()).unwrap()
        };
        let token = source.token();
        let directory = root.path().join(".khor/uploads/chat").join(
            serde_json::to_value(&token).unwrap()["directory"]
                .as_str()
                .unwrap(),
        );
        let mut blocked = ReadStall::new(path.clone(), &bytes);
        let mut stream = begin(
            root.path(),
            Request {
                stage: Some(token),
                ..request()
            },
        );
        codec::write(&vec![path.display().to_string()], &mut stream).unwrap();
        until(|| blocked.reading());
        drop(stream);
        let (done, finished) = mpsc::channel();
        let cleanup = std::thread::spawn(move || {
            drop(source);
            done.send(()).unwrap();
        });
        assert!(finished.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(path.exists());
        assert!(!crate::khor_agent::runtime::idle(root.path()));
        blocked.release();
        finished.recv_timeout(Duration::from_secs(8)).unwrap();
        cleanup.join().unwrap();
        until(|| crate::khor_agent::runtime::idle(root.path()));
        assert_eq!(
            fs::read(root.path().join("khor-drop").join(name)).unwrap(),
            bytes
        );
        assert!(!directory.exists());
        if !raw {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }
    close(&rt, root.path(), server);
}

#[test]
fn progress_keeps_a_real_batch_observed_beyond_both_control_and_far_request_budgets() {
    let rt = runtime("chat-stream-long-owner", 2);
    let (root, _node, server) = util::serve(&rt);
    let mut blocked = ReadStall::new(
        root.path().join("long.txt"),
        b"finished after original control budgets",
    );
    let paths = vec![blocked.path.display().to_string()];
    let home = root.path().to_owned();
    let (done, finished) = mpsc::channel();
    let client = std::thread::spawn(move || {
        done.send(on_published(&home, request(), paths)).unwrap();
    });
    until(|| blocked.reading());
    std::thread::sleep(ipc::DEADLINE_FAR + Duration::from_millis(500));
    assert!(matches!(
        finished.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    blocked.release();
    let result = finished
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
    client.join().unwrap();
    assert_eq!(
        fs::read(&result[0]).unwrap(),
        b"finished after original control budgets"
    );
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
}

#[test]
fn absent_and_old_capabilities_or_a_wrong_cookie_cannot_create_a_cold_identity_or_copy_files() {
    let absent = tempfile::tempdir().unwrap();
    assert!(on_published(absent.path(), request(), vec!["not opened".into()]).is_err());
    assert!(!absent.path().join(".khor").exists());
    let rt = runtime("chat-stream-refusal-owner", 2);
    let (root, _node, server) = util::serve(&rt);
    let original = fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    let source = root.path().join("never-admitted.txt");
    fs::write(&source, b"original").unwrap();
    for field in ["face_chat_files", "ipc_cookie", "ipc_max_version"] {
        let mut value: serde_json::Value = serde_json::from_slice(&original).unwrap();
        value[field] = match field {
            "face_chat_files" => false.into(),
            "ipc_cookie" => "wrong original cookie".into(),
            _ => 1.into(),
        };
        fs::write(
            root.path().join(".khor/endpoint.json"),
            serde_json::to_vec(&value).unwrap(),
        )
        .unwrap();
        assert!(on_published(root.path(), request(), vec![source.display().to_string()]).is_err());
        assert!(!root.path().join("khor-drop/never-admitted.txt").exists());
    }
    assert_eq!(fs::read(source).unwrap(), b"original");
    fs::write(root.path().join(".khor/endpoint.json"), original).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
}

#[test]
fn wrong_result_kinds_truncation_and_extra_reply_data_stay_unconfirmed_without_replay() {
    let rt = runtime("chat-stream-lost-result", 2);
    let (root, _node, server) = util::serve(&rt);
    let original = fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    for mode in 0..4 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut publication: serde_json::Value = serde_json::from_slice(&original).unwrap();
        publication["ipc_port"] = listener.local_addr().unwrap().port().into();
        fs::write(
            root.path().join(".khor/endpoint.json"),
            serde_json::to_vec(&publication).unwrap(),
        )
        .unwrap();
        let peer = listener.try_clone().unwrap();
        let mock = std::thread::spawn(move || {
            let (mut stream, _) = peer.accept().unwrap();
            let mut header = [0; 21];
            stream.read_exact(&mut header).unwrap();
            let length = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
            assert!(length <= crate::proto::MAX_FRAME);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let handoff: ipc::Handoff = rmp_serde::from_slice(&body).unwrap();
            assert!(matches!(handoff.op, ipc::Op::FaceChatFiles { .. }));
            stream.write_all(MAGIC).unwrap();
            stream.write_all(&[READY]).unwrap();
            let paths: Vec<String> = codec::read(&mut stream).unwrap();
            stream.write_all(&[FINAL]).unwrap();
            let reply = if mode == 0 {
                ipc::Reply::FaceAgentRegistry {
                    reply: crate::face_agent_registry::Reply::Registered,
                }
            } else {
                ipc::Reply::FaceChatFiles {
                    paths: if mode == 3 { Vec::new() } else { paths.clone() },
                }
            };
            let mut bytes = Vec::new();
            codec::write(&reply, &mut bytes).unwrap();
            if mode == 1 {
                bytes.truncate(bytes.len() - 2);
            }
            if mode == 2 {
                bytes.push(19);
            }
            stream.write_all(&bytes).unwrap();
            stream.shutdown(std::net::Shutdown::Write).unwrap();
            paths
        });
        let relative = "original-client-relative-path";
        let error = on_published(root.path(), request(), vec![relative.into()]).unwrap_err();
        let pending = msg::storage_io_write_pending().to_string();
        assert!(error.starts_with(pending.as_str()));
        assert_eq!(
            mock.join().unwrap(),
            vec![
                std::env::current_dir()
                    .unwrap()
                    .join(relative)
                    .display()
                    .to_string()
            ]
        );
        listener.set_nonblocking(true).unwrap();
        assert!(
            matches!(listener.accept(),Err(error)if error.kind()==std::io::ErrorKind::WouldBlock)
        );
    }
    fs::write(root.path().join(".khor/endpoint.json"), original).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
}
