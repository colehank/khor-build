//! Real Node serve, real authenticated local TCP and the unchanged public API.
#![cfg(not(any(target_os = "ios", target_os = "android")))]

use khor_node::{NetworkPolicy, Node, ipc};
use serde_json::{Value, json};
use std::{
    fs,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-usage-agents-resident-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Task(Option<tokio::task::JoinHandle<Result<(), String>>>);
impl Drop for Task {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}
struct Resident {
    task: Task,
    rt: tokio::runtime::Runtime,
    root: Scratch,
    endpoint: Value,
    ready_by: Instant,
    usage: Value,
    agents: Value,
}
impl Resident {
    fn new() -> Self {
        let root = Scratch::new();
        fs::create_dir(root.path().join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [root.path().to_owned(), root.path().join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.path().join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .unwrap();
        let node =
            Node::open_hosting(root.path().to_owned(), "usage-agents-tcp-owner", false).unwrap();
        seed(&node);
        let usage = original(&node, "usage");
        let agents = original(&node, "agents");
        let task = Task(Some(rt.spawn(async move { node.serve_resumable().await })));
        let until = Instant::now() + Duration::from_secs(90);
        let endpoint = loop {
            assert!(!task.0.as_ref().unwrap().is_finished(), "real serve exited");
            if let Ok(bytes) = fs::read(root.path().join(".khor/endpoint.json"))
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                && value["ipc_port"].as_u64().is_some_and(|p| p > 0)
            {
                break value;
            }
            assert!(
                Instant::now() < until,
                "real serve must publish its endpoint"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(endpoint["pid"], std::process::id());
        assert!(
            endpoint["face_read_version"]
                .as_u64()
                .is_some_and(|version| version >= 10)
        );
        Self {
            task,
            rt,
            root,
            endpoint,
            ready_by: until,
            usage,
            agents,
        }
    }
    fn port(&self) -> u16 {
        u16::try_from(self.endpoint["ipc_port"].as_u64().unwrap()).unwrap()
    }
    fn api(&self, command: &str) -> Result<Value, String> {
        let text = khor_gui_core::api::answer_on(
            self.rt.handle(),
            self.root.path(),
            None,
            command,
            json!({}),
        )?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
    fn request(&self, cookie: &str, command: &str) -> Result<ipc::Reply, String> {
        self.rt.block_on(ipc::call(
            self.port(),
            cookie,
            if command == "usage" {
                ipc::Op::FaceUsage
            } else {
                ipc::Op::FaceAgents
            },
        ))
    }
    fn unchanged_owner(&self) {
        assert!(!self.task.0.as_ref().unwrap().is_finished());
        let now: Value = serde_json::from_slice(
            &fs::read(self.root.path().join(".khor/endpoint.json")).unwrap(),
        )
        .unwrap();
        for field in ["id", "pid", "ipc_port", "ipc_cookie"] {
            assert!(now[field] == self.endpoint[field], "owner {field} changed");
        }
    }
    fn stop(&mut self) -> bool {
        let Some(mut task) = self.task.0.take() else {
            return true;
        };
        let stopped = self.rt.block_on(async {
            let shutdown = tokio::time::timeout(
                Duration::from_secs(20),
                khor_node::link::stop_serving(self.root.path()),
            )
            .await;
            let joined = tokio::time::timeout(Duration::from_secs(5), &mut task).await;
            if !matches!(joined, Ok(Ok(Ok(())))) {
                task.abort();
                let _ = task.await;
                return false;
            }
            matches!(
                shutdown,
                Ok(Ok(khor_node::khor_agent::RuntimeClose::Closed))
            )
        });
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port()));
        let closed = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err();
        stopped && closed
    }
}
impl Drop for Resident {
    fn drop(&mut self) {
        let stopped = self.stop();
        if stopped {
            eprintln!(
                "USAGE_AGENTS_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true"
            );
        } else if std::thread::panicking() {
            eprintln!("USAGE_AGENTS_RESIDENT_CLEANUP failed during test unwinding");
        } else {
            panic!("real usage/agent serve and TCP listener must stop before scratch removal");
        }
    }
}
fn seed(node: &Node) {
    node.register_agent(
        "dsh",
        &["/original/dsh".into(), "--profile".into(), "work".into()],
    )
    .unwrap();
    node.register_agent(
        "z-custom",
        &["/program with space".into(), "two words".into()],
    )
    .unwrap();
    let dir = node.root().join(".claude/projects/p");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("s.jsonl"), concat!(
        "{\"type\":\"assistant\",\"timestamp\":\"1999-01-02T06:00:00Z\",\"message\":{\"id\":\"old\",\"model\":\"fixture-model\",\"usage\":{\"input_tokens\":1,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":7}}}\n",
        "{\"type\":\"assistant\",\"timestamp\":\"2001-05-06T06:00:00Z\",\"message\":{\"id\":\"later\",\"usage\":{\"input_tokens\":2,\"cache_read_input_tokens\":0,\"cache_creation_input_tokens\":0,\"output_tokens\":11}}}\n"
    )).unwrap();
}
fn original(node: &Node, command: &str) -> Value {
    if command == "usage" {
        serde_json::to_value(node.usage_everywhere().unwrap()).unwrap()
    } else {
        Value::Array(
            node.agents()
                .unwrap()
                .into_iter()
                .map(|(name, spec)| json!({"name":name,"command":spec.typed()}))
                .collect(),
        )
    }
}
fn keys(root: &Path) -> (Vec<u8>, Option<Vec<u8>>) {
    (
        fs::read(root.join(".khor/identity.key")).unwrap(),
        fs::read(root.join(".khor/root.pub")).ok(),
    )
}
fn fence(root: &Path, ready_by: Instant) -> fs::File {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    let began = Instant::now();
    let mut busy_observations = 0;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                busy_observations += 1;
                assert!(
                    Instant::now() < ready_by,
                    "real constructor fence must become available within the original resident readiness window"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("acquiring real constructor fence: {error}"),
        }
    }
    assert!(
        Node::try_open(root.to_owned()).is_err(),
        "real constructor fence required"
    );
    eprintln!(
        "USAGE_AGENTS_REAL_FENCE actual_os_lock_acquired=true constructor_refused=true readiness_busy_observations={busy_observations} readiness_wait_ms={}",
        began.elapsed().as_millis()
    );
    file
}
#[test]
fn actual_tcp_and_core_api_read_the_original_owner_history_and_agents_under_the_os_fence() {
    let resident = Resident::new();
    let before = keys(resident.root.path());
    let gate = fence(resident.root.path(), resident.ready_by);
    let usage = resident.api("usage").unwrap();
    assert_eq!(usage, resident.usage);
    assert_eq!(usage["days"].as_array().unwrap().len(), 2);
    assert_eq!(usage["models"].as_array().unwrap().len(), 2);
    assert!(usage["today"].is_string());
    let agents = resident.api("agents").unwrap();
    assert_eq!(agents, resident.agents);
    assert_eq!(
        agents
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["name"] == "dsh")
            .count(),
        1
    );
    assert!(keys(resident.root.path()) == before);
    resident.unchanged_owner();
    drop(gate);
    eprintln!(
        "USAGE_AGENTS_REAL_TCP actual_capability10=true actual_os_constructor_fence=true actual_api_full_history_models_and_agents=true same_owner_and_identity=true"
    );
}
#[test]
fn actual_tcp_rejects_both_bad_cookies_and_the_same_owner_keeps_answering() {
    let resident = Resident::new();
    for command in ["usage", "agents"] {
        assert!(matches!(
            resident
                .request("fixture-only-wrong-query-cookie", command)
                .unwrap(),
            ipc::Reply::Refused { .. }
        ));
    }
    assert_eq!(resident.api("usage").unwrap(), resident.usage);
    assert_eq!(resident.api("agents").unwrap(), resident.agents);
    resident.unchanged_owner();
    eprintln!(
        "USAGE_AGENTS_REAL_AUTH both_actual_tcp_bad_cookies_refused=true actual_api_after_refusal=true same_owner=true"
    );
}
