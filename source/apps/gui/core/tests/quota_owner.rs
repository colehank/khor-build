//! Original quota output and ownership controls, independent of the implementation.
use khor_node::{AccountKind, NetworkPolicy, Node, Provider, proto};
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
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-quota-owner-{}-{}",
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
        for name in [
            "identity.key",
            "root.pub",
            "subs-adopted.json",
            "quotas",
            "keys",
        ] {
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
            eprintln!("retained quota fixture: {}", self.0.display());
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
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(rt.handle(), root, node, "quota_board", json!({}))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn cli(root: &Path, rest: &[&str]) -> khor_commands::CommandOutcome {
    let args = std::iter::once("quota")
        .chain(rest.iter().copied())
        .map(String::from)
        .collect::<Vec<_>>();
    khor_commands::execute(root, &args, None)
}

struct Dataset {
    root: Scratch,
    node: Arc<Node>,
}
impl Dataset {
    fn new() -> Self {
        let root = Scratch::new();
        let node = Arc::new(Node::open_hosting(root.0.clone(), "quota-owner", true).unwrap());
        node.rename_machine(node.device_str(), "额度 / original owner")
            .unwrap();
        for (name, pinned) in [("first account", true), ("second account", false)] {
            let a = node
                .register_account(
                    name,
                    Provider::Newapi,
                    AccountKind::Bill,
                    Some("http://127.0.0.1:9"),
                    "fixture-only-quota-key",
                    Some(50.0),
                )
                .unwrap();
            node.update_account(
                &a.id,
                name,
                a.base_url.as_deref(),
                None,
                Some(50.0),
                Some("credits"),
            )
            .unwrap();
            node.pin_account(&a.id, pinned).unwrap();
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;
            let reading = json!({
                "account":a.id,"name":"old cached name","provider":"newapi","home":node.device_str(),
                "fill":0.25,"spent":12.5,"limit":50.0,"remaining":37.5,"currency":"USD",
                "at_ms":now,"trouble":null,"models":["fixture-model"],
                "expires_at":now/1000+3600,"resets_at":now/1000+600
            });
            let _: khor_core::AccountReading = serde_json::from_value(reading.clone()).unwrap();
            fs::create_dir_all(root.0.join(".khor/quotas")).unwrap();
            fs::write(
                root.0.join(".khor/quotas").join(format!("{}.json", a.id)),
                serde_json::to_vec(&json!({"reading":reading,"failed_at_ms":null})).unwrap(),
            )
            .unwrap();
        }
        Self { root, node }
    }
    fn original(&self, rt: &tokio::runtime::Runtime) -> Value {
        let rows = api(rt, &self.root.0, None).unwrap();
        let values = rows.as_array().unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values[0]["reading"]["name"], "first account");
        assert_eq!(values[1]["reading"]["name"], "second account");
        for (i, row) in values.iter().enumerate() {
            assert_eq!(row.as_object().unwrap().len(), 10);
            assert_eq!(row["mine"], true);
            // The original board uses DeviceInfo.name, not the display alias.
            assert_eq!(row["home_name"], "quota-owner");
            assert_eq!(row["base_url"], "http://127.0.0.1:9");
            assert_eq!(row["unit"], "credits");
            assert_eq!(row["budget"], 50.0);
            assert_eq!(row["pinned"], i == 0);
            assert_eq!(row["kind"], "bill");
            assert_eq!(row["age_ms"], 0);
            assert_eq!(row["reading"]["spent"], 12.5);
            assert_eq!(row["reading"]["remaining"], 37.5);
            assert_eq!(row["reading"]["currency"], "credits");
            assert_eq!(
                row["strain"],
                serde_json::to_value(khor_node::accounts::strain_of(Some(0.25))).unwrap()
            );
        }
        rows
    }
}

