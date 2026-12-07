use khor_acp::{start_configured, Environment};
use serde_json::{json, Value};

#[tokio::test]
async fn opening_and_adoption_read_the_acp_response_on_every_supported_road() {
    for (mode, model) in [
        ("config-options", "provider-model"),
        ("config-meta", "metadata-model"),
        ("config-legacy", "legacy-model"),
        ("config-load", "legacy-model"),
    ] {
        for road in ["new", "resume", "fork"] {
            let root = std::env::temp_dir()
                .join(format!("khor-config-{}-{mode}-{road}", std::process::id()));
            std::fs::create_dir_all(&root).unwrap();
            let command =
                json!({"command":env!("CARGO_BIN_EXE_acp-import-fixture"),"args":[mode,root]})
                    .to_string();
            let environment = Environment {
                fork_from: (road == "fork").then(|| "original".into()),
                ..Default::default()
            };
            let (handle, _events) = start_configured(
                &command,
                root.clone(),
                (road == "resume").then(|| "original".into()),
                environment,
            )
            .await
            .unwrap();
            assert_eq!(
                handle.settings().model.as_deref(),
                Some(model),
                "{mode}/{road}"
            );
            let methods: Vec<Value> = std::fs::read_to_string(root.join("methods.jsonl"))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let wanted = match road {
                "new" => "session/new",
                "fork" => "session/fork",
                _ if mode == "config-load" => "session/load",
                _ => "session/resume",
            };
            assert!(methods.iter().any(|row| row["method"] == wanted));
            assert!(!methods.iter().any(|row| row["method"] == "session/prompt"));
            drop(handle);
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
