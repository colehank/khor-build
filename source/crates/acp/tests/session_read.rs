use khor_acp::read_session;
use serde_json::{json, Value};

fn fixture(mode: &str) -> (std::path::PathBuf, String) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!(
        "khor-observer-{}-{mode}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let command =
        json!({"command":env!("CARGO_BIN_EXE_acp-import-fixture"),"args":[mode,root]}).to_string();
    (root, command)
}
fn requests(root: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("methods.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
#[tokio::test]
async fn optional_read_configuration_does_not_open_or_adopt_the_source() {
    let (root, command) = fixture("read-settings");
    let read = read_session(&command, "original", None, None)
        .await
        .unwrap();
    let settings = khor_acp::Settings::from_response(read.configuration.as_ref().unwrap()).unwrap();
    assert_eq!(settings.model.as_deref(), Some("read-model"));
    assert_eq!(settings.modes.unwrap().current_mode_id.to_string(), "ask");
    assert_eq!(
        requests(&root)
            .iter()
            .filter_map(|row| row["method"].as_str())
            .collect::<Vec<_>>(),
        ["initialize", "_session/read"]
    );
    let _ = std::fs::remove_dir_all(root);
}
#[tokio::test]
async fn observing_never_opens_resumes_prompts_or_grants_execution() {
    let (root, command) = fixture("read-full");
    let mut read = read_session(&command, "original", None, None)
        .await
        .unwrap();
    assert!(read.replace);
    assert_eq!(read.cursor.as_deref(), Some("next-read"));
    assert_eq!(
        read.updates.iter().unwrap().next().unwrap().unwrap()["update"]["_meta"]["provider"]
            ["action"],
        "read"
    );
    let wire = requests(&root);
    assert_eq!(
        wire.iter()
            .filter_map(|r| r["method"].as_str())
            .collect::<Vec<_>>(),
        ["initialize", "_session/read"]
    );
    assert_ne!(wire[0]["params"]["clientCapabilities"]["terminal"], true);
    assert_ne!(
        wire[0]["params"]["clientCapabilities"]["fs"]["writeTextFile"],
        true
    );
    let _ = std::fs::remove_dir_all(root);
}
#[tokio::test]
async fn cursor_invalidation_discards_staged_prefix_and_replaces_once() {
    let (root, command) = fixture("read-invalid");
    let mut read = read_session(&command, "original", None, Some("old".into()))
        .await
        .unwrap();
    assert!(read.replace);
    assert_eq!(read.updates.len(), 1);
    assert_eq!(
        read.updates.iter().unwrap().next().unwrap().unwrap()["update"]["toolCallId"],
        "base"
    );
    assert_eq!(
        requests(&root)
            .iter()
            .filter(|r| r["method"] == "_session/read")
            .count(),
        2
    );
    let _ = std::fs::remove_dir_all(root);
}
#[tokio::test]
async fn cursor_success_appends_but_legacy_empty_receipt_replaces() {
    for (mode, replaces) in [("read-full", false), ("read-legacy", true)] {
        let (root, command) = fixture(mode);
        let read = read_session(&command, "original", None, Some("old".into()))
            .await
            .unwrap();
        assert_eq!(read.replace, replaces);
        let _ = std::fs::remove_dir_all(root);
    }
}
#[tokio::test]
async fn errors_and_cross_session_updates_never_return_a_partial_success() {
    for mode in ["read-error", "read-foreign", "read-unsupported"] {
        let (root, command) = fixture(mode);
        assert!(read_session(&command, "original", None, None)
            .await
            .is_err());
        let wire = requests(&root);
        if mode == "read-unsupported" {
            assert_eq!(wire.len(), 1);
        } else {
            assert_eq!(
                wire.iter()
                    .filter(|r| r["method"] == "_session/read")
                    .count(),
                1
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

#[tokio::test]
async fn repeated_observation_reuses_the_adapter_without_opening_a_session() {
    let (root, command) = fixture("read-full");
    let reader = khor_acp::Reader::connect(&command).await.unwrap();
    let first = reader.read("original", None, None).await.unwrap();
    let second = reader
        .read("another-native-session", None, first.cursor)
        .await
        .unwrap();
    assert!(!second.replace);
    let wire = requests(&root);
    assert_eq!(
        wire.iter()
            .filter_map(|r| r["method"].as_str())
            .collect::<Vec<_>>(),
        ["initialize", "_session/read", "_session/read"]
    );
    drop(reader);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn image_sized_histories_spool_beyond_the_old_memory_budget() {
    let (root, command) = fixture("read-large");
    let mut read = read_session(&command, "original", None, None)
        .await
        .unwrap();
    assert_eq!(read.updates.len(), 5001);
    let bytes: usize = read
        .updates
        .iter()
        .unwrap()
        .map(|note| {
            note.unwrap()["update"]["content"]["text"]
                .as_str()
                .map(str::len)
                .unwrap_or(0)
        })
        .sum();
    assert!(bytes > 64 * 1024 * 1024);
    assert_eq!(requests(&root).len(), 2);
    let _ = std::fs::remove_dir_all(root);
}