#[derive(Deserialize)]
struct Handoff {
    cookie: String,
    op: Value,
}
#[derive(Clone, Copy)]
enum Response {
    Rows,
    Refused,
    Lost,
    Unexpected,
    Large,
    Slow,
}
struct Owner {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<u64>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Owner {
    fn new(root: &Scratch, version: u8, supported: bool, response: Response, rows: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        fs::write(root.0.join(".khor/endpoint.json"), serde_json::to_vec(&json!({
            "id":"fixture-quota-owner","addrs":[],"pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-quota-cookie",
            "ipc_max_version":version,"face_quota":supported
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
                    Err(e) => panic!("quota listener: {e}"),
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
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
                assert_eq!(request.cookie, "fixture-only-quota-cookie");
                assert_eq!(request.op, json!("FaceQuotaBoard"));
                accepted.lock().unwrap().push(remaining);
                let reply = match response {
                    Response::Lost => continue,
                    Response::Rows | Response::Slow => json!({"FaceQuotaBoard":{"rows":rows}}),
                    Response::Refused => json!({"Refused":{"why":"original-quota-owner-refusal"}}),
                    Response::Unexpected => json!({"Hops":{"links":[]}}),
                    Response::Large => json!("FaceReadTooLarge"),
                };
                if matches!(response, Response::Slow) {
                    thread::sleep(Duration::from_millis(6100));
                }
                let _ = stream.write_all(&proto::encode(&reply).unwrap());
            }
        });
        Self {
            stop,
            seen,
            worker: Some(worker),
        }
    }
    fn requests(&self) -> Vec<u64> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn owner_rows(version: u8, response: Response) {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt);
    let root = Scratch::new();
    let owner = Owner::new(&root, version, true, response, expected.clone());
    let got = api(&rt, &root.0, None);
    root.untouched();
    assert_eq!(got.unwrap(), expected);
    assert_eq!(owner.requests().len(), 1);
    if version == 2 {
        assert!(
            owner.requests()[0] > 15_000_000,
            "provider's original budget was shortened"
        );
    }
}
#[test]
fn standalone_keeps_original_rings_cached_figures_names_and_edit_metadata() {
    let rt = runtime();
    let data = Dataset::new();
    data.original(&rt);
}
#[test]
fn an_old_owner_keeps_the_original_standalone_board_without_sending_a_new_operation() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt);
    let owner = Owner::new(&data.root, 2, false, Response::Rows, json!([]));
    assert_eq!(api(&rt, &data.root.0, None).unwrap(), expected);
    assert!(owner.requests().is_empty());
}
#[test]
fn app_reaches_the_existing_owner_before_constructing_another_identity() {
    owner_rows(2, Response::Rows);
}
#[test]
fn version_one_framing_keeps_the_newly_advertised_board_operation() {
    owner_rows(1, Response::Rows);
}
#[test]
fn the_original_provider_wait_beyond_five_seconds_is_not_cut_short() {
    owner_rows(2, Response::Slow);
}
#[test]
fn cli_keeps_original_stdout_and_raw_board_json_without_a_second_identity() {
    let rt = runtime();
    let data = Dataset::new();
    let rows = data.original(&rt);
    let expected = cli(&data.root.0, &[]);
    assert_eq!(expected.exit_code, 0, "{:?}", expected.error);
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, Response::Rows, rows);
    let got = cli(&root.0, &[]);
    root.untouched();
    assert_eq!(got.exit_code, 0, "{:?}", got.error);
    assert_eq!(got.stdout, expected.stdout);
    assert_eq!(got.data, expected.data);
    assert_eq!(owner.requests().len(), 1);
}
#[test]
fn supplied_arc_keeps_the_original_board_under_the_actual_constructor_fence() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt);
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(data.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(data.root.0.clone()).is_err());
    assert_eq!(api(&rt, &data.root.0, Some(&data.node)).unwrap(), expected);
}
#[test]
fn supplied_arc_uses_its_own_identity_instead_of_an_unrelated_client_root() {
    let rt = runtime();
    let data = Dataset::new();
    let expected = data.original(&rt);
    let root = Scratch::new();
    let got = api(&rt, &root.0, Some(&data.node));
    root.untouched();
    assert_eq!(got.unwrap(), expected);
}
fn failed_owner(response: Response, reason: Option<&str>) {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, response, json!([]));
    let got = api(&rt, &root.0, None);
    root.untouched();
    let why = got.expect_err("a delivered request must never be replayed");
    if let Some(reason) = reason {
        assert!(why.contains(reason), "{why}");
    }
    assert_eq!(owner.requests().len(), 1);
}
#[test]
fn a_refused_board_keeps_the_original_reason_without_local_adoption() {
    failed_owner(Response::Refused, Some("original-quota-owner-refusal"));
}
#[test]
fn a_lost_reply_never_replays_adoption_or_opens_another_node() {
    failed_owner(Response::Lost, None);
}
#[test]
fn an_unexpected_reply_never_replays_adoption_or_opens_another_node() {
    failed_owner(Response::Unexpected, None);
}
#[test]
fn an_oversized_reply_is_explicit_without_local_adoption_replay() {
    failed_owner(Response::Large, None);
}
#[test]
fn malformed_owner_metadata_does_not_authorize_another_identity() {
    let rt = runtime();
    for bytes in [b"{".as_slice(), b"[]".as_slice()] {
        let root = Scratch::new();
        fs::write(root.0.join(".khor/endpoint.json"), bytes).unwrap();
        let got = api(&rt, &root.0, None);
        root.untouched();
        assert!(got.is_err());
    }
}
#[test]
fn a_closed_advertised_owner_does_not_authorize_another_identity() {
    let rt = runtime();
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, Response::Rows, json!([]));
    drop(owner);
    let got = api(&rt, &root.0, None);
    root.untouched();
    assert!(got.is_err());
}
#[test]
fn invalid_cli_arguments_and_why_do_not_request_a_board_or_initialize() {
    let root = Scratch::new();
    let owner = Owner::new(&root, 2, true, Response::Rows, json!([]));
    assert_ne!(cli(&root.0, &["--unknown"]).exit_code, 0);
    root.untouched();
    let why = cli(&root.0, &["--why"]);
    assert_eq!(why.exit_code, 0, "{:?}", why.error);
    root.untouched();
    assert!(owner.requests().is_empty());
}
