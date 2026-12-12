//! Actual commands through a real authenticated resident, with private HOME.
#![cfg(target_os = "linux")]
use khor_node::{AccountKind, NetworkPolicy, Node, Provider};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained real account CLI fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn isolated(name: &str, body: impl FnOnce(&Path)) {
    if let Some(path) = std::env::var_os("KHOR_ACCOUNT_RESIDENT_CHILD").map(PathBuf::from) {
        assert_eq!(
            PathBuf::from(std::env::var_os("HOME").unwrap()),
            path.join("home")
        );
        body(&path);
        return;
    }
    let root = Scratch(std::env::temp_dir().join(format!(
        "khor-real-cli-accounts-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    )));
    fs::create_dir(&root.0).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&root.0, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(root.0.join("home")).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env("KHOR_ACCOUNT_RESIDENT_CHILD", &root.0)
        .env("HOME", root.0.join("home"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("KHOR_VENDOR_HOME")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .unwrap();
    let observed = root.0.join("observed.json");
    if observed.exists() {
        eprintln!(
            "ACCOUNT_CLI_RESIDENT {}",
            fs::read_to_string(observed).unwrap()
        );
    }
    assert!(
        out.status.success(),
        "real account CLI failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
fn command(root: &Path, words: &[&str], input: Option<&str>) -> khor_commands::CommandOutcome {
    khor_commands::execute(
        root,
        &words.iter().map(|s| (*s).into()).collect::<Vec<_>>(),
        input,
    )
}
struct Resident {
    root: PathBuf,
    rt: tokio::runtime::Runtime,
    node: Arc<Node>,
    task: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Resident {
    fn new(root: &Path) -> Self {
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        fs::create_dir(store.join(".khor")).unwrap();
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            store.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let node = Node::open_hosting(store.clone(), "real-cli-accounts", false).unwrap();
        fs::write(
            store.join(".khor/subs-adopted.json"),
            serde_json::to_vec(&khor_node::accounts::sub_provider_words()).unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let task = rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        // The first publication deliberately says Web=Starting. Wait for our
        // disabled listener's actual ready publication before recording bytes.
        while !fs::read(store.join(".khor/endpoint.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|file| {
                file["web"]["state"] == "disabled"
                    && file["pid"].as_u64() == Some(u64::from(std::process::id()))
                    && file["ipc_port"].as_u64().is_some_and(|port| port > 0)
            })
        {
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(2));
        }
        Self {
            root: store,
            rt,
            node,
            task: Some(task),
        }
    }
    fn published(&self) -> Vec<u8> {
        fs::read(self.root.join(".khor/endpoint.json")).unwrap()
    }
    fn fence(&self) -> fs::File {
        let gate = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.root.join(".khor/trust-mutation/gate"))
            .unwrap();
        gate.try_lock().unwrap();
        assert!(Node::try_open(self.root.clone()).is_err());
        gate
    }
    fn close(&mut self) {
        assert_eq!(
            self.rt
                .block_on(khor_node::link::stop_serving(&self.root))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        self.rt
            .block_on(self.task.take().unwrap())
            .unwrap()
            .unwrap();
    }
}
impl Drop for Resident {
    fn drop(&mut self) {
        if self.task.is_some() {
            let _ = self.rt.block_on(khor_node::link::stop_serving(&self.root));
            if let Some(task) = self.task.take() {
                let _ = self.rt.block_on(task);
            }
        }
    }
}
fn birth() -> String {
    fs::read_to_string("/proc/self/stat")
        .unwrap()
        .rsplit(')')
        .next()
        .unwrap()
        .split_whitespace()
        .nth(19)
        .unwrap()
        .into()
}
#[test]
fn actual_cli_list_register_and_name_removal_share_the_authenticated_existing_owner() {
    isolated(
        "actual_cli_list_register_and_name_removal_share_the_authenticated_existing_owner",
        |r| {
            let mut s = Resident::new(r);
            let no_http = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            no_http.set_nonblocking(true).unwrap();
            let url = format!("http://{}", no_http.local_addr().unwrap());
            let a = s
                .node
                .register_account(
                    "shared",
                    Provider::Newapi,
                    AccountKind::Bill,
                    Some(&url),
                    "synthetic-original-key",
                    None,
                )
                .unwrap();
            let b = s
                .node
                .register_account(
                    "shared",
                    Provider::Deepseek,
                    AccountKind::Bill,
                    None,
                    "synthetic-other-key",
                    None,
                )
                .unwrap();
            let c = s
                .node
                .register_account(
                    &a.id,
                    Provider::Deepseek,
                    AccountKind::Bill,
                    None,
                    "synthetic-name-is-id-key",
                    None,
                )
                .unwrap();
            let published = s.published();
            let metadata: Value = serde_json::from_slice(&published).unwrap();
            assert_eq!(metadata["face_cli_accounts"], true);
            let process_birth = birth();
            let gate = s.fence();
            let names: std::collections::HashMap<_, _> = s
                .node
                .devices()
                .unwrap()
                .into_iter()
                .map(|d| (d.id.clone(), d.shown().to_owned()))
                .collect();
            let expected = s
                .node
                .accounts()
                .unwrap()
                .into_iter()
                .map(|a| {
                    format!(
                        "{}\t{}\t{}\t{}\t{}\t{}\n",
                        a.id,
                        a.name,
                        a.provider.word(),
                        a.kind.word(),
                        names.get(&a.home).cloned().unwrap_or(a.home),
                        a.base_url.unwrap_or_default()
                    )
                })
                .collect::<String>();
            for args in [vec!["accounts"], vec!["accounts", "ls"]] {
                let out = command(&s.root, &args, None);
                assert_eq!(out.exit_code, 0, "{:?}", out.error);
                assert_eq!(out.stdout, expected);
                assert!(out.stderr.is_empty() && out.data.is_none());
            }
            let denied =
                s.rt.block_on(khor_node::ipc::call(
                    metadata["ipc_port"].as_u64().unwrap() as u16,
                    "wrong-fixture-cookie",
                    khor_node::ipc::Op::FaceAccountList,
                ))
                .unwrap();
            assert!(matches!(denied, khor_node::ipc::Reply::Refused { .. }));
            let added = command(
                &s.root,
                &[
                    "accounts",
                    "add",
                    "actual stdin",
                    "--provider",
                    "deepseek",
                    "--key-stdin",
                    "--budget",
                    "17",
                ],
                Some("  synthetic-stdin-key\n"),
            );
            assert_eq!(added.exit_code, 0, "{:?}", added.error);
            assert!(added.stderr.is_empty());
            let id = added.stdout.trim();
            let account = s
                .node
                .accounts()
                .unwrap()
                .into_iter()
                .find(|a| a.id == id)
                .unwrap();
            assert_eq!(account.home, s.node.device_str());
            assert_eq!(account.budget, Some(17.0));
            assert_eq!(
                fs::read_to_string(s.root.join(".khor/keys").join(id)).unwrap(),
                "synthetic-stdin-key"
            );
            let ambiguous = command(&s.root, &["accounts", "rm", "shared"], None);
            assert_eq!(
                ambiguous.error,
                Some(khor_catalog::cli::account_name_ambiguous("shared"))
            );
            assert_eq!(
                command(&s.root, &["accounts", "rm", &a.id], None).exit_code,
                0
            );
            assert!(s.node.accounts().unwrap().iter().any(|a| a.id == c.id));
            assert_eq!(
                command(&s.root, &["accounts", "rm", "shared"], None).exit_code,
                0
            );
            assert!(!s.node.accounts().unwrap().iter().any(|a| a.id == b.id));
            let missing = command(&s.root, &["accounts", "rm", "absent"], None);
            assert_eq!(
                missing.error,
                Some(khor_catalog::msg::no_such_account("absent"))
            );
            assert_eq!(s.published(), published);
            assert_eq!(birth(), process_birth);
            assert!(
                no_http
                    .accept()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
            );
            assert!(Node::try_open(s.root.clone()).is_err());
            drop(gate);
            s.close();
            fs::write(r.join("observed.json"),serde_json::to_vec(&json!({"case":"actual-commands","actualCliEntry":true,"authenticatedResident":true,"wrongCookieRefused":true,"constructorFence":true,"sixColumnsExact":true,"stdinKeyStayedHere":true,"originalNameAndIdResolution":true,"providerHttpRequests":0,"samePublishedEndpoint":true,"samePid":std::process::id(),"sameBirth":process_birth,"normalRuntimeClose":true})).unwrap()).unwrap();
        },
    );
}
#[test]
fn actual_cli_cold_adoption_read_finishes_after_five_seconds_without_reopening_node() {
    isolated(
        "actual_cli_cold_adoption_read_finishes_after_five_seconds_without_reopening_node",
        |r| {
            use std::{io::Write, os::unix::fs::OpenOptionsExt};
            let mut s = Resident::new(r);
            let published = s.published();
            let process_birth = birth();
            let gate = s.fence();
            let note = s.root.join(".khor/subs-adopted.json");
            fs::remove_file(&note).unwrap();
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&note)
                    .status()
                    .unwrap()
                    .success()
            );
            let mut guardian = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(0o4000)
                .open(&note)
                .unwrap();
            let payload = serde_json::to_vec(&khor_node::accounts::sub_provider_words()).unwrap();
            let original = note.clone();
            let release = std::thread::spawn(move || {
                let by = Instant::now() + Duration::from_secs(8);
                loop {
                    let open = fs::read_dir("/proc/self/fd")
                        .unwrap()
                        .flatten()
                        .filter(|p| fs::read_link(p.path()).is_ok_and(|p| p == original))
                        .count();
                    if open > 1 {
                        break;
                    }
                    assert!(
                        Instant::now() < by,
                        "actual CLI never reached adoption read"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
                std::thread::sleep(Duration::from_millis(6100));
                fs::remove_file(&original).unwrap();
                fs::write(&original, &payload).unwrap();
                guardian.write_all(&payload).unwrap();
                drop(guardian);
            });
            let start = Instant::now();
            let out = command(&s.root, &["accounts"], None);
            let elapsed = start.elapsed();
            release.join().unwrap();
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            assert_eq!(
                out.stdout,
                format!("{}\n", khor_catalog::cli::accounts_none())
            );
            assert!(elapsed >= Duration::from_secs(6) && elapsed < Duration::from_secs(20));
            assert!(out.stderr.is_empty() && out.data.is_none());
            assert_eq!(s.published(), published);
            assert_eq!(birth(), process_birth);
            assert!(Node::try_open(s.root.clone()).is_err());
            drop(gate);
            s.close();
            fs::write(r.join("observed.json"),serde_json::to_vec(&json!({"case":"actual-cold-adoption","actualCliEntry":true,"actualAdoptionFifoRead":true,"elapsedMs":elapsed.as_millis(),"constructorFence":true,"samePublishedEndpoint":true,"samePid":std::process::id(),"sameBirth":process_birth,"originalEmptyOutput":true,"normalRuntimeClose":true})).unwrap()).unwrap();
        },
    );
}
