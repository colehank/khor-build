//! Qualified native history, shared by desktop and CLI installations. Metadata
//! only: no process, login, writer lock or execution claim is acquired here.
use khor_acp::{CatalogCapabilities, CatalogSession, SessionCatalog};
use std::path::Path;

pub(super) fn catalog(root: &Path, native: &str) -> Result<SessionCatalog, String> {
    let home = match native {
        "claude" => crate::adaptor::claude_home(root),
        "codex" => crate::adaptor::codex_home(root),
        "dsh" => crate::adaptor::dsh_home(root),
        _ => return Err("No qualified local history reader".into()),
    };
    let directory = home.join(if native == "claude" {
        "projects"
    } else {
        "sessions"
    });
    match std::fs::read_dir(&directory) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(readonly(Vec::new()));
        }
        Err(error) => return Err(format!("Cannot read {}: {error}", directory.display())),
    }
    let rows = match native {
        "claude" => crate::adaptor::claude::Claude::at(home).stored_sessions(),
        "codex" => crate::adaptor::codex::Codex::at(home).stored_sessions(),
        "dsh" => crate::dsh_sessions::sessions_in(&home)?
            .into_iter()
            .map(|row| CatalogSession {
                id: row.id,
                cwd: row.cwd.into(),
                title: row.title,
                updated_at: crate::adaptor::modified_at(Path::new(&row.path)),
                archived: None,
            })
            .collect(),
        _ => unreachable!(),
    };
    Ok(readonly(rows))
}
/// Compare the recorded directory independently of native identity. Equal
/// absolute spellings may still supply a title after the directory was removed.
pub(crate) fn same_directory(a: &Path, b: &Path) -> bool {
    a.is_absolute()
        && b.is_absolute()
        && (a == b
            || a.canonicalize()
                .is_ok_and(|a| b.canonicalize().as_ref().ok() == Some(&a)))
}

pub(super) fn fill_titles(catalog: &mut SessionCatalog, local: SessionCatalog) {
    let unique: std::collections::HashMap<_, _> = local
        .sessions
        .into_iter()
        .map(|row| (row.id.clone(), row))
        .collect();
    catalog.sessions.retain_mut(|row| {
        if local.conflicts.contains(&row.id) {
            catalog.conflicts.insert(row.id.clone());
            return false;
        }
        if let Some(original) = unique.get(&row.id) {
            if !same_directory(&original.cwd, &row.cwd) {
                catalog.conflicts.insert(row.id.clone());
                return false;
            }
            if row
                .title
                .as_deref()
                .is_none_or(|title| title.trim().is_empty())
            {
                row.title.clone_from(&original.title);
            }
            if row.updated_at.is_none() {
                row.updated_at.clone_from(&original.updated_at);
            }
        }
        true
    });
}

/// Keep a provider's name unchanged. A fallback is display text only:
/// it must never participate in resolution, fuzzy matching or deduplication.
pub(super) fn display_title(title: Option<String>, updated_at: Option<&str>) -> String {
    if let Some(name) = title.filter(|t| !t.trim().is_empty()) {
        return name;
    }
    let untitled = khor_catalog::gui::import_untitled_session();
    match updated_at.and_then(|s| s.parse::<jiff::Timestamp>().ok()) {
        Some(at) => format!(
            "{untitled} · {}",
            at.to_zoned(jiff::tz::TimeZone::UTC)
                .strftime("%Y-%m-%d %H:%M UTC")
        ),
        None => untitled.to_owned(),
    }
}

