use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

#[path = "agent_runtime_test_util.rs"]
mod util;

fn witnesses() -> &'static Mutex<HashMap<PathBuf, mpsc::Sender<String>>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, mpsc::Sender<String>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

pub(super) fn record_runtime(root: &Path) {
    if let Some(send) = witnesses().lock().unwrap().get(root).cloned() {
        tokio::runtime::Handle::current().spawn(async move {
            let _ = send.send(std::thread::current().name().unwrap().to_owned());
        });
    }
}

struct Witness(PathBuf);
impl Drop for Witness {
    fn drop(&mut self) {
        witnesses().lock().unwrap().remove(&self.0);
    }
}

#[test]
fn a_complete_real_batch_keeps_the_actual_runtime_original_receipts_and_duplicate_paths() {
    let rt = runtime("chat-files-actual-owner", 2);
    let foreign = runtime("chat-files-foreign", 2);
    let (root, node, server) = util::serve(&rt);
    let source = root.path().join("original.txt");
    fs::write(&source, b"original complete bytes").unwrap();
    let paths = vec![source.display().to_string(); 2];
    let (send, receive) = mpsc::channel();
    witnesses()
        .lock()
        .unwrap()
        .insert(root.path().to_owned(), send);
    let _witness = Witness(root.path().to_owned());
    let publication = fs::read(root.path().join(".khor/endpoint.json")).unwrap();
    fs::remove_file(root.path().join(".khor/endpoint.json")).unwrap();
    let batch = foreign.block_on(async {
        node.submit_chat_files(None, paths.clone(), String::new())
            .unwrap()
            .unwrap()
    });
    let result = batch.wait().unwrap();
    let executor = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        result,
        vec![
            root.path()
                .join("khor-drop/original.txt")
                .display()
                .to_string();
            2
        ]
    );
    assert_eq!(fs::read(&result[0]).unwrap(), b"original complete bytes");
    assert_eq!(fs::read(&source).unwrap(), b"original complete bytes");
    assert_eq!(
        fs::read_dir(root.path().join("khor-drop")).unwrap().count(),
        1
    );
    let receipt = crate::road::receipt(
        root.path(),
        &crate::files::digest(b"original complete bytes"),
    )
    .unwrap();
    assert_eq!(receipt.path, Path::new(&result[0]));
    assert_eq!(receipt.from, node.device_str());
    let custom = root.path().join("custom");
    fs::create_dir(&custom).unwrap();
    assert_eq!(
        node.submit_chat_files(None, paths, custom.display().to_string())
            .unwrap()
            .unwrap()
            .wait()
            .unwrap(),
        vec![custom.join("original.txt").display().to_string(); 2]
    );
    fs::write(root.path().join(".khor/endpoint.json"), publication).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
    assert_eq!(executor, "chat-files-actual-owner");
}

#[test]
fn a_later_file_error_retains_the_original_earlier_landing_and_receipt() {
    let rt = runtime("chat-files-partial", 2);
    let (root, node, server) = util::serve(&rt);
    let first = root.path().join("first.txt");
    fs::write(&first, b"first survives").unwrap();
    let result = node
        .submit_chat_files(
            None,
            vec![
                first.display().to_string(),
                root.path().join("absent.txt").display().to_string(),
            ],
            String::new(),
        )
        .unwrap()
        .unwrap()
        .wait();
    assert!(result.is_err());
    let landed = root.path().join("khor-drop/first.txt");
    assert_eq!(fs::read(&landed).unwrap(), b"first survives");
    assert_eq!(
        crate::road::receipt(root.path(), &crate::files::digest(b"first survives"))
            .unwrap()
            .path,
        landed
    );
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
}

struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    payload: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, payload: &[u8]) -> Self {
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
            payload: payload.to_vec(),
        }
    }
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|entry| fs::read_link(entry.path()).is_ok_and(|path| path == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut guardian) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.payload).unwrap();
            guardian.write_all(&self.payload).unwrap();
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn an_accepted_whole_batch_continues_after_its_observer_and_foreign_runtime_leave() {
    let rt = runtime("chat-files-persistent-owner", 2);
    let caller = runtime("chat-files-departing-caller", 2);
    let (root, node, server) = util::serve(&rt);
    let mut stall = ReadStall::new(root.path().join("first.txt"), b"first real source");
    let second = root.path().join("second.txt");
    fs::write(&second, b"second real source").unwrap();
    let physical = node.clone();
    let paths = vec![
        stall.path.display().to_string(),
        second.display().to_string(),
    ];
    let watching = caller.spawn(async move {
        let batch = physical
            .submit_chat_files(None, paths, String::new())
            .unwrap()
            .unwrap();
        tokio::task::spawn_blocking(move || batch.wait())
            .await
            .unwrap()
    });
    until(|| stall.reading());
    watching.abort();
    assert!(caller.block_on(watching).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!root.path().join("khor-drop/second.txt").exists());
    stall.release();
    until(|| {
        root.path().join("khor-drop/second.txt").exists()
            && crate::khor_agent::runtime::idle(root.path())
    });
    assert_eq!(
        fs::read(root.path().join("khor-drop/first.txt")).unwrap(),
        b"first real source"
    );
    assert_eq!(
        fs::read(root.path().join("khor-drop/second.txt")).unwrap(),
        b"second real source"
    );
    close(&rt, root.path(), server);
}

#[test]
fn a_started_physical_copy_answers_only_after_return_even_if_its_node_runtime_shuts_down() {
    let rt = runtime("chat-files-shutdown-owner", 2);
    let (root, node, server) = util::serve(&rt);
    let mut stall = ReadStall::new(root.path().join("survives.txt"), b"physical completion");
    let batch = node
        .submit_chat_files(None, vec![stall.path.display().to_string()], String::new())
        .unwrap()
        .unwrap();
    until(|| stall.reading());
    rt.shutdown_timeout(Duration::from_millis(100));
    drop(server);
    assert!(matches!(
        batch.receive.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    stall.release();
    let landed = batch
        .receive
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(&landed[0]).unwrap(), b"physical completion");
    until(|| crate::khor_agent::runtime::idle(root.path()));
}

#[test]
fn two_physical_file_workers_refuse_a_third_batch_without_touching_its_source_or_destination() {
    let rt = runtime("chat-files-shared-seats", 2);
    let (root, node, server) = util::serve(&rt);
    let mut a = ReadStall::new(root.path().join("a.txt"), b"first admitted");
    let mut b = ReadStall::new(root.path().join("b.txt"), b"second admitted");
    let first = node
        .submit_chat_files(None, vec![a.path.display().to_string()], String::new())
        .unwrap()
        .unwrap();
    until(|| a.reading());
    let second = node
        .submit_chat_files(None, vec![b.path.display().to_string()], String::new())
        .unwrap()
        .unwrap();
    until(|| b.reading());
    let extra = root.path().join("extra.txt");
    fs::write(&extra, b"never admitted").unwrap();
    let denied = node
        .submit_chat_files(None, vec![extra.display().to_string()], String::new())
        .unwrap()
        .unwrap()
        .wait();
    assert_eq!(denied.unwrap_err(), khor_catalog::msg::storage_io_busy());
    assert!(!root.path().join("khor-drop/extra.txt").exists());
    assert_eq!(fs::read(extra).unwrap(), b"never admitted");
    a.release();
    b.release();
    first.wait().unwrap();
    second.wait().unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
}

#[test]
fn a_retired_resident_is_refused_while_an_explicit_cold_node_keeps_its_original_facade() {
    let rt = runtime("chat-files-retired", 2);
    let (root, node, server) = util::serve(&rt);
    let source = root.path().join("retained.txt");
    fs::write(&source, b"retained original").unwrap();
    close(&rt, root.path(), server);
    assert!(
        node.submit_chat_files(None, vec![source.display().to_string()], String::new())
            .is_err()
    );
    assert!(!root.path().join("khor-drop/retained.txt").exists());
    let cold = Node::open(root.path().to_owned()).unwrap();
    assert!(
        cold.submit_chat_files(None, vec![source.display().to_string()], String::new())
            .unwrap()
            .is_none()
    );
    let landed = cold
        .land_local_paths(&[source.display().to_string()], "")
        .unwrap();
    assert_eq!(fs::read(&landed[0]).unwrap(), b"retained original");
}
