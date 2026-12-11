//! Foreground directory/workspace operations keep the existing node and its writes.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, Served, external, runtime};
use khor_node::{DirectoryEdit as Edit, Node, khor_agent::RuntimeClose};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn actual_directory_workspace_and_shared_api_operations_use_the_given_owner_under_fence() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "places-positive");
    let base = owner.root.0.join("project 中");
    let from = base.join("original.txt");
    let to = base.join("renamed.txt");
    let existing = base.join("existing.txt");
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let held = owner.fence_without_metadata();
    rt.block_on(
        owner
            .client
            .edit_directory("", Edit::Mkdir(base.to_str().unwrap())),
    )
    .unwrap();
    rt.block_on(
        owner
            .client
            .edit_directory("", Edit::Touch(from.to_str().unwrap())),
    )
    .unwrap();
    fs::write(&from, b"first\nneedle original\n").unwrap();
    fs::write(&existing, b"do not overwrite").unwrap();
    assert!(
        rt.block_on(
            owner
                .client
                .edit_directory("", Edit::Touch(from.to_str().unwrap()))
        )
        .is_err()
    );
    rt.block_on(owner.client.edit_directory(
        "",
        Edit::Rename {
            from: from.to_str().unwrap(),
            to: to.to_str().unwrap(),
        },
    ))
    .unwrap();
    assert!(!from.exists());
    assert_eq!(fs::read(&to).unwrap(), b"first\nneedle original\n");
    assert!(
        rt.block_on(owner.client.edit_directory(
            "",
            Edit::Rename {
                from: to.to_str().unwrap(),
                to: existing.to_str().unwrap()
            }
        ))
        .is_err()
    );
    assert_eq!(fs::read(&existing).unwrap(), b"do not overwrite");
    let found = rt
        .block_on(owner.client.search("", base.to_str().unwrap(), "needle"))
        .unwrap();
    assert!(
        found
            .lines
            .iter()
            .any(|h| h.text == "needle original" && h.path.ends_with("renamed.txt"))
    );
    assert!(
        rt.block_on(owner.client.launch("", to.to_str().unwrap()))
            .is_err(),
        "the actual nonhosting node must retain its no-opener refusal"
    );
    rt.block_on(owner.client.ws_add("", base.to_str().unwrap()))
        .unwrap();
    let device = owner.node.device_str().to_owned();
    rt.block_on(owner.client.ws_pin(&device, base.to_str().unwrap(), true))
        .unwrap();
    let rows = rt.block_on(owner.client.workspaces()).unwrap();
    assert!(
        rows.iter()
            .any(|r| r.path == base.to_str().unwrap() && r.pinned)
    );
    assert!(
        rt.block_on(owner.client.touched("", base.to_str().unwrap()))
            .unwrap()
            > 0
    );
    rt.block_on(owner.client.ws_rm(&device, base.to_str().unwrap()))
        .unwrap();
    assert!(rt.block_on(owner.client.workspaces()).unwrap().is_empty());
    assert!(base.is_dir());
    let caller = Scratch::new("shared-api-decoy");
    let answer = khor_gui_core::api::answer_on(
        rt.handle(),
        &caller.0,
        Some(&owner.node),
        "search",
        json!({"machine":"","dir":base,"query":"needle"}),
    )
    .unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert!(
        answer["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == "needle original")
    );
    assert!(
        khor_gui_core::api::answer_on(
            rt.handle(),
            &caller.0,
            Some(&owner.node),
            "launch",
            json!({"machine":"","target":to})
        )
        .is_err()
    );
    assert!(!caller.0.join(".khor/identity.key").exists());
    rt.block_on(
        owner
            .client
            .edit_directory("", Edit::Remove(to.to_str().unwrap())),
    )
    .unwrap();
    assert!(!to.exists());
    assert_eq!(fs::read(&existing).unwrap(), b"do not overwrite");
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    owner.root.observe(json!({"actualServeReady":true,"actualNonhostingNode":!owner.node.hosts(),"constructorFenceProved":true,"endpointAbsent":true,"originalDirectoryEffects":true,"noOverwriteAndNoTruncation":true,"actualSearchOriginalLine":true,"originalNonhostingLaunchRefused":true,"workspaceAddPinListRemove":true,"workspaceRemovalKeptDirectory":true,"originalTouchedPositive":true,"sharedApiGivenArcUsed":true,"noDecoyIdentity":true,"identityKept":true,"nativeAppExecuted":false}));
    drop(held);
    owner.close();
}

