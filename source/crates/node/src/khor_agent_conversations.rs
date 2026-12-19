//! Each ordinary Khor conversation owns its config, Pi history and executor slot.
use super::*;
use khor_fslock::{FileLockExt, TryLockError as FileTryLockError};
use khor_sync::chat::AgentConversation;

pub(super) fn deleted(root: &Path, board: &str) -> Result<bool, String> {
    if !crate::wide::agent_board(board) {
        return Ok(false);
    }
    let dir = khor_sync::seen::seen_dir(root);
    if !dir.is_dir() {
        return Ok(false);
    }
    let loaded = khor_sync::store::load_pile::<khor_sync::seen::SeenDoc>(
        &dir,
        khor_sync::chat::ChatDoc::fresh_peer(),
    )?;
    Ok(loaded.doc.closed_watermark(board).is_some())
}

pub(super) fn stop_producer(root: &Path, board: &str) {
    let active = running()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&execution_key(root, board))
        .cloned();
    if let Some(active) = active {
        active.request_stop();
    }
}

pub(super) fn execution_key(root: &Path, board: &str) -> PathBuf {
    if board == crate::wide::BROADCAST {
        root.to_owned()
    } else {
        directory(root)
            .join("conversations")
            .join(blake3::hash(board.as_bytes()).to_hex().as_str())
    }
}

pub(super) fn executor_path(root: &Path, board: &str) -> PathBuf {
    if board == crate::wide::BROADCAST {
        directory(root).join("executor.lock")
    } else {
        execution_key(root, board).join("executor.lock")
    }
}

pub(super) fn claim_in(root: &Path, board: &str) -> Result<File, String> {
    fs::create_dir_all(directory(root).join("runs")).map_err(|e| e.to_string())?;
    let path = executor_path(root, board);
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.khor_try_lock()
        .map_err(|_| msg::agent_busy().to_owned())?;
    Ok(file)
}

impl Node {
    pub(crate) fn delete_khor_conversation(&self, board: &str) -> Result<(), String> {
        if !crate::wide::agent_board(board) || self.chat.agent_conversation(board)?.is_none() {
            return Err(msg::no_such_session(board));
        }
        let _admission = match close_claim(self.root(), true)? {
            CloseClaim::Held(file) => Some(file),
            CloseClaim::Missing => None,
            CloseClaim::Busy => return Err(msg::agent_busy().into()),
        };
        let loaded = self.seen_loaded()?;
        loaded.doc.put_away(board, now())?;
        let mut store = loaded.store;
        store.flush(&loaded.doc)?;
        stop_producer(self.root(), board);
        Ok(())
    }

    pub fn khor_conversation(&self, board: &str) -> Result<AgentConversation, String> {
        if !crate::wide::agent_board(board) {
            return Err(msg::agent_arguments().into());
        }
        if deleted(self.root(), board)? {
            return Err(msg::no_such_session(board));
        }
        self.chat
            .agent_conversation(board)?
            .ok_or_else(|| msg::agent_arguments().into())
    }

    pub fn khor_agent_config_in(&self, board: &str) -> Result<Option<AgentConfig>, String> {
        crate::wide::board(board)?;
        if board != crate::wide::BROADCAST {
            self.khor_conversation(board)?;
        }
        self.chat.agent_config_in(board)
    }

    pub(super) fn create_khor_conversation(
        &self,
        token: &str,
        title: &str,
        cwd: &str,
        selection: Option<&ModelSelection>,
    ) -> Result<Report, String> {
        self.refuse_unless_hosting()?;
        if !safe_token(token)
            || title.chars().count() > 256
            || title.chars().any(char::is_control)
            || cwd.len() > 4096
            || cwd.contains('\0')
        {
            return Err(msg::agent_arguments().into());
        }
        let _admission = prompt_admission(self.root())?;
        let identity =
            serde_json::to_vec(&(self.device_str(), token)).map_err(|e| e.to_string())?;
        let board = format!("wide/agent-{}", blake3::hash(&identity).to_hex());
        let creation =
            serde_json::to_vec(&(title.trim(), cwd, selection)).map_err(|e| e.to_string())?;
        let requested = AgentConversation {
            creation: blake3::hash(&creation).to_hex().to_string(),
            home: self.device_str().into(),
            title: title.trim().into(),
            cwd: cwd.into(),
            auto_title: title.trim().is_empty(),
        };
        let config = if let Some(existing) = self.chat.agent_conversation(&board)? {
            if existing.home != requested.home || existing.creation != requested.creation {
                return Err(msg::console_token_conflict().into());
            }
            self.chat.agent_config_in(&board)?
        } else {
            let config = match selection {
                Some(choice) => {
                    Some(self.agent_model_config(&choice.account, &choice.model, None)?)
                }
                None => self
                    .khor_agent_config()?
                    .filter(|c| c.home == self.device_str()),
            };
            self.chat
                .set_agent_conversation(&board, &requested, config.as_ref())?;
            config
        };
        let conversation = self.khor_conversation(&board)?;
        let _ = self.emit_row_of(&crate::SessionId(board.clone()));
        Ok(Report {
            config,
            run: None,
            data: Some(
                json!({"session":board,"conversation":conversation,"commands":available_commands()}),
            ),
        })
    }

