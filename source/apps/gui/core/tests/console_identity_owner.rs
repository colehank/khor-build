//! These controls also compile against the frozen 22d lifecycle implementation.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Scratch, runtime};
use khor_gui_core::client::{Client, Startup};
use khor_node::{Node, console_receipts as receipts};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

struct Served<'a> {
    rt: &'a tokio::runtime::Runtime,
    root: Scratch,
    node: Arc<Node>,
    client: Client,
    _startup: Arc<Startup>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl<'a> Served<'a> {
    fn start(rt: &'a tokio::runtime::Runtime) -> Self {
        let root = Scratch::new("console-identity");
        fs::create_dir(root.0.join(".khor")).unwrap();
        let mut policy = khor_node::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.0.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        let node = Node::open_hosting(root.0.clone(), "console-identity-owner", false).unwrap();
        khor_gui_core::console::install(&node);
        let (client, startup) = Client::starting(root.0.clone());
        let startup = Arc::new(startup);
        let ready = startup.clone();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            ready.ready(node).unwrap();
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("console ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        loop {
            if fs::read(root.0.join(".khor/endpoint.json"))
                .ok()
                .is_some_and(|bytes| {
                    serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| {
                        v["console_submit"] == true && v["web"]["state"] == "disabled"
                    })
                })
            {
                break;
            }
            assert!(Instant::now() < by, "final console publication absent");
            std::thread::sleep(Duration::from_millis(5));
        }
        Self {
            rt,
            root,
            node,
            client,
            _startup: startup,
            server: Some(server),
        }
    }
    fn run(&self, client: &Client, line: &str, token: &str, input: Option<&str>) -> String {
        self.rt
            .block_on(client.console_run(line, token, input, khor_node::wide::BROADCAST))
            .unwrap()
    }
    fn close(&mut self) {
        assert_eq!(
            self.rt
                .block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        self.rt
            .block_on(self.server.take().unwrap())
            .unwrap()
            .unwrap();
    }
}
impl Drop for Served<'_> {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            let _ = self
                .rt
                .block_on(khor_node::link::stop_serving(&self.root.0));
            server.abort();
            let _ = self.rt.block_on(server);
        }
    }
}
fn finished(root: &Path, id: &str) -> receipts::Stored {
    let by = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(stored) = receipts::read(root, id) {
            if stored.record.status != "running" {
                return stored;
            }
        }
        assert!(Instant::now() < by, "console completion absent: {id}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn console_reset(external: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let prior = served.node.device_str().to_owned();
    let old_key = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let (outside, startup) = Client::starting(served.root.0.clone());
    startup.external_ready();
    let client = if external { &outside } else { &served.client };
    let line = format!("/id --reset '{}'", served.node.name());
    let token = "console-identity-reset-1234";
    let id = served.run(client, &line, token, None);
    let done = finished(&served.root.0, &id);
    assert_eq!(done.record.status, "done", "{:?}", done.record);
    assert_eq!(
        done.record.stdout,
        format!("{}\n", khor_catalog::cli::identity_reset())
    );
    assert_eq!(done.record.owner, prior);
    let current = served.client.node().unwrap().unwrap();
    assert_ne!(current.device_str(), prior);
    assert!(current.require_serving().is_ok());
    let new_key = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    assert_ne!(new_key, old_key);
    let original = fs::read(receipts::path(&served.root.0, &id)).unwrap();
    assert_eq!(served.run(client, &line, token, None), id);
    assert_eq!(
        fs::read(receipts::path(&served.root.0, &id)).unwrap(),
        original
    );
    assert_eq!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        new_key
    );
    assert_eq!(
        current
            .log(khor_node::wide::BROADCAST)
            .unwrap()
            .messages
            .iter()
            .filter(|message| message.id == id)
            .count(),
        1
    );
    served.root.observe(json!({"external":external,"old":prior,"new":current.device_str(),"record":done.record,"sameTokenDidNotRekeyAgain":true}));
    served.close();
}

#[test]
fn owned_console_reset_completes_after_new_ready_without_waiting_for_its_own_command_call() {
    console_reset(false);
}
#[test]
fn published_console_reset_keeps_its_original_claim_reply_through_the_old_service_drain() {
    console_reset(true);
}

#[test]
fn legacy_half_close_console_reset_keeps_its_original_claim_reply_and_final_result() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let endpoint: Value =
        serde_json::from_slice(&fs::read(served.root.0.join(".khor/endpoint.json")).unwrap())
            .unwrap();
    let request = khor_node::console_submit::Request {
        line: format!("/id --reset '{}'", served.node.name()),
        token: "console-legacy-reset-1234".into(),
        input: None,
        board: khor_node::wide::BROADCAST.into(),
        workdir: khor_node::console_submit::Workdir::capture(),
    };
    let reply = rt
        .block_on(khor_node::ipc::call(
            endpoint["ipc_port"].as_u64().unwrap() as u16,
            endpoint["ipc_cookie"].as_str().unwrap(),
            khor_node::ipc::Op::ConsoleSubmit { request },
        ))
        .unwrap();
    let id = match reply {
        khor_node::ipc::Reply::ConsoleSubmitted { id } => id,
        other => panic!("unexpected legacy console reply: {other:?}"),
    };
    assert_eq!(finished(&served.root.0, &id).record.status, "done");
    assert_ne!(
        served.client.node().unwrap().unwrap().device_str(),
        served.node.device_str()
    );
    served.close();
}

