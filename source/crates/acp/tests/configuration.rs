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

#[tokio::test]
async fn steering_uses_the_negotiated_safe_fallback_and_never_retries_unknown_delivery() {
    for mode in [
        "steering-injected",
        "steering-idle",
        "steering-unknown",
        "steering-unsupported",
        "steering-old",
        "steering-unrecognized",
    ] {
        let root =
            std::env::temp_dir().join(format!("khor-steering-{}-{mode}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let command =
            json!({"command":env!("CARGO_BIN_EXE_acp-import-fixture"),"args":[mode,root]})
                .to_string();
        let (handle, _events) =
            start_configured(&command, root.clone(), None, Environment::default())
                .await
                .unwrap();
        assert!(handle.facts().images && handle.facts().embeds);
        assert_eq!(
            handle.facts().protocol["_meta"]["steering"]["supported"],
            mode != "steering-unsupported"
        );
        let result = handle
            .steer_with(
                "follow-up",
                &[("image/png".into(), "eA==".into())],
                &[("note.txt".into(), "context".into())],
            )
            .await;
        match mode {
            "steering-injected" => assert_eq!(result.unwrap(), true),
            "steering-idle" => assert_eq!(result.unwrap(), false),
            _ => assert!(result.is_err()),
        }
        let calls: Vec<Value> = std::fs::read_to_string(root.join("methods.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(!calls
            .iter()
            .any(|row| row["method"] == "session/prompt" || row["method"] == "session/cancel"));
        let steer = calls
            .iter()
            .filter(|row| row["method"] == "_session/steering")
            .collect::<Vec<_>>();
        assert_eq!(
            steer.len(),
            usize::from(matches!(
                mode,
                "steering-injected" | "steering-idle" | "steering-unknown"
            ))
        );
        if let Some(call) = steer.first() {
            assert_eq!(call["params"]["prompt"][1]["type"], "image");
            assert_eq!(call["params"]["prompt"][2]["type"], "resource");
        }
        drop(handle);
        let _ = std::fs::remove_dir_all(root);
    }
}