    pub(crate) fn accept_agent_report(
        &self,
        action: &Action,
        report: &Report,
    ) -> Result<(), String> {
        if matches!(action, Action::CreateConversation { .. }) {
            let data = report
                .data
                .as_ref()
                .ok_or_else(|| msg::agent_arguments().to_owned())?;
            let board = data["session"]
                .as_str()
                .filter(|s| crate::wide::agent_board(s))
                .ok_or_else(|| msg::agent_arguments().to_owned())?;
            if deleted(self.root(), board)? {
                return Ok(());
            }
            let conversation: AgentConversation =
                serde_json::from_value(data["conversation"].clone()).map_err(|e| e.to_string())?;
            if let Some(existing) = self.chat.agent_conversation(board)? {
                if existing.home != conversation.home || existing.creation != conversation.creation
                {
                    return Err(msg::console_token_conflict().into());
                }
            } else {
                self.chat
                    .set_agent_conversation(board, &conversation, report.config.as_ref())?;
            }
        } else if configuration_reply(action, report) {
            if deleted(self.root(), action.board())? {
                return Ok(());
            }
            if let Some(config) = &report.config {
                self.chat.set_agent_config_in(action.board(), config)?;
            }
        }
        Ok(())
    }
}

// The root admission lock is held while taking these existing execution locks.
pub(super) fn close_claims(root: &Path) -> Result<Option<Vec<File>>, String> {
    let path = directory(root).join("conversations");
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Some(Vec::new())),
        Err(error) => return Err(error.to_string()),
    };
    let mut held = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| e.to_string())?
            .path()
            .join("executor.lock");
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        match file.khor_try_lock() {
            Ok(()) => held.push(file),
            Err(FileTryLockError::WouldBlock) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(Some(held))
}

