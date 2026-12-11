//! Workspace and recent-list queries reuse the owner before local initialization.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::{Node, PlaceKind};
use serde_json::{Value, json};

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("khor-place-reads-{tag}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&root, &root.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            root.join(".khor/relays.json"),
            json!({"relays":["http://127.0.0.1:9"],"only_mine":true}).to_string(),
        )
        .unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
fn seed(root: &Scratch) -> (Node, String, String) {
    let node = Node::open_as(root.0.clone(), "places").unwrap();
    let id = node.device_str().to_owned();
    let path = root.0.join("workspace");
    fs::create_dir(&path).unwrap();
    let path = fs::canonicalize(path).unwrap().to_str().unwrap().to_owned();
    node.ws_pin(&id, &path, true).unwrap();
    node.recent_visit_from(
        PlaceKind::Dir,
        node.name(),
        &path,
        Some("shell/place-fixture"),
    )
    .unwrap();
    (node, id, path)
}
fn gate(root: &Scratch, rt: &tokio::runtime::Runtime) -> fs::File {
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                match gate.try_lock() {
                    Ok(()) => break,
                    Err(std::fs::TryLockError::WouldBlock) => {
                        tokio::time::sleep(Duration::from_millis(25)).await
                    }
                    Err(error) => panic!("cannot hold initialization gate: {error}"),
                }
            }
        })
        .await
    })
    .expect("startup releases the initialization gate");
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn args(command: &str) -> Value {
    if command == "recents" {
        json!({"kind":"dir","limit":10})
    } else {
        json!({})
    }
}
fn check_rows(reply: &str, command: &str, id: &str, path: &str) {
    let rows: Value = serde_json::from_str(reply).unwrap();
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["device"] == id)
        .unwrap();
    if command == "workspaces" {
        assert_eq!(row["path"], path);
        assert_eq!(row["pinned"], true);
        for name in [
            "branch",
            "changed",
            "changed_capped",
            "changed_ms",
            "git",
            "newest",
        ] {
            assert!(
                row.get(name).is_some(),
                "the workspace response keeps {name}"
            );
        }
    } else {
        assert_eq!(row["place"], path);
        assert_eq!(row["session"], "shell/place-fixture");
        assert!(row["at_ms"].as_i64().unwrap() > 0);
    }
}
fn check_in_process(command: &str) {
    let root = Scratch::new(command);
    let rt = runtime();
    let (node, id, path) = seed(&root);
    let node = Arc::new(node);
    let gate = gate(&root, &rt);
    let reply =
        khor_gui_core::api::answer_on(rt.handle(), &root.0, Some(&node), command, args(command))
            .expect("an in-process place query uses the existing resident");
    check_rows(&reply, command, &id, &path);
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}
#[test]
fn workspace_api_uses_the_existing_node_without_a_client_endpoint() {
    check_in_process("workspaces");
}
#[test]
fn recent_api_uses_the_existing_node_without_a_client_endpoint() {
    check_in_process("recents");
}
#[test]
fn desktop_place_queries_use_local_ipc_while_initialization_is_locked() {
    let root = Scratch::new("ipc");
    let rt = runtime();
    let (node, id, path) = seed(&root);
    let resident = rt.spawn(async move { node.serve().await });
    let endpoint = root.0.join(".khor/endpoint.json");
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            while !endpoint.exists() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
    })
    .expect("the real resident publishes local IPC");
    let original = fs::read(&endpoint).unwrap();
    let gate = gate(&root, &rt);
    let replies: Vec<_> = ["workspaces", "recents"]
        .into_iter()
        .map(|command| {
            (
                command,
                khor_gui_core::api::answer(&rt, &root.0, command, &args(command)),
            )
        })
        .collect();
    let final_endpoint = fs::read(&endpoint).unwrap();
    drop(gate);
    resident.abort();
    let _ = rt.block_on(resident);
    for (command, reply) in replies {
        check_rows(
            &reply.expect("a desktop place query reaches its owner before initialization"),
            command,
            &id,
            &path,
        );
    }
    assert_eq!(final_endpoint, original);
}
#[test]
fn an_advertised_place_reader_that_cannot_reply_never_opens_another_node() {
    for command in ["workspaces", "recents"] {
        let root = Scratch::new(&format!("unanswered-{command}"));
        fs::write(
            root.0.join(".khor/endpoint.json"),
            json!({
                "id":"fixture", "addrs":[], "pid":std::process::id(),
                "ipc_port":0, "ipc_cookie":"place-cookie", "face_read_version":6
            })
            .to_string(),
        )
        .unwrap();
        let mut before: Vec<_> = fs::read_dir(root.0.join(".khor"))
            .unwrap()
            .map(|row| row.unwrap().file_name())
            .collect();
        let rt = runtime();
        assert!(
            khor_gui_core::api::answer(&rt, &root.0, command, &args(command)).is_err(),
            "an advertised place-reader failure never becomes a standalone read"
        );
        let mut after: Vec<_> = fs::read_dir(root.0.join(".khor"))
            .unwrap()
            .map(|row| row.unwrap().file_name())
            .collect();
        before.sort();
        after.sort();
        assert_eq!(
            after, before,
            "a failed place query never initializes identity or trust"
        );
    }
}
#[test]
fn root_only_place_queries_keep_the_existing_list_shapes() {
    let root = Scratch::new("standalone");
    let rt = runtime();
    let (node, id, path) = seed(&root);
    drop(node);
    for command in ["workspaces", "recents"] {
        let reply = khor_gui_core::api::answer(&rt, &root.0, command, &args(command)).unwrap();
        check_rows(&reply, command, &id, &path);
    }
    assert!(!root.0.join(".khor/endpoint.json").exists());
}

fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
    args: Value,
) -> Result<String, String> {
    match node {
        Some(node) => {
            khor_gui_core::api::answer_on(rt.handle(), &root.0, Some(node), command, args)
        }
        None => khor_gui_core::api::answer(rt, &root.0, command, &args),
    }
}

fn exercise_writes(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    id: &str,
) {
    let directory = root.0.join("added-workspace");
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("kept"), b"keep this file").unwrap();
    let path = fs::canonicalize(&directory)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let call = |command, args| answer(rt, root, node, command, args);
    let rows =
        || -> Vec<Value> { serde_json::from_str(&call("workspaces", json!({})).unwrap()).unwrap() };
    assert_eq!(
        call("ws_add", json!({"path":path})).expect("workspace add reaches the existing owner"),
        "null"
    );
    assert!(
        rows()
            .iter()
            .any(|row| row["path"] == path && row["pinned"] == false)
    );
    call("ws_pin", json!({"device":id,"path":path,"on":true})).unwrap();
    call("ws_add", json!({"path":path})).unwrap();
    assert!(
        rows()
            .iter()
            .any(|row| row["path"] == path && row["pinned"] == true),
        "adding again preserves the pin"
    );
    call("ws_pin", json!({"device":id,"path":path,"on":false})).unwrap();
    assert!(
        rows()
            .iter()
            .any(|row| row["path"] == path && row["pinned"] == false)
    );
    call("ws_rm", json!({"device":id,"path":path})).unwrap();
    assert!(!rows().iter().any(|row| row["path"] == path));
    assert_eq!(fs::read(directory.join("kept")).unwrap(), b"keep this file");
    assert!(call("ws_add", json!({"path":directory.join("kept")})).is_err());
    assert!(call("ws_add", json!({"path":"relative"})).is_err());
    let page = "https://example.test/place-edit";
    let recents = || -> Vec<Value> {
        serde_json::from_str(&call("recents", json!({"kind":"page","limit":10})).unwrap()).unwrap()
    };
    call(
        "recent_visit",
        json!({"kind":"page","machine":"places","place":page,"session":"shell/edit-origin"}),
    )
    .expect("recent visit reaches the existing owner");
    let recent = recents();
    let row = recent.iter().find(|row| row["place"] == page).unwrap();
    assert_eq!(row["device"], id);
    assert_eq!(row["session"], "shell/edit-origin");
    call(
        "forget_recent",
        json!({"kind":"page","machine":"places","place":page}),
    )
    .unwrap();
    assert!(!recents().iter().any(|row| row["place"] == page));
    call(
        "recent_visit",
        json!({"kind":"page","machine":"places","place":page}),
    )
    .unwrap();
    assert!(recents().iter().any(|row| row["place"] == page));
    call(
        "forget_recent",
        json!({"kind":"page","device":id,"place":page}),
    )
    .unwrap();
    assert!(!recents().iter().any(|row| row["place"] == page));
    assert!(
        call(
            "recent_visit",
            json!({"kind":"unknown","machine":"places","place":page})
        )
        .is_err()
    );
    assert!(
        call(
            "recent_visit",
            json!({"kind":"dir","machine":"places","place":"relative"})
        )
        .is_err()
    );
    call("ws_rm", json!({"device":"12".repeat(32),"path":path})).unwrap();
    call(
        "forget_recent",
        json!({"kind":"page","device":"12".repeat(32),"place":page}),
    )
    .unwrap();
}

