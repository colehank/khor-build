//! Child-only synthetic credentials; real standalone and paired subscriptions.
use super::*;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};

#[path = "../tests/util/mod.rs"]
mod util;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "retained synthetic subscription login: {}",
                self.0.display()
            );
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn fixture() -> Scratch {
    let root = std::env::temp_dir().join(format!(
        "khor-subscription-login-{}-{}",
        std::process::id(),
        crate::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&root).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::create_dir_all(root.join("home/.codex")).unwrap();
    fs::write(root.join("home/.codex/auth.json"),serde_json::to_vec(&json!({
        "auth_mode":"chatgpt","tokens":{"access_token":"fixture-only-subscription-login","account_id":"fixture-only-subscription-account"}
    })).unwrap()).unwrap();
    Scratch(root)
}
fn child_root() -> Option<PathBuf> {
    std::env::var_os("KHOR_SUBSCRIPTION_LOGIN_CHILD").map(PathBuf::from)
}
fn run_child(root: &Path, test: &str) -> Value {
    let full = format!("subscriptions::peer_tests::{test}");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &full, "--show-output", "--test-threads=1"])
        .env("KHOR_SUBSCRIPTION_LOGIN_CHILD", root)
        .env("HOME", root.join("home"))
        .env("KHOR_HOME", root.join("home/.khor"))
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("KHOR_VENDOR_HOME")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .env("NO_PROXY", "127.0.0.1,localhost,::1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "synthetic login child failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&fs::read(root.join("report.json")).unwrap()).unwrap()
}
fn check_home(root: &Path) {
    assert_eq!(
        std::env::var_os("HOME").map(PathBuf::from).unwrap(),
        root.join("home")
    );
    assert!(std::env::var_os("CODEX_HOME").is_none());
    assert!(std::env::var_os("KHOR_VENDOR_HOME").is_none());
}
fn account(answer: Answer) -> Account {
    let Answer::Imported { account } = answer else {
        panic!("import result")
    };
    assert_eq!(account.provider, Provider::Codex);
    assert!(account.kind.is_sub());
    let text = serde_json::to_string(&account).unwrap();
    assert!(
        !text.contains("fixture-only-subscription-login")
            && !text.contains("fixture-only-subscription-account")
    );
    account
}
fn report(root: &Path, value: Value) {
    fs::write(
        root.join("report.json"),
        serde_json::to_vec(&value).unwrap(),
    )
    .unwrap();
}
fn serve(
    rt: &tokio::runtime::Runtime,
    node: Node,
) -> (Arc<Node>, tokio::task::JoinHandle<Result<(), String>>) {
    let (send, receive) = oneshot::channel();
    let task = rt.spawn(node.serve_with(move |node| {
        let _ = send.send(node.clone());
        crate::face::WebStatus::Disabled
    }));
    let owner = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    (owner, task)
}
fn fence(root: &Path) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.to_owned()).is_err());
    gate
}
fn close(
    rt: &tokio::runtime::Runtime,
    node: &Node,
    task: tokio::task::JoinHandle<Result<(), String>>,
) {
    assert_eq!(
        rt.block_on(crate::link::stop_serving(node.root())).unwrap(),
        crate::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(task).unwrap().unwrap();
}

#[cfg(unix)]
#[test]
fn real_synthetic_login_standalone_import_keeps_its_original_cold_marker_wait() {
    const TEST: &str = "real_synthetic_login_standalone_import_keeps_its_original_cold_marker_wait";
    let Some(root) = child_root() else {
        let root = fixture();
        let value = run_child(&root.0, TEST);
        assert!(value["elapsedMs"].as_u64().unwrap() >= 6100);
        assert_eq!(value["accounts"], 1);
        assert_eq!(value["marker"], json!(["codex"]));
        assert!(
            value["actualStaticOwnerBeforeConstruction"]
                .as_bool()
                .unwrap()
        );
        eprintln!(
            "SUBSCRIPTION_LOGIN_COLD {}",
            serde_json::to_string(&value).unwrap()
        );
        return;
    };
    check_home(&root);
    let rt = runtime();
    let store = root.join("cold");
    util::hermetic(&store);
    let n = Node::open_hosting(store.clone(), "subscription-cold-login", true).unwrap();
    let selected = n.device_str().to_owned();
    drop(n);
    let marker = store.join(".khor/subs-adopted.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&marker)
            .status()
            .unwrap()
            .success()
    );
    let path = marker.clone();
    let thread = std::thread::spawn(move || {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let by = std::time::Instant::now() + Duration::from_secs(15);
        let mut writer = loop {
            match fs::File::options()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            {
                Ok(f) => break f,
                Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                    assert!(
                        std::time::Instant::now() < by,
                        "real static import never reached its original marker"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("marker writer: {e}"),
            }
        };
        std::thread::sleep(Duration::from_millis(6100));
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"[]").unwrap();
        writer.write_all(b"[]").unwrap();
    });
    let began = std::time::Instant::now();
    let imported = account(
        rt.block_on(on(
            &store,
            &selected,
            Action::Import {
                provider: "codex".into(),
            },
        ))
        .unwrap(),
    );
    thread.join().unwrap();
    let elapsed = began.elapsed().as_millis() as u64;
    let reopened = Node::open(store.clone()).unwrap();
    assert_eq!(imported.home, selected);
    assert_eq!(reopened.accounts().unwrap(), [imported.clone()]);
    report(
        &root,
        json!({"pid":std::process::id(),"elapsedMs":elapsed,"accounts":1,
        "marker":serde_json::from_slice::<Value>(&fs::read(marker).unwrap()).unwrap(),
        "actualStaticOwnerBeforeConstruction":true,"identity":selected,"account":imported.id}),
    );
}

#[test]
fn real_paired_synthetic_login_import_keeps_target_id_metadata_and_both_owners() {
    const TEST: &str =
        "real_paired_synthetic_login_import_keeps_target_id_metadata_and_both_owners";
    let Some(root) = child_root() else {
        let root = fixture();
        let value = run_child(&root.0, TEST);
        assert!(
            value["actualPairAndAuthenticatedDeviceProtocol"]
                .as_bool()
                .unwrap()
        );
        assert!(value["sameTwoEndpointRecords"].as_bool().unwrap());
        assert!(value["originalTargetMarkerOnly"].as_bool().unwrap());
        assert!(
            value["originalMetadataPreservedOnRepeat"]
                .as_bool()
                .unwrap()
        );
        assert!(value["normalClose"].as_bool().unwrap());
        eprintln!(
            "SUBSCRIPTION_LOGIN_PEER {}",
            serde_json::to_string(&value).unwrap()
        );
        return;
    };
    check_home(&root);
    let rt = runtime();
    let a_root = root.join("source");
    let b_root = root.join("target");
    util::hermetic(&a_root);
    util::hermetic(&b_root);
    let a = Node::open_hosting(a_root.clone(), "subscription-asker", true).unwrap();
    let b = Node::open_hosting(b_root.clone(), "subscription-target", true).unwrap();
    let (b, b_task) = serve(&rt, b);
    let ticket = b.invite().unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), a.pair(&ticket))
            .await
            .unwrap()
            .unwrap();
    });
    let (a, a_task) = serve(&rt, a);
    let a_ep = a.current_ears().unwrap();
    let b_ep = b.current_ears().unwrap();
    let a_record: Value =
        serde_json::from_slice(&fs::read(a_root.join(".khor/endpoint.json")).unwrap()).unwrap();
    let b_record: Value =
        serde_json::from_slice(&fs::read(b_root.join(".khor/endpoint.json")).unwrap()).unwrap();
    let a_gate = fence(&a_root);
    let b_gate = fence(&b_root);
    let target = b.device_str().to_owned();
    let Answer::Candidates { candidates } = rt
        .block_on(a.subscriptions_resident(&target, Action::Discover))
        .unwrap()
    else {
        panic!("discovery")
    };
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].provider, "codex");
    assert!(candidates[0].account.is_none());
    assert!(a.accounts().unwrap().is_empty() && b.accounts().unwrap().is_empty());
    let first = account(
        rt.block_on(a.subscriptions_resident(
            &target,
            Action::Import {
                provider: "codex".into(),
            },
        ))
        .unwrap(),
    );
    assert_eq!(first.home, target);
    assert_eq!(b.accounts().unwrap(), [first.clone()]);
    assert_eq!(a.accounts().unwrap(), [first.clone()]);
    a.update_account(
        &first.id,
        "edited on asking machine",
        None,
        None,
        Some(42.0),
        Some("units"),
    )
    .unwrap();
    let edited = a
        .accounts()
        .unwrap()
        .into_iter()
        .find(|v| v.id == first.id)
        .unwrap();
    let again = account(
        rt.block_on(on(
            &a_root,
            &target,
            Action::Import {
                provider: "codex".into(),
            },
        ))
        .unwrap(),
    );
    assert_eq!(again.id, first.id);
    assert_eq!(
        a.accounts()
            .unwrap()
            .into_iter()
            .find(|v| v.id == first.id)
            .unwrap(),
        edited
    );
    assert_eq!(b.accounts().unwrap().len(), 1);
    assert!(!a_root.join(".khor/subs-adopted.json").exists());
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(b_root.join(".khor/subs-adopted.json")).unwrap())
            .unwrap(),
        json!(["codex"])
    );
    for (node, path, original, ep) in [
        (&a, &a_root, &a_record, &a_ep),
        (&b, &b_root, &b_record, &b_ep),
    ] {
        let now: Value =
            serde_json::from_slice(&fs::read(path.join(".khor/endpoint.json")).unwrap()).unwrap();
        for key in ["id", "pid", "ipc_port", "ipc_cookie"] {
            assert_eq!(now[key], original[key]);
        }
        assert!(Arc::ptr_eq(ep, &node.current_ears().unwrap()));
        assert!(!ep.is_closed());
    }
    drop((a_gate, b_gate));
    close(&rt, &a, a_task);
    close(&rt, &b, b_task);
    assert!(a_ep.is_closed() && b_ep.is_closed());
    report(
        &root,
        json!({"pid":std::process::id(),"source":a.device_str(),"target":target,
        "account":first.id,"actualPairAndAuthenticatedDeviceProtocol":true,
        "actualTwoConstructorFences":true,"sameTwoEndpointRecords":true,"explicitRemoteAndRepeatedImport":true,
        "originalTargetMarkerOnly":true,"originalMetadataPreservedOnRepeat":true,"normalClose":true}),
    );
}
