//! Durable receipts for explicit command submissions. Replication only
//! carries receipts: it never schedules work. A disk claim is written
//! before starting a command so a lost HTTP answer cannot run it twice.

#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::path::{Path, PathBuf};

use khor_catalog::msg;
#[cfg(test)]
use khor_node::Node;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
pub struct ConsoleCommand {
    pub word: String,
    pub aliases: Vec<String>,
    pub usage: String,
    pub reach: String,
    pub mode: String,
    pub parameters: Vec<String>,
}

/// Dispatch a terminal-owned stream before starting any window or server.
pub fn main_if_requested(start_web: khor_commands::StartWeb) -> Option<i32> {
    khor_commands::console_main_if_requested(start_web)
}

pub fn catalog() -> Vec<ConsoleCommand> {
    khor_commands::catalog()
        .into_iter()
        .map(|c| ConsoleCommand {
            word: c.word,
            aliases: c.aliases,
            usage: c.usage,
            reach: c.reach,
            mode: c.mode,
            parameters: c.parameters,
        })
        .collect()
}

pub use khor_commands::console_submit::install;
pub use khor_commands::console_submit::{run, run_in, run_in_with_node};
pub use khor_node::console_receipts::reconcile;

pub async fn submit_in(
    root: &std::path::Path,
    node: Option<&std::sync::Arc<khor_node::Node>>,
    line: &str,
    token: &str,
    input: Option<&str>,
    board: &str,
    allow_standalone: bool,
) -> Result<String, String> {
    khor_commands::console_submit::validate(line, token)?;
    let request = khor_node::console_submit::Request {
        line: line.into(),
        token: token.into(),
        input: input.map(str::to_owned),
        board: board.into(),
        workdir: khor_node::console_submit::Workdir::capture(),
    };
    if let Some(node) = node {
        install(node);
        return khor_node::console_submit::resident(node.clone(), request).await;
    }
    if let Some(owner) = khor_node::ConsoleClient::published(root).await? {
        if owner.supports_submission() || !allow_standalone {
            return owner.submit(request).await;
        }
    } else if !allow_standalone {
        return Err(khor_catalog::msg::app_node_stopped().into());
    }
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        run_in(
            &root,
            &request.line,
            &request.token,
            request.input.as_deref(),
            &request.board,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}
#[cfg(test)]
use khor_commands::console_submit::{OUTPUT_MAX, bounded};
#[cfg(test)]
use khor_node::console_receipts::{Stored, now, publish, read, save};

#[cfg(test)]
mod tests {
    use super::*;
    use khor_node::console_receipts::safe_id;
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn scratch(tag: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!(
            "khor-console-{tag}-{}-{}",
            std::process::id(),
            now()
        ));
        fs::create_dir_all(p.join(".khor")).unwrap();
        fs::write(
            p.join(".khor/relays.json"),
            r#"{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}"#,
        )
        .unwrap();
        Scratch(p)
    }
    fn finished(root: &Path, id: &str) -> Stored {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Ok(s) = read(root, id) {
                if s.record.status != "running" {
                    return s;
                }
            }
            assert!(
                std::time::Instant::now() < end,
                "command must finish within the deadline"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    #[test]
    fn a_retry_returns_the_original_receipt_and_never_repeats_a_write() {
        let root = scratch("once");
        let file = root.0.join("only-once.txt");
        let line = format!("/touch '{}'", file.display());
        let id = run(&root.0, &line, "one-submission-12345678", None).unwrap();
        let first = finished(&root.0, &id);
        assert_eq!(first.record.status, "done", "{:?}", first.record.error);
        assert!(file.is_file());
        assert_eq!(
            run(&root.0, &line, "one-submission-12345678", None).unwrap(),
            id
        );
        assert_eq!(read(&root.0, &id).unwrap().record, first.record);
        assert!(run(&root.0, "/version", "one-submission-12345678", None).is_err());
        let node = Node::open(root.0.clone()).unwrap();
        let log = node.log(khor_node::wide::BROADCAST).unwrap();
        assert_eq!(log.messages.iter().filter(|m| m.id == id).count(), 1);
    }
    #[tokio::test]
    async fn slash_receipts_stay_in_the_conversation_that_submitted_them() {
        let root = scratch("conversation");
        let node = Node::open_hosting(root.0.clone(), "conversation", true).unwrap();
        let report = node
            .khor_agent_on(
                node.device_str(),
                khor_node::khor_agent::Action::CreateConversation {
                    token: "create-conversation-1234".into(),
                    title: "Commands".into(),
                    cwd: "/fixture".into(),
                    selection: None,
                },
            )
            .await
            .unwrap();
        let board = report.data.unwrap()["session"].as_str().unwrap().to_owned();
        let id = run_in(
            &root.0,
            "/version",
            "conversation-command-1234",
            None,
            &board,
        )
        .unwrap();
        assert_eq!(finished(&root.0, &id).record.status, "done");
        assert_eq!(
            run_in(
                &root.0,
                "/version",
                "conversation-command-1234",
                None,
                &board
            )
            .unwrap(),
            id
        );
        let log = node.log(&board).unwrap();
        assert_eq!(log.messages.iter().filter(|m| m.id == id).count(), 1);
        assert!(
            !node
                .log(khor_node::wide::BROADCAST)
                .unwrap()
                .messages
                .iter()
                .any(|m| m.id == id)
        );
    }

    #[test]
    fn a_dead_executor_is_reported_without_replaying_its_command() {
        let root = scratch("restart");
        let id = run(&root.0, "/version", "dead-executor-12345678", None).unwrap();
        let mut saved = finished(&root.0, &id);
        saved.pid = u32::MAX;
        saved.process_started = 0;
        saved.record.status = "running".into();
        saved.record.ended_at_ms = None;
        saved.record.line = "/touch should-never-exist".into();
        save(&root.0, &saved).unwrap();
        publish(&root.0, &saved).unwrap();
        let node = Node::open(root.0.clone()).unwrap();
        let mut log = node.log(khor_node::wide::BROADCAST).unwrap();
        reconcile(&root.0, &node, &mut log.messages);
        assert_eq!(read(&root.0, &id).unwrap().record.status, "interrupted");
        assert!(!root.0.join("should-never-exist").exists());
    }
    #[test]
    fn credentials_are_local_and_the_replicated_receipt_is_redacted() {
        let root = scratch("private");
        let id = run(
            &root.0,
            "/lock pin",
            "private-input-abcdefgh",
            Some("123456\n"),
        )
        .unwrap();
        let saved = finished(&root.0, &id);
        assert_eq!(saved.record.status, "done", "{:?}", saved.record.error);
        assert!(saved.private);
        let node = Node::open(root.0.clone()).unwrap();
        let log = node.log(khor_node::wide::BROADCAST).unwrap();
        let public = log
            .messages
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .command
            .as_ref()
            .unwrap();
        assert_eq!(public.line, "/lock …");
        assert_eq!(public.stdout, msg::console_private());
        assert!(!serde_json::to_string(public).unwrap().contains("123456"));
    }
    #[test]
    fn output_limits_preserve_utf8() {
        let s = bounded("é".repeat(OUTPUT_MAX));
        assert!(s.ends_with(msg::console_output_cut()));
        assert!(s.len() < OUTPUT_MAX + 200);
    }
    #[test]
    fn receipt_paths_cannot_escape_the_store() {
        assert!(safe_id("cmd-0123456789abcdef-0123456789abcdef"));
        for s in ["../0123456789012345", "/tmp/01234567890123", "short"] {
            assert!(!safe_id(s));
        }
    }
}
