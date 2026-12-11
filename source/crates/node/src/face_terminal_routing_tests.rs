//! Exercise the real route factory, with a real host record after a physical-I/O gate.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    sync::{Mutex, OnceLock, mpsc},
    time::Duration,
};

#[derive(Clone)]
struct Probe {
    began: mpsc::Sender<(String, String)>,
    returned: mpsc::Sender<Result<String, String>>,
    gate: Option<PathBuf>,
}
fn probes() -> &'static Mutex<HashMap<PathBuf, Probe>> {
    static PROBES: OnceLock<Mutex<HashMap<PathBuf, Probe>>> = OnceLock::new();
    PROBES.get_or_init(Default::default)
}
fn observed_select(node: &Node, id: &SessionId) -> Result<Route, String> {
    let probe = probes().lock().unwrap().get(node.root()).cloned().unwrap();
    fs::write(
        node.root().join("route-selector-ran"),
        b"physical route entered",
    )
    .map_err(|error| error.to_string())?;
    let physical = std::thread::current().name().unwrap_or("").to_owned();
    let (send, receive) = mpsc::channel();
    tokio::runtime::Handle::current().spawn(async move {
        let _ = send.send(std::thread::current().name().unwrap_or("").to_owned());
    });
    let gate = probe
        .gate
        .map(File::open)
        .transpose()
        .map_err(|error| error.to_string())?;
    let dispatched = receive
        .recv_timeout(Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    let _ = probe.began.send((physical, dispatched));
    if let Some(mut file) = gate {
        file.read_exact(&mut [0])
            .map_err(|error| error.to_string())?;
    }
    // Do not substitute a canned route: read the actual Node's original
    // session index, admission and host record after the physical gate.
    let result = select_chat(node, id);
    let _ = probe.returned.send(
        result
            .as_ref()
            .map(|route| serde_json::to_string(route).unwrap())
            .map_err(Clone::clone),
    );
    result
}

struct Fixture {
    root: tempfile::TempDir,
    rt: Option<tokio::runtime::Runtime>,
    node: Arc<Node>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
    id: SessionId,
    expected: String,
}
impl Fixture {
    fn new() -> Self {
        let rt = runtime("attachment-route-actual", 2);
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(".khor")).unwrap();
        let mut policy = crate::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.path().join(".khor/relays.json"),
            serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]}))
                .unwrap(),
        )
        .unwrap();
        let node =
            Node::open_hosting(root.path().to_owned(), "attachment-route-owner", true).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            let _ = send.send(node.clone());
            crate::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        until(|| {
            fs::read(root.path().join(".khor/endpoint.json"))
                .ok()
                .is_some_and(|raw| {
                    serde_json::from_slice::<serde_json::Value>(&raw)
                        .is_ok_and(|v| v["web"]["state"] == "disabled")
                })
        });
        let id = SessionId(format!(
            "gui/{}",
            crate::live::clean_leaf(&crate::link::fresh_hex().unwrap())
        ));
        let live = crate::live::LiveKind::new(root.path().to_owned(), node.device());
        live.register(
            &id,
            "gui",
            "actual attachment route",
            Some(std::process::id()),
            None,
        )
        .unwrap();
        let record = crate::host::HostFile {
            port: 49217,
            cookie: "actual-attachment-route-cookie".into(),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
        };
        fs::write(
            crate::host::host_file_path(&live.dir_of(&id).unwrap()),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        let expected = serde_json::to_string(&select_chat(&node, &id).unwrap()).unwrap();
        until(|| crate::khor_agent::runtime::idle(root.path()));
        Self {
            root,
            rt: Some(rt),
            node,
            server: Some(server),
            id,
            expected,
        }
    }
    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.as_ref().unwrap()
    }
    fn watch(
        &self,
        gate: Option<PathBuf>,
    ) -> (
        mpsc::Receiver<(String, String)>,
        mpsc::Receiver<Result<String, String>>,
    ) {
        let (began, started) = mpsc::channel();
        let (returned, finished) = mpsc::channel();
        probes().lock().unwrap().insert(
            self.root.path().to_owned(),
            Probe {
                began,
                returned,
                gate,
            },
        );
        (started, finished)
    }
    fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            close(self.rt(), self.root.path(), server);
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            server.abort();
        }
        if let Some(rt) = self.rt.take() {
            rt.shutdown_timeout(Duration::from_millis(100));
        }
        probes().lock().unwrap().remove(self.root.path());
    }
}

struct Gate(Option<File>);
impl Gate {
    fn fifo(path: &Path) -> Self {
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
        let raw = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(raw.as_ptr(), 0o600) }, 0);
        Self(Some(
            OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
                .unwrap(),
        ))
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        if let Some(mut file) = self.0.take() {
            let _ = file.write_all(b"x");
        }
    }
}

