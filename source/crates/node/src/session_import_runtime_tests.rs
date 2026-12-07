//! Real FIFO/catalog receipt work keeps the actual Node after its reader ends.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{fs, io::Write, sync::Arc, time::Duration};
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
    let node = Node::open_hosting(root.path().to_path_buf(), "modern-import-owner", true).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        tx.send(node.clone())
            .unwrap_or_else(|_| panic!("ready receiver ended"));
        crate::face::WebStatus::Disabled
    }));
    let node = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .unwrap()
            .unwrap()
    });
    until(|| {
        fs::read(root.path().join(".khor/endpoint.json")).is_ok_and(|b| {
            serde_json::from_slice::<serde_json::Value>(&b)
                .is_ok_and(|v| v["web"]["state"] == "disabled")
        })
    });
    (root, node, server)
}
struct Fifo {
    path: PathBuf,
    file: Option<fs::File>,
    payload: Vec<u8>,
}
impl Fifo {
    fn new(path: PathBuf, payload: Vec<u8>) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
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
    fn release(&mut self) {
        if let Some(mut file) = self.file.take() {
            file.write_all(&self.payload).unwrap();
        }
    }
    fn blocked_worker(&self) -> Option<String> {
        for entry in fs::read_dir("/proc/self/task").unwrap().flatten() {
            let Ok(call) = fs::read_to_string(entry.path().join("syscall")) else {
                continue;
            };
            let parts: Vec<_> = call.split_whitespace().collect();
            if parts.len() < 2
                || !matches!(parts[0].parse::<libc::c_long>().ok(), Some(v) if v==libc::SYS_read || v==libc::SYS_readv)
            {
                continue;
            }
            let Ok(fd) = u64::from_str_radix(parts[1].trim_start_matches("0x"), 16) else {
                continue;
            };
            if fs::read_link(format!("/proc/self/fd/{fd}")).is_ok_and(|p| p == self.path) {
                return fs::read_to_string(entry.path().join("comm"))
                    .ok()
                    .map(|v| v.trim().to_owned());
            }
        }
        None
    }
}
impl Drop for Fifo {
    fn drop(&mut self) {
        self.release();
    }
}
#[test]
fn a_timed_out_modern_catalog_keeps_real_snapshot_io_and_generation_after_caller_exit() {
    let rt = runtime("modern-import-owner", 1);
    let caller = runtime("modern-import-caller", 1);
    let (root, node, server) = serve(&rt);
    node.register_agent("private-catalog", &["must-never-launch".into()])
        .unwrap();
    let spec = node.agent("private-catalog").unwrap().unwrap();
    let data = serde_json::to_vec(&Snapshot {
        spec,
        at_ms: crate::live::now_ms(),
        catalog: khor_acp::SessionCatalog {
            capabilities: khor_acp::CatalogCapabilities {
                list: true,
                ..Default::default()
            },
            sessions: Vec::new(),
        },
    })
    .unwrap();
    let mut fifo = Fifo::new(snapshot_path(root.path(), "private-catalog"), data);
    let request_node = node.clone();
    let request = caller.spawn(async move {
        crate::deadline::scope(
            tokio::time::Instant::now() + Duration::from_millis(300),
            request_node.session_import_on(request_node.device_str(), SessionImportAction::Read),
        )
        .await
    });
    until(|| fifo.blocked_worker().is_some());
    assert_eq!(fifo.blocked_worker().unwrap(), "khor-agent-file");
    assert!(caller.block_on(request).unwrap().is_err());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(node.require_serving().is_ok());
    fifo.release();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert!(!root.path().join(".khor/import-actions").exists());
    close(&rt, root.path(), server);
}
#[test]
fn an_accepted_real_provider_refresh_publishes_after_the_calling_runtime_ends() {
    let rt = runtime("modern-import-owner", 1);
    let caller = runtime("modern-import-caller", 1);
    let (root, node, server) = serve(&rt);
    let executable =
        std::env::var("KHOR_TEST_IMPORT_STUB").expect("same-source private provider fixture");
    node.register_agent(
        "private-refresh",
        &[
            executable,
            "wait-list".into(),
            root.path().display().to_string(),
        ],
    )
    .unwrap();
    let mut fifo = Fifo::new(
        root.path().join("catalog-release"),
        b"release catalog".to_vec(),
    );
    let request_node = node.clone();
    let request = caller.spawn(async move {
        request_node
            .session_import_on(
                request_node.device_str(),
                SessionImportAction::Refresh {
                    agent: "private-refresh".into(),
                },
            )
            .await
    });
    until(|| root.path().join("catalog-entered").is_file());
    let child: u32 = fs::read_to_string(root.path().join("catalog-entered"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(Path::new(&format!("/proc/{child}")).exists());
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    let SessionImportReply::Catalog { value } = rt
        .block_on(node.session_import_on(node.device_str(), SessionImportAction::Read))
        .unwrap()
    else {
        panic!("catalog");
    };
    assert!(
        value
            .agents
            .iter()
            .any(|row| row.agent == "private-refresh" && row.status == "unasked")
    );
    fifo.release();
    until(|| {
        snapshot_path(root.path(), "private-refresh").is_file()
            && crate::khor_agent::runtime::idle(root.path())
    });
    let snapshot = read_snapshot(
        root.path(),
        "private-refresh",
        &node.agent("private-refresh").unwrap().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(snapshot.catalog.sessions.len(), 2);
    let calls = fs::read_to_string(root.path().join("methods.jsonl")).unwrap();
    let calls: Vec<serde_json::Value> = calls
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(
        calls.iter().filter(|v| v["method"] == "initialize").count(),
        1
    );
    assert_eq!(
        calls
            .iter()
            .filter(|v| v["method"] == "session/list")
            .count(),
        2
    );
    assert!(
        calls
            .iter()
            .all(|v| matches!(v["method"].as_str(), Some("initialize" | "session/list")))
    );
    close(&rt, root.path(), server);
}
#[test]
fn the_original_import_token_and_cached_receipt_refuse_changed_parameters_without_provider_replay()
{
    let rt = runtime("modern-import-owner", 1);
    let (root, node, server) = serve(&rt);
    let token = crate::link::fresh_hex().unwrap();
    let directory = root.path().join(".khor/import-actions").join(&token);
    fs::create_dir_all(&directory).unwrap();
    let fingerprint =
        serde_json::to_vec(&("private-original", "provider/full/id", ImportIntent::Fork)).unwrap();
    let result = SessionImportReply::Imported {
        home: node.device_str().to_owned(),
        id: "gui/0011223344556677".into(),
        intent: ImportIntent::Fork,
    };
    let bytes = serde_json::to_vec(&result).unwrap();
    fs::write(directory.join("request.json"), &fingerprint).unwrap();
    fs::write(directory.join("result.json"), &bytes).unwrap();
    let apply = |native: &str| SessionImportAction::Apply {
        agent: "private-original".into(),
        native_id: native.into(),
        intent: ImportIntent::Fork,
        token: token.clone(),
    };
    let actual = rt
        .block_on(node.session_import_on(node.device_str(), apply("provider/full/id")))
        .unwrap();
    assert_eq!(serde_json::to_vec(&actual).unwrap(), bytes);
    let error = rt
        .block_on(node.session_import_on(node.device_str(), apply("different-native")))
        .unwrap_err();
    assert!(error.contains("another action"));
    assert_eq!(
        fs::read(directory.join("request.json")).unwrap(),
        fingerprint
    );
    assert_eq!(fs::read(directory.join("result.json")).unwrap(), bytes);
    assert!(!root.path().join(".khor/import-catalog").exists());
    close(&rt, root.path(), server);
}
