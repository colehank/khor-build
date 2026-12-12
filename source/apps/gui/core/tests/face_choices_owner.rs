//! Face previews belong to their existing owner, preserving target seeds and every field.
//! This fixture describes additive local IPC without needing product support.
use khor_node::{NetworkPolicy, Node, proto};
use serde::Deserialize;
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

const COOKIE: &str = "fixture-only-face-choices-cookie";

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-face-choices-owner-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&root, &root.join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        Self(root)
    }
    fn untouched(&self) {
        assert!(
            !self.0.join(".khor/identity.key").exists(),
            "a query must not create another identity"
        );
        assert!(!self.0.join(".khor/root.pub").exists());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained face choices fixture: {}", self.0.display());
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
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        rt.handle(),
        root,
        node,
        "face_choices",
        json!({"machine":machine}),
    )?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Operation,
}
#[derive(Deserialize)]
enum Operation {
    FaceChoices { machine: String },
}
#[derive(Clone, Copy)]
enum Response {
    Rows,
    Lost,
    Refused,
    Unexpected,
    Large,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, read_version: u8, response: Response, view: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({"id":"fixture-face-choices-owner","addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":COOKIE,"ipc_max_version":2,"face_read_version":read_version})).unwrap()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let accepted = seen.clone();
        let worker = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(e) => panic!("query listener: {e}"),
                };
                // The listener polls shutdown; accepted streams use the bounded read below.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let bytes = if first[0] == 0xff {
                    let mut header = [0; 21];
                    header[0] = first[0];
                    stream.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(count > 0 && count <= 64 * 1024);
                    assert!(u64::from_be_bytes(header[13..21].try_into().unwrap()) > 0);
                    let mut bytes = vec![0; count];
                    stream.read_exact(&mut bytes).unwrap();
                    bytes
                } else {
                    let mut bytes = first.to_vec();
                    Read::by_ref(&mut stream)
                        .take(64 * 1024 - 1)
                        .read_to_end(&mut bytes)
                        .unwrap();
                    bytes
                };
                let request: Handoff = proto::decode(&bytes).unwrap();
                assert_eq!(request.cookie, COOKIE);
                let Operation::FaceChoices { machine } = request.op;
                accepted.lock().unwrap().push(machine);
                let reply = match response {
                    Response::Lost => continue,
                    Response::Rows => json!({"FaceChoices":{"view":view.clone()}}),
                    Response::Refused => json!({"Refused":{"why":"original-face-owner-refusal"}}),
                    Response::Unexpected => json!({"FaceDevices":{"rows":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                };
                stream.write_all(&proto::encode(&reply).unwrap()).unwrap();
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

fn seed(root: &Scratch) -> Arc<Node> {
    let node = Arc::new(Node::open_hosting(root.0.clone(), "face-owner", false).unwrap());
    let mut style = khor_node::AvatarStyle::default();
    style.palette = khor_node::PRESETS.last().unwrap().palette();
    style.variant = *khor_node::Variant::ALL.last().unwrap();
    style.shape = *khor_node::FaceShape::ALL.last().unwrap();
    node.set_avatar_style_of(node.device_str(), &style).unwrap();
    node
}
// Obtain the complete real public result before any constructor fence or
// synthetic endpoint is installed. The test never supplies a reduced mock DTO.
fn original(rt: &tokio::runtime::Runtime, root: &Scratch, node: &Node) -> Value {
    let view = api(rt, &root.0, None, "").unwrap();
    assert_eq!(
        view["face"],
        serde_json::to_value(
            node.face_under_for(
                node.device_str(),
                &node
                    .checked_avatar_style_of(node.device_str())
                    .unwrap()
                    .unwrap()
            )
            .unwrap()
        )
        .unwrap()
    );
    let keys = |name: &str| {
        view[name]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["key"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys("palettes"),
        khor_node::PRESETS
            .iter()
            .map(|p| p.id.to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        keys("variants"),
        khor_node::Variant::ALL
            .iter()
            .map(|v| v.key().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        keys("shapes"),
        khor_node::FaceShape::ALL
            .iter()
            .map(|v| v.key().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(view["colors"].as_array().unwrap().len(), 5);
    assert_eq!(view.as_object().unwrap().len(), 8);
    view
}
fn owner_result(machine_empty: bool) {
    let rt = runtime();
    let source = Scratch::new();
    let node = seed(&source);
    let view = original(&rt, &source, &node);
    let root = Scratch::new();
    let owner = Owner::new(&root, 10, Response::Rows, view.clone());
    let machine = if machine_empty { "" } else { node.device_str() };
    let actual = api(&rt, &root.0, None, machine);
    root.untouched();
    assert_eq!(actual.unwrap(), view);
    assert_eq!(owner.requests(), [machine]);
    eprintln!(
        "FACE_CHOICES_OWNER empty_target={machine_empty} complete_actual_nondefault_previews=true original_order=true authenticated_once=true no_client_identity=true"
    );
}
#[test]
fn explicit_machine_reaches_its_owner_with_every_original_preview() {
    owner_result(false);
}
#[test]
fn empty_machine_means_the_owners_actual_identity_and_style() {
    owner_result(true);
}
fn rejected(response: Response, why: Option<&str>) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 10, response, Value::Null);
    let result = api(&rt, &root.0, None, "original-target");
    root.untouched();
    assert!(result.is_err());
    if let Some(why) = why {
        assert_eq!(result.unwrap_err(), why);
    }
    assert_eq!(owner.requests(), ["original-target"]);
}
#[test]
fn refusal_keeps_the_original_reason_without_a_new_identity() {
    rejected(Response::Refused, Some("original-face-owner-refusal"));
}
#[test]
fn accepted_lost_reply_never_replays_or_constructs_another_node() {
    rejected(Response::Lost, None);
}
#[test]
fn unexpected_reply_never_constructs_another_node() {
    rejected(Response::Unexpected, None);
}
#[test]
fn oversized_owner_reply_is_an_explicit_error_not_another_node() {
    rejected(Response::Large, None);
}
#[test]
fn malformed_owner_metadata_does_not_initialize_a_client_identity() {
    let rt = runtime();
    for directory in [false, true] {
        let root = Scratch::new();
        let p = root.0.join(".khor/endpoint.json");
        if directory {
            fs::create_dir(p).unwrap();
        } else {
            fs::write(p, b"{broken").unwrap();
        }
        assert!(api(&rt, &root.0, None, "").is_err());
        root.untouched();
    }
}
#[test]
fn supplied_arc_answers_with_constructor_fenced_and_unrelated_root() {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let expected = original(&rt, &root, &node);
    let unknown = node
        .checked_avatar_style_of("missing-face-target")
        .unwrap_err();
    let fence = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.try_lock().unwrap();
    assert!(
        Node::try_open(root.0.clone()).is_err(),
        "actual constructor fence required"
    );
    let unrelated = root.0.join("not-another-node");
    fs::write(&unrelated, b"only the supplied face owner may answer").unwrap();
    for machine in ["", node.device_str()] {
        assert_eq!(
            api(&rt, &unrelated, Some(&node), machine).unwrap(),
            expected
        );
    }
    assert_eq!(
        api(&rt, &unrelated, Some(&node), "missing-face-target").unwrap_err(),
        unknown
    );
    eprintln!(
        "FACE_CHOICES_ARC actual_os_constructor_fence=true full_nondefault_previews=true original_unknown_machine_error=true unrelated_root_not_opened=true"
    );
}
fn legacy(owner_present: bool) {
    let rt = runtime();
    let root = Scratch::new();
    let node = seed(&root);
    let expected = original(&rt, &root, &node);
    let unknown = node
        .checked_avatar_style_of("missing-face-target")
        .unwrap_err();
    let owner = owner_present.then(|| Owner::new(&root, 9, Response::Rows, Value::Null));
    for machine in ["", node.device_str()] {
        assert_eq!(api(&rt, &root.0, None, machine).unwrap(), expected);
    }
    assert_eq!(
        api(&rt, &root.0, None, "missing-face-target").unwrap_err(),
        unknown
    );
    if let Some(owner) = owner {
        assert!(owner.requests().is_empty());
    }
    eprintln!(
        "FACE_CHOICES_LEGACY owner_present={owner_present} actual_full_previews_and_original_unknown_machine_error=true unsupported_operation_not_sent=true"
    );
}
#[test]
fn older_owner_preserves_original_styles_previews_and_unknown_machine_error() {
    legacy(true);
}
#[test]
fn standalone_preserves_original_styles_previews_and_unknown_machine_error() {
    legacy(false);
}
#[test]
fn a_closed_advertised_endpoint_never_creates_another_identity() {
    let rt = runtime();
    let root = Scratch::new();
    drop(Owner::new(&root, 10, Response::Rows, Value::Null));
    assert!(api(&rt, &root.0, None, "").is_err());
    root.untouched();
}