async fn errors(client: &khor_gui_core::client::Client, path: &str) -> Vec<String> {
    vec![
        client
            .edit_directory("", Edit::Remove(path))
            .await
            .unwrap_err(),
        client
            .edit_directory("", Edit::Mkdir(path))
            .await
            .unwrap_err(),
        client
            .edit_directory("", Edit::Touch(path))
            .await
            .unwrap_err(),
        client
            .edit_directory(
                "",
                Edit::Rename {
                    from: path,
                    to: path,
                },
            )
            .await
            .unwrap_err(),
        client.search("", path, "needle").await.err().unwrap(),
        client.launch("", path).await.unwrap_err(),
        client.touched("", path).await.unwrap_err(),
        client.workspaces().await.err().unwrap(),
        client.ws_add("", path).await.unwrap_err(),
        client.ws_rm("invalid", path).await.unwrap_err(),
        client.ws_pin("invalid", path, true).await.unwrap_err(),
    ]
}
#[test]
fn all_eleven_starting_stopped_entrypoints_refuse_before_creating_metadata() {
    let rt = runtime();
    let root = Scratch::new("places-states");
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    for expected in [
        khor_catalog::msg::app_node_starting(),
        khor_catalog::msg::app_node_stopped(),
    ] {
        let got = rt.block_on(errors(&client, root.0.to_str().unwrap()));
        assert_eq!(got.len(), 11);
        assert!(got.iter().all(|s| s == expected));
        assert!(!root.0.join(".khor").exists());
        startup.finished(Ok(()));
    }
    root.observe(json!({"elevenStartingRefusals":true,"elevenStoppedRefusals":true,"noMetadataOrIdentity":true}));
}
#[test]
fn ended_places_owner_never_contacts_a_replacement_or_performs_an_effect() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "places-ended");
    let file = owner.root.0.join("untouched.txt");
    fs::write(&file, b"untouched original").unwrap();
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    owner.close();
    let held = owner.fence();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    fs::write(owner.root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string()).unwrap();
    let got = rt.block_on(errors(&owner.client, file.to_str().unwrap()));
    assert_eq!(got.len(), 11);
    assert!(
        got.iter()
            .all(|s| s == khor_catalog::msg::reach_needs_serve())
    );
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(750), listener.accept()).await
        })
        .is_err()
    );
    assert_eq!(fs::read(&file).unwrap(), b"untouched original");
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    owner.root.observe(json!({"endedActualOwner":true,"elevenConsumersRefused":true,"replacementNeverContacted":true,"noDirectoryEffect":true,"identityKept":true}));
    drop(held);
}
#[test]
fn external_original_directory_ops_keep_order_effects_and_lost_reply_without_cold_replay() {
    #[derive(serde::Deserialize)]
    struct Handoff {
        cookie: String,
        op: Operation,
    }
    #[derive(serde::Deserialize)]
    enum Operation {
        MkdirOn {
            machine: String,
            path: String,
        },
        TouchOn {
            machine: String,
            path: String,
        },
        RenameOn {
            machine: String,
            from: String,
            to: String,
        },
        RemoveOn {
            machine: String,
            path: String,
        },
        LaunchOn {
            machine: String,
            target: String,
        },
        SearchOn {
            machine: String,
            dir: String,
            query: String,
        },
        TouchedOn {
            machine: String,
            path: String,
        },
    }
    let rt = runtime();
    let root = Scratch::new("places-external");
    fs::create_dir(root.0.join(".khor")).unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let from = root.0.join("from");
    let to = root.0.join("to");
    fs::write(&from, b"one physical rename").unwrap();
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"ab".repeat(32),"pid":std::process::id(),"addrs":[],"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"places-private"}).to_string()).unwrap();
    let endpoint = fs::read(root.0.join(".khor/endpoint.json")).unwrap();
    let source = from.clone();
    let target = to.clone();
    let server = rt.spawn(async move {
        let mut ops = Vec::new();
        for n in 0..7 {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(4), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut b = Vec::new();
            (&mut stream).take(65536).read_to_end(&mut b).await.unwrap();
            let h: Handoff = khor_node::proto::decode(&b).unwrap();
            assert_eq!(h.cookie, "places-private");
            let reply = match h.op {
                Operation::MkdirOn { machine, path } => {
                    assert_eq!((n, machine.as_str(), path.as_str()), (0, "peer", "dir"));
                    ops.push("MkdirOn");
                    khor_node::ipc::Reply::Made
                }
                Operation::TouchOn { machine, path } => {
                    assert_eq!((n, machine.as_str(), path.as_str()), (1, "peer", "file"));
                    ops.push("TouchOn");
                    khor_node::ipc::Reply::Made
                }
                Operation::RenameOn { machine, from, to } => {
                    assert_eq!(n, 2);
                    assert_eq!(machine, "peer");
                    assert_eq!(PathBuf::from(from), source);
                    assert_eq!(PathBuf::from(to), target);
                    fs::rename(&source, &target).unwrap();
                    ops.push("RenameOn");
                    continue;
                }
                Operation::RemoveOn { machine, path } => {
                    assert_eq!(
                        (n, machine.as_str(), path.as_str()),
                        (3, "peer", "protected")
                    );
                    ops.push("RemoveOn");
                    khor_node::ipc::Reply::Refused {
                        why: "original remove refused".into(),
                    }
                }
                Operation::LaunchOn { machine, target } => {
                    assert_eq!(
                        (n, machine.as_str(), target.as_str()),
                        (4, "peer", "original")
                    );
                    ops.push("LaunchOn");
                    khor_node::ipc::Reply::Refused {
                        why: "original opener refused".into(),
                    }
                }
                Operation::SearchOn {
                    machine,
                    dir,
                    query,
                } => {
                    assert_eq!(
                        (n, machine.as_str(), dir.as_str(), query.as_str()),
                        (5, "peer", "project", "needle")
                    );
                    ops.push("SearchOn");
                    khor_node::ipc::Reply::Found {
                        found: khor_node::files::Found {
                            names: vec!["z-original".into(), "a-original".into()],
                            lines: vec![khor_node::files::Hit {
                                path: "original.txt".into(),
                                line: 7,
                                text: "needle 中".into(),
                            }],
                            more: true,
                        },
                    }
                }
                Operation::TouchedOn { machine, path } => {
                    assert_eq!((n, machine.as_str(), path.as_str()), (6, "peer", "project"));
                    ops.push("TouchedOn");
                    khor_node::ipc::Reply::Touched { at_ms: 12345 }
                }
            };
            stream
                .write_all(&khor_node::proto::encode(&reply).unwrap())
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(750), listener.accept())
                .await
                .is_err()
        );
        ops
    });
    let client = external(&root);
    rt.block_on(client.edit_directory("peer", Edit::Mkdir("dir")))
        .unwrap();
    rt.block_on(client.edit_directory("peer", Edit::Touch("file")))
        .unwrap();
    assert!(
        rt.block_on(client.edit_directory(
            "peer",
            Edit::Rename {
                from: from.to_str().unwrap(),
                to: to.to_str().unwrap()
            }
        ))
        .is_err()
    );
    assert!(!from.exists());
    assert_eq!(fs::read(&to).unwrap(), b"one physical rename");
    assert_eq!(
        rt.block_on(client.edit_directory("peer", Edit::Remove("protected")))
            .err()
            .as_deref(),
        Some("original remove refused")
    );
    assert_eq!(
        rt.block_on(client.launch("peer", "original"))
            .err()
            .as_deref(),
        Some("original opener refused")
    );
    let found = rt
        .block_on(client.search("peer", "project", "needle"))
        .unwrap();
    assert_eq!(
        serde_json::to_value(&found).unwrap(),
        json!({"names":["z-original","a-original"],"lines":[{"path":"original.txt","line":7,"text":"needle 中"}],"more":true})
    );
    assert_eq!(
        rt.block_on(client.touched("peer", "project")).unwrap(),
        12345
    );
    assert!(rt.block_on(client.workspaces()).is_err());
    assert!(
        rt.block_on(client.ws_pin(&"ab".repeat(32), "/project", true))
            .is_err()
    );
    let ops = rt.block_on(server).unwrap();
    assert!(!root.0.join(".khor/identity.key").exists());
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    root.observe(json!({"legacyCapabilitiesOmitted":true,"originalOperations":ops,"physicalRenameCommittedOnceBeforeEof":true,"noReplayOrColdIdentity":true,"originalSearchProjection":serde_json::to_value(found).unwrap(),"legacyWorkspaceCapabilityClearlyRefused":true,"workspaceLegacyCompatibilityComplete":false,"actualOldBinary":false}));
}

