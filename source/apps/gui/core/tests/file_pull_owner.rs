//! Pull callers keep their ready owner and the existing whole-file transfer contract.
#![cfg(not(any(target_os = "android", target_os = "ios")))]
use khor_node::{Node, ipc, proto};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const COOKIE: &str = "fixture-only-file-pull-cookie";

fn isolated(run: impl FnOnce(&Path)) {
    let case = std::thread::current().name().unwrap().to_owned();
    if std::env::var("KHOR_FILE_PULL_CHILD").ok().as_deref() == Some(case.as_str()) {
        let root = PathBuf::from(std::env::var_os("KHOR_FILE_PULL_FIXTURE").unwrap());
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("khor-file-pull-owner-")
        );
        assert_eq!(std::env::home_dir().unwrap(), root.join("home"));
        run(&root);
        return;
    }
    let root = std::env::temp_dir().join(format!(
        "khor-file-pull-owner-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&root).unwrap();
    for name in ["home", "tmp"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [&root, &root.join("home"), &root.join("tmp")] {
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &case, "--nocapture", "--test-threads=1"])
        .env("KHOR_FILE_PULL_CHILD", &case)
        .env("KHOR_FILE_PULL_FIXTURE", &root)
        .env("KHOR_NAME", "fixture-pull-cold")
        .env("HOME", root.join("home"))
        .env("KHOR_HOME", root.join("home"))
        .env("TMPDIR", root.join("tmp"))
        .env("KHOR_RUNTIME_DIR", root.join("runtime"))
        .env_remove("RUST_MIN_STACK")
        .env_remove("TOKIO_WORKER_THREADS")
        .env_remove("KHOR_SESSION")
        .output()
        .unwrap();
    fs::write(root.join("child.stdout.log"), &output.stdout).unwrap();
    fs::write(root.join("child.stderr.log"), &output.stderr).unwrap();
    fs::write(
        root.join("child-result.json"),
        json!({"case":case,"success":output.status.success(),"exit":output.status.code()})
            .to_string(),
    )
    .unwrap();
    eprintln!("retained file pull fixture: {}", root.display());
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn storage(root: &Path) -> PathBuf {
    let p = root.join("node");
    fs::create_dir(&p).unwrap();
    fs::create_dir(p.join(".khor")).unwrap();
    fs::write(
        p.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    p
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn fence(root: &Path) -> fs::File {
    let f = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    f.try_lock().unwrap();
    assert!(Node::try_open(root.to_path_buf()).is_err());
    f
}
fn source(root: &Path) -> (PathBuf, Vec<u8>) {
    let path = root.join("原始 数据.bin");
    let bytes = format!("header:{}", "中🙂".repeat(30000)).into_bytes();
    fs::write(&path, &bytes).unwrap();
    (path, bytes)
}
#[test]
fn api_download_reuses_the_supplied_arc_and_caller_downloads() {
    isolated(|root| {
        let store = storage(root);
        let rt = runtime();
        let node = Arc::new(Node::open_hosting(store.clone(), "pull-owner", true).unwrap());
        let identity = fs::read(store.join(".khor/identity.key")).unwrap();
        let held = fence(&store);
        let (path, bytes) = source(root);
        let downloads = root.join("home/Downloads");
        fs::create_dir(&downloads).unwrap();
        let reply = khor_gui_core::api::answer_on(
            rt.handle(),
            &store,
            Some(&node),
            "pull",
            json!({"machine":node.name(),"path":path.to_str().unwrap()}),
        );
        let landed = reply
            .as_ref()
            .ok()
            .and_then(|v| serde_json::from_str::<String>(v).ok())
            .map(PathBuf::from);
        let copied = landed.as_ref().is_some_and(|p| {
            p.parent() == Some(downloads.as_path()) && fs::read(p).unwrap() == bytes
        });
        let observation = json!({"error":reply.as_ref().err(),"landed":landed,"copiedOriginalBytes":copied,"identityKept":fs::read(store.join(".khor/identity.key")).unwrap()==identity,"endpointAbsent":!store.join(".khor/endpoint.json").exists()});
        fs::write(root.join("observed.json"), observation.to_string()).unwrap();
        drop(held);
        assert!(
            copied && observation["identityKept"] == true && observation["endpointAbsent"] == true,
            "{observation}"
        );
    });
}
#[test]
fn supplied_nonhosting_owner_refuses_download_but_returns_its_local_temporary_path() {
    isolated(|root| {
        let store = storage(root);
        let rt = runtime();
        let node = Arc::new(Node::open_hosting(store.clone(), "phone-pull-owner", false).unwrap());
        let (path, _) = source(root);
        let downloads = root.join("home/Downloads");
        fs::create_dir(&downloads).unwrap();
        let download = khor_gui_core::api::answer_on(
            rt.handle(),
            &store,
            Some(&node),
            "pull",
            json!({"machine":node.name(),"path":path.to_str().unwrap()}),
        );
        let temporary = khor_gui_core::api::answer_on(
            rt.handle(),
            &store,
            Some(&node),
            "pull_temp",
            json!({"machine":node.name(),"path":path.to_str().unwrap()}),
        );
        let same = temporary
            .as_ref()
            .ok()
            .and_then(|v| serde_json::from_str::<String>(v).ok())
            .as_deref()
            == path.to_str();
        let observation = json!({"download":download,"temporary":temporary,"localPathKept":same,"downloadsEmpty":fs::read_dir(&downloads).unwrap().next().is_none()});
        fs::write(root.join("observed.json"), observation.to_string()).unwrap();
        assert_eq!(
            download.unwrap_err(),
            khor_catalog::msg::pull_needs_a_computer()
        );
        assert!(
            same && observation["downloadsEmpty"] == true,
            "{observation}"
        );
    });
}
fn wire(root: &Path, warm: bool, refuse: bool) {
    let store = storage(root);
    let rt = runtime();
    let node =
        warm.then(|| Node::open_hosting(store.clone(), "published-pull-owner", true).unwrap());
    let identity = fs::read(store.join(".khor/identity.key")).ok();
    let held = warm.then(|| fence(&store));
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let endpoint=json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"file_pull":{"name":"published-pull-owner","hosts":true}}).to_string();
    fs::write(store.join(".khor/endpoint.json"), &endpoint).unwrap();
    let owner = rt.spawn(async move {
        let Ok(Ok((mut stream, _))) =
            tokio::time::timeout(Duration::from_secs(3), listener.accept()).await
        else {
            return false;
        };
        let mut bytes = Vec::new();
        (&mut stream)
            .take(64 * 1024)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let h: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(h.cookie, COOKIE);
        let ipc::Op::Pull { machine, path, dir } = h.op else {
            panic!("the existing Pull protocol was not retained");
        };
        assert_eq!(machine, "remote-pull-owner");
        assert_eq!(path, "/remote/原始 数据.bin");
        assert!(Path::new(&dir).is_absolute());
        assert_eq!(Path::new(&dir), std::env::home_dir().unwrap());
        let reply = if refuse {
            ipc::Reply::Refused {
                why: "fixture definitive pull refusal".into(),
            }
        } else {
            ipc::Reply::Pulled {
                moved: 91234,
                dest: "/actual/已落盘 original.bin".into(),
            }
        };
        stream
            .write_all(&proto::encode(&reply).unwrap())
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(150), listener.accept())
                .await
                .is_err()
        );
        true
    });
    let result = rt.block_on(khor_gui_core::files::pull(
        &store,
        "remote-pull-owner",
        "/remote/原始 数据.bin",
    ));
    let delivered = rt.block_on(owner).unwrap();
    let matched = if refuse {
        result
            .as_ref()
            .err()
            .is_some_and(|e| e == "fixture definitive pull refusal")
    } else {
        result.as_deref() == Ok("/actual/已落盘 original.bin")
    };
    let observation = json!({"warm":warm,"refusal":refuse,"delivered":delivered,"matched":matched,"result":result,"identityKept":fs::read(store.join(".khor/identity.key")).ok()==identity,"endpointKept":fs::read_to_string(store.join(".khor/endpoint.json")).unwrap()==endpoint});
    fs::write(root.join("observed.json"), observation.to_string()).unwrap();
    drop(held);
    drop(node);
    assert!(
        delivered
            && matched
            && observation["identityKept"] == true
            && observation["endpointKept"] == true,
        "{observation}"
    );
}
#[test]
fn published_pull_precedes_a_warm_constructor_and_returns_the_owners_actual_path() {
    isolated(|root| wire(root, true, false));
}
#[test]
fn a_definitive_published_pull_refusal_does_not_create_identity_or_replay() {
    isolated(|root| wire(root, false, true));
}
#[test]
fn root_only_download_without_a_resident_keeps_the_legacy_copy() {
    isolated(|root| {
        let store = storage(root);
        let (path, bytes) = source(root);
        let result = runtime()
            .block_on(khor_gui_core::files::pull(
                &store,
                "fixture-pull-cold",
                path.to_str().unwrap(),
            ))
            .unwrap();
        let landed = PathBuf::from(result);
        assert_eq!(landed.parent(), Some(root.join("home").as_path()));
        assert_eq!(fs::read(&landed).unwrap(), bytes);
        assert!(store.join(".khor/identity.key").is_file());
        assert!(!store.join(".khor/endpoint.json").exists());
        fs::write(
            root.join("observed.json"),
            json!({"landed":landed,"legacyCreatedIdentity":true,"originalBytesMatched":true})
                .to_string(),
        )
        .unwrap();
    });
}