fn readonly(mut sessions: Vec<CatalogSession>) -> SessionCatalog {
    // Each native row is a separate history file. Even identical directories
    // do not say which copy to read, so withhold both from resolution.
    let mut seen = std::collections::HashSet::new();
    let conflicts: std::collections::BTreeSet<_> = sessions
        .iter()
        .filter(|row| !seen.insert(row.id.clone()))
        .map(|row| row.id.clone())
        .collect();
    sessions.retain(|row| !conflicts.contains(&row.id));
    SessionCatalog {
        conflicts,
        capabilities: CatalogCapabilities {
            list: true,
            ..Default::default()
        },
        sessions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_import::{SessionImportAction, SessionImportReply};
    use crate::{Node, SessionId};
    use serde_json::json;

    #[test]
    fn session_import_titles_use_the_source_timestamp_only_for_unnamed_rows() {
        let at = Some("2026-12-15T13:10:00+08:00");
        assert_eq!(display_title(Some("Project".into()), at), "Project");
        let empty = display_title(None, None);
        assert!(!empty.is_empty());
        assert_eq!(
            display_title(Some("  ".into()), at),
            format!("{empty} · 2026-12-15 05:10 UTC")
        );
        assert_eq!(display_title(None, Some("bad-time")), empty);
    }

    #[test]
    fn local_titles_do_not_change_membership_or_cross_identity_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let make = |id: &str, title: Option<&str>| CatalogSession {
            id: id.to_owned(),
            cwd: root.path().to_owned(),
            title: title.map(str::to_owned),
            updated_at: None,
            archived: None,
        };
        let mut catalog = readonly(vec![
            make("same", None),
            make("conflict", None),
            make("moved", None),
            make("original", Some("Renamed")),
            make("empty", None),
        ]);
        let mut moved = make("moved", Some("Other project"));
        moved.cwd.push("other");
        let local = readonly(vec![
            make("same", Some("Local title")),
            make("conflict", Some("A")),
            make("conflict", Some("B")),
            moved,
            make("original", Some("Older")),
            make("unlisted", Some("Extra")),
        ]);
        fill_titles(&mut catalog, local);
        let titles: Vec<_> = catalog
            .sessions
            .iter()
            .map(|s| s.title.as_deref())
            .collect();
        assert_eq!(titles, [Some("Local title"), Some("Renamed"), None]);
        assert!(catalog.conflicts.contains("conflict"));
        assert!(catalog.conflicts.contains("moved"));
    }

    #[test]
    fn desktop_histories_without_cli_support_readonly_preview_and_import() {
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "session_import::stored::tests::isolated_desktop_worker",
                "--nocapture",
            ])
            .env("KHOR_DESKTOP_CATALOG_TEST", root.path())
            .env("KHOR_VENDOR_HOME", root.path())
            .env("KHOR_PATH", root.path().join("no-cli"))
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("DSH_HOME", root.path().join(".dsh"))
            .env_remove("CODEX_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("KHOR_CODEX")
            .env_remove("KHOR_CLAUDE")
            .env_remove("OPENAI_API_KEY")
            .env_remove("ANTHROPIC_API_KEY")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .contains("desktop sources: 3 previewed and imported read-only")
        );
    }

    // A fresh process owns environment inspection/OnceLocks. Running the
    // ordinary suite never changes the parent test process's HOME or PATH.
    #[test]
    fn isolated_desktop_worker() {
        let Some(root) =
            std::env::var_os("KHOR_DESKTOP_CATALOG_TEST").map(std::path::PathBuf::from)
        else {
            return;
        };
        std::fs::create_dir_all(root.join("no-cli")).unwrap();
        let codex_id = "12345678-1234-7234-8234-123456789abc";
        let claude_id = "22345678-1234-4234-8234-123456789abc";
        let dsh_id = "session-desktop-12345678";
        let write = |relative: &str, data: Vec<u8>| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &data).unwrap();
            (path, data)
        };
        let lines = |rows: &[serde_json::Value]| {
            rows.iter()
                .map(|row| row.to_string() + "\n")
                .collect::<String>()
        };
        let codex = write(&format!(".codex/sessions/2026/12/12/rollout-2026-12-12T10-00-00-{codex_id}.jsonl"), lines(&[
            json!({"type":"session_meta","payload":{"id":codex_id,"cwd":root}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Codex desktop message"}]}}),
        ]).into_bytes());
        write(".codex/session_index.jsonl",lines(&[
            json!({"id":codex_id,"thread_name":"Old name","updated_at":"2026-12-11T00:00:00Z"}),
            json!({"id":codex_id,"thread_name":"Codex desktop title","updated_at":"2026-12-12T00:00:00Z"}),
        ]).into_bytes());
        let claude = write(&format!(".claude/projects/private/{claude_id}.jsonl"), lines(&[
            json!({"type":"user","sessionId":claude_id,"cwd":root,"message":{"role":"user","content":"Claude native message"}}),
            json!({"type":"ai-title","aiTitle":"Claude native title"}),
        ]).into_bytes());
        let text = lines(&[
            json!({"type":"session","version":4,"id":dsh_id,"createdAt":1797033600000i64,"cwd":root}),
            json!({"type":"session/title","data":{"title":"DSH desktop title","source":{"kind":"provider"}}}),
            json!({"type":"user/message","data":{"content":[{"type":"text","text":"DSH desktop message"}]}}),
        ]);
        // Valid raw zstd frames exercise the real streaming decoder.
        let pack = |text: &str| {
            let size = text.len() as u32;
            let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
            frame.extend(size.to_le_bytes());
            frame.extend_from_slice(&((size << 3) | 1).to_le_bytes()[..3]);
            frame.extend(text.as_bytes());
            frame
        };
        let dsh = write(
            &format!(".dsh/sessions/private/{dsh_id}/session.v4.jsonl.zstd"),
            pack(&text),
        );
        let cold = "32345678-1234-7234-8234-123456789abc";
        let header = lines(&[json!({"type":"session_meta","payload":{"id":cold,"cwd":root}})]);
        let message = lines(&[json!({
            "type":"event_msg","payload":{"type":"agent_message","message":"Cold history"}
        })]);
        let archived = write(
            &format!(".codex/sessions/2026/12/12/rollout-2026-12-12T09-00-00-{cold}.jsonl.zst"),
            [pack(&header), pack(&message)].concat(),
        );
        let node = Node::open_hosting(root.clone(), "desktop-readonly-test", true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            // Exercise the same post-probe policy used by Discovery::list,
            // with the real DSH v4 reader and this worker's isolated home.
            // The actual stdio classifier's startup/auth/version boundary is
            // separately covered by acp/tests/session_catalog.rs.
            use super::super::discovery::Discovery;
            use khor_acp::session_catalog::CatalogProbe;
            let dsh_spec = crate::agent_registry::builtin("dsh")
                .unwrap()
                .spec()
                .unwrap();
            let fallback = Discovery::from_probe(
                &node,
                &dsh_spec,
                Ok(CatalogProbe::Unavailable(khor_acp::Refusal::Wont(
                    "native launcher failed before initialize".into(),
                ))),
            )
            .await
            .unwrap();
            assert!(!fallback.verified_adapter);
            assert_eq!(fallback.catalog.sessions.len(), 1);
            assert_eq!(fallback.catalog.sessions[0].id, dsh_id);
            assert_eq!(fallback.catalog.sessions[0].cwd, root);
            let capabilities = &fallback.catalog.capabilities;
            assert!(
                capabilities.list
                    && !capabilities.read
                    && !capabilities.load
                    && !capabilities.resume
                    && !capabilities.fork
                    && !capabilities.archive,
                "native fallback supplies a local catalog, never ACP execution/read capability"
            );
            for error in [
                khor_acp::Refusal::Login("explicit authentication refusal".into()),
                khor_acp::Refusal::Version("unsupported protocol version".into()),
                khor_acp::Refusal::Wont("session/list failed after initialize".into()),
                khor_acp::Refusal::Wont("transport disconnected after initialize".into()),
            ] {
                let said = match &error {
                    khor_acp::Refusal::Login(_) => "Sign in to the agent on the execution machine and refresh",
                    khor_acp::Refusal::Version(_) => "The agent requires a different ACP protocol version",
                    khor_acp::Refusal::Wont(_) => "The agent refused or disconnected during the history request",
                };
                let result = Discovery::from_probe(&node, &dsh_spec, Err(error)).await;
                assert!(
                    matches!(result,Err(message) if message==said),
                    "a protocol refusal cannot read through another source"
                );
            }
            for error in [khor_acp::Refusal::Login("authentication is not unavailable".into()),
                khor_acp::Refusal::Version("version is not unavailable".into())] {
                assert!(Discovery::from_probe(&node,&dsh_spec,Ok(CatalogProbe::Unavailable(error))).await.is_err(),
                    "even an incorrectly classified refusal must not bypass authentication/version boundaries");
            }
            let mut other_profile=dsh_spec.clone();other_profile.args.push("--different-account".into());
            assert!(Discovery::from_probe(&node,&other_profile,Ok(CatalogProbe::Unavailable(
                khor_acp::Refusal::Wont("other profile unavailable".into())
            ))).await.is_err(),"a different launch/account profile cannot use this native reader");
            let directory=root.join(".dsh/sessions");let hidden=root.join(".dsh/sessions-unavailable");
            std::fs::rename(&directory,&hidden).unwrap();
            let empty=Discovery::from_probe(&node,&dsh_spec,Ok(CatalogProbe::Unavailable(
                khor_acp::Refusal::Wont("original startup failure".into())
            ))).await;
            std::fs::rename(&hidden,&directory).unwrap();
            assert!(matches!(empty,Err(error) if error=="The agent refused or disconnected during the history request"),
                "an empty fallback cannot hide the original startup failure");
            let custom = crate::AgentSpec::from_argv(&[
                "unrelated-dsh".into(),
                "--profile".into(),
                "acp".into(),
            ])
            .unwrap();
            assert!(
                Discovery::from_probe(
                    &node,
                    &custom,
                    Ok(CatalogProbe::Unavailable(khor_acp::Refusal::Wont(
                        "custom launcher unavailable".into()
                    ),))
                )
                .await
                .is_err(),
                "a similar display/command name cannot select DSH history"
            );
            let available = Discovery::from_probe(
                &node,
                &dsh_spec,
                Ok(CatalogProbe::Available {
                    catalog: SessionCatalog {
                        conflicts: Default::default(),
                        capabilities: CatalogCapabilities {
                            list: true,
                            ..Default::default()
                        },
                        sessions: vec![],
                    },
                    agent_name: Some("DSH".into()),
                    agent_version: Some("fixture".into()),
                }),
            )
            .await
            .unwrap();
            assert!(
                available.catalog.sessions.is_empty(),
                "a successful empty ACP catalog stays authoritative"
            );

            for (agent, native, title, vendor) in [
                ("codex-acp", codex_id, "Codex desktop title", "codex"),
                ("claude-acp", claude_id, "Claude native title", "claude"),
                ("dsh", dsh_id, "DSH desktop title", "dsh"),
            ] {
                let SessionImportReply::Catalog { value } = node
                    .session_import_here(SessionImportAction::Refresh {
                        agent: agent.into(),
                    })
                    .await
                    .unwrap()
                else {
                    panic!("catalog")
                };
                let source = value
                    .agents
                    .iter()
                    .find(|source| source.agent == agent)
                    .unwrap_or_else(|| panic!("missing source {agent}"));
                assert!(source.read && !source.load && !source.resume && !source.fork);
                let row = value
                    .rows
                    .iter()
                    .find(|row| row.agent == agent && row.native_id == native)
                    .unwrap_or_else(|| {
                        panic!("missing {agent}/{native} ({} rows)", value.rows.len())
                    });
                assert_eq!(row.title, title);
                assert_eq!(Path::new(&row.cwd), root);
                assert!(row.intent.is_none());
                let SessionImportReply::Previewed { id: preview, .. } = node
                    .session_import_here(SessionImportAction::Preview {
                        agent: agent.into(),
                        native_id: native.into(),
                    })
                    .await
                    .unwrap()
                else {
                    panic!("preview")
                };
                assert!(
                    crate::session_content::Observation::read(&root, &SessionId(preview.clone()))
                        .unwrap()
                        .is_none()
                );
                assert!(
                    node.session_import_here(SessionImportAction::Apply {
                        agent: agent.into(),
                        native_id: native.into(),
                        intent: khor_core::session_import::ImportIntent::Import,
                        token: format!("reject-control-{vendor}")
                    })
                    .await
                    .is_err()
                );
                assert!(node.session_import_here(SessionImportAction::Observe {
                    agent: agent.into(), native_id: native.into(),
                }).await.is_err(), "legacy clients cannot create a new read-only import");
                // Seed a pre-upgrade record directly to verify compatibility.
                let SessionImportReply::Observed { id, .. } = node.observe_acp_session(agent,native).await.unwrap()
                else { panic!("observe") };
                assert_eq!(preview, id);
                let observation = crate::session_content::Observation::read(&root, &SessionId(id))
                    .unwrap()
                    .unwrap();
                assert_eq!(observation.reference.agent, vendor);
                assert!(!observation.adopt_on_open);
                assert!(!observation.session().can_control);
            }

            // Reopen the same history with the old synced registration. The
            // existing observation still owns it and preview never forks it.
            node.register_agent(
                "codex-acp",
                &[
                    "npx".into(),
                    "-y".into(),
                    "@agentclientprotocol/codex-acp@2.2.2".into(),
                ],
            )
            .unwrap();
            let SessionImportReply::Catalog { value } = node
                .session_import_here(SessionImportAction::Refresh {
                    agent: "codex-acp".into(),
                })
                .await
                .unwrap()
            else {
                panic!("old Codex catalog")
            };
            let row = value
                .rows
                .iter()
                .find(|row| row.agent == "codex-acp" && row.native_id == codex_id)
                .unwrap();
            let SessionImportReply::Previewed { id, .. } = node
                .preview_acp_session("codex-acp", codex_id)
                .await
                .unwrap()
            else {
                panic!("old Codex preview")
            };
            assert_eq!(row.existing_id.as_deref(), Some(id.as_str()));
            assert!(row.intent.is_none());
            assert_eq!(row.preview_on_demand, None);

            let packed = value.rows.iter().find(|row| row.native_id == cold).unwrap();
            assert_eq!(packed.preview_on_demand, Some(true));
            assert!(packed.existing_id.is_none());
            let cache = root.join(".khor/cache/codex-history");
            assert!(!cache.exists(), "listing must not unpack a cold history");
            let SessionImportReply::Previewed { id, .. } =
                node.preview_acp_session("codex-acp", cold).await.unwrap()
            else {
                panic!("compressed Codex preview")
            };
            let cached = std::fs::read_dir(&cache)
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .find(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(cached).unwrap(),
                format!("{header}{message}")
            );
            let SessionImportReply::Observed { id: saved, .. } =
                node.observe_acp_session("codex-acp", cold).await.unwrap()
            else {
                panic!("compressed Codex observation")
            };
            assert_eq!(saved, id);
            assert_eq!(std::fs::read(&archived.0).unwrap(), archived.1);
            // A different source version must not reuse or publish a partial snapshot.
            let wrong = pack(&header.replace(cold, codex_id));
            let truncated = &archived.1[..archived.1.len() - 1];
            for broken in [wrong.as_slice(), truncated] {
                std::fs::write(&archived.0, broken).unwrap();
                assert!(node.preview_acp_session("codex-acp", cold).await.is_err());
            }
            std::fs::write(&archived.0, &archived.1).unwrap();
            assert_eq!(
                std::fs::read_dir(&cache)
                    .unwrap()
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|ext| ext == "jsonl"))
                    .count(),
                1
            );
        });
        for (path, original) in [codex, archived, claude, dsh] {
            assert_eq!(
                std::fs::read(path).unwrap(),
                original,
                "source files stay unchanged"
            );
        }
        println!("desktop sources: 3 previewed and imported read-only");
    }
}