#[test]
fn in_process_place_writes_use_the_existing_owner_and_keep_their_semantics() {
    let root = Scratch::new("in-process-writes");
    let rt = runtime();
    let (node, id, _) = seed(&root);
    let node = Arc::new(node);
    let gate = gate(&root, &rt);
    exercise_writes(&rt, &root, Some(&node), &id);
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}

#[test]
fn desktop_place_writes_reach_the_resident_and_wake_its_readers() {
    let root = Scratch::new("ipc-writes");
    let rt = runtime();
    let (node, id, _) = seed(&root);
    let resident = rt.spawn(async move { node.serve().await });
    let endpoint = root.0.join(".khor/endpoint.json");
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            while !endpoint.exists() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
    })
    .unwrap();
    let original = fs::read(&endpoint).unwrap();
    let gate = gate(&root, &rt);
    let mode = khor_node::list::Arrange::Recent;
    let first = rt
        .block_on(khor_node::face_reads::sessions_next(&root.0, mode, None))
        .unwrap()
        .unwrap();
    let observed_root = root.0.clone();
    let cursor = first.cursor.clone();
    let updates = rt.spawn(async move {
        khor_node::face_reads::sessions_next(&observed_root, mode, Some(cursor)).await
    });
    rt.block_on(async { tokio::time::sleep(Duration::from_millis(50)).await });
    assert!(
        !updates.is_finished(),
        "a current reader waits before an edit"
    );
    exercise_writes(&rt, &root, None, &id);
    let update = rt
        .block_on(async { tokio::time::timeout(Duration::from_secs(2), updates).await })
        .expect("the resident edit wakes its readers")
        .unwrap()
        .unwrap()
        .unwrap();
    assert_ne!(update.cursor, first.cursor);
    assert_eq!(fs::read(&endpoint).unwrap(), original);
    drop(gate);
    resident.abort();
    let _ = rt.block_on(resident);
}

#[test]
fn a_failed_advertised_place_writer_never_initializes_another_node() {
    let root = Scratch::new("unanswered-writer");
    let rt = runtime();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":"fixture", "addrs":[], "pid":std::process::id(),
            "ipc_port":0, "ipc_cookie":"place-cookie", "face_place_edits":true
        })
        .to_string(),
    )
    .unwrap();
    let snapshot = || {
        let mut entries: Vec<_> = fs::read_dir(root.0.join(".khor"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        entries
    };
    let before = snapshot();
    assert!(
        answer(
            &rt,
            &root,
            None,
            "ws_rm",
            json!({"device":"12".repeat(32),"path":root.0.join("kept")})
        )
        .is_err(),
        "an unanswered advertised write is never replayed locally"
    );
    assert_eq!(
        snapshot(),
        before,
        "failure cannot initialize identity or trust"
    );
}

#[test]
fn standalone_place_writes_keep_the_existing_list_and_directory_behavior() {
    let root = Scratch::new("standalone-writes");
    let rt = runtime();
    let (node, id, _) = seed(&root);
    drop(node);
    exercise_writes(&rt, &root, None, &id);
}

#[test]
fn a_resident_without_place_write_capability_never_receives_a_new_edit() {
    let root = Scratch::new("legacy-writer");
    let rt = runtime();
    let (node, id, path) = seed(&root);
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":id, "addrs":[], "pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(), "ipc_cookie":"old-cookie",
            "face_session_edits":true, "face_device_edits":true
        })
        .to_string(),
    )
    .unwrap();
    answer(
        &rt,
        &root,
        None,
        "ws_pin",
        json!({"device":id,"path":path,"on":false}),
    )
    .unwrap();
    assert!(
        !node
            .workspaces()
            .unwrap()
            .into_iter()
            .find(|row| row.path == path)
            .unwrap()
            .pinned
    );
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), listener.accept()).await
        })
        .is_err(),
        "no unsupported operation reaches the old endpoint"
    );
}

