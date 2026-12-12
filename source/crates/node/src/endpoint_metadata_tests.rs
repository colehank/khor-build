use super::*;
use std::{
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

fn publication(id: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "id": id, "addrs": [], "pid": std::process::id()
    }))
    .unwrap()
}

struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
}
impl ReadStall {
    fn new(root: &Path) -> Self {
        fs::create_dir(root.join(".khor")).unwrap();
        let path = root.join(".khor/endpoint.json");
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let guardian = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        Self {
            path,
            guardian: Some(guardian),
        }
    }
    fn readers(&self) -> usize {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|entry| fs::read_link(entry.path()).is_ok_and(|path| path == self.path))
            .count()
            .saturating_sub(usize::from(self.guardian.is_some()))
    }
    fn release(&mut self) {
        if let Some(mut guardian) = self.guardian.take() {
            let bytes = publication("first");
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, &bytes).unwrap();
            guardian.write_all(&bytes).unwrap();
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn until(rt: &tokio::runtime::Runtime, mut ready: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !ready() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    });
}

fn callers(root: &Path) -> usize {
    endpoint_reads()
        .lock()
        .unwrap()
        .get(root)
        .and_then(std::sync::Weak::upgrade)
        .map_or(0, |read| std::sync::Arc::strong_count(&read) - 1)
}

#[test]
fn thirty_two_endpoint_callers_share_one_read_and_completed_publications_are_fresh() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    let mut stall = ReadStall::new(root.path());
    let mut tasks = Vec::new();
    for _ in 0..CONTENT_RESPONSES {
        let path = root.path().to_owned();
        tasks.push(rt.spawn(async move { endpoint_file_async(&path).await }));
    }
    until(&rt, || {
        stall.readers() == 1 && callers(root.path()) == CONTENT_RESPONSES
    });
    let cancelled = tasks.pop().unwrap();
    cancelled.abort();
    assert!(matches!(rt.block_on(cancelled), Err(error) if error.is_cancelled()));
    until(&rt, || callers(root.path()) == CONTENT_RESPONSES - 1);
    assert_eq!(
        stall.readers(),
        1,
        "one physical publication read owns the burst"
    );
    stall.release();
    for task in tasks {
        assert_eq!(rt.block_on(task).unwrap().unwrap().unwrap().id, "first");
    }
    fs::write(&stall.path, publication("second")).unwrap();
    assert_eq!(
        rt.block_on(endpoint_file_async(root.path()))
            .unwrap()
            .unwrap()
            .id,
        "second"
    );
    fs::remove_file(&stall.path).unwrap();
    assert!(
        rt.block_on(endpoint_file_async(root.path()))
            .unwrap()
            .is_none()
    );
}

#[test]
fn an_expired_endpoint_initializer_does_not_expire_another_callers_budget() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    let mut stall = ReadStall::new(root.path());
    let began = tokio::time::Instant::now();
    let path = root.path().to_owned();
    let first = rt.spawn(crate::deadline::scope(
        began + Duration::from_millis(400),
        async move { endpoint_file_async(&path).await },
    ));
    until(&rt, || stall.readers() == 1);
    let path = root.path().to_owned();
    let second = rt.spawn(async move { endpoint_file_async(&path).await });
    until(&rt, || callers(root.path()) == 2);
    let first = rt.block_on(first).unwrap();
    assert!(first.is_err() && began.elapsed() < Duration::from_millis(1400));
    assert!(
        !second.is_finished() && stall.readers() == 1,
        "the later caller and the original physical read both remain owned"
    );
    stall.release();
    assert_eq!(rt.block_on(second).unwrap().unwrap().unwrap().id, "first");
}
