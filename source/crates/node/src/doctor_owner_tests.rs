use super::*;
use serde_json::json;
use std::fs;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let n = Arc::new(Node::open_hosting(root.path().to_owned(), "doctor-physical", false).unwrap());
    (root, n)
}
fn until(rt: &tokio::runtime::Runtime, mut ready: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(8), async {
            while !ready() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
}
fn store(n: Arc<Node>) -> impl Future<Output = Check> {
    let root = n.root().clone();
    execution::context(Some(n), true, timed("store", check_store(root)))
}

#[cfg(target_os = "linux")]
struct Fifo(PathBuf, fs::File, usize);
#[cfg(target_os = "linux")]
impl Fifo {
    fn new(root: &Path) -> Self {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let path = root.join(".khor/doctor.probe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        let mut filled = 0;
        loop {
            match (&file).write(&[0; 4096]) {
                Ok(n) => {
                    assert!(n > 0);
                    filled += n;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("fill synthetic FIFO: {e}"),
            }
        }
        assert!(filled > 0);
        Self(path, file, filled)
    }
    fn owners(&self) -> usize {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|entry| fs::read_link(entry.path()).is_ok_and(|path| path == self.0))
            .count()
    }
    fn read(&self) -> Vec<u8> {
        use std::io::Read;
        let mut bytes = vec![0; self.2 + 6];
        let mut read = 0;
        let by = Instant::now() + Duration::from_secs(8);
        while read < bytes.len() {
            match (&self.1).read(&mut bytes[read..]) {
                Ok(n) => {
                    assert!(n > 0);
                    read += n;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < by, "original doctor writer never finished");
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("read synthetic FIFO: {e}"),
            }
        }
        assert!(bytes[..self.2].iter().all(|b| *b == 0));
        bytes[self.2..].to_vec()
    }
}
#[cfg(target_os = "linux")]
impl Drop for Fifo {
    fn drop(&mut self) {
        // A failed assertion must also free space for our admitted writer
        // before the runtime waits for its physical blocking jobs.
        use std::io::Read;
        let mut bytes = [0; 4096];
        while matches!((&self.1).read(&mut bytes),Ok(n) if n>0) {}
    }
}

#[cfg(target_os = "linux")]
#[test]
fn timed_out_original_probe_keeps_its_actual_node_and_store_seat_until_the_fifo_write_finishes() {
    let rt = runtime();
    let (root, n) = node();
    let fifo = Fifo::new(root.path());
    let before = fifo.owners();
    let weak = Arc::downgrade(&n);
    let began = Instant::now();
    let work = rt.spawn(store(n));
    until(&rt, || fifo.owners() > before);
    let row = rt.block_on(work).unwrap();
    assert_eq!(row.state, Health::Unmeasured);
    assert!(row.fix.is_none() && began.elapsed() >= CHECK_TIMEOUT);
    assert!(weak.upgrade().is_some());
    assert_eq!(execution::available("store").0, 0);
    let other = rt.block_on(timed("identity", check_identity(root.path().to_owned())));
    assert_eq!(other.state, Health::Ok, "another key must still finish");
    assert_eq!(fifo.read(), b"doctor");
    until(&rt, || {
        weak.upgrade().is_none() && execution::available("store") == (1, 8)
    });
    assert!(!root.path().join(".khor/doctor.probe").exists());
    eprintln!(
        "DOCTOR_FIFO original_three_seconds=true actual_full_fifo_write=true node_and_store_seat_retained=true unrelated_identity_completes=true original_doctor_bytes_then_remove=true"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn eight_waiters_share_their_inherited_deadline_and_never_start_late_store_probes() {
    let rt = runtime();
    let (root, n) = node();
    let fifo = Fifo::new(root.path());
    let before = fifo.owners();
    let owner = n.clone();
    let first = rt.spawn(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(500),
        store(owner),
    ));
    until(&rt, || fifo.owners() > before);
    let by = tokio::time::Instant::now() + Duration::from_millis(700);
    let mut waiting = Vec::new();
    for _ in 0..8 {
        waiting.push(rt.spawn(crate::deadline::scope(by, store(n.clone()))));
    }
    until(&rt, || execution::available("store") == (0, 0));
    let began = Instant::now();
    let ninth = rt.block_on(store(n.clone()));
    assert_eq!(ninth.state, Health::Unmeasured);
    assert!(began.elapsed() < Duration::from_millis(300));
    let cancelled = waiting.pop().unwrap();
    cancelled.abort();
    assert!(rt.block_on(cancelled).unwrap_err().is_cancelled());
    assert_eq!(rt.block_on(first).unwrap().state, Health::Unmeasured);
    for task in waiting {
        assert_eq!(rt.block_on(task).unwrap().state, Health::Unmeasured);
    }
    assert_eq!(execution::available("store"), (0, 8));
    assert_eq!(
        fifo.read(),
        b"doctor",
        "only the original admitted writer may execute"
    );
    until(&rt, || execution::available("store") == (1, 8));
    assert!(!root.path().join(".khor/doctor.probe").exists());
    drop(n);
    eprintln!(
        "DOCTOR_WAIT eight_waiters=true ninth_unmeasured_without_work=true cancelled_waiter_removed=true inherited_deadline_not_restarted=true one_original_fifo_write_only=true"
    );
}

#[test]
fn cancelled_real_blocking_pool_queue_keeps_the_owner_until_discarded_without_a_late_write() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    struct Release(Option<std::sync::mpsc::Sender<()>>);
    impl Drop for Release {
        fn drop(&mut self) {
            if let Some(send) = self.0.take() {
                let _ = send.send(());
            }
        }
    }
    let release = Release(Some(send));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = receive.recv();
    });
    ready.recv_timeout(Duration::from_secs(3)).unwrap();
    let (root, n) = node();
    let weak = Arc::downgrade(&n);
    let request = rt.spawn(store(n));
    until(&rt, || execution::available("store").0 == 0);
    request.abort();
    assert!(rt.block_on(request).unwrap_err().is_cancelled());
    assert!(weak.upgrade().is_some());
    assert!(!root.path().join(".khor/doctor.probe").exists());
    drop(release);
    rt.block_on(occupy).unwrap();
    until(&rt, || {
        weak.upgrade().is_none() && execution::available("store") == (1, 8)
    });
    assert!(!root.path().join(".khor/doctor.probe").exists());
    eprintln!(
        "DOCTOR_POOL actual_saturated_blocking_pool=true cancelled_job_retains_owner_until_discard=true original_probe_never_written=true physical_seat_returns_after_discard=true"
    );
}