#[test]
fn a_started_route_keeps_the_actual_runtime_generation_and_four_seat_lane_after_its_caller_ends() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("route-physical-fifo");
    let gate = Gate::fifo(&path);
    let (started, finished) = fixture.watch(Some(path));
    let caller = runtime("attachment-route-foreign", 1);
    let request = caller.spawn(resident_route_with(
        fixture.node.clone(),
        fixture.id.clone(),
        "FaceChatRoute",
        observed_select,
    ));
    let context = started.recv_timeout(Duration::from_secs(8)).unwrap();
    let entered_seats = ROUTES.available_permits();
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    let retained = !crate::khor_agent::runtime::idle(fixture.root.path());
    let held_seats = ROUTES.available_permits();
    drop(gate);
    let actual = finished
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
    until(|| ROUTES.available_permits() == 4);
    until(|| crate::khor_agent::runtime::idle(fixture.root.path()));
    fixture.stop();
    assert_eq!(actual, fixture.expected);
    assert_eq!((entered_seats, held_seats), (3, 3));
    eprintln!("ATTACHMENT_ROUTE context={context:?} actual_generation_retained={retained}");
    assert_eq!(
        context,
        (
            "attachment-route-actual".into(),
            "attachment-route-actual".into()
        )
    );
    assert!(retained);
}

#[test]
fn a_cancelled_route_queued_in_the_actual_pool_never_late_reads_or_creates_a_viewer() {
    let mut fixture = Fixture::new();
    let (started, _) = fixture.watch(None);
    let mut releases = Vec::new();
    let mut workers = Vec::new();
    for _ in 0..2 {
        let (send, receive) = mpsc::channel::<()>();
        let (began, active) = mpsc::channel();
        workers.push(fixture.rt().spawn_blocking(move || {
            let _ = began.send(());
            let _ = receive.recv_timeout(Duration::from_secs(15));
        }));
        active.recv_timeout(Duration::from_secs(5)).unwrap();
        releases.push(send);
    }
    let caller = runtime("attachment-route-foreign", 1);
    let request = caller.spawn(resident_route_with(
        fixture.node.clone(),
        fixture.id.clone(),
        "FaceChatRoute",
        observed_select,
    ));
    until(|| ROUTES.available_permits() == 3 || request.is_finished());
    request.abort();
    let _ = caller.block_on(request);
    caller.shutdown_timeout(Duration::from_millis(100));
    drop(releases);
    for worker in workers {
        fixture.rt().block_on(worker).unwrap();
    }
    until(|| ROUTES.available_permits() == 4);
    let ran = fixture.root.path().join("route-selector-ran").exists();
    let observed = started.try_recv().is_ok();
    fixture.stop();
    assert!(
        !ran && !observed,
        "cancelled queued route performed actual selector I/O"
    );
}

#[test]
fn a_retained_retired_route_owner_refuses_before_reading_the_original_host_or_starting_a_viewer() {
    let mut fixture = Fixture::new();
    let _ = fixture.watch(None);
    fixture.stop();
    let result = fixture.rt().block_on(resident_route_with(
        fixture.node.clone(),
        fixture.id.clone(),
        "FaceChatRoute",
        observed_select,
    ));
    let ran = fixture.root.path().join("route-selector-ran").exists();
    eprintln!("ATTACHMENT_ROUTE retired_result={result:?} selector_entered={ran}");
    assert!(result.is_err() && !ran);
}

#[test]
fn an_explicit_cold_route_keeps_its_original_actual_host_record_and_constructor_fence() {
    let root = tempfile::tempdir().unwrap();
    let node = Arc::new(Node::open_hosting(root.path().to_owned(), "cold-route", true).unwrap());
    let id = SessionId(format!(
        "gui/{}",
        crate::live::clean_leaf(&crate::link::fresh_hex().unwrap())
    ));
    let live = crate::live::LiveKind::new(root.path().to_owned(), node.device());
    live.register(
        &id,
        "gui",
        "original cold route",
        Some(std::process::id()),
        None,
    )
    .unwrap();
    fs::write(
        crate::host::host_file_path(&live.dir_of(&id).unwrap()),
        serde_json::to_vec(&crate::host::HostFile {
            port: 49218,
            cookie: "original-cold-cookie".into(),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
        })
        .unwrap(),
    )
    .unwrap();
    let expected = serde_json::to_string(&select_chat(&node, &id).unwrap()).unwrap();
    let fence = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(Node::try_open(root.path().to_owned()).is_err());
    let rt = runtime("attachment-route-cold", 1);
    let result = rt.block_on(resident_chat_route(node, id)).unwrap();
    assert_eq!(serde_json::to_string(&result).unwrap(), expected);
}
