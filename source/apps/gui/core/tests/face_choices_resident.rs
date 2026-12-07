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
            "khor-face-choices-resident-{}-{}",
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
        if std::thread::panicking() {
            eprintln!(
                "retained failed face resident fixture: {}",
                self.0.display()
            );
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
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
    view: Value,
    machine: String,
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
            Node::open_hosting(root.path().to_owned(), "face-choices-tcp-owner", false).unwrap();
        seed(&node);
        let machine = node.device_str().to_owned();
        let view: Value = serde_json::from_str(
            &khor_gui_core::api::answer_on(
                rt.handle(),
                root.path(),
                None,
                "face_choices",
                json!({"machine":""}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            view["face"],
            serde_json::to_value(
                node.face_under_for(
                    &machine,
                    &node.checked_avatar_style_of(&machine).unwrap().unwrap()
                )
                .unwrap()
            )
            .unwrap()
        );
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
            view,
            machine,
        }
    }
    fn port(&self) -> u16 {
        u16::try_from(self.endpoint["ipc_port"].as_u64().unwrap()).unwrap()
    }
    fn api(&self, machine: &str) -> Result<Value, String> {
        let text = khor_gui_core::api::answer_on(
            self.rt.handle(),
            self.root.path(),
            None,
            "face_choices",
            json!({"machine":machine}),
        )?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }
    fn request(&self, cookie: &str) -> Result<ipc::Reply, String> {
        self.rt.block_on(ipc::call(
            self.port(),
            cookie,
            ipc::Op::FaceChoices {
                machine: String::new(),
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
                "FACE_CHOICES_RESIDENT_CLEANUP actual_serve_joined=true actual_tcp_closed=true"
            );
        } else if std::thread::panicking() {
            eprintln!("FACE_CHOICES_RESIDENT_CLEANUP failed during test unwinding");
        } else {
            panic!("real usage/agent serve and TCP listener must stop before scratch removal");
        }
    }
}
fn seed(node: &Node) {
    let mut style = khor_node::AvatarStyle::default();
    style.palette = khor_node::PRESETS.last().unwrap().palette();
    style.variant = *khor_node::Variant::ALL.last().unwrap();
    style.shape = *khor_node::FaceShape::ALL.last().unwrap();
    node.set_avatar_style_of(node.device_str(), &style).unwrap();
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
        "FACE_CHOICES_REAL_FENCE actual_os_lock_acquired=true constructor_refused=true readiness_busy_observations={busy_observations} readiness_wait_ms={}",
        began.elapsed().as_millis()
    );
    file
}

#[test]
fn actual_tcp_and_api_keep_original_previews_with_constructor_fenced() {
    let resident = Resident::new();
    let before = keys(resident.root.path());
    let gate = fence(resident.root.path(), resident.ready_by);
    for machine in ["", resident.machine.as_str()] {
        assert_eq!(resident.api(machine).unwrap(), resident.view);
    }
    assert!(resident.api("missing-face-target").is_err());
    assert!(keys(resident.root.path()) == before);
    resident.unchanged_owner();
    drop(gate);
    eprintln!(
        "FACE_CHOICES_REAL_TCP actual_capability10=true actual_os_constructor_fence=true complete_actual_nondefault_previews=true actual_empty_and_explicit_target=true same_owner_and_identity=true"
    );
}
#[test]
fn actual_tcp_rejects_bad_cookie_and_the_same_owner_keeps_answering() {
    let resident = Resident::new();
    assert!(matches!(
        resident.request("fixture-only-wrong-face-cookie").unwrap(),
        ipc::Reply::Refused { .. }
    ));
    assert_eq!(resident.api("").unwrap(), resident.view);
    resident.unchanged_owner();
    eprintln!(
        "FACE_CHOICES_REAL_AUTH actual_tcp_bad_cookie_refused=true original_owner_keeps_answering=true"
    );
}
