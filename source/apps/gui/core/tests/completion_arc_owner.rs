//! The original console API must read its supplied owner, including under a constructor fence.
#![cfg(target_os = "linux")]
use khor_node::Node;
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
        let path = std::env::temp_dir().join(format!(
            "khor-completion-arc-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join(".khor")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(path.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            path.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
        Self(path)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("COMPLETION_ARC_OWNER {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained completion Arc fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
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
struct Served {
    root: Scratch,
    node: Arc<Node>,
    session: String,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime) -> Self {
        let root = Scratch::new();
        let seed = Node::open_hosting(root.0.clone(), "completion-actual", true).unwrap();
        let session = seed
            .open_ephemeral(khor_core::kind::SHELL, "Completion 中🙂")
            .unwrap()
            .0;
        let identity = fs::read(root.0.join(".khor/identity.key")).unwrap();
        drop(seed);
        let node = Node::open_hosting(root.0.clone(), "completion-actual", false).unwrap();
        assert!(!node.hosts());
        assert_eq!(
            fs::read(root.0.join(".khor/identity.key")).unwrap(),
            identity
        );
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
            assert!(Instant::now() < by, "final owner publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        fs::remove_file(path).unwrap();
        Self {
            root,
            node,
            session,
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
fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    line: &str,
) -> Result<Value, String> {
    let text = khor_gui_core::api::answer_on(
        rt.handle(),
        &root.0,
        node,
        "console_complete",
        json!({"line":line,"caret":line.encode_utf16().count()}),
    )?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}
fn metadata(sessions: bool) {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let caller = Scratch::new();
    let original_devices: Vec<_> = served
        .node
        .devices()
        .unwrap()
        .into_iter()
        .map(|d| (d.name, d.id))
        .collect();
    let original_sessions: Vec<_> = served
        .node
        .sessions()
        .unwrap()
        .into_iter()
        .map(|v| (v.session.id.0, v.session.title))
        .collect();
    assert!(
        original_devices
            .iter()
            .any(|(name, _)| name == served.node.name())
    );
    assert!(
        original_sessions
            .iter()
            .any(|(id, title)| id == &served.session && title == "Completion 中🙂")
    );
    let gate = fence(&served.root);
    let identity = fs::read(served.root.0.join(".khor/identity.key")).unwrap();
    let line = if sessions {
        format!("/attach {}", served.session)
    } else {
        "/ls completion-act".into()
    };
    let reply = answer(&rt, &caller, Some(&served.node), &line);
    let expected = if sessions {
        served.session.as_str()
    } else {
        served.node.name()
    };
    let kind = if sessions { "session" } else { "machine" };
    let matched = reply.as_ref().is_ok_and(|v| {
        v["choices"].as_array().unwrap().iter().any(|c| {
            c["kind"] == kind
                && c["value"] == expected
                && (!sessions || c["detail"] == "Completion 中🙂")
        })
    });
    let no_caller_identity = !caller.0.join(".khor/identity.key").exists();
    let identity_kept = fs::read(served.root.0.join(".khor/identity.key")).unwrap() == identity;
    caller.observe(json!({"sessions":sessions,"actualServeReady":true,"constructorFenceProved":true,"endpointRemoved":true,"actualNodeNonhosting":!served.node.hosts(),"differentCallerRoot":true,"originalDeviceRows":original_devices,"originalSessionRows":original_sessions,"expected":expected,"reply":reply,"matched":matched,"noCallerIdentity":no_caller_identity,"identityKept":identity_kept}));
    drop(gate);
    served.close(&rt);
    assert!(matched && no_caller_identity && identity_kept);
}
#[test]
fn supplied_api_machine_completion_uses_the_actual_arc_without_caller_identity() {
    metadata(false)
}
#[test]
fn supplied_api_session_completion_uses_the_actual_arc_and_original_title() {
    metadata(true)
}
#[test]
fn supplied_api_directory_completion_keeps_quotes_utf16_and_bytes_under_constructor_fence() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let gate = fence(&served.root);
    let files = served.root.0.join("资料🙂");
    fs::create_dir(&files).unwrap();
    fs::create_dir(files.join("目录 with space")).unwrap();
    fs::write(files.join("目录.txt"), "unchanged 中🙂").unwrap();
    let files = files.canonicalize().unwrap();
    let line = format!("/ls {} \"{}/目录", served.node.name(), files.display());
    let reply = answer(&rt, &served.root, Some(&served.node), &line);
    let prefix = format!("/ls {} ", served.node.name());
    let matched = reply.as_ref().is_ok_and(|v| {
        let choices = v["choices"].as_array().unwrap();
        v["start"] == prefix.encode_utf16().count()
            && v["end"] == line.encode_utf16().count()
            && choices.iter().all(|c| c["kind"] != "file")
            && choices.iter().any(|c| {
                c["kind"] == "directory"
                    && c["value"] == format!("\"{}/目录 with space/\"", files.display())
            })
    });
    let original_kept = fs::read_to_string(files.join("目录.txt")).unwrap() == "unchanged 中🙂";
    served.root.observe(json!({"actualServeReady":true,"constructorFenceProved":true,"endpointRemoved":true,"actualNodeNonhosting":!served.node.hosts(),"line":line,"reply":reply,"matched":matched,"originalBytesKept":original_kept}));
    drop(gate);
    served.close(&rt);
    assert!(matched && original_kept);
}
#[test]
fn pure_catalog_and_literal_completion_keep_the_original_no_identity_behavior() {
    let rt = runtime();
    let caller = Scratch::new();
    let commands = answer(&rt, &caller, None, "/dev").unwrap();
    let literals = answer(&rt, &caller, None, "/devices --r").unwrap();
    let matched = commands["choices"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["value"] == "/devices")
        && literals["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["value"] == "--roads");
    let no_identity = !caller.0.join(".khor/identity.key").exists();
    caller.observe(
        json!({"commands":commands,"literals":literals,"matched":matched,"noIdentity":no_identity}),
    );
    assert!(matched && no_identity);
}

#[test]
fn foreground_completion_borrows_ready_arc_refuses_after_stop_and_releases_it() {
    let rt = runtime();
    let mut served = Served::start(&rt);
    let caller = Scratch::new();
    let (_wrong_client, wrong_startup) = khor_gui_core::client::Client::starting(caller.0.clone());
    assert_eq!(
        wrong_startup.ready(&served.node).err().as_deref(),
        Some(khor_catalog::msg::app_node_wrong_root())
    );
    let (client, startup) = khor_gui_core::client::Client::starting(served.root.0.clone());
    startup.ready(&served.node).unwrap();
    let gate = fence(&served.root);
    let files = served.root.0.join("completion drop target");
    fs::create_dir(&files).unwrap();
    fs::create_dir(files.join("dir with space")).unwrap();
    let line = format!(
        "/drop --to {} --into \"{}/dir",
        served.session,
        files.canonicalize().unwrap().display()
    );
    let paths = rt
        .block_on(client.console_complete(&line, line.encode_utf16().count()))
        .unwrap();
    assert!(
        paths
            .choices
            .iter()
            .any(|c| c.kind == "directory" && c.label == "dir with space/")
    );
    let line = "/ls completion-act";
    let machines = rt
        .block_on(client.console_complete(line, line.encode_utf16().count()))
        .unwrap();
    assert!(
        machines
            .choices
            .iter()
            .any(|c| c.kind == "machine" && c.value == served.node.name())
    );
    let line = format!("/attach {}", served.session);
    let sessions = rt
        .block_on(client.console_complete(&line, line.encode_utf16().count()))
        .unwrap();
    assert!(
        sessions
            .choices
            .iter()
            .any(|c| c.kind == "session" && c.value == served.session)
    );
    drop(gate);
    served.close(&rt);
    let gate = fence(&served.root);
    let mut refused = Vec::new();
    for line in [
        "/ls completion-act".to_owned(),
        format!("/attach {}", served.session),
        format!("/ls {} \"{}/dir", served.node.name(), files.display()),
    ] {
        let api = answer(&rt, &caller, Some(&served.node), &line);
        let frontend = rt.block_on(client.console_complete(&line, line.encode_utf16().count()));
        assert_eq!(
            api.as_ref().err().map(String::as_str),
            Some(khor_catalog::msg::reach_needs_serve())
        );
        assert_eq!(
            frontend.as_ref().err().map(String::as_str),
            Some(khor_catalog::msg::reach_needs_serve())
        );
        refused.push(json!({"line":line,"api":api,"frontendRefusal":frontend.err()}));
    }
    let pure = rt.block_on(client.console_complete("/dev", 4)).unwrap();
    assert!(pure.choices.iter().any(|c| c.value == "/devices"));
    assert!(!caller.0.join(".khor/identity.key").exists());
    let weak = Arc::downgrade(&served.node);
    drop(gate);
    drop(served.node);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(5));
    }
    let released = weak.upgrade().is_none();
    caller.observe(json!({"actualServeReady":true,"endpointRemoved":true,"constructorFenceProved":true,"foregroundClientRootMatchesActualNode":true,"wrongForegroundRootRefused":true,"differentCallerApiRoot":true,"actualLocalDropRoute":true,"originalPathChoices":paths,"machineChoices":machines,"sessionChoices":sessions,"endedOwnerRefusals":refused,"pureCatalogAfterStop":pure,"noCallerIdentity":true,"arcReleasedWhileClientAlive":released}));
    assert!(released);
}

#[test]
fn foreground_startup_refuses_reads_but_keeps_node_free_grammar_completion() {
    let rt = runtime();
    let root = Scratch::new();
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    let mut observations = Vec::new();
    for stopped in [false, true] {
        if stopped {
            startup.finished(Ok(()));
        }
        let expected = if stopped {
            khor_catalog::msg::app_node_stopped()
        } else {
            khor_catalog::msg::app_node_starting()
        };
        let pure = rt
            .block_on(client.console_complete("/devices --r", 12))
            .unwrap();
        assert!(pure.choices.iter().any(|c| c.value == "--roads"));
        let read = rt.block_on(client.console_complete("/ls completion-act", 18));
        assert_eq!(read.as_ref().err().map(String::as_str), Some(expected));
        observations.push(json!({"stopped":stopped,"grammar":pure,"readRefusal":read.err()}));
    }
    let no_identity = !root.0.join(".khor/identity.key").exists();
    root.observe(json!({"states":observations,"noIdentity":no_identity}));
    assert!(no_identity);
}
