//! Independent wire controls compile before ConsoleSubmit exists in the product.
#![cfg(target_os = "linux")]
use khor_node::{Node, console_receipts as receipts, ipc, proto};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const COOKIE: &str = "fixture-only-console-owner";
const REFUSAL: &str = "fixture definitive console refusal";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-console-published-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join(".khor")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(p.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            p.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(p)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("CONSOLE_PUBLISHED {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained published console fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn fence(root: &Scratch) -> fs::File {
    let f = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    f
}
fn publish(root: &Scratch, port: u16) -> Vec<u8> {
    let bytes=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":port,"ipc_cookie":COOKIE,"face_read_version":3,"console_submit":true}).to_string().into_bytes();
    fs::write(root.0.join(".khor/endpoint.json"), &bytes).unwrap();
    bytes
}
#[derive(Deserialize)]
struct ProbeHandoff {
    cookie: String,
    op: ProbeOp,
}
#[derive(Deserialize)]
enum ProbeOp {
    ConsoleSubmit { request: ProbeRequest },
}
#[derive(Deserialize)]
struct ProbeRequest {
    line: String,
    token: String,
    input: Option<String>,
    board: String,
    workdir: ProbeWorkdir,
}
#[derive(Deserialize)]
struct ProbeWorkdir {
    process: Option<PathBuf>,
    standing: Option<PathBuf>,
}
#[derive(Serialize)]
enum ProbeReply {
    ConsoleSubmitted { id: String },
}
fn invoke(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    external: bool,
    line: &str,
    token: &str,
) -> Result<String, String> {
    if external {
        let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
        startup.external_ready();
        return rt.block_on(client.console_run(line, token, None, khor_node::wide::BROADCAST));
    }
    let raw = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        None,
        "console_run",
        json!({"line":line,"token":token}),
    )?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}