#[test]
fn original_doctor_fields_bounded_frames_and_old_hops_bytes_remain_exact() {
    let checks = KEYS
        .iter()
        .enumerate()
        .map(|(i, key)| Check {
            key: (*key).into(),
            group: group(key).into(),
            state: [Health::Ok, Health::Warn, Health::Fail, Health::Unmeasured][i % 4],
            said: format!("original-{key}"),
            fix: None,
        })
        .collect::<Vec<_>>();
    let expected = serde_json::to_value(&checks).unwrap();
    let reply = crate::ipc::Reply::FaceDoctor {
        checks,
        hosts: true,
    };
    let bytes = crate::ipc::encode_reply(&reply).unwrap();
    let crate::ipc::Reply::FaceDoctor { mut checks, hosts } = crate::proto::decode(&bytes).unwrap()
    else {
        panic!("doctor reply");
    };
    assert!(hosts);
    assert_eq!(serde_json::to_value(&checks).unwrap(), expected);
    checks[0].said = "x".repeat(crate::proto::MAX_FRAME + 1);
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(
            &crate::ipc::encode_reply(&crate::ipc::Reply::FaceDoctor {
                checks,
                hosts: true
            })
            .unwrap()
        )
        .unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    for op in [
        crate::ipc::Op::FaceDoctor,
        crate::ipc::Op::FaceDoctorFix {
            key: "identity".into(),
        },
    ] {
        assert_eq!(op.deadline(), crate::ipc::DEADLINE_FAR);
    }
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    eprintln!(
        "DOCTOR_WIRE original_fields_and_four_states=true named_bounded_frame=true original_hops_bytes=true thirty_second_handoff_budget=true"
    );
}

