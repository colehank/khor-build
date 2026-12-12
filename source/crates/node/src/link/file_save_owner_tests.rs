use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Mutex, OnceLock, mpsc},
    time::Duration,
};

#[path = "../agent_runtime_test_util.rs"]
mod util;

fn witnesses() -> &'static Mutex<HashMap<PathBuf, mpsc::Sender<Option<String>>>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, mpsc::Sender<Option<String>>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

// Observe the executor entered by the real physical save worker. The original
// hash, conflict check, write and fsync still run immediately after this probe.
pub(super) fn record_runtime(path: &str) {
    let send = witnesses().lock().unwrap().get(Path::new(path)).cloned();
    if let Some(send) = send {
        tokio::runtime::Handle::current().spawn(async move {
            let _ = send.send(std::thread::current().name().map(str::to_owned));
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
fn a_real_decoded_save_uses_the_actual_residents_executor_and_original_digest_receipt() {
    let rt = runtime("file-save-actual-owner", 2);
    let caller = runtime("file-save-foreign-caller", 2);
    let (root, node, server) = util::serve(&rt);
    let path = root.path().join("actual-save.txt");
    fs::write(&path, b"original").unwrap();
    let (send, receive) = mpsc::channel();
    witnesses().lock().unwrap().insert(path.clone(), send);
    let _witness = Witness(path.clone());
    let saved = caller
        .block_on(node.save_resident(
            "",
            path.to_str().unwrap(),
            &files::digest(b"original"),
            b"written by the actual owner".to_vec(),
        ))
        .unwrap();
    let executor = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"written by the actual owner");
    assert_eq!(saved.1, files::digest(b"written by the actual owner"));
    close(&rt, root.path(), server);
    // Close before the old-product negative assertion, preserving its cleanup.
    assert_eq!(executor.as_deref(), Some("file-save-actual-owner"));
}

struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    payload: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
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
        Self {
            path,
            guardian: Some(guardian),
            payload,
        }
    }
    fn reading(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|p| fs::read_link(p.path()).is_ok_and(|p| p == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut file) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &self.payload).unwrap();
            file.write_all(&self.payload).unwrap();
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn an_original_save_already_hashing_keeps_its_body_and_generation_after_foreign_runtime_exit() {
    let rt = runtime("file-save-io-owner", 2);
    let caller = runtime("file-save-io-caller", 2);
    let (root, node, server) = util::serve(&rt);
    let path = root.path().join("blocked-original-save.txt");
    fs::write(&path, b"original").unwrap();
    let mut stall = ReadStall::new(path.clone(), b"original".to_vec());
    let actual = node.clone();
    let target = path.clone();
    let saving = caller.spawn(async move {
        actual
            .save_resident(
                "",
                target.to_str().unwrap(),
                &files::digest(b"original"),
                b"original confirmed writer".to_vec(),
            )
            .await
    });
    until(|| stall.reading());
    saving.abort();
    assert!(caller.block_on(saving).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    stall.release();
    until(|| {
        fs::read(&path).is_ok_and(|bytes| bytes == b"original confirmed writer")
            && crate::khor_agent::runtime::idle(root.path())
    });
    close(&rt, root.path(), server);
}

#[test]
fn a_retired_actual_save_owner_cannot_admit_a_new_body_or_change_the_original_file() {
    let rt = runtime("file-save-retired-owner", 2);
    let (root, node, server) = util::serve(&rt);
    let path = root.path().join("retained-original-save.txt");
    fs::write(&path, b"original").unwrap();
    close(&rt, root.path(), server);
    assert!(
        rt.block_on(node.save_resident(
            "",
            path.to_str().unwrap(),
            &files::digest(b"original"),
            b"late body".to_vec()
        ))
        .is_err()
    );
    assert_eq!(fs::read(path).unwrap(), b"original");
}
