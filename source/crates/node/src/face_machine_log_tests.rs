use super::*;
use serde_json::json;
use std::{fs, io::Write, path::PathBuf, time::Duration};

mod lifecycle {
    use super::*;
    use crate::khor_agent::RuntimeClose;

    #[test]
    fn actual_pending_receipt_io_must_join_the_final_close_barrier() {
        let rt = runtime();
        let (root, n) = node();
        let (path, payload) = receipt(root.path(), &n);
        let mut stall = ReadStall::new(path, payload);
        let by = tokio::time::Instant::now() + Duration::from_millis(150);
        let caller = rt.spawn(crate::deadline::scope(
            by,
            resident(n, crate::wide::BROADCAST.into()),
        ));
        until(&rt, || {
            stall.readers_started() && WORK.available_permits() == 0
        });
        assert!(rt.block_on(caller).unwrap().is_err());
        let closing_root = root.path().to_owned();
        let mut closing =
            rt.spawn(async move { Node::shutdown_agent_runtime(&closing_root).await });
        until(&rt, || {
            crate::khor_agent::runtime::enter_observer(root.path()).is_err()
        });
        let early = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_millis(500), &mut closing).await
            })
            .ok();
        let completed_before_io = early.is_some();
        assert!(stall.readers_started());
        eprintln!(
            "MACHINE_LOG_CLOSE_BARRIER {}",
            json!({"actualReceiptFifoStillBlocked":true,"callerExpired":true,"closeCompletedBeforeActualIo":completed_before_io})
        );
        stall.release();
        let retired = match early {
            Some(v) => v,
            None => rt.block_on(closing),
        }
        .unwrap()
        .unwrap();
        assert_eq!(retired, RuntimeClose::Closed);
        until(&rt, || WORK.available_permits() == 1);
        assert!(
            !completed_before_io,
            "final close reported completion while accepted receipt I/O was still running"
        );
    }

    #[test]
    fn final_close_refuses_a_supplied_node_before_any_receipt_repair() {
        let rt = runtime();
        let (root, n) = node();
        let (path, before) = receipt(root.path(), &n);
        assert_eq!(
            rt.block_on(Node::shutdown_agent_runtime(root.path()))
                .unwrap(),
            RuntimeClose::Closed
        );
        let result = rt.block_on(resident(n, crate::wide::BROADCAST.into()));
        let unchanged = fs::read(path).unwrap() == before;
        eprintln!(
            "MACHINE_LOG_CLOSED_ARC {}",
            json!({"explicitShutdownError":result.as_ref().err().is_some_and(|e|e=="RuntimeShutDown"),"receiptUnchanged":unchanged})
        );
        assert_eq!(result.unwrap_err(), "RuntimeShutDown");
        assert!(unchanged);
    }

    #[test]
    fn final_close_refuses_legacy_constructor_before_recreating_removed_state() {
        let rt = runtime();
        let (root, n) = node();
        assert_eq!(
            rt.block_on(Node::shutdown_agent_runtime(root.path()))
                .unwrap(),
            RuntimeClose::Closed
        );
        drop(n);
        fs::remove_dir_all(root.path().join(".khor")).unwrap();
        let result = rt.block_on(read(root.path(), None, crate::wide::BROADCAST));
        let absent = !root.path().join(".khor").exists();
        eprintln!(
            "MACHINE_LOG_CLOSED_LEGACY {}",
            json!({"explicitShutdownError":result.as_ref().err().is_some_and(|e|e=="RuntimeShutDown"),"stateNotRecreated":absent})
        );
        assert_eq!(result.unwrap_err(), "RuntimeShutDown");
        assert!(absent);
    }

    #[test]
    fn closed_root_returns_a_framed_refusal_without_repair() {
        let rt = runtime();
        let (root, n) = node();
        let (path, before) = receipt(root.path(), &n);
        assert_eq!(
            rt.block_on(Node::shutdown_agent_runtime(root.path()))
                .unwrap(),
            RuntimeClose::Closed
        );
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = rt.spawn(one_server(n, listener));
        let result = rt.block_on(crate::ipc::call_target(
            target(port, "private-fixture-cookie"),
            op(),
            || None,
        ));
        let server_ok = rt.block_on(server).unwrap().is_ok();
        let refused =
            matches!(&result, Ok(crate::ipc::Reply::Refused{why}) if why=="RuntimeShutDown");
        let unchanged = fs::read(path).unwrap() == before;
        eprintln!(
            "MACHINE_LOG_CLOSED_WIRE {}",
            json!({"framedShutdownRefusal":refused,"serverFinishedNormally":server_ok,"receiptUnchanged":unchanged})
        );
        assert!(refused && server_ok && unchanged);
    }

    #[test]
    fn exhausted_real_waiters_return_a_framed_busy_refusal() {
        let rt = runtime();
        let (root, n) = node();
        let (path, payload) = receipt(root.path(), &n);
        let mut stall = ReadStall::new(path, payload);
        let first = rt.spawn(resident(n.clone(), crate::wide::BROADCAST.into()));
        until(&rt, || {
            stall.readers_started() && WORK.available_permits() == 0
        });
        let mut waits = Vec::new();
        for _ in 0..8 {
            waits.push(rt.spawn(resident(n.clone(), crate::wide::BROADCAST.into())));
        }
        until(&rt, || WAITING.available_permits() == 0);
        let listener = rt
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = rt.spawn(one_server(n, listener));
        let by = tokio::time::Instant::now() + Duration::from_secs(2);
        let result = rt.block_on(crate::deadline::scope(
            by,
            crate::ipc::call_target(target(port, "private-fixture-cookie"), op(), || None),
        ));
        let server_ok = rt.block_on(server).unwrap().is_ok();
        let refused = matches!(&result,Ok(crate::ipc::Reply::Refused{why})if why=="too many pending conversation log reads");
        eprintln!(
            "MACHINE_LOG_BUSY_WIRE {}",
            json!({"actualReceiptIoBlocked":stall.readers_started(),"eightActualWaiters":WAITING.available_permits()==0,"framedBusyRefusal":refused,"serverFinishedNormally":server_ok})
        );
        for wait in waits {
            wait.abort();
            let _ = rt.block_on(wait);
        }
        first.abort();
        let _ = rt.block_on(first);
        stall.release();
        until(&rt, || {
            WORK.available_permits() == 1 && WAITING.available_permits() == 8
        });
        assert!(refused && server_ok);
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn node() -> (tempfile::TempDir, Arc<Node>) {
    assert!(!crate::quota::as_the_account(), "private HOME required");
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Arc::new(
        Node::open_hosting(root.path().to_owned(), "machine-log-physical", false).unwrap(),
    );
    (root, node)
}
fn until(rt: &tokio::runtime::Runtime, mut done: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(8), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    });
}
struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
    payload: Vec<u8>,
}
impl ReadStall {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::remove_file(&path);
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let guardian = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        Self {
            path,
            guardian: Some(guardian),
            payload,
        }
    }
    fn readers_started(&self) -> bool {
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
            drop(file);
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}
fn receipt(root: &Path, n: &Node) -> (PathBuf, Vec<u8>) {
    let id = "cmd-0123456789abcdef-physical-log-receipt".to_owned();
    let record = crate::CommandRecord {
        id: id.clone(),
        owner: n.device_str().into(),
        line: "/never-execute".into(),
        status: "running".into(),
        started_at_ms: 123,
        stdout: "private-log-output".into(),
        ..Default::default()
    };
    fs::create_dir_all(root.join(".khor/console")).unwrap();
    let stored = crate::console_receipts::Stored {
        origin: None,
        board: crate::wide::BROADCAST.into(),
        fingerprint: "original".into(),
        pid: u32::MAX,
        process_started: 0,
        private: true,
        record,
    };
    crate::console_receipts::save(root, &stored).unwrap();
    n.record_command(&crate::console_receipts::public_record(&stored))
        .unwrap();
    let path = crate::console_receipts::path(root, &id);
    let payload = fs::read(&path).unwrap();
    (path, payload)
}
async fn one_server(n: Arc<Node>, listener: tokio::net::TcpListener) -> Result<(), String> {
    let (mut stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
    let request = crate::ipc::lease::read(&mut stream).await?;
    let crate::ipc::Op::FaceMachineLog { id } = request.handoff.op else {
        panic!("log op")
    };
    serve(
        n,
        stream,
        id,
        request.handoff.cookie == "private-fixture-cookie",
        request.by,
    )
    .await
}
fn target(port: u16, cookie: &str) -> crate::ipc::Target {
    crate::ipc::Target {
        port,
        cookie: cookie.into(),
        max_version: crate::ipc::lease::VERSION,
    }
}
fn op() -> crate::ipc::Op {
    crate::ipc::Op::FaceMachineLog {
        id: crate::wide::BROADCAST.into(),
    }
}

#[test]
fn actual_receipt_read_retains_node_and_seat_after_deadline_and_bounds_eight_waiters() {
    let rt = runtime();
    let (root, n) = node();
    let (path, payload) = receipt(root.path(), &n);
    let weak = Arc::downgrade(&n);
    let mut stall = ReadStall::new(path, payload);
    let by = tokio::time::Instant::now() + Duration::from_secs(2);
    let first = rt.spawn(crate::deadline::scope(
        by,
        resident(n.clone(), crate::wide::BROADCAST.into()),
    ));
    until(&rt, || {
        stall.readers_started() && WORK.available_permits() == 0
    });
    let mut waits = Vec::new();
    for _ in 0..8 {
        waits.push(rt.spawn(crate::deadline::scope(
            by,
            resident(n.clone(), crate::wide::BROADCAST.into()),
        )));
    }
    until(&rt, || WAITING.available_permits() == 0);
    assert_eq!(
        rt.block_on(resident(n.clone(), crate::wide::BROADCAST.into()))
            .unwrap_err(),
        "too many pending conversation log reads"
    );
    waits.pop().unwrap().abort();
    until(&rt, || WAITING.available_permits() == 1);
    drop(n);
    assert!(rt.block_on(first).unwrap().is_err());
    for wait in waits {
        assert!(rt.block_on(wait).unwrap().is_err());
    }
    assert!(tokio::time::Instant::now() < by + Duration::from_secs(1));
    assert!(
        weak.upgrade().is_some()
            && WORK.available_permits() == 0
            && WAITING.available_permits() == 8
    );
    let (_other, independent) = node();
    assert!(independent.devices().is_ok());
    stall.release();
    until(&rt, || {
        weak.upgrade().is_none() && WORK.available_permits() == 1
    });
    eprintln!(
        "MACHINE_LOG_FIFO actual_receipt_read=true node_and_seat_retained=true eight_waiters=true ninth_busy=true cancelled_waiter_returned=true inherited_deadline=true independent_node_readable=true actual_io_ended=true"
    );
}
#[test]
fn blocking_pool_cancellation_does_not_late_read_or_repair_a_receipt() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (root, n) = node();
    let (path, before) = receipt(root.path(), &n);
    let weak = Arc::downgrade(&n);
    let (started, running) = tokio::sync::oneshot::channel();
    let (release, hold) = std::sync::mpsc::channel::<()>();
    let busy = rt.spawn_blocking(move || {
        let _ = started.send(());
        let _ = hold.recv();
    });
    rt.block_on(running).unwrap();
    let by = tokio::time::Instant::now() + Duration::from_millis(150);
    let queued = rt.spawn(crate::deadline::scope(
        by,
        resident(n.clone(), crate::wide::BROADCAST.into()),
    ));
    until(&rt, || WORK.available_permits() == 0);
    drop(n);
    assert!(rt.block_on(queued).unwrap().is_err());
    assert!(weak.upgrade().is_some() && WORK.available_permits() == 0);
    release.send(()).unwrap();
    rt.block_on(busy).unwrap();
    until(&rt, || {
        weak.upgrade().is_none() && WORK.available_permits() == 1
    });
    assert_eq!(fs::read(path).unwrap(), before);
    eprintln!(
        "MACHINE_LOG_POOL actual_saturated_pool=true node_and_seat_retained=true queued_cancellation=true no_late_read_or_repair=true"
    );
}
#[test]
fn actual_loopback_stream_preserves_a_large_log_without_changing_old_control_bytes() {
    let rt = runtime();
    let (_root, n) = node();
    for i in 0..64 {
        n.record_command(&crate::CommandRecord {
            id: format!("original-large-log-{i:016}"),
            owner: "original-peer-executor".into(),
            status: "done".into(),
            stdout: "界".repeat(44 * 1024),
            started_at_ms: i,
            ..Default::default()
        })
        .unwrap();
    }
    let expected = serde_json::to_value(original(&n, crate::wide::BROADCAST).unwrap()).unwrap();
    assert!(serde_json::to_vec(&expected).unwrap().len() > crate::proto::MAX_FRAME);
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(n.root().join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(n.root().clone()).is_err());
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = rt.spawn(one_server(n.clone(), listener));
    let reply = rt
        .block_on(crate::ipc::call_target(
            target(port, "private-fixture-cookie"),
            op(),
            || None,
        ))
        .unwrap();
    let crate::ipc::Reply::FaceMachineLog { log } = reply else {
        panic!("full log reply")
    };
    assert_eq!(serde_json::to_value(log).unwrap(), expected);
    rt.block_on(server).unwrap().unwrap();
    assert_eq!(
        crate::proto::encode(&crate::ipc::Op::Hops).unwrap(),
        b"\xa4Hops"
    );
    assert_eq!(op().deadline(), crate::ipc::DEADLINE_SLOW);
    assert_eq!(WORK.available_permits(), 1);
    eprintln!(
        "MACHINE_LOG_STREAM actual_loopback=true actual_existing_node=true constructor_fence=true complete_original_large_log=true unicode=true old_hops_bytes=true original_slow_budget=true bounded_chunks=true"
    );
}
#[test]
fn wrong_cookie_never_repairs_a_local_receipt_and_the_owner_remains_usable() {
    let rt = runtime();
    let (root, n) = node();
    let (path, before) = receipt(root.path(), &n);
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = rt.spawn(one_server(n.clone(), listener));
    let reply = rt
        .block_on(crate::ipc::call_target(
            target(port, "wrong-cookie"),
            op(),
            || None,
        ))
        .unwrap();
    assert!(matches!(reply, crate::ipc::Reply::Refused { .. }));
    rt.block_on(server).unwrap().unwrap();
    assert_eq!(fs::read(path).unwrap(), before);
    let log = rt
        .block_on(resident(n, crate::wide::BROADCAST.into()))
        .unwrap();
    assert_eq!(
        log.messages[0].command.as_ref().unwrap().status,
        "interrupted"
    );
    assert_eq!(
        log.messages[0].command.as_ref().unwrap().stdout,
        "private-log-output"
    );
    eprintln!(
        "MACHINE_LOG_AUTH wrong_cookie_refused=true no_receipt_repair=true owner_remains_usable=true original_private_output=true"
    );
}
#[test]
fn disconnect_during_actual_receipt_io_retains_physical_work_until_it_ends() {
    let rt = runtime();
    let (root, n) = node();
    let (path, payload) = receipt(root.path(), &n);
    let weak = Arc::downgrade(&n);
    let mut stall = ReadStall::new(path, payload);
    let listener = rt
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = rt.spawn(one_server(n.clone(), listener));
    drop(n);
    let by = tokio::time::Instant::now() + Duration::from_secs(1);
    let client = rt.spawn(crate::deadline::scope(
        by,
        crate::ipc::call_target(target(port, "private-fixture-cookie"), op(), || None),
    ));
    until(&rt, || {
        stall.readers_started() && WORK.available_permits() == 0
    });
    assert!(rt.block_on(client).unwrap().is_err());
    assert!(rt.block_on(server).unwrap().is_err());
    assert!(weak.upgrade().is_some() && WORK.available_permits() == 0);
    stall.release();
    until(&rt, || {
        weak.upgrade().is_none() && WORK.available_permits() == 1
    });
    eprintln!(
        "MACHINE_LOG_DISCONNECT actual_receipt_io=true client_expired=true server_lease_ended=true physical_node_and_seat_retained=true actual_io_ended=true"
    );
}
#[test]
fn refused_connect_refresh_is_actual_bounded_io_and_does_not_block_runtime_timers() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("endpoint.json");
    let mut stall = ReadStall::new(path.clone(), b"{}".to_vec());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let by = tokio::time::Instant::now() + Duration::from_secs(1);
    let request = rt.spawn(crate::deadline::scope(
        by,
        crate::ipc::call_target_async(target(port, "private-fixture-cookie"), op(), move || {
            let path = path.clone();
            async move {
                metadata(move || fs::read(path).map_err(|e| e.to_string()))
                    .await
                    .ok()
                    .map(|_| target(port, "private-fixture-cookie"))
            }
        }),
    ));
    until(&rt, || {
        stall.readers_started() && METADATA.available_permits() == 0
    });
    let began = std::time::Instant::now();
    rt.block_on(async { tokio::time::sleep(Duration::from_millis(30)).await });
    assert!(began.elapsed() < Duration::from_millis(500));
    assert!(rt.block_on(request).unwrap().is_err());
    assert!(METADATA.available_permits() == 0);
    assert!(tokio::time::Instant::now() < by + Duration::from_millis(500));
    stall.release();
    until(&rt, || METADATA.available_permits() == 1);
    eprintln!(
        "MACHINE_LOG_REFRESH actual_refused_connect=true actual_endpoint_fifo=true runtime_timer_live=true inherited_deadline=true metadata_seat_retained_until_actual_io=true no_second_identity=true"
    );
}