fn finished(root: &std::path::Path, id: &str) -> Option<receipts::Stored> {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(v) = receipts::read(root, id) {
            if v.record.status != "running" {
                return Some(v);
            }
        }
        if Instant::now() >= by {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn wire(warm: bool, refuse: bool) {
    let rt = runtime();
    let root = Scratch::new();
    let held = if warm {
        drop(Node::open_hosting(root.0.clone(), "console-before", false).unwrap());
        Some(fence(&root))
    } else {
        None
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).ok();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint = publish(&root, listener.local_addr().unwrap().port());
    let owner = rt.spawn(async move {
        let mut received = Vec::new();
        for _ in 0..2 {
            let Ok(Ok((mut stream, _))) =
                tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
            else {
                return received;
            };
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ProbeHandoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let ProbeOp::ConsoleSubmit { request } = h.op;
            assert_eq!(request.line, "/version");
            assert!(request.input.is_none());
            assert_eq!(request.board, khor_node::wide::BROADCAST);
            assert_eq!(request.workdir.process, std::env::current_dir().ok());
            assert_eq!(request.workdir.standing, khor_node::cwd::standing());
            let id = format!("cmd-{}-{}", "ab".repeat(8), request.token);
            received.push(json!({"token":request.token,"id":id,"actualWorkdirKept":true}));
            let reply = if refuse {
                proto::encode(&ipc::Reply::Refused {
                    why: REFUSAL.into(),
                })
                .unwrap()
            } else {
                proto::encode(&ProbeReply::ConsoleSubmitted { id }).unwrap()
            };
            stream.write_all(&reply).await.unwrap();
            stream.shutdown().await.unwrap();
        }
        received
    });
    let mut matched = true;
    let mut replies = Vec::new();
    for external in [false, true] {
        let token = if external {
            "console-wire-external-1234"
        } else {
            "console-wire-api-1234"
        };
        let reply = invoke(&rt, &root, external, "/version", token);
        matched &= if refuse {
            reply.as_ref().err().map(String::as_str) == Some(REFUSAL)
        } else {
            reply
                .as_ref()
                .is_ok_and(|id| id == &format!("cmd-{}-{token}", "ab".repeat(8)))
        };
        replies.push(json!({"external":external,"reply":reply}));
    }
    let received = rt.block_on(owner).unwrap();
    let identity_kept = fs::read(root.0.join(".khor/identity.key")).ok() == identity;
    let endpoint_kept = fs::read(root.0.join(".khor/endpoint.json")).unwrap() == endpoint;
    root.observe(json!({"warm":warm,"refuse":refuse,"constructorFenceProved":warm,"identityExistedBefore":identity.is_some(),"identityKept":identity_kept,"endpointKept":endpoint_kept,"received":received,"replies":replies,"matched":matched,"actualPairedNode":false}));
    drop(held);
    assert!(matched && identity_kept && endpoint_kept && received.len() == 2);
}
#[test]
fn published_acceptance_precedes_a_warm_constructor_for_api_and_external() {
    wire(true, false)
}
#[test]
fn published_definitive_refusal_never_initializes_a_fresh_identity() {
    wire(false, true)
}
#[test]
fn foreground_without_a_published_owner_never_claims_or_executes_a_command() {
    let rt = runtime();
    let root = Scratch::new();
    let reply = invoke(&rt, &root, true, "/version", "console-missing-owner-1234");
    let saved = reply.as_ref().ok().and_then(|id| finished(&root.0, id));
    let refused =
        reply.as_ref().err().map(String::as_str) == Some(khor_catalog::msg::app_node_stopped());
    let no_identity = !root.0.join(".khor/identity.key").exists();
    let no_claim = !root.0.join(".khor/console").exists();
    root.observe(json!({"missingOwner":true,"reply":reply,"record":saved.as_ref().map(|v|&v.record),"refused":refused,"noIdentity":no_identity,"noClaim":no_claim}));
    assert!(refused && no_identity && no_claim);
}
#[test]
fn explicit_root_cold_submission_keeps_the_original_durable_retry() {
    let root = Scratch::new();
    let token = "console-explicit-cold-1234";
    let first = khor_gui_core::console::run(&root.0, "/version", token, None).unwrap();
    let before = finished(&root.0, &first).unwrap();
    let bytes = fs::read(receipts::path(&root.0, &first)).unwrap();
    let second = khor_gui_core::console::run(&root.0, "/version", token, None).unwrap();
    let matched = before.record.status == "done"
        && first == second
        && fs::read(receipts::path(&root.0, &first)).unwrap() == bytes;
    root.observe(json!({"explicitLegacyPositive":true,"matched":matched,"record":before.record,"sameRetry":first==second,"identityCreated":root.0.join(".khor/identity.key").is_file()}));
    assert!(matched);
}

struct Served {
    root: Scratch,
    node: std::sync::Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        let node = Node::open_hosting(root.0.clone(), "console-resident-actual", false).unwrap();
        khor_gui_core::console::install(&node);
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        loop {
            let value: Value =
                serde_json::from_slice(&fs::read(root.0.join(".khor/endpoint.json")).unwrap())
                    .unwrap();
            if value["web"]["state"] == "disabled" {
                assert_eq!(value["console_submit"], true);
                break;
            }
            assert!(Instant::now() < by, "final publication missing");
            std::thread::sleep(Duration::from_millis(10));
        }
        Self {
            root,
            node,
            server: Some(server),
        }
    }
    fn close(&mut self, rt: &tokio::runtime::Runtime) {
        assert_eq!(
            rt.block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        rt.block_on(self.server.take().unwrap()).unwrap().unwrap();
    }
}
fn request(line: &str, token: &str, workdir: PathBuf) -> khor_node::console_submit::Request {
    khor_node::console_submit::Request {
        line: line.into(),
        token: token.into(),
        input: None,
        board: khor_node::wide::BROADCAST.into(),
        workdir: khor_node::console_submit::Workdir {
            process: Some(workdir.clone()),
            standing: Some(workdir),
        },
    }
}

#[test]
fn actual_published_execution_keeps_caller_paths_durable_retry_and_foreground_owner() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let held = fence(&served.root);
    let caller = Scratch::new();
    let input = caller.0.join("input.bin");
    let original = "actual resident source 中 UTF-8 bytes".as_bytes();
    fs::write(&input, original).unwrap();
    let output = caller.0.join("output.bin");
    let line = format!("/put --new '' input.bin '{}'", output.display());
    let token = "actual-console-cwd-1234";
    let cwd = std::env::current_dir().unwrap();
    let identity = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let owner = rt
        .block_on(khor_node::ConsoleClient::published(&served.root.0))
        .unwrap()
        .unwrap();
    assert!(owner.supports_submission());
    let id = rt
        .block_on(owner.submit(request(&line, token, caller.0.clone())))
        .unwrap();
    let stored = finished(&served.root.0, &id).unwrap();
    assert_eq!(stored.record.status, "done", "{:?}", stored.record.error);
    assert_eq!(fs::read(&output).unwrap(), original);
    let before = fs::read(receipts::path(&served.root.0, &id)).unwrap();
    fs::write(&output, b"one actual execution").unwrap();
    // Same invocation with a different current directory must still return its
    // original receipt, rather than trying to open input.bin a second time.
    let retry = invoke(&rt, &served.root, false, &line, token).unwrap();
    assert_eq!(retry, id);
    assert_eq!(
        fs::read(receipts::path(&served.root.0, &id)).unwrap(),
        before
    );
    assert_eq!(fs::read(&output).unwrap(), b"one actual execution");
    let external = invoke(
        &rt,
        &served.root,
        true,
        "/devices",
        "console-external-actual-1234",
    )
    .unwrap();
    let external = finished(&served.root.0, &external).unwrap();
    assert_eq!(external.record.status, "done");
    assert!(external.record.stdout.contains(served.node.name()));
    let identity_kept = fs::read(served.root.0.join(".khor/identity.key")).unwrap() == identity;
    let cwd_kept = std::env::current_dir().unwrap() == cwd;
    let caller_identity_absent = !caller.0.join(".khor/identity.key").exists();
    served.root.observe(json!({"actualPublishedNode":true,"actualNodeNonhosting":!served.node.hosts(),"constructorFenceProved":true,"actualCallerSourceCopied":true,"actualOwner":stored.record.owner,"sameTokenRetryKeptReceiptAndEffect":retry==id,"foregroundExternalCompleted":external.record.status=="done","identityKept":identity_kept,"processCwdKept":cwd_kept,"callerIdentityAbsent":caller_identity_absent,"actualPairedNode":false}));
    assert!(identity_kept && cwd_kept && caller_identity_absent);
    drop(owner);
    drop(held);
    served.close(&rt);
}

#[test]
fn a_dispatched_console_submission_with_a_lost_reply_never_replays_or_creates_identity() {
    let rt = runtime();
    for external in [false, true] {
        let root = Scratch::new();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        publish(&root, listener.local_addr().unwrap().port());
        let effect = root.0.join("accepted-effect");
        let observed = effect.clone();
        let owner = rt.spawn(async move {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(3), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            (&mut stream)
                .take(65536)
                .read_to_end(&mut bytes)
                .await
                .unwrap();
            let h: ProbeHandoff = proto::decode(&bytes).unwrap();
            assert_eq!(h.cookie, COOKIE);
            let ProbeOp::ConsoleSubmit { request } = h.op;
            assert_eq!(request.line, "/version");
            fs::write(&effect, b"one accepted submission").unwrap();
            drop(stream);
            match tokio::time::timeout(Duration::from_millis(750), listener.accept()).await {
                Ok(Ok(_)) => 2,
                _ => 1,
            }
        });
        let reply = invoke(&rt, &root, external, "/version", "console-lost-reply-1234");
        let count = rt.block_on(owner).unwrap();
        let no_identity = !root.0.join(".khor/identity.key").exists();
        let accepted = fs::read(observed).unwrap() == b"one accepted submission";
        root.observe(json!({"lostReplyAfterAcceptedRequest":true,"external":external,"reply":reply,"requests":count,"acceptedFixtureEffect":accepted,"noIdentity":no_identity,"actualPairedNode":false}));
        assert!(reply.is_err() && count == 1 && accepted && no_identity);
    }
}

#[test]
fn an_actual_accepted_console_transfer_finishes_after_its_caller_discards_the_reply() {
    use std::io::Write;
    let rt = runtime();
    let mut served = Served::start(&rt);
    let held = fence(&served.root);
    let fifo = served.root.0.join("accepted-source.fifo");
    let output = served.root.0.join("accepted-output.bin");
    assert!(
        std::process::Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let line = format!("/put --new '' '{}' '{}'", fifo.display(), output.display());
    let token = "console-accepted-fifo-1234";
    let id = format!("cmd-{}-{token}", &served.node.device_str()[..16]);
    let endpoint: Value =
        serde_json::from_slice(&fs::read(served.root.0.join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let port = endpoint["ipc_port"].as_u64().unwrap() as u16;
    let cookie = endpoint["ipc_cookie"].as_str().unwrap().to_owned();
    let ask = request(&line, token, served.root.0.clone());
    let bytes = proto::encode(&ipc::Handoff {
        cookie,
        op: ipc::Op::ConsoleSubmit { request: ask },
    })
    .unwrap();
    let mut caller = rt
        .block_on(tokio::net::TcpStream::connect(("127.0.0.1", port)))
        .unwrap();
    rt.block_on(async {
        caller.write_all(&bytes).await.unwrap();
        caller.shutdown().await.unwrap();
    });
    let (ready, read_ready) = std::sync::mpsc::channel();
    let (release, may_write) = std::sync::mpsc::channel();
    let source = fifo.clone();
    let writer = std::thread::spawn(move || {
        let mut f = fs::File::options().write(true).open(source).unwrap();
        ready.send(()).unwrap();
        may_write.recv_timeout(Duration::from_secs(12)).unwrap();
        f.write_all(b"real accepted console transfer").unwrap();
    });
    read_ready.recv_timeout(Duration::from_secs(10)).unwrap();
    let running = receipts::read(&served.root.0, &id).unwrap();
    assert_eq!(running.record.status, "running");
    assert!(!output.exists());
    // A complete authenticated frame was accepted and execution reached the
    // real FIFO read. The caller never reads any application acknowledgement.
    drop(caller);
    release.send(()).unwrap();
    writer.join().unwrap();
    let done = finished(&served.root.0, &id).unwrap();
    assert_eq!(done.record.status, "done", "{:?}", done.record.error);
    assert_eq!(
        fs::read(&output).unwrap(),
        b"real accepted console transfer"
    );
    let count = served
        .node
        .log(khor_node::wide::BROADCAST)
        .unwrap()
        .messages
        .iter()
        .filter(|m| m.id == id)
        .count();
    assert_eq!(count, 1);
    // Also exercise the supplied-Arc entry from a foreign runtime. Its
    // shutdown must finish while the original resident's physical read waits.
    let foreign = runtime();
    let fifo2 = served.root.0.join("foreign-source.fifo");
    let output2 = served.root.0.join("foreign-output.bin");
    assert!(
        std::process::Command::new("mkfifo")
            .args(["-m", "600"])
            .arg(&fifo2)
            .status()
            .unwrap()
            .success()
    );
    let line2 = format!(
        "/put --new '' '{}' '{}'",
        fifo2.display(),
        output2.display()
    );
    let raw = khor_gui_core::api::answer_on(
        foreign.handle(),
        &served.root.0,
        Some(&served.node),
        "console_run",
        json!({"line":line2,"token":"console-foreign-fifo-1234"}),
    )
    .unwrap();
    let id2: String = serde_json::from_str(&raw).unwrap();
    let (ready2, read_ready2) = std::sync::mpsc::channel();
    let (release2, may_write2) = std::sync::mpsc::channel();
    let writer2 = std::thread::spawn(move || {
        let mut f = fs::File::options().write(true).open(fifo2).unwrap();
        ready2.send(()).unwrap();
        may_write2.recv_timeout(Duration::from_secs(12)).unwrap();
        f.write_all(b"resident survives foreign runtime exit")
            .unwrap();
    });
    read_ready2.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        receipts::read(&served.root.0, &id2).unwrap().record.status,
        "running"
    );
    assert!(!output2.exists());
    let (exited, exit_seen) = std::sync::mpsc::channel();
    let dropper = std::thread::spawn(move || {
        drop(foreign);
        let _ = exited.send(());
    });
    let foreign_exited_while_blocked = exit_seen.recv_timeout(Duration::from_secs(3)).is_ok();
    release2.send(()).unwrap();
    writer2.join().unwrap();
    dropper.join().unwrap();
    let done2 = finished(&served.root.0, &id2).unwrap();
    assert_eq!(done2.record.status, "done", "{:?}", done2.record.error);
    assert_eq!(
        fs::read(&output2).unwrap(),
        b"resident survives foreign runtime exit"
    );
    assert!(
        foreign_exited_while_blocked,
        "console work ran on the foreign caller runtime"
    );
    served.root.observe(json!({"actualAcceptedTransfer":true,"authenticatedLegacyFrame":true,"applicationReplyRead":false,"physicalFifoReaderProved":true,"foreignCallerRuntimeExitedWhilePhysicalTransferBlocked":foreign_exited_while_blocked,"originalResidentCompletedAfterForeignRuntimeExit":done2.record.status=="done","runningReceiptBeforeCallerDrop":running.record.status=="running","finalReceiptDone":done.record.status=="done","originalBytesCopied":true,"publicReceiptCount":count,"constructorFenceProved":true,"actualPairedNode":false}));
    drop(held);
    served.close(&rt);
}

#[cfg(target_arch = "x86_64")]
fn blocked_receipt_locks(paths: &[PathBuf]) -> Vec<Value> {
    let mut seen = Vec::new();
    for entry in fs::read_dir("/proc/self/task").unwrap().flatten() {
        let thread = entry.path();
        let Ok(first) = fs::read_to_string(thread.join("syscall")) else {
            continue;
        };
        let words: Vec<_> = first.split_whitespace().collect();
        if words.len() < 3 || words[0] != "73" {
            continue;
        }
        let Ok(fd) = u32::from_str_radix(words[1].trim_start_matches("0x"), 16) else {
            continue;
        };
        let Ok(path) = fs::read_link(format!("/proc/self/fd/{fd}")) else {
            continue;
        };
        if !paths.contains(&path) {
            continue;
        }
        if fs::read_to_string(thread.join("syscall")).ok().as_ref() != Some(&first) {
            continue;
        }
        seen.push(json!({"thread":entry.file_name().to_string_lossy(),"fd":fd,"path":path,"syscall":first}));
    }
    seen
}
#[cfg(target_arch = "x86_64")]
#[test]
fn physical_console_work_retains_four_seats_after_timeout_and_cancelled_waiters_never_claim() {
    use std::future::Future;
    let rt = runtime();
    let mut served = Served::start(&rt);
    fs::create_dir_all(served.root.0.join(".khor/console")).unwrap();
    let mut held = Vec::new();
    let mut paths = Vec::new();
    let mut blocked_tokens = Vec::new();
    for index in 0..4 {
        let token = format!("console-physical-{index}-1234");
        let id = format!("cmd-{}-{token}", &served.node.device_str()[..16]);
        let path = receipts::path(&served.root.0, &id).with_extension("lock");
        let f = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        f.try_lock().unwrap();
        held.push(f);
        paths.push(path);
        blocked_tokens.push(token);
    }
    let mut physical = Vec::new();
    for token in &blocked_tokens {
        let node = served.node.clone();
        let ask = request("/version", token, served.root.0.clone());
        physical.push(rt.spawn(khor_node::console_submit::resident(node, ask)));
    }
    let by = Instant::now() + Duration::from_secs(4);
    let observed = loop {
        let found = blocked_receipt_locks(&paths);
        if found.len() == 4 {
            break found;
        }
        assert!(
            Instant::now() < by,
            "four actual receipt locks did not block"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    for task in physical {
        let reply = rt.block_on(task).unwrap();
        assert!(reply.is_err());
    }
    assert_eq!(
        blocked_receipt_locks(&paths).len(),
        4,
        "timeouts released physical work too early"
    );
    let mut waiting = Vec::new();
    let mut tokens = Vec::new();
    for index in 0..8 {
        let token = format!("console-waiting-{index}-1234");
        tokens.push(token.clone());
        let ask = request("/version", &token, served.root.0.clone());
        let node = served.node.clone();
        let (mark, marked) = std::sync::mpsc::channel();
        let task = rt.spawn(async move {
            let mut sent = Some(mark);
            let mut call = Box::pin(khor_node::console_submit::resident(node, ask));
            std::future::poll_fn(move |cx| {
                let result = call.as_mut().poll(cx);
                if result.is_pending() {
                    if let Some(mark) = sent.take() {
                        mark.send(()).unwrap();
                    }
                }
                result
            })
            .await
        });
        marked.recv_timeout(Duration::from_secs(1)).unwrap();
        waiting.push(task);
    }
    let ninth = rt.block_on(khor_node::console_submit::resident(
        served.node.clone(),
        request(
            "/version",
            "console-waiting-ninth-1234",
            served.root.0.clone(),
        ),
    ));
    assert_eq!(
        ninth.as_ref().err().map(String::as_str),
        Some("ResourceLimit")
    );
    for task in waiting {
        task.abort();
        assert!(rt.block_on(task).unwrap_err().is_cancelled());
    }
    // Independent read capacity still serves the same actual node.
    let rows = rt
        .block_on(served.node.completion_rows(true, false, None))
        .unwrap();
    assert!(rows.0.iter().any(|v| v.id == served.node.device_str()));
    drop(held);
    let final_id = rt
        .block_on(khor_node::console_submit::resident(
            served.node.clone(),
            request(
                "/version",
                "console-after-unblock-1234",
                served.root.0.clone(),
            ),
        ))
        .unwrap();
    assert_eq!(
        finished(&served.root.0, &final_id).unwrap().record.status,
        "done"
    );
    let no_claims = blocked_tokens.iter().chain(tokens.iter()).all(|token| {
        !receipts::path(
            &served.root.0,
            &format!("cmd-{}-{token}", &served.node.device_str()[..16]),
        )
        .exists()
    });
    assert!(no_claims);
    served.root.observe(json!({"physicalConsoleAdmission":true,"actualBlockedReceiptLocks":observed,"physicalWorkStillBlockedAfterTimeout":true,"eightWaitersCancelled":true,"ninthRefused":ninth,"cancelledAndExpiredWorkCreatedNoClaims":no_claims,"independentActualNodeReadSucceeded":true,"newCommandSucceededAfterPhysicalRelease":true,"actualPairedNode":false}));
    served.close(&rt);
}