#[test]
fn foreground_pulls_refuse_starting_and_stopped_without_opening_a_store() {
    isolated(|root| {
        let store = storage(root);
        let rt = runtime();
        let (client, startup) = khor_gui_core::client::Client::starting(store.clone());
        let starting = [
            rt.block_on(client.pull("", "/not-needed")),
            rt.block_on(client.pull_temp("", "/not-needed")),
        ];
        assert!(
            starting
                .iter()
                .all(|answer| answer.as_deref().map_err(String::as_str)
                    == Err(khor_catalog::msg::app_node_starting()))
        );
        startup.finished(Ok(()));
        let stopped = [
            rt.block_on(client.pull("", "/not-needed")),
            rt.block_on(client.pull_temp("", "/not-needed")),
        ];
        assert!(
            stopped
                .iter()
                .all(|answer| answer.as_deref().map_err(String::as_str)
                    == Err(khor_catalog::msg::app_node_stopped()))
        );
        assert!(!store.join(".khor/identity.key").exists());
        assert!(!store.join(".khor/endpoint.json").exists());
        assert!(!std::env::temp_dir().join("khor-share").exists());
        fs::write(root.join("observed.json"), json!({"starting":starting,"stopped":stopped,"identityAbsent":true,"temporaryDirectoryAbsent":true}).to_string()).unwrap();
    });
}

