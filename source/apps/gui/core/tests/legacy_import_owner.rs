//! Legacy discovery and batch imports retain their semantics through one owner.
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use khor_node::Node;
use serde_json::{Value, json};

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("khor-legacy-import-{tag}-{}", std::process::id()));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&p, &p.join(".khor")] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        fs::write(
            p.join(".khor/relays.json"),
            json!({"relays":["http://127.0.0.1:9"],"only_mine":true}).to_string(),
        )
        .unwrap();
        Self(p)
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
fn seed(root: &Scratch) -> (Arc<Node>, Vec<String>) {
    use khor_sync::{
        agents::{AgentDoc, Answer, Seen, agents_dir},
        store::load_pile,
    };
    let node = Arc::new(Node::open_as(root.0.clone(), "legacy-owner").unwrap());
    node.register_agent("fixture-source", &["/unavailable/legacy-provider".into()])
        .unwrap();
    let mut loaded = load_pile::<AgentDoc>(&agents_dir(&root.0), 77).unwrap();
    loaded
        .doc
        .set_seen(
            "fixture-source",
            &Answer::Sessions {
                home: Some(node.device().0),
                rows: ["first", "second"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| Seen {
                        id: id.into(),
                        cwd: root.0.to_str().unwrap().into(),
                        title: Some("same recorded title".into()),
                        updated_at: Some(format!("2026-11-29T00:00:0{}Z", 2 - i)),
                    })
                    .collect(),
            },
        )
        .unwrap();
    loaded.store.flush(&loaded.doc).unwrap();
    drop(loaded);
    let rows: Vec<_> = node
        .import_candidates()
        .unwrap()
        .into_iter()
        .filter(|r| r.agent.as_deref() == Some("fixture-source"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].at_ms > rows[1].at_ms);
    let ids = rows.into_iter().map(|r| r.id).collect();
    (node, ids)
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
    .expect("startup releases the gate");
    assert!(Node::try_open(root.0.clone()).is_err());
    gate
}
fn answer(
    rt: &tokio::runtime::Runtime,
    root: &Scratch,
    node: Option<&Arc<Node>>,
    command: &str,
    ids: &[String],
) -> Result<Value, String> {
    let reply =
        khor_gui_core::api::answer_on(rt.handle(), &root.0, node, command, json!({"ids":ids}))?;
    serde_json::from_str(&reply).map_err(|e| e.to_string())
}
fn check_read(value: Value, node: &Node, ids: &[String]) {
    let rows: Vec<_> = value
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["agent"] == "fixture-source")
        .collect();
    assert_eq!(
        rows.iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ids
    );
    for row in rows {
        assert_eq!(row["machine"], node.name());
        assert_eq!(row["device"], node.device_str());
        assert_eq!(row["form"], "observe");
        assert_eq!(row["title"], "same recorded title");
        assert_eq!(row["place"], node.root().to_str().unwrap());
        assert_eq!(row["command"], Value::Null);
        assert!(row["at_ms"].as_i64().unwrap() > 0);
    }
}
fn check_write(value: Value, node: &Node, original: &[String]) {
    let ids: Vec<String> = serde_json::from_value(value).unwrap();
    assert_eq!(ids.len(), original.len());
    assert_ne!(ids[0], original[0]);
    let rows = node.sessions().unwrap();
    for id in &ids {
        let row = &rows.iter().find(|r| r.session.id.0 == *id).unwrap().session;
        assert_eq!(row.kind.0, "observe");
        assert!(!row.can_control && !row.term);
    }
    assert!(
        node.import_candidates()
            .unwrap()
            .iter()
            .all(|r| !original.contains(&r.id))
    );
}
fn in_process(command: &str) {
    let root = Scratch::new(command);
    let rt = runtime();
    let (node, ids) = seed(&root);
    let gate = gate(&root, &rt);
    let value = answer(&rt, &root, Some(&node), command, &ids)
        .expect("an in-process legacy import uses its existing owner");
    if command == "import_candidates" {
        check_read(value, &node, &ids)
    } else {
        check_write(value, &node, &ids)
    }
    assert!(!root.0.join(".khor/endpoint.json").exists());
    drop(gate);
}
#[test]
fn in_process_legacy_candidates_reuse_the_existing_node() {
    in_process("import_candidates")
}
#[test]
fn in_process_legacy_batch_reuses_the_existing_node() {
    in_process("import_sessions")
}

