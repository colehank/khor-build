//! Published legacy readers must remain the content owner, even without new capability fields.
#![cfg(target_os = "linux")]
use khor_core::{DeviceId, ObservationNamespace};
use khor_node::{
    Node, SessionId,
    adaptor::transcript_page::Position,
    ipc, proto,
    session_content::{
        ContentLocator, ContentReference, ReadBinding,
        remote::{Action, Client, ClientRead, Reply, Resolution},
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const VIEW: &str = "observe/published-legacy-content";
const NATIVE: &str = "01a17c1a-a542-7822-b01d-82a832a158e6";
const SOURCE: &str = "0b0814c5de844879745c248a4768aa0bfc885f78";
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
struct Scratch(PathBuf);
impl Scratch {
    fn new(label: &str, parent: &Path) -> Self {
        let root = parent.join(format!(
            "published-content-{label}-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(root)
    }
    fn local(label: &str) -> Self {
        Self::new(label, &std::env::temp_dir())
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("PUBLISHED_CONTENT_OWNER {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained published content fixture: {}", self.0.display());
    }
}
fn locator(home: DeviceId) -> ContentLocator {
    serde_json::from_value(
        json!({"version":1,"view":VIEW,"target":{"at":"reference","reference":{
            "home":home,"namespace":"native","agent":"codex","native_id":NATIVE
        }}}),
    )
    .unwrap()
}
fn binding(home: DeviceId) -> ReadBinding {
    ReadBinding::new(
        SessionId(VIEW.into()),
        ContentReference {
            home,
            namespace: ObservationNamespace::Native,
            agent: "codex".into(),
            native_id: NATIVE.into(),
        },
    )
    .unwrap()
}
fn birth(pid: u32) -> String {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rest: Vec<_> = text
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    assert_ne!(rest[0], "Z");
    rest[19].to_owned()
}
struct Published {
    root: Scratch,
    local_runtime: Scratch,
    program: PathBuf,
    keeper: Child,
    endpoint: Value,
    node_birth: String,
}
impl Published {
    fn command(&self, verb: &str) -> Command {
        let mut command = Command::new(&self.program);
        command
            .arg(verb)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", &self.root.0)
            .env("KHOR_HOME", &self.root.0)
            .env("KHOR_RUNTIME_DIR", &self.local_runtime.0)
            .env("KHOR_NO_MDNS", "1")
            .env("KHOR_NAME", "fixture-old-content")
            .env("TMPDIR", &self.root.0);
        command
    }
    fn start(label: &str) -> Self {
        assert_eq!(std::env::var("KHOR_TEST_LEGACY_ISOLATED").unwrap(), "1");
        let program = PathBuf::from(
            std::env::var_os("KHOR_TEST_PUBLISHED_RC36").expect("frozen actual rc36 required"),
        );
        let root = Scratch::new(
            label,
            &PathBuf::from(std::env::var_os("KHOR_TEST_LEGACY_FIXTURE_ROOT").unwrap()),
        );
        let local_runtime = Scratch::new(label, Path::new("/dev/shm"));
        fs::create_dir(root.0.join(".khor")).unwrap();
        fs::write(
            root.0.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        let info = Command::new(&program)
            .arg("_release_info")
            .output()
            .unwrap();
        assert!(info.status.success());
        let info: Value = serde_json::from_slice(&info.stdout).unwrap();
        assert_eq!(info["build"]["source"], SOURCE);
        assert_eq!(info["build"]["release"]["tag"], "v0.2.0-rc.36");
        fs::write(root.0.join("actual-release-info.json"), info.to_string()).unwrap();
        let log = fs::File::create(root.0.join("serve.log")).unwrap();
        let mut keeper = Command::new(&program)
            .arg("serve")
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", &root.0)
            .env("KHOR_HOME", &root.0)
            .env("KHOR_RUNTIME_DIR", &local_runtime.0)
            .env("KHOR_NAME", "fixture-old-content")
            .env("KHOR_NO_MDNS", "1")
            .env("TMPDIR", &root.0)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let by = Instant::now() + Duration::from_secs(75);
        let endpoint = loop {
            assert!(
                keeper.try_wait().unwrap().is_none(),
                "original keeper exited before ready"
            );
            if let Ok(bytes) = fs::read(root.0.join(".khor/endpoint.json")) {
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                    break value;
                }
            }
            assert!(Instant::now() < by, "original 75 second ready budget");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(endpoint["ipc_max_version"], 2);
        assert!(
            endpoint.get("face_content_reads").is_none() && endpoint.get("file_pull").is_none()
        );
        let node_birth = birth(endpoint["pid"].as_u64().unwrap() as u32);
        fs::write(root.0.join("endpoint-before.json"), endpoint.to_string()).unwrap();
        Self {
            root,
            local_runtime,
            program,
            keeper,
            endpoint,
            node_birth,
        }
    }
    fn home(&self) -> DeviceId {
        let text = self.endpoint["id"].as_str().unwrap();
        let mut bytes = [0u8; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap();
        }
        DeviceId(bytes)
    }
    async fn original(&self, action: Action) -> ipc::Reply {
        ipc::call(
            self.endpoint["ipc_port"].as_u64().unwrap() as u16,
            self.endpoint["ipc_cookie"].as_str().unwrap(),
            ipc::Op::ContentRead { action },
        )
        .await
        .unwrap()
    }
    fn assert_same_node(&self) {
        let after: Value =
            serde_json::from_slice(&fs::read(self.root.0.join(".khor/endpoint.json")).unwrap())
                .unwrap();
        assert_eq!(after["pid"], self.endpoint["pid"]);
        assert_eq!(after["id"], self.endpoint["id"]);
        assert_eq!(
            birth(after["pid"].as_u64().unwrap() as u32),
            self.node_birth
        );
        fs::write(self.root.0.join("endpoint-after.json"), after.to_string()).unwrap();
    }
}
impl Drop for Published {
    fn drop(&mut self) {
        if self.keeper.try_wait().ok().flatten().is_none() {
            match self.command("quit").output() {
                Ok(out) => {
                    fs::write(self.root.0.join("quit.stdout.log"), out.stdout).unwrap();
                    fs::write(self.root.0.join("quit.stderr.log"), out.stderr).unwrap();
                    fs::write(self.root.0.join("quit.status"), out.status.to_string()).unwrap();
                }
                Err(error) => eprintln!("private legacy quit failed: {error}"),
            }
            let by = Instant::now() + Duration::from_secs(15);
            while self.keeper.try_wait().ok().flatten().is_none() && Instant::now() < by {
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.keeper.try_wait().ok().flatten().is_none() {
                self.keeper.kill().unwrap();
            }
            let status = self.keeper.wait().unwrap();
            fs::write(self.root.0.join("keeper.status"), status.to_string()).unwrap();
        }
    }
}

fn fixture_filesystem(path: &Path) -> String {
    let output = Command::new("findmnt")
        .args(["-n", "-o", "FSTYPE", "-T"])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn original_nfs_rename_refusals(
    old: &Published,
    rt: &tokio::runtime::Runtime,
    client: &khor_gui_core::client::Client,
) -> Value {
    assert_eq!(fixture_filesystem(&old.root.0), "nfs4");
    let directory = old.root.0.join("legacy-original-nfs-rename");
    fs::create_dir(&directory).unwrap();
    let from = directory.join("original.txt");
    let to = directory.join("renamed.txt");
    let protected = directory.join("protected.txt");
    fs::write(&from, b"original legacy needle\n").unwrap();
    fs::write(&protected, b"do not overwrite").unwrap();
    let mut replies = Vec::new();
    for target in [&to, &protected] {
        let original = rt
            .block_on(ipc::call(
                old.endpoint["ipc_port"].as_u64().unwrap() as u16,
                old.endpoint["ipc_cookie"].as_str().unwrap(),
                ipc::Op::RenameOn {
                    machine: String::new(),
                    from: from.to_str().unwrap().into(),
                    to: target.to_str().unwrap().into(),
                },
            ))
            .unwrap();
        let ipc::Reply::Refused { why } = original else {
            panic!("the original NFS rename must refuse without changing files");
        };
        if target == &to {
            assert!(why.contains("Invalid argument (os error 22)"));
        }
        assert!(!why.is_empty());
        assert_eq!(fs::read(&from).unwrap(), b"original legacy needle\n");
        assert!(!to.exists());
        assert_eq!(fs::read(&protected).unwrap(), b"do not overwrite");
        let current = rt
            .block_on(client.edit_directory(
                "",
                khor_node::DirectoryEdit::Rename {
                    from: from.to_str().unwrap(),
                    to: target.to_str().unwrap(),
                },
            ))
            .unwrap_err();
        assert_eq!(current, why, "preserve the exact original resident refusal");
        assert_eq!(fs::read(&from).unwrap(), b"original legacy needle\n");
        assert!(!to.exists());
        assert_eq!(fs::read(&protected).unwrap(), b"do not overwrite");
        replies.push(why);
    }
    json!({"filesystem":"nfs4","originalAndCurrentRefusals":replies,
        "sourceAndProtectedBytesKept":true,"renameTargetAbsent":true})
}

#[cfg(target_os = "linux")]
fn actual_published(root_only: bool) {
    let rt = runtime();
    let old = Published::start(if root_only {
        "root-discovery"
    } else {
        "external"
    });
    let path = old.root.0.join(format!(
        ".codex/sessions/2026/12/03/rollout-2026-12-03T00-00-00-{NATIVE}.jsonl"
    ));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = format!("not-json-original-record:{}\n", "中🙂abc".repeat(60000)).into_bytes();
    fs::write(path, &original).unwrap();
    let selected = locator(old.home());
    let direct = rt.block_on(old.original(Action::Resolve {
        locator: selected.clone(),
    }));
    assert!(matches!(
        direct,
        ipc::Reply::ContentRead {
            reply: Reply::Resolved(Resolution::Available { .. })
        }
    ));
    // The original reader constructs a Node in its own process on Resolve.
    // A shared store gate prevents that legitimate read too. Fence only this
    // current client process, and prove both the denial and the original read.
    let fence = khor_node::acceptance_test::ConstructorFence::new(&old.root.0);
    assert_eq!(
        Node::try_open(old.root.0.clone()).err().as_deref(),
        Some(khor_node::acceptance_test::CONSTRUCTION_FENCED),
        "constructor fence must actually reject a second Node"
    );
    assert_eq!(fence.denied(), 1);
    let direct = rt.block_on(old.original(Action::Resolve {
        locator: selected.clone(),
    }));
    assert!(matches!(
        direct,
        ipc::Reply::ContentRead {
            reply: Reply::Resolved(Resolution::Available { .. })
        }
    ));
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    old.root.observe(json!({"phase":"qualified-before-client","rootOnly":root_only,"actualSource":SOURCE,
        "originalResolveAvailable":true,"constructorFenceProved":true,"pid":old.endpoint["pid"],"birth":old.node_birth}));
    rt.block_on(async {
        let client = if root_only { Client::open(&old.root.0).await.expect("discover the actual old owner without a constructor") }
                     else { Client::new(&old.root.0,None) };
        let resolved = tokio::time::timeout(Duration::from_secs(3),client.resolve(selected.clone())).await
            .expect("published resolution must not wait on a constructor").expect("actual old published content resolve");
        let Resolution::Available { binding: selected_binding,.. } = resolved else { panic!("old content unavailable"); };
        assert_eq!(selected_binding, binding(old.home()));
        let key = client.begin(&selected_binding).await.unwrap();
        let request = ClientRead::claim(&old.root.0,selected_binding.clone(),&key).unwrap();
        let page = client.page(&request,None,false).await.unwrap();
        let cursor = page.cursor_before(Position { start:0,end:original.len()as u64,item:0 });
        client.cancel(&selected_binding,&key).await.unwrap();drop(request);
        let mut bytes = Vec::new();let mut chunks = 0;
        loop {
            let key = client.begin(&selected_binding).await.unwrap();
            let request = ClientRead::claim(&old.root.0,selected_binding.clone(),&key).unwrap();
            let chunk = client.record(&request,cursor.clone(),bytes.len()as u64).await.unwrap();
            assert_eq!(chunk.offset,bytes.len()as u64);assert!(chunk.bytes.len()<=65536);
            bytes.extend_from_slice(&chunk.bytes);chunks+=1;
            client.cancel(&selected_binding,&key).await.unwrap();drop(request);
            if chunk.next.is_none(){break;}
            assert_eq!(chunk.next,Some(bytes.len()as u64));assert!(chunks<100);
        }
        assert_eq!(chunks,10);assert_eq!(bytes,original);
        let key=client.begin(&selected_binding).await.unwrap();
        client.cancel(&selected_binding,&key).await.unwrap();
        let refused=old.original(Action::Record { binding:selected_binding.clone(),request:key,cursor,from:0 }).await;
        assert!(matches!(refused,ipc::Reply::Refused{..}));
        if !root_only {
            let face = khor_gui_core::chat::session_content(&old.root.0,VIEW,&selected.encode().unwrap()).await.unwrap();
            assert_eq!(serde_json::to_value(face).unwrap()["kind"],"available");
        }
        old.root.observe(json!({"phase":"complete","rootOnly":root_only,"actualSource":SOURCE,
            "originalResolveAvailable":true,"constructorFenceProved":true,"originalBytes":original.len(),
            "recordChunks":chunks,"originalBytesMatched":true,"cancelAfterBeginRefused":true,
            "coreFaceResolve":!root_only,"identityKept":fs::read(old.root.0.join(".khor/identity.key")).unwrap()==identity,
            "pid":old.endpoint["pid"],"birth":old.node_birth}));
    });
    old.assert_same_node();
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        fence.denied(),
        1,
        "published clients must never try another constructor"
    );
    drop(fence);
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_external_content_preserves_its_reader_and_original_bytes() {
    actual_published(false);
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_root_discovery_uses_the_published_reader_before_constructor() {
    actual_published(true);
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_shared_constructor_gate_preserves_original_busy_without_replay() {
    let old = Published::start("shared-gate-busy");
    let rt = runtime();
    let path = old.root.0.join(format!(
        ".codex/sessions/2026/12/03/rollout-2026-12-03T00-00-00-{NATIVE}.jsonl"
    ));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"not-json-original-record:shared-gate\n").unwrap();
    let selected = locator(old.home());
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    assert!(matches!(
        rt.block_on(old.original(Action::Resolve {
            locator: selected.clone()
        })),
        ipc::Reply::ContentRead {
            reply: Reply::Resolved(Resolution::Available { .. })
        }
    ));
    let gate_path = old.root.0.join(".khor/trust-mutation/gate");
    fs::create_dir_all(gate_path.parent().unwrap()).unwrap();
    let gate = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(gate_path)
        .unwrap();
    gate.try_lock().unwrap();
    assert!(
        Node::try_open(old.root.0.clone()).is_err(),
        "the original physical constructor gate must still reject a second Node"
    );
    let original = rt.block_on(old.original(Action::Resolve {
        locator: selected.clone(),
    }));
    let ipc::Reply::Refused { why } = original else {
        panic!("original shared gate must refuse");
    };
    assert_eq!(why, "document transfer state busy");
    for root_only in [false, true] {
        let client = if root_only {
            rt.block_on(Client::open(&old.root.0)).unwrap()
        } else {
            Client::new(&old.root.0, None)
        };
        let current = rt
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(3), client.resolve(selected.clone())).await
            })
            .expect("original three second response budget")
            .err()
            .expect("the old reader's original Busy must remain a refusal");
        assert_eq!(
            current, why,
            "do not replay the actual old resident's Busy refusal"
        );
    }
    drop(gate);
    assert!(matches!(
        rt.block_on(old.original(Action::Resolve { locator: selected })),
        ipc::Reply::ContentRead {
            reply: Reply::Resolved(Resolution::Available { .. })
        }
    ));
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    old.assert_same_node();
    old.root.observe(
        json!({"actualLegacyBinary":SOURCE,"sharedPhysicalGateKept":true,
        "originalBusyRefusal":why,"externalAndRootDiscoveryKeepOriginalRefusal":true,
        "availableAgainAfterUnlock":true,"sameOriginalNodePidBirthAndIdentity":true}),
    );
}

#[test]
fn external_content_without_an_owner_cannot_initialize_identity() {
    let root = Scratch::local("absent");
    let rt = runtime();
    let answer = rt.block_on(Client::new(&root.0, None).resolve(locator(DeviceId([7; 32]))));
    let identity_created = root.0.join(".khor/identity.key").exists();
    root.observe(json!({"identityCreated":identity_created,"error":answer.as_ref().err()}));
    assert_eq!(
        answer.err().as_deref(),
        Some("content resident is not available")
    );
    assert!(!identity_created);
}

#[test]
fn a_legacy_content_refusal_is_never_replayed_through_a_new_identity() {
    let root = Scratch::local("refusal");
    let rt = runtime();
    fs::create_dir(root.0.join(".khor")).unwrap();
    fs::write(
        root.0.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"07".repeat(32),"addrs":[],
        "pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"legacy-content-cookie"}).to_string()).unwrap();
    let owner = rt.spawn(async move {
        let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
        else {
            return 0;
        };
        let mut request = Vec::new();
        (&mut stream)
            .take(32768)
            .read_to_end(&mut request)
            .await
            .unwrap();
        let request: ipc::Handoff = proto::decode(&request).unwrap();
        assert_eq!(request.cookie, "legacy-content-cookie");
        assert!(matches!(
            request.op,
            ipc::Op::ContentRead {
                action: Action::Resolve { .. }
            }
        ));
        stream
            .write_all(
                &proto::encode(&ipc::Reply::Refused {
                    why: "definitive old content refusal".into(),
                })
                .unwrap(),
            )
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        1
    });
    let answer = rt.block_on(Client::new(&root.0, None).resolve(locator(DeviceId([7; 32]))));
    let calls = rt.block_on(owner).unwrap();
    let identity_created = root.0.join(".khor/identity.key").exists();
    root.observe(json!({"ownerCalls":calls,"identityCreated":identity_created,"error":answer.as_ref().err()}));
    assert_eq!(
        answer.err().as_deref(),
        Some("definitive old content refusal")
    );
    assert_eq!(calls, 1);
    assert!(!identity_created);
}

#[test]
fn root_only_content_without_a_resident_preserves_cold_initialization() {
    let root = Scratch::local("cold");
    let rt = runtime();
    fs::create_dir(root.0.join(".khor")).unwrap();
    fs::write(
        root.0.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let client = rt
        .block_on(Client::open(&root.0))
        .expect("original no-owner cold path");
    assert_eq!(client.root(), root.0);
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(!root.0.join(".khor/endpoint.json").exists());
    root.observe(json!({"legacyColdIdentityCreated":true,"endpointAbsent":true}));
}

#[test]
fn malformed_root_only_content_cannot_initialize_identity() {
    let root = Scratch::local("malformed-root");
    let rt = runtime();
    assert!(
        rt.block_on(khor_gui_core::chat::session_content(
            &root.0, VIEW, "invalid"
        ))
        .is_err()
    );
    assert!(!root.0.join(".khor").exists());
    root.observe(json!({"malformedRequestRefused":true,"noIdentityOrMetadataCreated":true}));
}

#[test]
fn foreground_content_refuses_starting_and_stopped_before_parsing_or_identity() {
    let root = Scratch::local("foreground-state");
    let rt = runtime();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    for stopped in [false, true] {
        if stopped {
            startup.finished(Ok(()));
        }
        let expected = if stopped {
            khor_catalog::msg::app_node_stopped()
        } else {
            khor_catalog::msg::app_node_starting()
        };
        rt.block_on(async {
            assert_eq!(
                client.session_content("bad", "bad").await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client.history_begin("bad", "bad").await.err().as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .history_cancel("bad", "bad", "bad")
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .history_page("bad", "bad", None, false, "bad")
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .history_record("bad", "bad", "bad", 0, "bad")
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
            assert_eq!(
                client
                    .history_projection("bad", "bad", "bad", "bad", 0, 1, None)
                    .await
                    .err()
                    .as_deref(),
                Some(expected)
            );
        });
        assert!(!root.0.join(".khor").exists());
    }
    root.observe(
        json!({"startingRefusals":6,"stoppedRefusals":6,"noIdentityOrMetadataCreated":true}),
    );
}

#[test]
fn foreground_content_borrows_the_actual_nonhosting_owner_without_endpoint_metadata() {
    use base64::Engine as _;
    use std::sync::Arc;
    let root = Scratch::local("foreground-owner");
    fs::create_dir(root.0.join(".khor")).unwrap();
    fs::write(
        root.0.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let native = root.0.join(format!(
        ".codex/sessions/2026/12/03/rollout-2026-12-03T00-00-00-{NATIVE}.jsonl"
    ));
    fs::create_dir_all(native.parent().unwrap()).unwrap();
    let original = format!("not-json-original-record:{}\n", "中🙂abc".repeat(60000)).into_bytes();
    fs::write(native, &original).unwrap();
    let node = Node::open_hosting(root.0.clone(), "foreground-content", false).unwrap();
    let rt = runtime();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    let startup = Arc::new(startup);
    let ready = startup.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        ready.ready(node).unwrap();
        send.send(node.clone())
            .unwrap_or_else(|_| panic!("foreground ready receiver ended"));
        khor_node::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let endpoint_path = root.0.join(".khor/endpoint.json");
    // The callback returns before serve publishes its final WebStatus. Wait for
    // that actual write before deliberately removing endpoint metadata.
    let by = Instant::now() + Duration::from_secs(8);
    let endpoint = loop {
        if let Ok(bytes) = fs::read(&endpoint_path) {
            if serde_json::from_slice::<Value>(&bytes)
                .is_ok_and(|v| v["web"]["state"] == "disabled")
            {
                break bytes;
            }
        }
        assert!(
            Instant::now() < by,
            "final serve metadata was not published"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
    fs::remove_file(&endpoint_path).unwrap();
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    let selected = locator(node.device());
    rt.block_on(async {
        let face = client.session_content(VIEW,&selected.encode().unwrap()).await.unwrap();
        let face = serde_json::to_value(face).unwrap();
        assert_eq!(face["kind"],"available");
        let encoded = face["binding"].as_str().unwrap();
        let selected_binding = ReadBinding::decode(encoded,&SessionId(VIEW.into())).unwrap();
        let key = client.history_begin(VIEW,encoded).await.unwrap();
        let page = client.history_page(VIEW,encoded,None,false,&key).await.unwrap();
        let cursor: khor_node::adaptor::transcript_page::Cursor = serde_json::from_str(&page.references.first().unwrap().cursor).unwrap();
        let cursor = cursor.at_record_range(&selected_binding.source_id(),0,original.len()as u64).unwrap();
        let cursor = serde_json::to_string(&cursor).unwrap();
        client.history_cancel(VIEW,encoded,&key).await.unwrap();
        let mut bytes = Vec::new();let mut chunks = 0;
        loop {
            let key = client.history_begin(VIEW,encoded).await.unwrap();
            let record = client.history_record(VIEW,encoded,&cursor,bytes.len()as u64,&key).await.unwrap();
            assert_eq!(record.offset,bytes.len()as u64);
            let part = base64::engine::general_purpose::STANDARD.decode(record.data).unwrap();
            assert!(part.len()<=65536);bytes.extend(part);chunks+=1;
            client.history_cancel(VIEW,encoded,&key).await.unwrap();
            if record.next.is_none(){break;}
            assert_eq!(record.next,Some(bytes.len()as u64));assert!(chunks<100);
        }
        assert_eq!(chunks,10);assert_eq!(bytes,original);
        let key = client.history_begin(VIEW,encoded).await.unwrap();
        let projection = client.history_projection(VIEW,encoded,&key,&cursor,0,original.len()as u64,None).await.unwrap();
        assert!(!projection.complete);
        client.history_cancel(VIEW,encoded,&key).await.unwrap();
        root.observe(json!({"actualServeReady":true,"actualNonhostingOwner":!node.hosts(),
            "constructorFenceProved":true,"endpointAbsent":!endpoint_path.exists(),
            "originalBytesMatched":true,"originalBytes":original.len(),"chunks":chunks,
            "sixForegroundCommandsExercised":true,"identityKept":fs::read(root.0.join(".khor/identity.key")).unwrap()==identity}));
    });
    assert!(!endpoint_path.exists());
    assert_eq!(
        fs::read(root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    fs::write(endpoint_path, endpoint).unwrap();
    drop(gate);
    assert_eq!(
        rt.block_on(khor_node::link::stop_serving(&root.0)).unwrap(),
        khor_node::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(server).unwrap().unwrap();
    startup.finished(Ok(()));
    drop(rt);
    let weak = Arc::downgrade(&node);
    drop(node);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "foreground client must not retain the finished Node"
    );
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_foreground_directory_keeps_the_original_ls_owner_and_fields() {
    let old = Published::start("foreground-directory");
    let rt = runtime();
    let directory = old.root.0.join("directory 中");
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("original.txt"), b"original old node").unwrap();
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    let (client, startup) = khor_gui_core::client::Client::starting(old.root.0.clone());
    startup.external_ready();
    let listing = rt
        .block_on(client.ls("", directory.to_str().unwrap(), None))
        .unwrap();
    assert_eq!(listing.path, directory.to_str().unwrap());
    assert!(
        listing
            .entries
            .iter()
            .any(|r| r.name == "original.txt" && !r.dir && r.size == 17)
    );
    assert!(!listing.truncated);
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    old.assert_same_node();
    old.root.observe(json!({"actualLegacyBinary":SOURCE,"actualLegacyTag":"v0.2.0-rc.36","foregroundDirectoryListing":serde_json::to_value(listing).unwrap(),"sameNodePidBirth":true,"identityKept":true}));
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_foreground_files_watches_and_resource_keep_the_original_owner() {
    use base64::Engine as _;
    let old = Published::start("foreground-files");
    let rt = runtime();
    let directory = old.root.0.join("original-files 中");
    fs::create_dir(&directory).unwrap();
    let path = directory.join("original.txt");
    let text = "actual legacy 中文🙂\r\n".repeat(30_000);
    fs::write(&path, text.as_bytes()).unwrap();
    assert!(text.len() as u64 > 2 * khor_node::proto::SLICE);
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>";
    let picture = directory.join("original.svg");
    fs::write(&picture, svg).unwrap();
    let html = b"<html>original legacy resource</html>";
    let anchor = directory.join("index.html");
    fs::write(&anchor, html).unwrap();
    let (client, startup) = khor_gui_core::client::Client::starting(old.root.0.clone());
    startup.external_ready();
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    let stat = rt
        .block_on(client.stat_text("", path.to_str().unwrap()))
        .unwrap();
    let read = rt
        .block_on(client.read_text("", path.to_str().unwrap()))
        .unwrap();
    assert_eq!(read.text, text);
    assert_eq!(stat.total, text.len() as u64);
    assert_eq!(
        read.digest,
        blake3::hash(text.as_bytes()).to_hex().to_string()
    );
    assert!(!read.cut && !read.binary);
    let preview = rt
        .block_on(client.preview("", picture.to_str().unwrap(), false))
        .unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(&preview.data)
            .unwrap(),
        svg
    );
    let watch = rt
        .block_on(client.dirs_begin(
            "",
            vec![khor_gui_core::files::DirWatchScope::Entries {
                path: directory.display().to_string(),
            }],
        ))
        .unwrap();
    let batch = rt
        .block_on(client.dirs_wait(&watch.machine_id, &watch.id, Some(&watch.batch.cursor), 0))
        .unwrap();
    rt.block_on(client.dirs_leave(&watch.machine_id, &watch.id))
        .unwrap();
    assert!(
        rt.block_on(client.dirs_wait(&watch.machine_id, &watch.id, None, 0))
            .is_err()
    );
    let resource = rt
        .block_on(client.file_resource_open("", anchor.to_str().unwrap(), None))
        .unwrap();
    rt.block_on(async {
        let url=url::Url::parse(&resource.url).unwrap();let port=url.port().unwrap();let mut stream=tokio::net::TcpStream::connect(("127.0.0.1",port)).await.unwrap();stream.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nRange: bytes=3-11\r\nConnection: close\r\n\r\n",url.path()).as_bytes()).await.unwrap();let mut reply=Vec::new();tokio::time::timeout(Duration::from_secs(10),stream.read_to_end(&mut reply)).await.unwrap().unwrap();let split=reply.windows(4).position(|b|b==b"\r\n\r\n").unwrap();assert!(String::from_utf8_lossy(&reply[..split]).starts_with("HTTP/1.1 206"));assert_eq!(&reply[split+4..],&html[3..12]);
    });
    khor_gui_core::resource_preview::close(&resource.id);
    old.assert_same_node();
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    old.root.observe(json!({"actualLegacyBinary":SOURCE,"actualLegacyTag":"v0.2.0-rc.36","sevenForegroundConsumersExercised":true,"originalTextBytes":text.len(),"originalDigestAndSvgMatched":true,"originalWatchMachineId":watch.machine_id,"originalWatchBatch":serde_json::to_value(batch).unwrap(),"originalWatchLeaveRemovedLease":true,"actualHttpRangeMatched":true,"sameNodePidBirth":true,"identityKept":true}));
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_resource_ranges_keep_the_first_channel_and_explicit_target() {
    async fn range(url: &str) -> Result<Vec<u8>, String> {
        let url = url::Url::parse(url).map_err(|e| e.to_string())?;
        let port = url.port().ok_or("preview URL has no port")?;
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .map_err(|e| e.to_string())?;
        stream
            .write_all(
                format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nRange: bytes=3-11\r\nConnection: close\r\n\r\n", url.path())
                    .as_bytes(),
            )
            .await
            .map_err(|e| e.to_string())?;
        let mut reply = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut reply))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        Ok(reply)
    }

    let old = Published::start("resource-local-read-channel");
    let rt = runtime();
    let anchor = old.root.0.join("original-resource.html");
    let html = b"<html>original legacy resource ranges</html>";
    fs::write(&anchor, html).unwrap();
    let channel_path = old.root.0.join(".khor/channel");
    let channel = fs::read(&channel_path).unwrap();
    let name = std::str::from_utf8(&channel).unwrap().trim();
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    let (client, startup) = khor_gui_core::client::Client::starting(old.root.0.clone());
    startup.external_ready();

    let resource = rt
        .block_on(client.file_resource_open("", anchor.to_str().unwrap(), None))
        .unwrap();
    fs::write(&channel_path, b"changed-after-resource-metadata").unwrap();
    let selected_reply = rt.block_on(range(&resource.url));
    fs::write(&channel_path, &channel).unwrap();
    khor_gui_core::resource_preview::close(&resource.id);

    fs::write(&channel_path, b"\xffnot-a-channel").unwrap();
    let explicit = rt.block_on(client.file_resource_open(name, anchor.to_str().unwrap(), None));
    fs::write(&channel_path, &channel).unwrap();
    let explicit = explicit.unwrap();
    let explicit_reply = rt.block_on(range(&explicit.url));
    khor_gui_core::resource_preview::close(&explicit.id);
    for reply in [selected_reply, explicit_reply] {
        let reply = reply.unwrap();
        let split = reply.windows(4).position(|b| b == b"\r\n\r\n").unwrap();
        assert!(String::from_utf8_lossy(&reply[..split]).starts_with("HTTP/1.1 206"));
        assert_eq!(&reply[split + 4..], &html[3..12]);
    }
    assert_eq!(fs::read(channel_path).unwrap(), channel);
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    old.assert_same_node();
    old.root.observe(json!({"actualLegacyBinary":SOURCE,
        "emptyResourceSelectorKeptLocal":true,"httpRangesKeptMetadataChannel":true,
        "explicitTargetIgnoresCorruptLocalPublication":true,"actualHttpRangeMatched":true,
        "sameNodePidBirth":true,"identityAndChannelKept":true}));
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_local_file_slices_keep_the_first_persisted_channel_and_explicit_targets() {
    let old = Published::start("foreground-local-read-channel");
    let rt = runtime();
    let path = old.root.0.join("original-local-file.txt");
    let bytes = b"original bytes on the original legacy node";
    fs::write(&path, bytes).unwrap();
    let channel_path = old.root.0.join(".khor/channel");
    let channel = fs::read(&channel_path).unwrap();
    let name = std::str::from_utf8(&channel).unwrap().trim();
    let identity = fs::read(old.root.0.join(".khor/identity.key")).unwrap();
    let client = khor_node::FileClient::published(&old.root.0);
    let stat = rt
        .block_on(client.stat("", path.to_str().unwrap()))
        .unwrap();
    assert_eq!(stat.0, bytes.len() as u64);

    // The old resident has already selected its immutable channel. A file
    // request that began there must not retarget its later physical slices.
    fs::write(&channel_path, b"changed-after-file-request-started").unwrap();
    let read = rt.block_on(client.read_at("", path.to_str().unwrap(), 0));
    fs::write(&channel_path, &channel).unwrap();
    assert_eq!(read.unwrap().2, bytes);

    // An explicit target retains the original operation even if a local
    // publication is corrupt. Restore before checking so cleanup stays real.
    fs::write(&channel_path, b"\xffnot-a-channel").unwrap();
    let explicit = khor_node::FileClient::published(&old.root.0);
    let stat = rt.block_on(explicit.stat(name, path.to_str().unwrap()));
    fs::write(&channel_path, &channel).unwrap();
    assert_eq!(stat.unwrap().0, bytes.len() as u64);
    assert_eq!(fs::read(channel_path).unwrap(), channel);
    assert_eq!(
        fs::read(old.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    old.assert_same_node();
    old.root.observe(
        json!({"actualLegacyBinary":SOURCE,"emptyApiSelectorKeptLocal":true,
        "onePersistedChannelForAllSlices":true,"explicitTargetIgnoresCorruptLocalPublication":true,
        "sameNodePidBirth":true,"originalBytesMatched":true,"identityAndChannelKept":true}),
    );
}

#[test]
#[ignore = "requires the frozen actual rc36 CLI and an isolated network/PID namespace"]
fn actual_rc36_foreground_directory_edits_search_and_touched_keep_original_operations() {
    let old = Published::start("foreground-places");
    let rt = runtime();
    let (client, startup) = khor_gui_core::client::Client::starting(old.root.0.clone());
    startup.external_ready();
    // The original exclusive rename rejects EINVAL on NFSv4. Keep that
    // refusal as a paired control, and exercise successful edits on ext4.
    let nfs_refusal = original_nfs_rename_refusals(&old, &rt, &client);
    let local = Scratch::local("foreground-places-ext4");
    assert_eq!(fixture_filesystem(&local.0), "ext4");
    let directory = local.0.join("legacy-project 中");
    let from = directory.join("original.txt");
    let to = directory.join("renamed.txt");
    let protected = directory.join("protected.txt");
    rt.block_on(client.edit_directory(
        "",
        khor_node::DirectoryEdit::Mkdir(directory.to_str().unwrap()),
    ))
    .unwrap();
    rt.block_on(client.edit_directory("", khor_node::DirectoryEdit::Touch(from.to_str().unwrap())))
        .unwrap();
    fs::write(&from, b"original legacy needle\n").unwrap();
    fs::write(&protected, b"do not overwrite").unwrap();
    assert!(
        rt.block_on(
            client.edit_directory("", khor_node::DirectoryEdit::Touch(from.to_str().unwrap()))
        )
        .is_err()
    );
    rt.block_on(client.edit_directory(
        "",
        khor_node::DirectoryEdit::Rename {
            from: from.to_str().unwrap(),
            to: to.to_str().unwrap(),
        },
    ))
    .unwrap();
    assert_eq!(fs::read(&to).unwrap(), b"original legacy needle\n");
    assert!(
        rt.block_on(client.edit_directory(
            "",
            khor_node::DirectoryEdit::Rename {
                from: to.to_str().unwrap(),
                to: protected.to_str().unwrap()
            }
        ))
        .is_err()
    );
    assert_eq!(fs::read(&protected).unwrap(), b"do not overwrite");
    let found = rt
        .block_on(client.search("", directory.to_str().unwrap(), "needle"))
        .unwrap();
    assert!(
        found
            .lines
            .iter()
            .any(|r| r.text == "original legacy needle")
    );
    assert!(
        rt.block_on(client.touched("", directory.to_str().unwrap()))
            .unwrap()
            > 0
    );
    assert!(
        rt.block_on(client.launch("", "javascript:original-refused"))
            .is_err()
    );
    rt.block_on(client.edit_directory("", khor_node::DirectoryEdit::Remove(to.to_str().unwrap())))
        .unwrap();
    assert!(!to.exists());
    assert!(directory.is_dir());
    old.assert_same_node();
    local.observe(json!({"successfulOriginalEditFilesystem":"ext4",
        "originalNfsRenameRefusals":nfs_refusal,"sameOriginalNodePidBirth":true}));
    old.root.observe(json!({"actualLegacyBinary":SOURCE,"actualLegacyTag":"v0.2.0-rc.36","originalMkdirTouchRenameRemove":true,"originalNoOverwriteAndNoTruncation":true,"originalSearch":serde_json::to_value(found).unwrap(),"originalTouchedPositive":true,"invalidLaunchRejectedWithoutAnOpener":true,"sameNodePidBirth":true,"legacyWorkspaceCapabilityNotCountedAsCompatibility":true}));
}
