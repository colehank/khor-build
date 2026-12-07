//! Real supplied owners: receipts and file effects must belong to the same Node.
#![cfg(target_os = "linux")]
use khor_node::{Node, console_receipts as receipts};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-console-owner-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join(".khor")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(p.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            p.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(p)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("CONSOLE_OWNER {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained console owner fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
struct Served {
    root: Scratch,
    node: Arc<Node>,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        let node = Node::open_hosting(root.0.clone(), "console-actual-owner", false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let path = root.0.join(".khor/endpoint.json");
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(bytes) = fs::read(&path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        fs::remove_file(path).unwrap();
        Self {
            root,
            node,
            endpoint,
            server: Some(server),
        }
    }
    fn close(&mut self, rt: &tokio::runtime::Runtime) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        assert_eq!(
            rt.block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        rt.block_on(self.server.take().unwrap()).unwrap().unwrap();
    }
}
fn fence(root: &Scratch) -> fs::File {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    file.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    file
}
fn invoke(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    line: &str,
    token: &str,
) -> Result<String, String> {
    let raw = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        node,
        "console_run",
        json!({"line":line,"token":token}),
    )?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}
fn finished(root: &std::path::Path, id: &str) -> Option<receipts::Stored> {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(stored) = receipts::read(root, id) {
            if stored.record.status != "running" {
                return Some(stored);
            }
        }
        if Instant::now() >= by {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn supplied(same_root: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let caller = Scratch::new();
    let root = if same_root { &served.root } else { &caller };
    let identity = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let held = fence(&served.root);
    let file = served.root.0.join("one actual effect 中🙂.txt");
    let line = format!("/touch '{}'", file.display());
    let token = if same_root {
        "console-same-owner-1234"
    } else {
        "console-other-owner-1234"
    };
    let expected_id = format!("cmd-{}-{token}", &served.node.device_str()[..16]);
    let reply = invoke(&rt, root, Some(&served.node), &line, token);
    let actual = reply
        .as_ref()
        .ok()
        .and_then(|id| finished(&served.root.0, id));
    // Also observe a legacy executor that wrote its receipt under the caller.
    let misplaced = if !same_root {
        reply.as_ref().ok().and_then(|id| finished(&caller.0, id))
    } else {
        None
    };
    let actual_done = actual
        .as_ref()
        .is_some_and(|v| v.record.status == "done" && v.record.owner == served.node.device_str());
    let actual_effect = file.is_file();
    let matched = reply.as_ref().is_ok_and(|id| id == &expected_id) && actual_done && actual_effect;
    let endpoint_absent = !served.root.0.join(".khor/endpoint.json").exists();
    let identity_kept = fs::read(served.root.0.join(".khor/identity.key")).unwrap() == identity;
    let no_caller_identity = !caller.0.join(".khor/identity.key").exists();
    let mut retry_same = false;
    let mut final_receipt_kept = false;
    let mut conflict_refused = false;
    let mut effect_kept = false;
    let mut one_public_receipt = false;
    if matched {
        let before = fs::read(receipts::path(&served.root.0, &expected_id)).unwrap();
        fs::write(&file, b"already ran once").unwrap();
        retry_same =
            invoke(&rt, root, Some(&served.node), &line, token).as_ref() == Ok(&expected_id);
        final_receipt_kept =
            fs::read(receipts::path(&served.root.0, &expected_id)).unwrap() == before;
        conflict_refused = invoke(&rt, root, Some(&served.node), "/version", token).is_err();
        effect_kept = fs::read(&file).unwrap() == b"already ran once";
        one_public_receipt = served
            .node
            .log(khor_node::wide::BROADCAST)
            .unwrap()
            .messages
            .iter()
            .filter(|m| m.id == expected_id)
            .count()
            == 1;
    }
    served.root.observe(json!({"sameRoot":same_root,"actualServeReady":true,"actualNodeNonhosting":!served.node.hosts(),"constructorFenceProved":true,"endpointAbsent":endpoint_absent,"identityKept":identity_kept,"noCallerIdentity":no_caller_identity,"reply":reply,"expectedId":expected_id,"actualReceipt":actual.as_ref().map(|v|&v.record),"callerReceipt":misplaced.as_ref().map(|v|&v.record),"actualEffect":actual_effect,"matched":matched,"retrySame":retry_same,"finalReceiptKept":final_receipt_kept,"conflictRefused":conflict_refused,"effectKept":effect_kept,"onePublicReceipt":one_public_receipt}));
    drop(held);
    served.close(&rt);
    assert!(
        matched
            && endpoint_absent
            && identity_kept
            && no_caller_identity
            && retry_same
            && final_receipt_kept
            && conflict_refused
            && effect_kept
            && one_public_receipt
    );
}
#[test]
fn original_api_uses_its_actual_owner_for_receipts_and_a_real_file_effect_under_fence() {
    supplied(true)
}
#[test]
fn original_api_keeps_execution_and_private_receipts_off_a_different_caller_root() {
    supplied(false)
}
#[test]
fn an_ended_actual_owner_does_not_claim_or_execute_a_new_submission() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    served.close(&rt);
    let file = served.root.0.join("must never be created.txt");
    let token = "console-ended-owner-1234";
    let line = format!("/touch '{}'", file.display());
    let expected_refusal = served.node.require_serving().unwrap_err();
    let reply = invoke(&rt, &served.root, Some(&served.node), &line, token);
    let prior = reply
        .as_ref()
        .ok()
        .and_then(|id| finished(&served.root.0, id));
    let refused = reply.as_ref().err() == Some(&expected_refusal);
    let no_effect = !file.exists();
    let no_receipt = !served.root.0.join(".khor/console").exists();
    served.root.observe(json!({"endedOwner":true,"actualNodeNonhosting":!served.node.hosts(),"reply":reply,"record":prior.as_ref().map(|v|&v.record),"refused":refused,"noEffect":no_effect,"noReceipt":no_receipt}));
    assert!(refused && no_effect && no_receipt);
}
#[test]
fn malformed_submissions_stay_node_free_and_explicit_root_keeps_its_original_receipt() {
    let rt = runtime();
    let root = Scratch::new();
    let bad_token = invoke(&rt, &root, None, "/version", "short");
    let bad_word = invoke(
        &rt,
        &root,
        None,
        "/not-a-real-verb",
        "console-invalid-word-1234",
    );
    let no_identity_before = !root.0.join(".khor/identity.key").exists();
    let id =
        khor_gui_core::console::run(&root.0, "/version", "console-legacy-root-1234", None).unwrap();
    let stored = finished(&root.0, &id).unwrap();
    let retry =
        khor_gui_core::console::run(&root.0, "/version", "console-legacy-root-1234", None).unwrap();
    let matched = bad_token.is_err()
        && bad_word.is_err()
        && no_identity_before
        && stored.record.status == "done"
        && retry == id;
    root.observe(json!({"legacyPositive":true,"badToken":bad_token,"badWord":bad_word,"invalidRequestsDidNotCreateIdentity":no_identity_before,"receipt":stored.record,"sameRetry":retry==id,"matched":matched}));
    assert!(matched);
}

#[test]
fn foreground_owned_private_receipts_keep_input_local_and_starting_stopped_do_no_work() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let held = fence(&served.root);
    let (client, startup) = khor_gui_core::client::Client::starting(served.root.0.clone());
    let starting = rt.block_on(client.console_run(
        "/version",
        "console-starting-no-work-1234",
        None,
        khor_node::wide::BROADCAST,
    ));
    assert_eq!(
        starting.as_ref().err().map(String::as_str),
        Some(khor_catalog::msg::app_node_starting())
    );
    assert!(!served.root.0.join(".khor/console").exists());
    startup.ready(&served.node).unwrap();
    let token = "console-private-owner-1234";
    let id = rt
        .block_on(client.console_run(
            "/lock pin",
            token,
            Some("472819\n"),
            khor_node::wide::BROADCAST,
        ))
        .unwrap();
    let stored = finished(&served.root.0, &id).unwrap();
    assert!(stored.private);
    assert_eq!(stored.record.status, "done", "{:?}", stored.record.error);
    let log = served.node.log(khor_node::wide::BROADCAST).unwrap();
    let public = log
        .messages
        .iter()
        .find(|m| m.id == id)
        .unwrap()
        .command
        .as_ref()
        .unwrap();
    let redacted = public.line == "/lock …"
        && public.stdout == khor_catalog::msg::console_private()
        && !serde_json::to_string(public).unwrap().contains("472819");
    assert!(redacted);
    let retry = rt
        .block_on(client.console_run(
            "/lock pin",
            token,
            Some("472819\n"),
            khor_node::wide::BROADCAST,
        ))
        .unwrap();
    assert_eq!(retry, id);
    startup.finished(Ok(()));
    let stopped = rt.block_on(client.console_run(
        "/version",
        "console-stopped-no-work-1234",
        None,
        khor_node::wide::BROADCAST,
    ));
    assert_eq!(
        stopped.as_ref().err().map(String::as_str),
        Some(khor_catalog::msg::app_node_stopped())
    );
    served.root.observe(json!({"foregroundOwned":true,"constructorFenceProved":true,"endpointAbsent":!served.root.0.join(".khor/endpoint.json").exists(),"actualPrivateReceiptDone":stored.record.status=="done","publicRedacted":redacted,"sameRetry":retry==id,"starting":starting,"stopped":stopped}));
    drop(held);
    served.close(&rt);
    drop(log);
    drop(stored);
    let weak = Arc::downgrade(&served.node);
    drop(served);
    let by = Instant::now() + Duration::from_secs(4);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "Client or completed work retained the owner"
    );
    drop(client);
}

#[test]
fn command_engine_uses_the_actual_owner_then_restores_the_standalone_request_scope() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let legacy = Scratch::new();
    let held = fence(&served.root);
    let actual =
        khor_commands::execute_with_on(served.node.clone(), &["devices".into()], None, None);
    assert_eq!(actual.exit_code, 0, "{:?}", actual.error);
    assert!(actual.stdout.contains(served.node.name()));
    let id = khor_commands::execute_with_on(served.node.clone(), &["id".into()], None, None);
    assert_eq!(id.exit_code, 0, "{:?}", id.error);
    assert!(id.stdout.contains(served.node.device_str()));
    let cold = khor_commands::execute(&legacy.0, &["devices".into()], None);
    let cold_identity = legacy.0.join(".khor/identity.key").is_file();
    assert_eq!(cold.exit_code, 0, "{:?}", cold.error);
    assert!(cold_identity && !cold.stdout.contains(served.node.name()));
    legacy.observe(json!({"executionScopeRestored":true,"actualDevices":actual,"actualIdSucceeded":id.exit_code==0,"explicitRootStandalone":cold,"standaloneCreatedItsOwnIdentity":cold_identity,"actualConstructorFenceProved":true}));
    drop(held);
    served.close(&rt);
    let weak = Arc::downgrade(&served.node);
    drop(served);
    let by = Instant::now() + Duration::from_secs(4);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        weak.upgrade().is_none(),
        "execution request context retained the owner"
    );
}