#[test]
fn external_pulls_without_an_owner_cannot_construct_a_fallback() {
    isolated(|root| {
        let store = storage(root);
        let rt = runtime();
        let (client, startup) = khor_gui_core::client::Client::starting(store.clone());
        startup.external_ready();
        let answers = [
            rt.block_on(client.pull("", "/not-needed")),
            rt.block_on(client.pull_temp("", "/not-needed")),
        ];
        assert!(
            answers
                .iter()
                .all(|answer| answer.as_deref().map_err(String::as_str)
                    == Err(khor_catalog::msg::app_node_stopped()))
        );
        assert!(!store.join(".khor/identity.key").exists());
        assert!(!store.join(".khor/endpoint.json").exists());
        fs::write(
            root.join("observed.json"),
            json!({"external":answers,"identityAbsent":true,"endpointAbsent":true}).to_string(),
        )
        .unwrap();
    });
}

#[test]
fn published_nonhosting_owner_refuses_download_and_preserves_its_named_local_path() {
    isolated(|root| {
        let store = storage(root);
        let rt = runtime();
        let (path, _) = source(root);
        let endpoint = json!({"id":"ab".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":COOKIE,"file_pull":{"name":"published-phone-owner","hosts":false}}).to_string();
        fs::write(store.join(".khor/endpoint.json"), &endpoint).unwrap();
        let download = rt.block_on(khor_gui_core::files::pull(
            &store,
            "",
            path.to_str().unwrap(),
        ));
        let temporary = rt.block_on(khor_gui_core::files::pull_temp(
            &store,
            "published-phone-owner",
            path.to_str().unwrap(),
        ));
        assert_eq!(
            download.as_deref().map_err(String::as_str),
            Err(khor_catalog::msg::pull_needs_a_computer())
        );
        assert_eq!(temporary.as_deref(), Ok(path.to_str().unwrap()));
        assert!(!store.join(".khor/identity.key").exists());
        assert!(!std::env::temp_dir().join("khor-share").exists());
        assert_eq!(
            fs::read_to_string(store.join(".khor/endpoint.json")).unwrap(),
            endpoint
        );
        fs::write(root.join("observed.json"), json!({"download":download,"temporary":temporary,"identityAbsent":true,"temporaryDirectoryAbsent":true,"endpointKept":true}).to_string()).unwrap();
    });
}