fn dated_file(path: &str) -> i64 {
    let file = fs::File::create(std::path::Path::new(path).join("dated-file")).unwrap();
    let seconds = 1_690_000_123;
    file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
    (seconds * 1000) as i64
}

#[test]
fn in_process_touched_uses_the_existing_node_with_no_local_endpoint() {
    let root = Scratch::new("in-process-touched");
    let rt = runtime();
    let (node, _, path) = seed(&root);
    let expected = dated_file(&path);
    let node = Arc::new(node);
    let gate = gate(&root, &rt);
    let reply = answer(&rt, &root, Some(&node), "touched", json!({"path":path}))
        .expect("an in-process timestamp query reuses the existing node");
    assert_eq!(serde_json::from_str::<i64>(&reply).unwrap(), expected);
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}

#[test]
fn desktop_touched_reaches_its_owner_before_local_initialization() {
    let root = Scratch::new("ipc-touched");
    let rt = runtime();
    let (node, _, path) = seed(&root);
    let expected = dated_file(&path);
    let resident = rt.spawn(async move { node.serve().await });
    let endpoint = root.0.join(".khor/endpoint.json");
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), async {
            while !endpoint.exists() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
    })
    .unwrap();
    let original = fs::read(&endpoint).unwrap();
    let gate = gate(&root, &rt);
    let reply = answer(&rt, &root, None, "touched", json!({"path":path}));
    assert_eq!(fs::read(&endpoint).unwrap(), original);
    drop(gate);
    resident.abort();
    let _ = rt.block_on(resident);
    assert_eq!(
        serde_json::from_str::<i64>(
            &reply.expect("a desktop timestamp query reaches the owner before initialization")
        )
        .unwrap(),
        expected
    );
}

#[test]
fn a_failed_timestamp_reader_never_initializes_identity_or_trust() {
    let root = Scratch::new("unanswered-touched");
    let rt = runtime();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        json!({
            "id":"fixture", "addrs":[], "pid":std::process::id(),
            "ipc_port":0, "ipc_cookie":"timestamp-cookie"
        })
        .to_string(),
    )
    .unwrap();
    let snapshot = || {
        let mut entries: Vec<_> = fs::read_dir(root.0.join(".khor"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        entries
    };
    let original = snapshot();
    assert!(answer(&rt, &root, None, "touched", json!({"path":root.0})).is_err());
    assert_eq!(
        snapshot(),
        original,
        "an unanswered timestamp query never initializes identity or trust"
    );
}

#[test]
fn standalone_timestamps_keep_milliseconds_empty_directories_and_device_refusals() {
    let root = Scratch::new("standalone-touched");
    let rt = runtime();
    let (node, _, path) = seed(&root);
    drop(node);
    let query = |args| answer(&rt, &root, None, "touched", args);
    assert_eq!(query(json!({"path":path})).unwrap(), "0");
    let expected = dated_file(&path);
    assert_eq!(
        serde_json::from_str::<i64>(&query(json!({"path":path})).unwrap()).unwrap(),
        expected
    );
    assert!(query(json!({"machine":"never-paired","path":path})).is_err());
}