#[test]
fn an_existing_command_token_keeps_its_original_claim_and_result_after_an_independent_rekey() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let token = "console-before-rekey-1234";
    let id = served.run(&served.client, "/id", token, None);
    assert_eq!(finished(&served.root.0, &id).record.status, "done");
    let original = fs::read(receipts::path(&served.root.0, &id)).unwrap();
    rt.block_on(served.client.reset_identity(served.node.name()))
        .unwrap();
    assert_ne!(
        served.client.node().unwrap().unwrap().device_str(),
        served.node.device_str()
    );
    let key = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    assert_eq!(served.run(&served.client, "/id", token, None), id);
    assert_eq!(
        fs::read(receipts::path(&served.root.0, &id)).unwrap(),
        original
    );
    assert_eq!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        key
    );
    served.close();
}

fn heal(unknown_origin: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let template = served.run(
        &served.client,
        "/id",
        "console-heal-template-1234",
        Some("fixture-only-private-input"),
    );
    let mut final_answer = finished(&served.root.0, &template);
    assert_eq!(final_answer.record.status, "done");
    // Seed the exact interrupted-publication boundary: a real-shaped local
    // final receipt and an original executor's still-running public claim.
    let id = format!(
        "cmd-{}-console-heal-rekey-1234",
        &served.node.device_str()[..16]
    );
    final_answer.record.id = id.clone();
    let mut stale = receipts::public_record(&final_answer);
    stale.status = "running".into();
    stale.ended_at_ms = None;
    rt.block_on(served.client.reset_identity(served.node.name()))
        .unwrap();
    let current = served.client.node().unwrap().unwrap();
    {
        // Materialize the original executor's CRDT input directly. Do not
        // downgrade a final record or depend on a retired Node accepting work.
        let dir = khor_sync::chat::board_dir(&served.root.0, khor_node::wide::BROADCAST).unwrap();
        let gate = fs::File::options()
            .read(true)
            .write(true)
            .open(dir.join(".command-lock"))
            .unwrap();
        gate.lock().unwrap();
        let loaded =
            khor_sync::chat::open_channel(&dir, khor_sync::chat::ChatDoc::fresh_peer()).unwrap();
        loaded
            .doc
            .command(
                &khor_sync::chat::Sender {
                    id: final_answer.record.owner.clone(),
                    name: final_answer.record.owner_name.clone(),
                },
                &stale,
            )
            .unwrap();
        let mut store = loaded.store;
        store.flush(&loaded.doc).unwrap();
    }
    {
        let _lock = receipts::lock(&served.root.0, &id).unwrap();
        receipts::save(&served.root.0, &final_answer).unwrap();
    }
    assert_eq!(
        current
            .log(khor_node::wide::BROADCAST)
            .unwrap()
            .messages
            .iter()
            .find(|message| message.id == id)
            .unwrap()
            .command
            .as_ref()
            .unwrap()
            .status,
        "running"
    );
    if unknown_origin {
        let path = receipts::path(&served.root.0, &id);
        let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["origin"] = json!("cf".repeat(32));
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    }
    let before = fs::read(receipts::path(&served.root.0, &id)).unwrap();
    let key = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let log = rt
        .block_on(served.client.machine_log(khor_node::wide::BROADCAST))
        .unwrap();
    let log = serde_json::to_value(log).unwrap();
    let record = &log["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["id"] == id)
        .unwrap()["command"];
    assert_eq!(
        record["status"],
        if unknown_origin { "running" } else { "done" }
    );
    assert_eq!(record["owner"], final_answer.record.owner);
    if unknown_origin {
        assert_ne!(record["stdout"], final_answer.record.stdout);
    } else {
        assert_eq!(record["stdout"], final_answer.record.stdout);
    }
    assert_eq!(
        fs::read(receipts::path(&served.root.0, &id)).unwrap(),
        before
    );
    assert_eq!(
        fs::read(served.root.0.join(".khor/identity.key")).unwrap(),
        key
    );
    served.close();
}

#[test]
fn the_new_identity_heals_its_original_local_final_receipt_without_reexecuting_or_changing_its_owner()
 {
    heal(false);
}
#[test]
fn an_unknown_receipt_origin_cannot_expose_private_old_owner_output_or_heal_its_public_row() {
    heal(true);
}
