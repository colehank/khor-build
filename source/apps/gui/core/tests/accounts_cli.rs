//! Actual command entry, original output, and the resident selection boundary.
#![cfg(target_os = "linux")]
use khor_node::{NetworkPolicy, Node, proto};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const KEY: &str = "synthetic-cli-account-key";
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!(
            "khor-accounts-cli-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained accounts CLI fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn isolated(name: &str, body: impl FnOnce(&Path)) {
    if let Some(path) = std::env::var_os("KHOR_ACCOUNTS_CLI_CHILD").map(PathBuf::from) {
        assert_eq!(std::env::var("KHOR_ACCOUNTS_CLI_TEST").unwrap(), name);
        assert_eq!(
            PathBuf::from(std::env::var_os("HOME").unwrap()),
            path.join("home")
        );
        body(&path);
        return;
    }
    let root = Scratch::new();
    fs::create_dir(root.0.join("home")).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--show-output", "--test-threads=1"])
        .env("KHOR_ACCOUNTS_CLI_CHILD", &root.0)
        .env("KHOR_ACCOUNTS_CLI_TEST", name)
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
    assert!(
        out.status.success(),
        "isolated {name} failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    eprintln!("ACCOUNT_CLI_CASE {}", json!({"name":name,"passed":true}));
}
fn store(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir(&path).unwrap();
    fs::create_dir(path.join(".khor")).unwrap();
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        path.join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    path
}
fn untouched(root: &Path) {
    for file in ["identity.key", "root.pub", "keys", "subs-adopted.json"] {
        assert!(
            !root.join(".khor").join(file).exists(),
            "client initialized {file}"
        );
    }
}
fn command(root: &Path, words: &[&str], input: Option<&str>) -> khor_commands::CommandOutcome {
    khor_commands::execute(
        root,
        &words.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        input,
    )
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Value,
}
// Decode the original positional struct representation before observing fields.
// This fixture compiles before the new list/name-aware operations exist.
#[derive(Serialize, Deserialize)]
enum Operation {
    FaceAccountList,
    FaceAccountEdit { edit: Edit },
}
#[derive(Serialize, Deserialize)]
enum Edit {
    Register {
        name: String,
        provider: khor_node::Provider,
        kind: khor_node::AccountKind,
        base_url: Option<String>,
        key: String,
        budget: Option<f64>,
    },
    RemoveNamed {
        which: String,
    },
}
#[derive(Clone, Copy)]
enum Response {
    Original,
    Empty,
    Refused,
    Lost,
    Unexpected,
    Large,
    Slow,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(Value, u64)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Path, version: u8, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.join(".khor/endpoint.json"), serde_json::to_vec(&json!({
            "id":"fixture-accounts-owner","addrs":[],"pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-accounts-cookie",
            "ipc_max_version":version,"face_account_edits":true,"face_cli_accounts":true
        })).unwrap()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let accepted = seen.clone();
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(s) => s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(e) => panic!("accounts fixture accept: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let (bytes, remaining) = if first[0] == 0xff {
                    let mut head = [0; 21];
                    head[0] = first[0];
                    stream.read_exact(&mut head[1..]).unwrap();
                    assert_eq!(&head[..9], b"\xffKHORIPC2");
                    let size = u32::from_be_bytes(head[9..13].try_into().unwrap()) as usize;
                    assert!(size > 0 && size <= 64 * 1024);
                    // The V2 header uses microseconds; this observer's public
                    // budget assertions below are in milliseconds.
                    let remaining = u64::from_be_bytes(head[13..].try_into().unwrap()) / 1000;
                    let mut bytes = vec![0; size];
                    stream.read_exact(&mut bytes).unwrap();
                    (bytes, remaining)
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    (bytes, 0)
                };
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, "fixture-accounts-cookie");
                let op: Operation = proto::decode(&proto::encode(&request.op).unwrap()).unwrap();
                let op = serde_json::to_value(op).unwrap();
                accepted.lock().unwrap().push((op.clone(), remaining));
                if matches!(response, Response::Lost) {
                    continue;
                }
                if matches!(response, Response::Slow) {
                    thread::sleep(Duration::from_millis(6100));
                }
                let original = if op == json!("FaceAccountList") {
                    json!({"FaceAccountList":{"rows":rows()}})
                } else if op
                    .get("FaceAccountEdit")
                    .and_then(|v| v.get("edit"))
                    .and_then(|v| v.get("Register"))
                    .is_some()
                {
                    json!({"FaceAccountEdited":{"result":{"Registered":"owner-account-id"}}})
                } else if op
                    == json!({"FaceAccountEdit":{"edit":{"RemoveNamed":{"which":"same name"}}}})
                {
                    json!({"FaceAccountEdited":{"result":"Changed"}})
                } else {
                    json!({"Refused":{"why":"fixture refuses another account operation"}})
                };
                let reply = match response {
                    Response::Empty => json!({"FaceAccountList":{"rows":[]}}),
                    Response::Refused => json!({"Refused":{"why":"owner-account-refusal"}}),
                    Response::Unexpected => json!({"Hops":{"links":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                    _ => original,
                };
                let _ = stream.write_all(&proto::encode(&reply).unwrap());
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<(Value, u64)> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn rows() -> Value {
    json!([
        {"id":"a","name":"same name","provider":"deepseek","kind":"bill","home":"owner shown","base_url":"http://127.0.0.1:1/no-request"},
        {"id":"b","name":"other","provider":"openai","kind":"sub","home":"foreign-id","base_url":null}
    ])
}
fn expected_rows() -> &'static str {
    "a\tsame name\tdeepseek\tbill\towner shown\thttp://127.0.0.1:1/no-request\nb\tother\topenai\tsub\tforeign-id\t\n"
}
fn listed(root: &Path, version: u8, words: &[&str], response: Response) {
    let owner = Owner::new(root, version, response);
    let out = command(root, words, None);
    untouched(root);
    assert_eq!(out.exit_code, 0, "{:?}", out.error);
    assert_eq!(out.stdout, expected_rows());
    assert!(out.stderr.is_empty() && out.data.is_none());
    let asked = owner.requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].0, json!("FaceAccountList"));
    if version == 2 {
        assert!(asked[0].1 > 5000 && asked[0].1 <= 300000);
    }
}
#[test]
fn bare_and_ls_keep_six_columns_and_choose_owner_before_initialization() {
    isolated(
        "bare_and_ls_keep_six_columns_and_choose_owner_before_initialization",
        |r| {
            listed(&store(r, "bare"), 2, &["accounts"], Response::Original);
            listed(&store(r, "ls"), 2, &["accounts", "ls"], Response::Original);
        },
    );
}
#[test]
fn version_one_advertised_listing_keeps_the_original_framing() {
    isolated(
        "version_one_advertised_listing_keeps_the_original_framing",
        |r| {
            listed(&store(r, "v1"), 1, &["accounts"], Response::Original);
        },
    );
}
#[test]
fn original_cold_listing_can_finish_after_five_seconds() {
    isolated("original_cold_listing_can_finish_after_five_seconds", |r| {
        let start = std::time::Instant::now();
        listed(&store(r, "slow"), 2, &["accounts"], Response::Slow);
        assert!(start.elapsed() >= Duration::from_secs(6));
    });
}
#[test]
fn empty_owner_list_keeps_original_sentence_and_no_json_data() {
    isolated(
        "empty_owner_list_keeps_original_sentence_and_no_json_data",
        |r| {
            let root = store(r, "empty");
            let owner = Owner::new(&root, 2, Response::Empty);
            let out = command(&root, &["accounts"], None);
            untouched(&root);
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            assert_eq!(
                out.stdout,
                format!("{}\n", khor_catalog::cli::accounts_none())
            );
            assert!(out.stderr.is_empty() && out.data.is_none());
            assert_eq!(owner.requests().len(), 1);
        },
    );
}
#[test]
fn register_keeps_stdin_key_provider_kind_url_and_budget_on_owner() {
    isolated(
        "register_keeps_stdin_key_provider_kind_url_and_budget_on_owner",
        |r| {
            let root = store(r, "add");
            let owner = Owner::new(&root, 2, Response::Original);
            let out = command(
                &root,
                &[
                    "accounts",
                    "add",
                    "named",
                    "--provider",
                    "deepseek",
                    "--kind",
                    "bill",
                    "--base-url",
                    "http://127.0.0.1:1/no-request",
                    "--budget",
                    "12.5",
                    "--key-stdin",
                ],
                Some(&format!("  {KEY}\n")),
            );
            untouched(&root);
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            assert_eq!(out.stdout, "owner-account-id\n");
            assert!(out.stderr.is_empty() && out.data.is_none());
            assert_eq!(
                owner.requests().iter().map(|v| &v.0).collect::<Vec<_>>(),
                vec![
                    &json!({"FaceAccountEdit":{"edit":{"Register":{"name":"named","provider":"deepseek","kind":"bill","base_url":"http://127.0.0.1:1/no-request","key":KEY,"budget":12.5}}}})
                ]
            );
        },
    );
}
#[test]
fn remove_name_is_resolved_by_owner_before_client_initialization() {
    isolated(
        "remove_name_is_resolved_by_owner_before_client_initialization",
        |r| {
            let root = store(r, "rm");
            let owner = Owner::new(&root, 2, Response::Original);
            let out = command(&root, &["accounts", "rm", "same name"], None);
            untouched(&root);
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            assert!(out.stdout.is_empty() && out.stderr.is_empty() && out.data.is_none());
            assert_eq!(
                owner.requests().iter().map(|v| &v.0).collect::<Vec<_>>(),
                vec![&json!({"FaceAccountEdit":{"edit":{"RemoveNamed":{"which":"same name"}}}})]
            );
        },
    );
}
fn bad(root: &Path, words: &[&str], expected: String) {
    let out = command(root, words, None);
    assert_eq!(out.exit_code, 1);
    assert_eq!(out.error.as_deref(), Some(expected.as_str()));
    assert!(out.stdout.is_empty());
    untouched(root);
}
#[test]
fn unknown_provider_is_refused_before_identity_initialization() {
    isolated(
        "unknown_provider_is_refused_before_identity_initialization",
        |r| {
            bad(
                &store(r, "bad"),
                &[
                    "accounts",
                    "add",
                    "a",
                    "--provider",
                    "no-vendor",
                    "--key",
                    KEY,
                ],
                khor_catalog::msg::no_such_provider("no-vendor"),
            )
        },
    );
}
#[test]
fn unknown_kind_is_refused_before_identity_initialization() {
    isolated(
        "unknown_kind_is_refused_before_identity_initialization",
        |r| {
            bad(
                &store(r, "bad"),
                &[
                    "accounts",
                    "add",
                    "a",
                    "--provider",
                    "deepseek",
                    "--kind",
                    "no-kind",
                    "--key",
                    KEY,
                ],
                khor_catalog::msg::no_such_kind("no-kind"),
            )
        },
    );
}
#[test]
fn invalid_budget_is_refused_before_identity_initialization() {
    isolated(
        "invalid_budget_is_refused_before_identity_initialization",
        |r| {
            bad(
                &store(r, "bad"),
                &[
                    "accounts",
                    "add",
                    "a",
                    "--provider",
                    "deepseek",
                    "--budget",
                    "bad-number",
                    "--key",
                    KEY,
                ],
                khor_catalog::cli::account_budget_number().into(),
            )
        },
    );
}
#[test]
fn missing_key_and_wrong_list_arguments_are_refused_before_initialization() {
    isolated(
        "missing_key_and_wrong_list_arguments_are_refused_before_initialization",
        |r| {
            bad(
                &store(r, "key"),
                &["accounts", "add", "a", "--provider", "deepseek"],
                khor_catalog::cli::usage().into(),
            );
            bad(
                &store(r, "ls"),
                &["accounts", "ls", "extra"],
                khor_catalog::cli::usage().into(),
            );
        },
    );
}
#[test]
fn malformed_advertised_owner_metadata_never_initializes_another_identity() {
    isolated(
        "malformed_advertised_owner_metadata_never_initializes_another_identity",
        |r| {
            let root = store(r, "metadata");
            fs::write(root.join(".khor/endpoint.json"), b"{").unwrap();
            let out = command(&root, &["accounts"], None);
            assert_eq!(out.exit_code, 1);
            untouched(&root);
        },
    );
}
#[test]
fn advertised_owner_without_a_port_never_falls_back() {
    isolated("advertised_owner_without_a_port_never_falls_back", |r| {
        let root = store(r, "port");
        fs::write(root.join(".khor/endpoint.json"),json!({"id":"fixture","addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"fixture","face_cli_accounts":true}).to_string()).unwrap();
        let out = command(&root, &["accounts"], None);
        assert_eq!(out.exit_code, 1);
        untouched(&root);
    });
}
fn delivered(r: &Path, response: Response) {
    for (label, words) in [
        ("ls", vec!["accounts"]),
        (
            "add",
            vec![
                "accounts",
                "add",
                "a",
                "--provider",
                "deepseek",
                "--key",
                KEY,
            ],
        ),
        ("rm", vec!["accounts", "rm", "same name"]),
    ] {
        let root = store(r, label);
        let owner = Owner::new(&root, 2, response);
        let out = command(&root, &words, None);
        assert_eq!(out.exit_code, 1);
        assert!(out.stdout.is_empty());
        untouched(&root);
        assert_eq!(
            owner.requests().len(),
            1,
            "a delivered request must not run locally or be replayed"
        );
        if matches!(response, Response::Refused) {
            assert_eq!(out.error.as_deref(), Some("owner-account-refusal"));
        }
    }
}
#[test]
fn delivered_refusal_is_preserved_without_local_replay() {
    isolated("delivered_refusal_is_preserved_without_local_replay", |r| {
        delivered(r, Response::Refused)
    });
}
#[test]
fn lost_delivered_reply_is_unconfirmed_without_local_replay() {
    isolated(
        "lost_delivered_reply_is_unconfirmed_without_local_replay",
        |r| delivered(r, Response::Lost),
    );
}
#[test]
fn unexpected_delivered_reply_is_unconfirmed_without_local_replay() {
    isolated(
        "unexpected_delivered_reply_is_unconfirmed_without_local_replay",
        |r| delivered(r, Response::Unexpected),
    );
}
#[test]
fn oversized_list_reply_is_unconfirmed_without_client_construction() {
    isolated(
        "oversized_list_reply_is_unconfirmed_without_client_construction",
        |r| {
            let root = store(r, "large");
            let owner = Owner::new(&root, 2, Response::Large);
            let out = command(&root, &["accounts"], None);
            assert_eq!(out.exit_code, 1);
            untouched(&root);
            assert_eq!(owner.requests().len(), 1);
        },
    );
}
#[test]
fn absent_owner_keeps_original_registration_list_resolution_and_birth_notice() {
    isolated(
        "absent_owner_keeps_original_registration_list_resolution_and_birth_notice",
        |r| {
            let root = store(r, "legacy");
            let out = command(
                &root,
                &[
                    "accounts",
                    "add",
                    "same name",
                    "--provider",
                    "deepseek",
                    "--key",
                    KEY,
                ],
                None,
            );
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            let id = out.stdout.trim().to_owned();
            assert!(!id.is_empty() && out.data.is_none());
            assert!(
                root.join(".khor/identity.key").is_file() && root.join(".khor/root.pub").is_file()
            );
            let n = Node::open(root.clone()).unwrap();
            let hint = khor_catalog::cli::root_born_hint(n.shown_name());
            assert_eq!(out.stderr.matches(&hint).count(), 1);
            assert_eq!(
                fs::read_to_string(root.join(".khor/keys").join(&id)).unwrap(),
                KEY
            );
            let list = command(&root, &["accounts", "ls"], None);
            assert_eq!(list.exit_code, 0, "{:?}", list.error);
            assert_eq!(
                list.stdout,
                format!("{}\tsame name\tdeepseek\tbill\t{}\t\n", id, n.shown_name())
            );
            let second = command(
                &root,
                &[
                    "accounts",
                    "add",
                    "same name",
                    "--provider",
                    "deepseek",
                    "--key",
                    KEY,
                ],
                None,
            );
            assert_eq!(second.exit_code, 0, "{:?}", second.error);
            let ambiguous = command(&root, &["accounts", "rm", "same name"], None);
            assert_eq!(
                ambiguous.error,
                Some(khor_catalog::cli::account_name_ambiguous("same name"))
            );
            assert_eq!(command(&root, &["accounts", "rm", &id], None).exit_code, 0);
            assert_eq!(
                command(&root, &["accounts", "rm", "same name"], None).exit_code,
                0
            );
            let missing = command(&root, &["accounts", "rm", "absent"], None);
            assert_eq!(
                missing.error,
                Some(khor_catalog::msg::no_such_account("absent"))
            );
            let empty = command(&root, &["accounts"], None);
            assert_eq!(
                empty.stdout,
                format!("{}\n", khor_catalog::cli::accounts_none())
            );
            assert!(empty.stderr.is_empty() && empty.data.is_none());
        },
    );
}
#[test]
fn old_capability_keeps_original_cold_empty_list_and_root_birth_notice() {
    isolated(
        "old_capability_keeps_original_cold_empty_list_and_root_birth_notice",
        |r| {
            let root = store(r, "old");
            fs::write(root.join(".khor/endpoint.json"),json!({"id":"old","addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"old","face_account_edits":false}).to_string()).unwrap();
            let out = command(&root, &["accounts"], None);
            assert_eq!(out.exit_code, 0, "{:?}", out.error);
            assert_eq!(
                out.stdout,
                format!("{}\n", khor_catalog::cli::accounts_none())
            );
            assert!(
                root.join(".khor/identity.key").is_file() && root.join(".khor/root.pub").is_file()
            );
            let n = Node::open(root).unwrap();
            let hint = khor_catalog::cli::root_born_hint(n.shown_name());
            assert_eq!(out.stderr.matches(&hint).count(), 1);
            assert!(out.data.is_none());
        },
    );
}
