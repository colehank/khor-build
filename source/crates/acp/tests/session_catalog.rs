use khor_acp::{session_catalog, CatalogCapabilities};
use serde_json::json;
use std::time::Duration;
use tokio::time::timeout;

#[test]
fn optional_archive_and_fork_facts_survive_the_pinned_sdk() {
    let facts=CatalogCapabilities::from_initialize(&json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{},"resume":{},"fork":{},"archive":{}}}})).unwrap();
    assert!(facts.list && facts.load && facts.resume && facts.fork && facts.archive);
    let absent =
        CatalogCapabilities::from_initialize(&json!({"protocolVersion":1,"agentCapabilities":{}}))
            .unwrap();
    assert!(!absent.list && !absent.fork && !absent.archive);
    assert!(CatalogCapabilities::from_initialize(&json!({"protocolVersion":2})).is_err());
}

#[tokio::test]
async fn generic_discovery_never_creates_or_loads_a_session() {
    let log = std::env::temp_dir().join(format!("khor-catalog-{}", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let command=json!({"command":env!("CARGO_BIN_EXE_acp-stub"),"env":{"KHOR_STUB_LISTS":"1","KHOR_STUB_SETUP_LOG":log}}).to_string();
    let catalog = session_catalog(&command, None).await.unwrap();
    assert!(catalog.capabilities.list);
    assert_eq!(catalog.sessions.len(), 2);
    assert!(catalog.sessions.iter().all(|row| row.archived.is_none()));
    let methods = std::fs::read_to_string(&log).unwrap();
    assert!(methods.contains("initialize"));
    assert!(
        !methods.contains("session/new")
            && !methods.contains("session/load")
            && !methods.contains("session/resume")
    );
    let _ = std::fs::remove_file(log);
}

fn fixture(mode: &str) -> (std::path::PathBuf, String) {
    let root = std::env::temp_dir().join(format!("khor-import-{}-{}", std::process::id(), mode));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let command =
        json!({"command":env!("CARGO_BIN_EXE_acp-import-fixture"),"args":[mode,root]}).to_string();
    (root, command)
}

#[tokio::test]
async fn archive_filter_pagination_and_exact_id_dedup_cross_the_actual_wire() {
    let (root, command) = fixture("full");
    let catalog = session_catalog(&command, None).await.unwrap();
    assert_eq!(
        catalog.sessions.len(),
        2,
        "Same title is two IDs, repeated ID is one row"
    );
    assert!(catalog
        .sessions
        .iter()
        .all(|row| row.archived == Some(false)));
    let requests = std::fs::read_to_string(root.join("methods.jsonl")).unwrap();
    let requests: Vec<serde_json::Value> = requests
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let lists: Vec<_> = requests
        .iter()
        .filter(|request| request["method"] == "session/list")
        .collect();
    assert_eq!(lists.len(), 2);
    assert!(lists
        .iter()
        .all(|request| request["params"]["archived"] == "exclude"));
    assert!(!requests
        .iter()
        .any(|request| request["method"] == "session/new"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn fork_creates_an_independent_native_identity_and_never_resumes_the_parent() {
    let (root, command) = fixture("fork-wire");
    let (handle, _events) = khor_acp::start_configured(
        &command,
        root.clone(),
        None,
        khor_acp::Environment {
            fork_from: Some("parent".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(handle.session().to_string(), "independent-branch");
    handle.prompt("A new branch turn").await.unwrap();
    handle.shutdown().await.unwrap();
    let requests = std::fs::read_to_string(root.join("methods.jsonl")).unwrap();
    let requests: Vec<serde_json::Value> = requests
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        requests
            .iter()
            .filter(|request| request["method"] == "session/fork")
            .count(),
        1
    );
    assert!(!requests.iter().any(|request| matches!(
        request["method"].as_str(),
        Some("session/new" | "session/load" | "session/resume")
    )));
    assert!(requests
        .iter()
        .filter(|request| request["method"] == "session/prompt")
        .all(|request| request["params"]["sessionId"] == "independent-branch"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn unsupported_or_identity_reusing_forks_are_refused() {
    for mode in ["no-fork", "bad-fork"] {
        let (root, command) = fixture(mode);
        assert!(khor_acp::start_configured(
            &command,
            root.clone(),
            None,
            khor_acp::Environment {
                fork_from: Some("parent".into()),
                ..Default::default()
            }
        )
        .await
        .is_err());
        let requests = std::fs::read_to_string(root.join("methods.jsonl")).unwrap();
        if mode == "no-fork" {
            assert!(!requests.contains("session/fork"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn refused_or_interrupted_recovery_retries_the_exact_native_identity_without_creating() {
    for mode in ["recovery-load", "recovery-resume", "recovery-both"] {
        let (root, command) = fixture(mode);
        // Include separators, spaces and non-ASCII: never shorten or rebuild
        // the provider's opaque identity from a title or a filesystem path.
        let native = "provider/full id/原会话";
        for fault in ["login", "refused", "disconnect"] {
            std::fs::write(root.join("fault"), fault).unwrap();
            let result = timeout(
                Duration::from_secs(10),
                khor_acp::start_resume(&command, root.clone(), native),
            )
            .await
            .expect("a refused recovery must settle, not wait for a replacement");
            let refusal = match result {
                Err(refusal) => refusal,
                Ok(_) => panic!("a refused recovery must not publish a usable session"),
            };
            if fault == "login" {
                assert!(matches!(refusal, khor_acp::Refusal::Login(_)));
            } else {
                assert!(matches!(refusal, khor_acp::Refusal::Wont(_)));
            }
        }
        std::fs::remove_file(root.join("fault")).unwrap();
        let (handle, mut events) = timeout(
            Duration::from_secs(10),
            khor_acp::start_resume(&command, root.clone(), native),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(handle.session().to_string(), native);
        assert!(!handle.facts().needs_login);
        let ready = timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(ready, khor_acp::Event::Ready { session } if session.to_string() == native)
        );
        handle
            .prompt("Check retained context without repeating its marker")
            .await
            .unwrap();
        handle.shutdown().await.unwrap();
        let requests = std::fs::read_to_string(root.join("methods.jsonl")).unwrap();
        let requests: Vec<serde_json::Value> = requests
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let method = if mode != "recovery-resume" {
            "session/load"
        } else {
            "session/resume"
        };
        assert_eq!(
            requests
                .iter()
                .filter(|request| request["method"] == method)
                .count(),
            4
        );
        assert!(requests.iter().all(|request| {
            request["method"] == method
                || matches!(
                    request["method"].as_str(),
                    Some("initialize" | "session/prompt")
                )
        }));
        assert!(requests
            .iter()
            .filter(|request| request["method"] != "initialize")
            .all(|request| request["params"]["sessionId"] == native));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn only_startup_failure_can_fall_back_to_a_read_only_native_catalog() {
    use khor_acp::{
        session_catalog::{probe_catalog, CatalogProbe},
        Refusal,
    };
    for mode in [
        "missing-adapter",
        "catalog-login",
        "catalog-disconnect",
        "catalog-ok",
    ] {
        let (root, command) = fixture(mode);
        let result = timeout(Duration::from_secs(10), probe_catalog(&command, None))
            .await
            .unwrap();
        match mode {
            "missing-adapter" => assert!(
                matches!(result, Ok(CatalogProbe::Unavailable(_))),
                "{result:?}"
            ),
            "catalog-login" => assert!(matches!(result, Err(Refusal::Login(_))), "{result:?}"),
            "catalog-disconnect" => assert!(result.is_err(), "{result:?}"),
            _ => match result.unwrap() {
                CatalogProbe::Available {
                    catalog,
                    agent_name,
                    agent_version,
                } => {
                    assert_eq!(agent_name.as_deref(), Some("arbitrary-provider"));
                    assert_eq!(agent_version.as_deref(), Some("fixture"));
                    assert_eq!(catalog.sessions.len(), 2);
                }
                _ => panic!("lost a live catalog"),
            },
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

#[tokio::test]
async fn third_party_catalog_roles_stay_independent_and_replay_cannot_substitute_identity() {
    for mode in [
        "create-only",
        "fork-only",
        "read-only",
        "no-archive",
        "repeat-cursor",
        "archive-after",
        "conflicting-pages",
        "wrong-id",
    ] {
        let (root, command) = fixture(mode);
        let found = timeout(Duration::from_secs(10), session_catalog(&command, None))
            .await
            .unwrap();
        if mode == "repeat-cursor" {
            assert!(found.is_err());
        } else {
            let found = found.unwrap();
            let caps = &found.capabilities;
            assert!(caps.initialized);
            assert_eq!(caps.version.as_deref(), Some("fixture"));
            match mode {
                "create-only" => {
                    assert!(!caps.list && !caps.read && !caps.load && !caps.resume);
                    let (handle, _events) = khor_acp::start_configured(
                        &command,
                        root.clone(),
                        None,
                        Default::default(),
                    )
                    .await
                    .unwrap();
                    handle.prompt("fixture").await.unwrap();
                    handle.shutdown().await.unwrap();
                }
                "fork-only" => assert!(caps.fork && !caps.load && !caps.resume && !caps.read),
                "read-only" => assert!(caps.read && !caps.load && !caps.resume && !caps.fork),
                "no-archive" => assert!(
                    found.sessions.len() == 2
                        && found.sessions.iter().all(|row| row.archived.is_none())
                ),
                "archive-after" => assert!(found.sessions.is_empty()),
                "conflicting-pages" => {
                    assert_eq!(found.sessions.len(), 1);
                    assert_eq!(found.sessions[0].id, "b");
                    assert!(found.conflicts.contains("a"));
                }
                "wrong-id" => assert!(khor_acp::start_resume(&command, root.clone(), "original")
                    .await
                    .is_err()),
                _ => unreachable!(),
            }
        }
        let log = std::fs::read_to_string(root.join("methods.jsonl")).unwrap();
        assert!(!log.contains("session/fork"));
        if mode != "create-only" {
            assert!(!log.contains("session/new"));
        }
        if mode != "wrong-id" {
            assert!(!log.contains("session/load") && !log.contains("session/resume"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