pub(super) fn name_conversation(
    root: &Path,
    board: &str,
    title: &str,
    key: &str,
) -> Result<(), String> {
    if board == crate::wide::BROADCAST
        || title.trim().is_empty()
        || title.chars().count() > 80
        || title.chars().any(char::is_control)
    {
        return Ok(());
    }
    let _configuration = configuration_lock(root)?;
    let node = Node::open(root.to_owned())?;
    let mut conversation = node.khor_conversation(board)?;
    if !conversation.auto_title {
        return Ok(());
    }
    conversation.title = if key.is_empty() {
        title.trim().into()
    } else {
        title.trim().replace(key, "[redacted]")
    };
    conversation.auto_title = false;
    node.chat
        .set_agent_conversation(board, &conversation, None)?;
    let _ = node.emit_row_of(&crate::SessionId(board.into()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KindSurface;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn node() -> (Scratch, Node) {
        let root = std::env::temp_dir().join(format!(
            "khor-conversations-{}",
            crate::link::fresh_hex().unwrap()
        ));
        fs::create_dir_all(root.join(".khor")).unwrap();
        fs::write(
            root.join(".khor/relays.json"),
            r#"{"relays":[{"url":"http://127.0.0.1:9"}],"only_mine":true}"#,
        )
        .unwrap();
        let node = Node::open_hosting(root.clone(), "conversations", true).unwrap();
        (Scratch(root), node)
    }
    fn create(node: &Node, token: &str, title: &str) -> String {
        node.create_khor_conversation(token, title, "/fixture", None)
            .unwrap()
            .data
            .unwrap()["session"]
            .as_str()
            .unwrap()
            .into()
    }

    #[tokio::test]
    async fn reading_a_conversation_announces_its_agent_commands_without_starting_a_turn() {
        let (_scratch, node) = node();
        let board = create(&node, "read-agent-commands-token", "");
        let report = node
            .khor_agent_here(Action::Conversation {
                session: board.clone(),
                action: Box::new(Action::Read),
            })
            .await
            .unwrap();
        let data = report.data.unwrap();
        let commands = data["commands"].as_array().unwrap();
        assert!(commands.iter().any(|command| command["name"] == "compact" && command["input"]["hint"].is_string()));
        assert!(commands.iter().any(|command| command["name"] == "session"));
        assert!(
            !commands
                .iter()
                .any(|command| command["name"] == "tell" || command["name"] == "status")
        );
        assert!(report.config.is_none());
        assert!(node.chat.log(&board).unwrap().messages.is_empty());
    }

    #[test]
    fn creation_saves_the_selected_home_account_and_model_without_changing_defaults() {
        let (_scratch, node) = node();
        let account = node
            .register_account(
                "Model account",
                crate::Provider::Newapi,
                crate::AccountKind::Bill,
                Some("http://127.0.0.1:1"),
                "synthetic-fixture-key",
                None,
            )
            .unwrap();
        let default = AgentConfig {
            home: node.device_str().into(),
            account: account.id.clone(),
            model: "default-model".into(),
            options: Default::default(),
        };
        node.chat
            .set_agent_config_in(crate::wide::BROADCAST, &default)
            .unwrap();
        let choice = ModelSelection {
            account: account.id.clone(),
            model: "selected-model".into(),
        };
        let report = node
            .create_khor_conversation("selected-model-token-a", "", "/fixture", Some(&choice))
            .unwrap();
        let a = report.data.as_ref().unwrap()["session"].as_str().unwrap();
        assert_eq!(report.config.as_ref().unwrap().model, "selected-model");
        assert_eq!(report.config.as_ref().unwrap().home, node.device_str());
        assert_eq!(node.khor_agent_config().unwrap(), Some(default));
        let b = create(&node, "selected-model-token-b", "");
        assert_eq!(
            node.khor_agent_config_in(&b).unwrap().unwrap().model,
            "default-model"
        );
        let retry = node
            .create_khor_conversation("selected-model-token-a", "", "/fixture", Some(&choice))
            .unwrap();
        assert_eq!(retry.data.unwrap()["session"], a);
        let different = ModelSelection {
            model: "other-model".into(),
            ..choice
        };
        assert!(
            node.create_khor_conversation(
                "selected-model-token-a",
                "",
                "/fixture",
                Some(&different)
            )
            .is_err()
        );
        assert_eq!(
            node.khor_agent_config_in(a).unwrap().unwrap().model,
            "selected-model"
        );
        let reopened = Node::open(node.root().to_owned()).unwrap();
        assert_eq!(
            reopened.khor_agent_config_in(a).unwrap().unwrap().model,
            "selected-model"
        );
    }

    #[test]
    fn creation_rejects_billing_only_or_missing_credentials_before_registering_a_conversation() {
        let (_scratch, node) = node();
        let billing = node
            .register_account(
                "Organization billing",
                crate::Provider::Claude,
                crate::AccountKind::Bill,
                None,
                "synthetic-billing-key",
                None,
            )
            .unwrap();
        for account in [billing.id, "account-on-another-home".into()] {
            let choice = ModelSelection {
                account,
                model: "fixture-model".into(),
            };
            assert!(
                node.create_khor_conversation(
                    "unavailable-model-token",
                    "",
                    "/fixture",
                    Some(&choice)
                )
                .is_err()
            );
        }
        assert!(
            !crate::wide::WideKind
                .rows(&node)
                .unwrap()
                .iter()
                .any(|row| crate::wide::agent_board(&row.id.0))
        );
    }

    #[test]
    fn deleting_a_conversation_does_not_hide_its_empty_replacement_or_revive_from_late_output() {
        let (_scratch, node) = node();
        let a = create(&node, "deleted-conversation-token-a", "");
        let mut saved = Saved {
            board: a.clone(),
            fingerprint: "deleted-conversation-fixture".into(),
            record: CommandRecord {
                id: "deleted-conversation-receipt".into(),
                owner: node.device_str().into(),
                status: "done".into(),
                started_at_ms: 1,
                ended_at_ms: Some(2),
                agent: Some(AgentTurn {
                    model: "fixture".into(),
                    approval: None,
                    updated_at_ms: 0,
                    updates: Vec::new(),
                    updates_truncated: false,
                }),
                ..Default::default()
            },
        };
        fs::create_dir_all(directory(node.root()).join("runs")).unwrap();
        save(node.root(), &saved).unwrap();
        node.close(&crate::SessionId(a.clone())).unwrap();
        let b = create(&node, "replacement-conversation-token-b", "");
        assert_ne!(a, b);
        assert_eq!(create(&node, "replacement-conversation-token-b", ""), b);
        let rows = crate::wide::WideKind.rows(&node).unwrap();
        assert!(rows.iter().any(|row| row.id.0 == b));
        assert!(!rows.iter().any(|row| row.id.0 == a));
        assert!(node.chat.log(&b).unwrap().messages.is_empty());

        saved.record.stdout = "late output after deletion".into();
        saved.record.ended_at_ms = Some(3);
        let _ = save(node.root(), &saved);
        let reopened = Node::open(node.root().to_owned()).unwrap();
        let rows = crate::wide::WideKind.rows(&reopened).unwrap();
        assert!(!rows.iter().any(|row| row.id.0 == a));
        assert!(rows.iter().any(|row| row.id.0 == b));
        assert!(reopened.chat.log(&b).unwrap().messages.is_empty());
        assert!(
            reopened
                .chat
                .log(&a)
                .unwrap()
                .messages
                .iter()
                .all(|message| {
                    message
                        .command
                        .as_ref()
                        .is_none_or(|record| record.stdout.is_empty())
                })
        );
    }

    #[test]
    fn an_empty_deleted_conversation_cannot_be_recreated_by_a_retry_or_late_reply() {
        let (_scratch, node) = node();
        let action = Action::CreateConversation {
            token: "empty-deleted-conversation-token".into(),
            title: "".into(),
            cwd: "/fixture".into(),
            selection: None,
        };
        let report = node
            .create_khor_conversation("empty-deleted-conversation-token", "", "/fixture", None)
            .unwrap();
        let a = report.data.as_ref().unwrap()["session"]
            .as_str()
            .unwrap()
            .to_owned();
        node.close(&crate::SessionId(a.clone())).unwrap();
        node.close(&crate::SessionId(a.clone())).unwrap();
        assert!(
            node.create_khor_conversation("empty-deleted-conversation-token", "", "/fixture", None)
                .is_err()
        );
        node.accept_agent_report(&action, &report).unwrap();
        let b = create(&node, "empty-replacement-conversation-token", "");
        let reopened = Node::open(node.root().to_owned()).unwrap();
        assert!(reopened.khor_conversation(&a).is_err());
        let rows = crate::wide::WideKind.rows(&reopened).unwrap();
        assert!(!rows.iter().any(|row| row.id.0 == a));
        assert!(rows.iter().any(|row| row.id.0 == b));
    }

    #[test]
    fn a_replicated_close_survives_an_old_snapshot_and_only_closes_its_own_conversation() {
        use khor_sync::store::Doc;
        let (_scratch, node) = node();
        let a = create(&node, "replicated-conversation-token-a", "");
        let b = create(&node, "replicated-conversation-token-b", "");
        let before = node.seen_loaded().unwrap().doc.snapshot().unwrap();
        let remote = khor_sync::seen::SeenDoc::new(0x1324).unwrap();
        remote.merge(&before).unwrap();
        remote.put_away(&a, 0).unwrap();
        {
            let loaded = node.seen_loaded().unwrap();
            loaded.doc.merge(&remote.snapshot().unwrap()).unwrap();
            loaded.doc.merge(&before).unwrap();
            let mut store = loaded.store;
            store.flush(&loaded.doc).unwrap();
        }
        assert!(deleted(node.root(), &a).unwrap());
        assert!(!deleted(node.root(), &b).unwrap());
        let rows = crate::wide::WideKind.rows(&node).unwrap();
        assert!(!rows.iter().any(|row| row.id.0 == a));
        assert!(rows.iter().any(|row| row.id.0 == b));
    }

    #[test]
    fn deleting_a_conversation_with_an_active_receipt_leaves_other_conversations_visible() {
        let (_scratch, node) = node();
        let a = create(&node, "running-conversation-token-a", "");
        let b = create(&node, "running-conversation-token-b", "");
        struct Producers(Vec<PathBuf>);
        impl Drop for Producers {
            fn drop(&mut self) {
                let mut runs = running().lock().unwrap_or_else(|p| p.into_inner());
                for key in &self.0 {
                    runs.remove(key);
                }
            }
        }
        let active_a = Arc::new(Running::new("running-conversation-receipt".into()));
        let active_b = Arc::new(Running::new("other-conversation-receipt".into()));
        let keys = vec![
            execution_key(node.root(), &a),
            execution_key(node.root(), &b),
        ];
        {
            let mut runs = running().lock().unwrap_or_else(|p| p.into_inner());
            runs.insert(keys[0].clone(), active_a.clone());
            runs.insert(keys[1].clone(), active_b.clone());
        }
        let _producers = Producers(keys);
        let saved = Saved {
            board: a.clone(),
            fingerprint: "running-conversation-fixture".into(),
            record: CommandRecord {
                id: "running-conversation-receipt".into(),
                owner: node.device_str().into(),
                status: "running".into(),
                started_at_ms: 1,
                agent: Some(AgentTurn {
                    model: "fixture".into(),
                    approval: None,
                    updated_at_ms: 0,
                    updates: Vec::new(),
                    updates_truncated: false,
                }),
                ..Default::default()
            },
        };
        fs::create_dir_all(directory(node.root()).join("runs")).unwrap();
        save(node.root(), &saved).unwrap();
        node.close(&crate::SessionId(a.clone())).unwrap();
        assert!(active_a.stopped.load(Ordering::SeqCst));
        assert!(!active_b.stopped.load(Ordering::SeqCst));
        let rows = crate::wide::WideKind.rows(&node).unwrap();
        assert!(!rows.iter().any(|row| row.id.0 == a));
        assert!(rows.iter().any(|row| row.id.0 == b));
    }

    #[test]
    fn creation_retries_reuse_one_conversation_and_configs_and_receipts_remain_separate() {
        let (_scratch, node) = node();
        let a = create(&node, "conversation-token-a", "");
        let b = create(&node, "conversation-token-b", "My conversation");
        assert_ne!(a, b);
        assert_eq!(create(&node, "conversation-token-a", ""), a);
        assert!(
            node.create_khor_conversation("conversation-token-a", "different", "/fixture", None)
                .is_err()
        );
        let config = AgentConfig {
            home: node.device_str().into(),
            account: "fixture-account".into(),
            model: "fixture-model".into(),
            options: Default::default(),
        };
        node.chat.set_agent_config_in(&a, &config).unwrap();
        assert_eq!(node.khor_agent_config_in(&a).unwrap(), Some(config));
        assert_eq!(node.khor_agent_config_in(&b).unwrap(), None);
        let _claim = claim_in(node.root(), &a).unwrap();
        let record = CommandRecord {
            id: "fixture-receipt".into(),
            line: "Only A".into(),
            owner: node.device_str().into(),
            status: "done".into(),
            started_at_ms: 1,
            ended_at_ms: Some(2),
            ..Default::default()
        };
        save(
            node.root(),
            &Saved {
                board: a.clone(),
                fingerprint: "receipt-fixture".into(),
                record: record.clone(),
            },
        )
        .unwrap();
        assert_eq!(node.chat.log(&a).unwrap().messages.len(), 1);
        assert!(node.chat.log(&b).unwrap().messages.is_empty());
        assert!(
            node.chat
                .log(crate::wide::BROADCAST)
                .unwrap()
                .messages
                .is_empty()
        );
        let rows = crate::wide::WideKind.rows(&node).unwrap();
        assert_eq!(
            rows.iter()
                .filter(|row| row.id.0 == a || row.id.0 == b)
                .count(),
            2
        );
        let reopened = Node::open(node.root().to_owned()).unwrap();
        assert_eq!(reopened.chat.log(&a).unwrap().messages.len(), 1);
        assert_eq!(
            reopened.khor_conversation(&b).unwrap().title,
            "My conversation"
        );
    }
    #[test]
    fn a_late_create_reply_cannot_replace_a_newer_title_or_config() {
        let (_scratch, node) = node();
        let action = Action::CreateConversation {
            token: "conversation-token-a".into(),
            title: "".into(),
            cwd: "/fixture".into(),
            selection: None,
        };
        let report = node
            .create_khor_conversation("conversation-token-a", "", "/fixture", None)
            .unwrap();
        let board = report.data.as_ref().unwrap()["session"].as_str().unwrap();
        name_conversation(node.root(), board, "Current title", "").unwrap();
        let config = AgentConfig {
            home: node.device_str().into(),
            account: "chosen-account".into(),
            model: "chosen-model".into(),
            options: Default::default(),
        };
        node.chat.set_agent_config_in(board, &config).unwrap();
        node.accept_agent_report(&action, &report).unwrap();
        assert_eq!(
            node.khor_conversation(board).unwrap().title,
            "Current title"
        );
        assert_eq!(node.khor_agent_config_in(board).unwrap(), Some(config));
    }

    #[test]
    fn management_replies_update_their_own_conversation_only() {
        let (_scratch, node) = node();
        let a = create(&node, "conversation-token-a", "");
        let b = create(&node, "conversation-token-b", "");
        let config = AgentConfig {
            home: node.device_str().into(),
            account: "selected-account".into(),
            model: "selected-model".into(),
            options: Default::default(),
        };
        let action = Action::Manage {
            request: json!({"operation":"poll","session":a}),
        };
        let report = Report {
            config: Some(config.clone()),
            run: None,
            data: Some(json!({"status":"done","result":{"options":{},"configOptions":[]}})),
        };
        node.accept_agent_report(&action, &report).unwrap();
        assert_eq!(node.khor_agent_config_in(&a).unwrap(), Some(config));
        assert!(node.khor_agent_config_in(&b).unwrap().is_none());
        assert!(node.khor_agent_config().unwrap().is_none());
    }

    #[test]
    fn executor_slots_are_independent_and_root_close_waits_for_every_slot() {
        let (_scratch, node) = node();
        let a = create(&node, "conversation-token-a", "");
        let b = create(&node, "conversation-token-b", "");
        let first = claim_in(node.root(), &a).unwrap();
        assert!(claim_in(node.root(), &a).is_err());
        let second = claim_in(node.root(), &b).unwrap();
        assert!(close_claims(node.root()).unwrap().is_none());
        drop(first);
        assert!(close_claims(node.root()).unwrap().is_none());
        drop(second);
        assert_eq!(close_claims(node.root()).unwrap().unwrap().len(), 2);
        assert_ne!(
            execution_key(node.root(), &a),
            execution_key(node.root(), &b)
        );
    }
    #[tokio::test]
    async fn approval_answers_reach_only_the_conversation_that_owns_the_run() {
        let (_scratch, node) = node();
        let a = create(&node, "conversation-token-a", "");
        let b = create(&node, "conversation-token-b", "");
        let first = Arc::new(Running::new("run-a".into()));
        let second = Arc::new(Running::new("run-b".into()));
        *first.approval.lock().unwrap() = Some(("ask-7".into(), None));
        *second.approval.lock().unwrap() = Some(("ask-7".into(), None));
        let first_key = execution_key(node.root(), &a);
        let second_key = execution_key(node.root(), &b);
        {
            let mut active = running().lock().unwrap();
            active.insert(first_key.clone(), first.clone());
            active.insert(second_key.clone(), second.clone());
        }
        let answer = |session: String, run: &str, allow| Action::Conversation {
            session,
            action: Box::new(Action::Answer {
                run: run.into(),
                ask: "ask-7".into(),
                allow,
            }),
        };
        let wrong = node.khor_agent_here(answer(b.clone(), "run-a", true)).await;
        let right = node.khor_agent_here(answer(a, "run-a", true)).await;
        let other = node.khor_agent_here(answer(b, "run-b", false)).await;
        running().lock().unwrap().remove(&first_key);
        running().lock().unwrap().remove(&second_key);
        assert!(
            wrong.is_err(),
            "a different conversation cannot answer this run"
        );
        right.unwrap();
        other.unwrap();
        assert_eq!(
            *first.approval.lock().unwrap(),
            Some(("ask-7".into(), Some(true)))
        );
        assert_eq!(
            *second.approval.lock().unwrap(),
            Some(("ask-7".into(), Some(false)))
        );
    }

    #[test]
    fn model_names_are_persisted_once_and_never_replace_explicit_titles() {
        let (_scratch, node) = node();
        let a = create(&node, "conversation-token-a", "");
        let b = create(&node, "conversation-token-b", "Manual title");
        name_conversation(node.root(), &a, "Model title", "").unwrap();
        name_conversation(node.root(), &a, "Later title", "").unwrap();
        name_conversation(node.root(), &b, "Wrong replacement", "").unwrap();
        assert_eq!(node.khor_conversation(&a).unwrap().title, "Model title");
        assert_eq!(node.khor_conversation(&b).unwrap().title, "Manual title");
        assert_eq!(create(&node, "conversation-token-a", ""), a);
    }
}
