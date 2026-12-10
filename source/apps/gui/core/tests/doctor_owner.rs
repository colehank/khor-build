//! Original doctor fields, explicit remedies and existing identity ownership.
use khor_node::{NetworkPolicy, Node, doctor, proto};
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

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-doctor-owner-{}-{}",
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
        for name in ["identity.key", "root.pub", "doctor.probe"] {
            assert!(
                !self.0.join(".khor").join(name).exists(),
                "client created {name}"
            );
        }
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained doctor fixture: {}", self.0.display());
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
fn node(root: &Scratch) -> Arc<Node> {
    Arc::new(Node::open_hosting(root.0.clone(), "doctor-foreground", false).unwrap())
}
fn fence(root: &Scratch) -> fs::File {
    let gate = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn api(
    rt: &tokio::runtime::Runtime,
    root: &Path,
    node: Option<&Arc<Node>>,
    key: Option<&str>,
) -> Result<Value, String> {
    let (name, args) = match key {
        Some(key) => ("doctor_fix", json!({"key":key})),
        None => ("doctor", json!({})),
    };
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, name, args)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn keys() -> Vec<&'static str> {
    vec![
        "identity", "store", "serve", "relays", "peers", "roster", "roads", "disk", "terminal",
    ]
}
fn checks() -> Vec<Value> {
    keys().into_iter().enumerate().map(|(index,key)|json!({
        "key":key,"group":doctor::group(key),"state":if index%2==0 {"unmeasured"} else {"warn"},
        "said":format!("original-doctor-{key}"),"fix":null
    })).collect()
}
fn rows() -> Value {
    json!(
        checks()
            .into_iter()
            .map(|mut row| {
                let key = row["key"].as_str().unwrap().to_owned();
                let group = row["group"].as_str().unwrap().to_owned();
                row["name"] = json!(doctor::name(&key));
                row["group_label"] = json!(doctor::group_name(&group));
                row
            })
            .collect::<Vec<_>>()
    )
}
#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Value,
}
#[derive(serde::Serialize, Deserialize)]
enum DoctorOperation {
    FaceDoctor,
    FaceDoctorFix { key: String },
}
#[derive(Clone, Copy)]
enum Response {
    Original,
    Refused,
    Lost,
    Unexpected,
    Large,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(Value, u64)>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, response: Response) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"),serde_json::to_vec(&json!({
            "id":"fixture-doctor-owner","addrs":[],"pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-doctor-cookie",
            "ipc_max_version":version,"face_doctor":true,"doctor_hosts":false
        })).unwrap()).unwrap();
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
                    Err(e) => panic!("doctor listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut first = [0];
                stream.read_exact(&mut first).unwrap();
                let (bytes, remaining) = if first[0] == 0xff {
                    let mut header = [0; 21];
                    header[0] = first[0];
                    stream.read_exact(&mut header[1..]).unwrap();
                    assert_eq!(&header[..9], b"\xffKHORIPC2");
                    let count = u32::from_be_bytes(header[9..13].try_into().unwrap()) as usize;
                    assert!(count > 0 && count <= 64 * 1024);
                    let remaining = u64::from_be_bytes(header[13..21].try_into().unwrap());
                    let mut bytes = vec![0; count];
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
                assert_eq!(request.cookie, "fixture-only-doctor-cookie");
                // MessagePack struct variants use positional fields. Decode
                // the two known operations as typed values before comparing
                // their public fields; keep unknown operations unchanged.
                let operation =
                    proto::decode::<DoctorOperation>(&proto::encode(&request.op).unwrap())
                        .map(|op| serde_json::to_value(op).unwrap())
                        .unwrap_or(request.op);
                accepted
                    .lock()
                    .unwrap()
                    .push((operation.clone(), remaining));
                if matches!(response, Response::Lost) {
                    continue;
                }
                let original = if operation == json!("FaceDoctor") {
                    json!({"FaceDoctor":{"checks":checks(),"hosts":false}})
                } else if operation == json!({"FaceDoctorFix":{"key":"identity"}}) {
                    json!({"FaceDoctorFixed":{"said":"original-doctor-remedy"}})
                } else {
                    json!({"Refused":{"why":"fixture refuses another original operation"}})
                };
                let reply = match response {
                    Response::Refused => json!({"Refused":{"why":"original-doctor-owner-refusal"}}),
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
#[test]
fn original_nonhosting_checklist_keeps_nine_checks_and_never_offers_a_desktop_fix() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let checks = rt.block_on(doctor::doctor(&n));
    assert_eq!(
        checks.iter().map(|v| v.key.as_str()).collect::<Vec<_>>(),
        keys()
    );
    for check in checks {
        assert_eq!(check.group, doctor::group(&check.key));
        assert!(check.fix.is_none());
    }
    assert_eq!(doctor::CHECK_TIMEOUT, Duration::from_secs(3));
}
#[test]
fn original_all_fourteen_keys_and_four_health_states_keep_their_public_wire_spelling() {
    assert_eq!(
        doctor::KEYS,
        [
            "version", "identity", "store", "serve", "web", "relays", "peers", "roster", "roads",
            "agents", "vscode", "disk", "launcher", "terminal"
        ]
    );
    for (state, word) in [
        (doctor::Health::Ok, "ok"),
        (doctor::Health::Warn, "warn"),
        (doctor::Health::Fail, "fail"),
        (doctor::Health::Unmeasured, "unmeasured"),
    ] {
        assert_eq!(state.key(), word);
        assert_eq!(serde_json::to_value(state).unwrap(), json!(word));
    }
}
fn original_owner(version: u8, key: Option<&str>) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, version, Response::Original);
    let answer = api(&rt, &root.0, None, key);
    root.untouched();
    assert_eq!(
        answer.unwrap(),
        if key.is_some() {
            json!("original-doctor-remedy")
        } else {
            rows()
        }
    );
    let asked = owner.requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        asked[0].0,
        if key.is_some() {
            json!({"FaceDoctorFix":{"key":"identity"}})
        } else {
            json!("FaceDoctor")
        }
    );
    if version == 2 {
        assert!(asked[0].1 > 0);
    }
}
#[test]
fn checklist_reaches_the_owner_before_initialization_with_all_original_fields() {
    original_owner(2, None);
}
#[test]
fn original_version_one_framing_supports_the_advertised_checklist_and_remedy() {
    original_owner(1, None);
    original_owner(1, Some("identity"));
}
#[test]
fn explicit_identity_remedy_reaches_the_existing_owner_without_local_permission_changes() {
    original_owner(2, Some("identity"));
}
#[test]
fn supplied_arc_keeps_the_nonhosting_checklist_under_a_real_constructor_fence() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let _gate = fence(&root);
    let rows = api(&rt, &root.0, Some(&n), None).unwrap();
    assert_eq!(
        rows.as_array()
            .unwrap()
            .iter()
            .map(|v| v["key"].as_str().unwrap())
            .collect::<Vec<_>>(),
        keys()
    );
    assert!(rows.as_array().unwrap().iter().all(|v| v["fix"].is_null()));
}
#[cfg(unix)]
#[test]
fn supplied_arc_identity_fix_keeps_the_real_key_and_original_permission_remedy() {
    use std::os::unix::fs::PermissionsExt;
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let path = doctor::identity_path(&root.0);
    let original = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let _gate = fence(&root);
    assert_eq!(
        api(&rt, &root.0, Some(&n), Some("identity")).unwrap(),
        json!(khor_catalog::cli::doctor_fixed_chmod())
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(&path).unwrap(), original);
}
#[test]
fn supplied_arc_ignores_an_unrelated_client_root_instead_of_initializing_it() {
    let rt = runtime();
    let root = Scratch::new();
    let n = node(&root);
    let other = Scratch::new();
    let answer = api(&rt, &other.0, Some(&n), None);
    other.untouched();
    assert!(answer.is_ok());
}
#[test]
fn malformed_owner_metadata_never_authorizes_a_second_identity() {
    let rt = runtime();
    for bytes in [b"{".as_slice(), b"[]".as_slice()] {
        let root = Scratch::new();
        fs::write(root.0.join(".khor/endpoint.json"), bytes).unwrap();
        let answer = api(&rt, &root.0, None, None);
        root.untouched();
        assert!(answer.is_err());
    }
}
fn failed(response: Response, reason: Option<&str>) {
    let rt = runtime();
    for key in [None, Some("identity")] {
        let root = Scratch::new();
        let owner = Owner::new(&root, 2, response);
        let answer = api(&rt, &root.0, None, key);
        root.untouched();
        let why = answer.expect_err("delivered doctor operations must not be replayed locally");
        if let Some(reason) = reason {
            assert!(why.contains(reason), "{why}");
        }
        assert_eq!(owner.requests().len(), 1);
    }
}
#[test]
fn explicit_refusals_keep_their_reason_without_local_checks_or_permission_replay() {
    failed(Response::Refused, Some("original-doctor-owner-refusal"));
}
#[test]
fn lost_replies_never_replay_a_checklist_or_permission_remedy_locally() {
    failed(Response::Lost, None);
}
#[test]
fn unexpected_and_oversized_replies_are_explicit_without_local_replay() {
    failed(Response::Unexpected, None);
    failed(Response::Large, None);
}
#[test]
fn unsupported_remedies_are_refused_before_any_identity_or_request() {
    let rt = runtime();
    let root = Scratch::new();
    let answer = api(&rt, &root.0, None, Some("relays"));
    root.untouched();
    assert_eq!(
        answer.unwrap_err(),
        khor_catalog::cli::doctor_no_fix("relays")
    );
    let root = Scratch::new();
    let out = khor_commands::execute(
        &root.0,
        &["doctor".into(), "--fix".into(), "relays".into()],
        None,
    );
    root.untouched();
    assert_ne!(out.exit_code, 0);
}
#[test]
fn invalid_cli_arguments_are_rejected_before_identity_initialization() {
    for words in [vec!["doctor", "--unknown"], vec!["doctor", "--fix"]] {
        let root = Scratch::new();
        let out = khor_commands::execute(
            &root.0,
            &words.into_iter().map(String::from).collect::<Vec<_>>(),
            None,
        );
        root.untouched();
        assert_ne!(out.exit_code, 0);
    }
}
