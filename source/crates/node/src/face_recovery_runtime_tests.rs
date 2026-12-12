//! Real metadata FIFOs and the original receipts qualify actual runtime ownership.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, until};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
fn runtime(name: &str, blocking: usize) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name(name)
        .max_blocking_threads(blocking)
        .enable_all()
        .build()
        .unwrap()
}
fn serve(
    rt: &tokio::runtime::Runtime,
) -> (
    tempfile::TempDir,
    Arc<Node>,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "recovery-owner", true).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        let _ = tx.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .unwrap()
            .unwrap()
    });
    until(|| {
        fs::read(root.path().join(".khor/endpoint.json")).is_ok_and(|raw| {
            serde_json::from_slice::<serde_json::Value>(&raw)
                .is_ok_and(|v| v["web"]["state"] == "disabled")
        })
    });
    (root, node, server)
}
fn shell(node: &Node) -> SessionId {
    let id = SessionId("shell/0011223344556677".into());
    node.live
        .register(
            &id,
            khor_core::kind::SHELL,
            "private previous Shell",
            None,
            None,
        )
        .unwrap();
    node.live.record_exit(&id, 0).unwrap();
    id
}
fn token() -> RecoveryToken {
    RecoveryToken {
        epoch: "1".into(),
        nonce: "a".repeat(32),
    }
}
struct Fifo {
    path: PathBuf,
    file: Option<fs::File>,
    payload: Vec<u8>,
}
impl Fifo {
    fn metadata(path: PathBuf) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        let payload = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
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
        Self {
            path,
            file: Some(file),
            payload,
        }
    }
    fn blocked(&self) -> Option<String> {
        for task in fs::read_dir("/proc/self/task").unwrap().flatten() {
            let Ok(call) = fs::read_to_string(task.path().join("syscall")) else {
                continue;
            };
            let args: Vec<_> = call.split_whitespace().collect();
            if args.len() < 2
                || !matches!(args[0].parse::<libc::c_long>().ok(),Some(v) if v==libc::SYS_read || v==libc::SYS_readv)
            {
                continue;
            }
            let Ok(fd) = u64::from_str_radix(args[1].trim_start_matches("0x"), 16) else {
                continue;
            };
            if fs::read_link(format!("/proc/self/fd/{fd}")).is_ok_and(|p| p == self.path) {
                return fs::read_to_string(task.path().join("comm"))
                    .ok()
                    .map(|s| s.trim().to_owned());
            }
        }
        None
    }
    fn release(&mut self) {
        if let Some(mut file) = self.file.take() {
            file.write_all(&self.payload).unwrap();
            let next = self.path.with_extension("fixture-restored");
            fs::write(&next, &self.payload).unwrap();
            fs::rename(next, &self.path).unwrap();
            // The old blocked fd drains its own FIFO to EOF; future reads get the restored file.
        }
    }
}
impl Drop for Fifo {
    fn drop(&mut self) {
        self.release();
    }
}
fn pulse(rt: &tokio::runtime::Runtime) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(1)).is_ok()
}
#[test]
fn recovery_offer_snapshot_io_keeps_the_actual_owner_and_leaves_its_only_reactor_available_after_reader_timeout()
 {
    let rt = runtime("recovery-owner", 2);
    let caller = runtime("recovery-caller", 1);
    let (root, node, server) = serve(&rt);
    let id = shell(&node);
    let mut fifo = Fifo::metadata(node.live.dir_of(&id).unwrap().join("meta.json"));
    let request_node = node.clone();
    let request_id = id.clone();
    let request = caller.spawn(async move {
        crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(300),
            request_node.session_recovery_on(request_node.device_str(), &request_id),
        )
        .await
    });
    until(|| fifo.blocked().is_some());
    let worker = fifo.blocked().unwrap();
    let reactor_available = pulse(&rt);
    let result = caller.block_on(request).unwrap();
    caller.shutdown_timeout(Duration::from_millis(100));
    let retained = !crate::khor_agent::runtime::idle(root.path());
    let ready = node.require_serving().is_ok();
    fifo.release();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    let offer = rt
        .block_on(node.session_recovery_on(node.device_str(), &id))
        .unwrap();
    assert_eq!(offer.id, id);
    assert_eq!(
        offer.execution,
        khor_core::recovery::RecoveryExecution::Ended
    );
    close(&rt, root.path(), server);
    assert!(result.is_err());
    assert_eq!(worker, "recovery-owner");
    assert!(
        reactor_available,
        "the sole reactor was blocked by snapshot IO"
    );
    assert!(retained && ready);
}
#[test]
fn accepted_shell_recovery_keeps_the_real_file_worker_and_records_the_original_token_result_after_reader_timeout()
 {
    let rt = runtime("recovery-owner", 2);
    let caller = runtime("recovery-caller", 1);
    let (root, node, server) = serve(&rt);
    let id = shell(&node);
    let mut fifo = Fifo::metadata(node.live.dir_of(&id).unwrap().join("meta.json"));
    let request_node = node.clone();
    let request_id = id.clone();
    let request = caller.spawn(async move {
        crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(300),
            request_node.new_shell_run_on(
                request_node.device_str(),
                &request_id,
                Some(&request_id.0),
                token(),
                None,
            ),
        )
        .await
    });
    until(|| fifo.blocked().is_some());
    let worker = fifo.blocked().unwrap();
    let reactor_available = pulse(&rt);
    let result = caller.block_on(request).unwrap().unwrap();
    caller.shutdown_timeout(Duration::from_millis(100));
    let retained = !crate::khor_agent::runtime::idle(root.path());
    fifo.release();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    let before = fs::read(node.live.dir_of(&id).unwrap().join("meta.json")).unwrap();
    let replay = rt
        .block_on(node.new_shell_run_on(node.device_str(), &id, Some(&id.0), token(), None))
        .unwrap();
    let after = fs::read(node.live.dir_of(&id).unwrap().join("meta.json")).unwrap();
    let no_start = !root.path().join(".khor/shell-opened").exists();
    close(&rt, root.path(), server);
    assert!(
        matches!(result,ShellRunResult::Unknown{id: ref actual,ref attempt_epoch,..}if actual==&id && attempt_epoch=="1")
    );
    assert!(matches!(replay,ShellRunResult::DirectoryRequired{id:ref actual}if actual==&id));
    assert_eq!(worker, "khor-agent-file");
    assert!(reactor_available && retained && no_start);
    assert_eq!(before, after);
}
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}
#[test]
fn an_admitted_close_waits_on_the_actual_pool_and_keeps_its_generation_until_the_original_roster_edit_finishes_after_caller_exit()
 {
    let rt = runtime("close-owner", 1);
    let caller = runtime("close-caller", 1);
    let (root, node, server) = serve(&rt);
    let id = SessionId("gui/8899aabbccddeeff".into());
    let loaded = node.roster_loaded().unwrap();
    loaded
        .doc
        .put(&id.0, khor_sync::roster::Entry::Import)
        .unwrap();
    let mut store = loaded.store;
    store.flush(&loaded.doc).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let release = Release(Some(tx));
    let (started, ready) = std::sync::mpsc::channel();
    let occupied = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = rx.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let request_node = node.clone();
    let request_id = id.clone();
    let request =
        caller.spawn(async move { request_node.close_session_resident(request_id).await });
    until(|| {
        CLOSES.available_permits() == 3
            && !crate::khor_agent::runtime::idle(root.path())
            && !request.is_finished()
    });
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    let retained =
        !crate::khor_agent::runtime::idle(root.path()) && CLOSES.available_permits() == 3;
    let before = node.roster_loaded().unwrap().doc.entry(&id.0);
    drop(release);
    rt.block_on(occupied).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    let after = node.roster_loaded().unwrap().doc.entry(&id.0);
    close(&rt, root.path(), server);
    assert!(retained);
    assert_eq!(before, Some(khor_sync::roster::Entry::Import));
    assert_ne!(after, Some(khor_sync::roster::Entry::Import));
}
#[test]
fn old_and_current_protocols_keep_the_original_observation_hint_and_unknown_results_without_initializing_a_node()
 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rt = runtime("recovery-wire", 2);
    let root = tempfile::tempdir().unwrap();
    let home = DeviceId([3; 32]);
    let record = crate::session_content::Observation::new(
        DeviceId([4; 32]),
        home,
        khor_core::ObservationNamespace::Acp,
        "private-provider".into(),
        "full/opaque/native/id".into(),
        "private source".into(),
        None,
        None,
    );
    for version in [12u8, 13u8] {
        for action in ["read", "recover"] {
            record.save(root.path()).unwrap();
            if version == 13 {
                for f in fs::read_dir(root.path().join(".khor/observations"))
                    .unwrap()
                    .flatten()
                {
                    fs::write(f.path(), b"must not be parsed by a new-owner client").unwrap();
                }
            }
            let listener = rt
                .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
                .unwrap();
            fs::write(root.path().join(".khor/endpoint.json"),serde_json::json!({"id":"04".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-recovery-cookie","face_read_version":version}).to_string()).unwrap();
            let (id, hint) = (record.id.clone(), record.reference.clone());
            let server = rt.spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = stream.into_split();
                let mut raw = Vec::new();
                read.take(65536).read_to_end(&mut raw).await.unwrap();
                let request: ipc::Handoff = crate::proto::decode(&raw).unwrap();
                assert_eq!(request.cookie, "fixture-only-recovery-cookie");
                let reply = match request.op {
                    ipc::Op::SessionRecovery {
                        home: actual,
                        id: got,
                        observation,
                    } => {
                        assert_eq!(action, "read");
                        assert_eq!(actual, home);
                        assert_eq!(got, id);
                        assert_eq!(
                            serde_json::to_value(observation).unwrap(),
                            serde_json::to_value((version == 12).then_some(hint)).unwrap()
                        );
                        ipc::Reply::SessionRecovery {
                            value: khor_core::recovery::SessionRecovery {
                                id,
                                home,
                                current_run: None,
                                next_attempt_epoch: Some("1".into()),
                                execution: khor_core::recovery::RecoveryExecution::Unknown,
                                action: khor_core::recovery::RecoveryAction::None,
                                native: None,
                                previous: None,
                                reason: Some("fixture wire only".into()),
                            },
                        }
                    }
                    ipc::Op::RecoverSession {
                        home: actual,
                        id: got,
                        expected_run,
                        token: supplied,
                        observation,
                    } => {
                        assert_eq!(action, "recover");
                        assert_eq!(actual, home);
                        assert_eq!(got, id);
                        assert_eq!(expected_run, None);
                        assert_eq!(supplied.epoch, "1");
                        assert_eq!(supplied.nonce, "a".repeat(32));
                        assert_eq!(
                            serde_json::to_value(observation).unwrap(),
                            serde_json::to_value((version == 12).then_some(hint)).unwrap()
                        );
                        ipc::Reply::RecoverSession {
                            value: RecoveryResult::Unknown {
                                id,
                                attempt_epoch: "1".into(),
                                reason: "fixture outcome stays unknown".into(),
                            },
                        }
                    }
                    other => panic!("unexpected recovery operation {other:?}"),
                };
                write
                    .write_all(&crate::proto::encode(&reply).unwrap())
                    .await
                    .unwrap();
            });
            if action == "read" {
                let value = rt
                    .block_on(
                        crate::NodeClient::new(root.path())
                            .session_recovery_on_resident(&home.hex(), &record.id),
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(value.id, record.id);
            } else {
                let value = rt
                    .block_on(
                        crate::NodeClient::new(root.path()).recover_session_on_resident(
                            &home.hex(),
                            &record.id,
                            None,
                            token(),
                        ),
                    )
                    .unwrap()
                    .unwrap();
                assert!(matches!(value, RecoveryResult::Unknown { .. }));
            }
            rt.block_on(server).unwrap();
            assert!(!root.path().join(".khor/identity.key").exists());
            assert!(!root.path().join(".khor/trust-mutation").exists());
        }
    }
}