#[test]
fn actual_resident_handoff_and_withdrawn_client_port_keep_the_same_owned_endpoint() {
    let rt = runtime();
    let (root, n) = node();
    let serving = Arc::try_unwrap(n).ok().unwrap();
    let (send, receive) = tokio::sync::oneshot::channel();
    let task = rt.spawn(serving.serve_with(move |node| {
        let _ = send.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let n = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let endpoint_path = root.path().join(".khor/endpoint.json");
    until(&rt, || {
        n.current_ears().is_some() && endpoint_path.is_file()
    });
    let endpoint = n.current_ears().unwrap();
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    let published = fs::read(&endpoint_path).unwrap();
    let wire = rt
        .block_on(crate::face_doctor::checklist(root.path(), None))
        .unwrap();
    assert_eq!(
        wire.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(),
        KEYS.iter()
            .copied()
            .filter(|k| applies(k, false))
            .collect::<Vec<_>>()
    );
    assert!(wire.iter().all(|r| r.fix.is_none()));
    let mut withdrawn: serde_json::Value = serde_json::from_slice(&published).unwrap();
    withdrawn["ipc_port"] = json!(0);
    fs::write(&endpoint_path, serde_json::to_vec(&withdrawn).unwrap()).unwrap();
    let direct = rt
        .block_on(crate::face_doctor::checklist(root.path(), Some(&n)))
        .unwrap();
    let original_links = rt
        .block_on(execution::context(Some(n.clone()), true, links(&n)))
        .unwrap();
    assert!(original_links.is_empty());
    let original_roads = rt
        .block_on(execution::context(Some(n.clone()), true, roads(&n)))
        .unwrap();
    assert!(original_roads.is_empty());
    assert!(
        rt.block_on(execution::context(Some(n.clone()), true, wire_counts(&n)))
            .is_ok()
    );
    assert_eq!(
        direct.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(),
        wire.iter().map(|r| r.key.as_str()).collect::<Vec<_>>()
    );
    assert!(Arc::ptr_eq(&endpoint, &n.current_ears().unwrap()) && !endpoint.is_closed());
    fs::write(&endpoint_path, published).unwrap();
    drop(gate);
    assert_eq!(
        rt.block_on(crate::link::stop_serving(root.path())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(task).unwrap().unwrap();
    assert!(endpoint.is_closed());
    eprintln!(
        "DOCTOR_RESIDENT actual_authenticated_handoff=true nonhosting_nine_rows=true constructor_fence=true withdrawn_port_direct_facts=true same_endpoint=true normal_close=true"
    );
}

#[cfg(windows)]
#[test]
fn contained_windows_editor_probe_keeps_the_fixed_batch_argument_and_literal_path() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("editor &(x)% fixture");
    fs::create_dir(&bin).unwrap();
    fs::write(bin.join("code.cmd"),b"@echo off\r\nif not \"%1\"==\"--version\" exit /b 17\r\necho 1.2.3\r\necho doctor-fixture-commit\r\n").unwrap();
    let mut command = crate::console::hidden("code");
    command.arg("--version").env("PATH", &bin);
    let output = execution::output(command, Instant::now() + CHECK_TIMEOUT).unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["1.2.3", "doctor-fixture-commit"]
    );
    eprintln!(
        "DOCTOR_WINDOWS_BATCH explicit_interpreter_in_owned_job=true fixed_version_argument=true literal_metacharacter_path=true"
    );
}