fn blocked_epoch_workers() -> Vec<Value> {
    let mut rows = Vec::new();
    for p in fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(Result::ok)
    {
        let p = p.path();
        let w = fs::read_to_string(p.join("wchan")).unwrap_or_default();
        if w.contains("break_lease") {
            rows.push(json!({"tid":p.file_name().unwrap().to_string_lossy(),"comm":fs::read_to_string(p.join("comm")).unwrap().trim(),"wchan":w.trim(),"syscall":fs::read_to_string(p.join("syscall")).unwrap_or_default()}));
        }
    }
    rows.sort_by_key(|v| v["tid"].as_str().unwrap().to_owned());
    rows
}
struct EpochLease {
    child: std::process::Child,
    events: mpsc::Receiver<String>,
    reader: Option<std::thread::JoinHandle<()>>,
    initial: Value,
    released: bool,
}
impl EpochLease {
    fn new(root: &Path, path: &Path) -> Self {
        let script = r#"import fcntl,json,os,signal,sys
from pathlib import Path
fd=os.open(sys.argv[1],os.O_RDWR)
signal.signal(signal.SIGIO,lambda *_:print('LEASE_BREAK',flush=True))
fcntl.fcntl(fd,fcntl.F_SETOWN,os.getpid())
fcntl.fcntl(fd,fcntl.F_SETLEASE,fcntl.F_WRLCK)
print('READY '+json.dumps({'pid':os.getpid(),'birth':Path('/proc/self/stat').read_text().rsplit(')',1)[1].split()[19],'leaseBreakSeconds':int(Path('/proc/sys/fs/lease-break-time').read_text())}),flush=True)
assert sys.stdin.readline().strip()=='release'
fcntl.fcntl(fd,fcntl.F_SETLEASE,fcntl.F_UNLCK)
os.close(fd)
"#;
        let file = root.join("epoch-lease.py");
        fs::write(&file, script).unwrap();
        let mut child = Command::new("python3")
            .args(["-u", "-B", "-S"])
            .arg(&file)
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(root.join("epoch-lease.stderr.log")).unwrap())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, events) = mpsc::channel();
        let log = root.join("epoch-lease.stdout.log");
        let reader = std::thread::spawn(move || {
            let mut log = fs::File::create(log).unwrap();
            for line in std::io::BufReader::new(stdout).lines() {
                let line = line.unwrap();
                writeln!(log, "{line}").unwrap();
                let _ = tx.send(line);
            }
        });
        let line = events.recv_timeout(Duration::from_secs(5)).unwrap();
        let initial = serde_json::from_str(line.strip_prefix("READY ").unwrap()).unwrap();
        Self {
            child,
            events,
            reader: Some(reader),
            initial,
            released: false,
        }
    }
    fn blocked(&self, path: &Path) -> Value {
        let out = Command::new("python3")
            .args([
                "-B",
                "-S",
                "-c",
                r#"import errno,json,os,sys
try:
 fd=os.open(sys.argv[1],os.O_RDONLY|os.O_NONBLOCK);os.close(fd);print(json.dumps({'blocked':False}))
except OSError as e:print(json.dumps({'blocked':e.errno==errno.EAGAIN,'errno':e.errno}))"#,
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success());
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn release(&mut self) -> bool {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"release\n")
            .unwrap();
        self.child.stdin.take();
        let good = self.child.wait().unwrap().success();
        self.reader.take().unwrap().join().unwrap();
        self.released = true;
        good
    }
}
impl Drop for EpochLease {
    fn drop(&mut self) {
        if !self.released {
            if let Some(mut s) = self.child.stdin.take() {
                let _ = s.write_all(b"release\n");
            }
            let _ = self.child.wait();
            if let Some(r) = self.reader.take() {
                let _ = r.join();
            }
        }
    }
}
fn role_probe(node: &Node) -> Value {
    let path = khor_runtime::Store::local()
        .unwrap()
        .directory()
        .join(format!("resident-{}.lock", node.device_str()));
    assert!(path.is_file());
    let out=Command::new("python3").args(["-B","-S","-c",r#"import fcntl,json,os,sys
from pathlib import Path
fd=os.open(sys.argv[1],os.O_RDWR)
try:fcntl.flock(fd,fcntl.LOCK_EX|fcntl.LOCK_NB);released=True
except BlockingIOError:released=False
print(json.dumps({'released':released,'path':sys.argv[1],'pid':os.getpid(),'birth':Path('/proc/self/stat').read_text().rsplit(')',1)[1].split()[19]}))"#]).arg(path).output().unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_ne!(v["pid"], std::process::id());
    v
}
fn until(timeout: Duration, mut f: impl FnMut() -> bool) {
    let by = Instant::now() + timeout;
    while !f() {
        assert!(Instant::now() < by);
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn actual_workspace_epoch_io_outlives_caller_runtime_and_keeps_the_node_role_until_return() {
    const CHILD: &str = "KHOR_WORKSPACE_PHYSICAL_CHILD";
    const NAME: &str =
        "actual_workspace_epoch_io_outlives_caller_runtime_and_keeps_the_node_role_until_return";
    if std::env::var_os(CHILD).is_none() {
        use std::os::unix::{fs::PermissionsExt, process::CommandExt};
        let root = Scratch::new("workspace-physical-child");
        for name in ["home", "runtime", "tmp"] {
            fs::create_dir(root.0.join(name)).unwrap();
            fs::set_permissions(root.0.join(name), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--show-output", "--test-threads=1"])
            .env_clear()
            .env(CHILD, &root.0)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", root.0.join("home"))
            .env("KHOR_HOME", root.0.join("home"))
            .env("KHOR_RUNTIME_DIR", root.0.join("runtime"))
            .env("TMPDIR", root.0.join("tmp"))
            .process_group(0)
            .output()
            .unwrap();
        fs::write(root.0.join("child.stdout.log"), &out.stdout).unwrap();
        fs::write(root.0.join("child.stderr.log"), &out.stderr).unwrap();
        assert!(
            out.status.success(),
            "actual isolated workspace child failed: {}",
            root.0.display()
        );
        return;
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("ws-node-A")
        .enable_all()
        .build()
        .unwrap();
    let mut owner = Served::start_isolated(&rt, "workspace-physical");
    let directory = owner.root.0.join("original");
    fs::create_dir(&directory).unwrap();
    rt.block_on(owner.client.ws_add("", directory.to_str().unwrap()))
        .unwrap();
    let path = directory.display().to_string();
    let device = owner.node.device_str().to_owned();
    let held = owner.fence_without_metadata();
    let epoch = owner.root.0.join(".khor/workspaces/.epoch");
    assert!(epoch.is_file());
    let mut lease = EpochLease::new(&owner.root.0, &epoch);
    assert!(lease.initial["leaseBreakSeconds"].as_u64().unwrap() >= 20);
    assert!(lease.events.try_recv().is_err());
    let before = role_probe(&owner.node);
    let caller_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("ws-caller-B")
        .enable_all()
        .build()
        .unwrap();
    let client = owner.client.clone();
    let target = path.clone();
    let target_device = device.clone();
    let task = caller_rt.spawn(async move { client.ws_pin(&target_device, &target, true).await });
    assert_eq!(
        lease.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        "LEASE_BREAK"
    );
    until(Duration::from_secs(3), || {
        !blocked_epoch_workers().is_empty()
    });
    let initial = blocked_epoch_workers();
    assert!(
        initial.iter().all(|v| v["comm"] == "ws-node-A"),
        "physical I/O must run on the actual Node runtime: {initial:?}"
    );
    assert!(!task.is_finished());
    task.abort();
    assert!(caller_rt.block_on(task).unwrap_err().is_cancelled());
    let began = Instant::now();
    drop(caller_rt);
    let caller_exit_ms = began.elapsed().as_millis();
    assert!(
        caller_exit_ms < 2000,
        "caller runtime exit waited for actual Node I/O"
    );
    let began = Instant::now();
    let (outcome, service) = owner.shutdown_observed();
    let close_ms = began.elapsed().as_millis();
    let still = blocked_epoch_workers();
    let probe = lease.blocked(&epoch);
    let during = role_probe(&owner.node);
    let clean = lease.release();
    until(Duration::from_secs(5), || {
        blocked_epoch_workers().is_empty()
    });
    until(Duration::from_secs(5), || {
        owner
            .node
            .workspaces()
            .unwrap()
            .iter()
            .any(|r| r.path == path && r.pinned)
    });
    let final_close = rt
        .block_on(Node::shutdown_agent_runtime(&owner.root.0))
        .unwrap();
    let after = role_probe(&owner.node);
    let late = rt.block_on(owner.client.ws_pin(&device, &path, false));
    owner.root.observe(json!({"actualServeReady":true,"actualNonhostingNode":!owner.node.hosts(),"constructorFenceProved":true,"actualEpochPath":epoch,"guardian":lease.initial,"before":before,"actualKernelOpenObserved":true,"initialBlockedWorkers":initial,"callerCancelledAfterKernelOpen":true,"callerRuntimeExitedBeforeReleaseMs":caller_exit_ms,"shutdownBusy":outcome==RuntimeClose::Busy,"shutdownElapsedMs":close_ms,"serveReturnedError":service.is_err(),"stillBlockedWorkers":still,"independentReadProbe":probe,"duringActualIo":during,"guardianClean":clean,"originalPinCompletedAfterRelease":true,"callerAcknowledgmentObserved":false,"finalClosed":final_close==RuntimeClose::Closed,"after":after,"lateWriteRefused":late.is_err()}));
    assert_eq!(initial, still);
    assert_eq!(probe["blocked"], true);
    assert_eq!(outcome, RuntimeClose::Busy);
    assert!(close_ms >= 10000 && service.is_err() && clean);
    assert_eq!(before["released"], false);
    assert_eq!(during["released"], false);
    assert_eq!(final_close, RuntimeClose::Closed);
    assert_eq!(after["released"], true);
    assert!(late.is_err());
    assert!(
        owner
            .node
            .workspaces()
            .unwrap()
            .iter()
            .any(|r| r.path == path && r.pinned)
    );
    drop(held);
}