fn resident(command: &str) {
    let root = Scratch::new(&format!("ipc-{command}"));
    let rt = runtime();
    let (node, ids) = seed(&root);
    let running = Node::open_as(root.0.clone(), node.name()).unwrap();
    let task = rt.spawn(async move { running.serve().await });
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
    let identity = fs::read(&endpoint).unwrap();
    let gate = gate(&root, &rt);
    let value = answer(&rt, &root, None, command, &ids);
    let after = fs::read(&endpoint).unwrap();
    drop(gate);
    task.abort();
    let _ = rt.block_on(task);
    let value = value.expect("a desktop legacy import reaches its owner before initialization");
    if command == "import_candidates" {
        check_read(value, &node, &ids)
    } else {
        check_write(value, &node, &ids)
    }
    assert_eq!(after, identity);
}
#[test]
fn desktop_legacy_candidates_reach_the_resident_before_initialization() {
    resident("import_candidates")
}
#[test]
fn desktop_legacy_batch_reaches_the_resident_before_initialization() {
    resident("import_sessions")
}

#[test]
fn an_advertised_legacy_import_failure_never_initializes_or_writes_locally() {
    for command in ["import_candidates", "import_sessions"] {
        let root = Scratch::new(&format!("unanswered-{command}"));
        let rt = runtime();
        fs::write(root.0.join(".khor/endpoint.json"),json!({"id":"fixture","addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"fixture","face_imports":true}).to_string()).unwrap();
        assert!(answer(&rt, &root, None, command, &["unknown".into()]).is_err());
        assert!(
            !root.0.join(".khor/identity.key").exists(),
            "an unanswered legacy import never initializes identity"
        );
        assert!(!root.0.join(".khor/observations").exists());
    }
}
fn fallback(legacy: bool) {
    let root = Scratch::new(if legacy {
        "old-capability"
    } else {
        "standalone"
    });
    let rt = runtime();
    let (node, ids) = seed(&root);
    if legacy {
        fs::write(root.0.join(".khor/endpoint.json"),json!({"id":node.device_str(),"addrs":[],"pid":std::process::id(),"ipc_port":0,"ipc_cookie":"old"}).to_string()).unwrap();
    }
    check_read(
        answer(&rt, &root, None, "import_candidates", &[]).unwrap(),
        &node,
        &ids,
    );
    check_write(
        answer(&rt, &root, None, "import_sessions", &ids).unwrap(),
        &node,
        &ids,
    );
}
#[test]
fn root_only_legacy_imports_preserve_the_original_results() {
    fallback(false)
}
#[test]
fn older_residents_keep_the_existing_legacy_import_compatibility() {
    fallback(true)
}

#[test]
fn legacy_import_batches_stop_at_the_first_refusal() {
    let root = Scratch::new("partial");
    let rt = runtime();
    let (node, ids) = seed(&root);
    let error = answer(
        &rt,
        &root,
        Some(&node),
        "import_sessions",
        &[ids[0].clone(), "missing-candidate".into(), ids[1].clone()],
    )
    .unwrap_err();
    assert!(error.contains("missing-candidate"), "{error}");
    let rows = node.import_candidates().unwrap();
    assert!(!rows.iter().any(|r| r.id == ids[0]));
    assert!(rows.iter().any(|r| r.id == ids[1]));
    let imported = node
        .sessions()
        .unwrap()
        .into_iter()
        .filter(|r| r.session.kind.0 == "observe")
        .count();
    assert_eq!(imported, 1);
}
