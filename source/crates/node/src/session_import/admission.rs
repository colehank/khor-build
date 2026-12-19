//! Execution-home admission. No launch occurs until the source is rechecked.
use super::*;
use crate::session_content::Observation;

impl Node {
    /// Compatibility entry for the GUI agent picker and CLI --gui --resume.
    /// A synced "seen" row supplies the user's selection, never write access.
    /// An existing managed session keeps its ID and ordinary recovery path.
    pub fn resume_agent_session(&self, agent: &str, session: &str) -> Result<SessionId, String> {
        self.refuse_unless_hosting()?;
        let spec = self.agent_or_refuse(agent)?;
        let seen = self
            .agent_seen_row(agent, session)?
            .ok_or_else(|| khor_catalog::msg::resume_unknown_session(session, agent))?;
        let snapshot = read_snapshot(self.root(), agent, &spec)?
            .ok_or("Refresh the list on this machine before resuming a session")?;
        if !snapshot.catalog.sessions.iter().any(|row| {
            row.id == session
                && row.archived != Some(true)
                && stored::same_directory(&row.cwd, Path::new(&seen.cwd))
        }) {
            return Err("Session import is unavailable: identity_conflict".into());
        }
        if let Some(row) = self
            .import_catalog_here()?
            .rows
            .into_iter()
            .find(|row| row.agent == agent && row.native_id == session)
            && row.legacy_readonly == Some(false)
            && let Some(id) = row.existing_id
        {
            return Ok(SessionId(id));
        }
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(self.apply_import(
                agent.to_owned(),
                session.to_owned(),
                ImportIntent::Import,
                crate::link::fresh_hex()?,
            ))?;
        match result {
            SessionImportReply::Imported { id, .. } => Ok(SessionId(id)),
            _ => Err("Unexpected session recovery response".into()),
        }
    }

    pub(super) async fn apply_import(
        &self,
        agent: String,
        native_id: String,
        requested: ImportIntent,
        token: String,
    ) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        if !crate::once::valid(&token)
            || agent.is_empty()
            || agent.len() > 256
            || native_id.is_empty()
            || native_id.len() > 4096
        {
            return Err("Invalid session import action".into());
        }
        let directory = self.root().join(".khor/import-actions").join(&token);
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let spec = self.agent_or_refuse(&agent)?;
        let domain = binding::fingerprint(self.root(), &spec)?;
        let fingerprint =
            serde_json::to_vec(&(self.device_str(), &agent, &native_id, requested, &domain))
                .map_err(|error| error.to_string())?;
        // The cross-process action gate is held through publication.
        // A crash after a fork started is uncertain, never a new fork.
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("action.lock"))
            .map_err(|error| error.to_string())?;
        lock.khor_try_lock()
            .map_err(|_| "This import action is already in progress".to_owned())?;
        let request_path = directory.join("request.json");
        let previous = match crate::session_content::read_metadata(&request_path)? {
            Some(previous) if previous != fingerprint => {
                return Err("Import token was used for another action".into());
            }
            Some(_) => true,
            None => false,
        };
        // A completed original must still have a published exact
        // source. A fork cannot be rediscovered by its parent's ID.
        if previous && requested == ImportIntent::Fork {
            match std::fs::read(directory.join("result.json")) {
                Ok(bytes) => {
                    return serde_json::from_slice(&bytes).map_err(|error| error.to_string());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        let nonce = blake3::hash(token.as_bytes()).to_hex()[..32].to_owned();
        let canonical = native_history_agent(&spec).unwrap_or(&agent);
        let _admission = (requested == ImportIntent::Import)
            .then(|| crate::observation_read::admission_lock(self.root(), canonical, &native_id))
            .transpose()?;
        if requested == ImportIntent::Import {
            let namespace = if native_history_agent(&spec).is_some() {
                ObservationNamespace::Native
            } else {
                ObservationNamespace::Acp
            };
            let id = Observation::id(self.device(), namespace, canonical, &native_id);
            let source = binding::registration(self.root(), &id, &spec)?;
            if self.live.published_observation(&id)?.is_some() {
                // Reconcile a lost acknowledgement, including the gap
                // after Ready but before result.json was flushed.
                if source.is_none() {
                    return Err("Session import is unavailable: already_managed".into());
                }
                Observation::complete_import(self.root(), &id)?;
                return Ok(SessionImportReply::Imported {
                    home: self.device_str().into(),
                    id: id.0,
                    intent: requested,
                });
            }
            if previous
                && !self.live.retryable_import(
                    &id,
                    &self.import_identity(canonical, &native_id),
                    &nonce,
                    namespace == ObservationNamespace::Native
                        && source.as_deref() == Some(agent.as_str()),
                )?
            {
                return Err("Previous import result is uncertain. Refresh the session list before retrying.".into());
            }
        } else if previous {
            return Err(
                "Previous import result is uncertain. Refresh the session list before retrying."
                    .into(),
            );
        }
        let previous_catalog = read_snapshot(self.root(), &agent, &spec)?
            .ok_or("Refresh this source before importing a session")?;
        let selected = previous_catalog
            .catalog
            .sessions
            .iter()
            .find(|row| row.id == native_id)
            .ok_or("Refresh this source before importing a session")?;
        let workspace = previous_catalog
            .workspaces
            .get(&selected.cwd)
            .ok_or("Refresh the source after restoring its working directory")?;
        if binding::directory_key(&selected.cwd).as_ref() != Some(workspace) {
            return Err("Session import is unavailable: identity_conflict".into());
        }
        self.refresh_import_here(&agent).await?;
        let catalog = self.import_catalog_here()?;
        let row = catalog
            .rows
            .into_iter()
            .find(|row| row.agent == agent && row.native_id == native_id)
            .ok_or("This session is archived, already managed, or no longer listed")?;
        if row.intent != Some(requested) {
            return Err(format!(
                "Session import is unavailable: {}",
                row.reason.as_deref().unwrap_or("action_changed")
            ));
        }
        if !Path::new(&row.cwd).is_dir() {
            return Err("The recorded session directory is unavailable".into());
        }
        if binding::directory_key(Path::new(&row.cwd)).as_ref() != Some(workspace)
            || self.agent_or_refuse(&agent)? != spec
            || binding::fingerprint(self.root(), &spec)? != domain
        {
            return Err("Session import is unavailable: identity_conflict".into());
        }
        let id = if requested == ImportIntent::Import {
            if row.takeover != Some(true) {
                return Err("The source cannot confirm a writable import".into());
            }
            let (namespace, identity_agent) = if let Some(native) = native_history_agent(&spec) {
                (ObservationNamespace::Native, native.to_owned())
            } else {
                (ObservationNamespace::Acp, agent.clone())
            };
            let mut record = Observation::new(
                self.device(),
                self.device(),
                namespace,
                identity_agent,
                native_id.clone(),
                row.title,
                Some(row.cwd.clone()),
                None,
            );
            if let Some(existing) = row.existing_id {
                if row.legacy_readonly != Some(true) || existing != record.id.0 {
                    return Err("Session import is unavailable: identity_conflict".into());
                }
                let old = Observation::read(self.root(), &record.id)?
                    .ok_or("The previous read-only session disappeared")?;
                if old
                    .cwd
                    .as_deref()
                    .is_none_or(|cwd| !stored::same_directory(Path::new(cwd), Path::new(&row.cwd)))
                    || old.import_spec.as_ref().is_some_and(|old| old != &spec)
                {
                    return Err("Session import is unavailable: identity_conflict".into());
                }
                record = old;
            }
            binding::bind(self.root(), &record.id, &agent, &spec, workspace)?;
            record.adopt_on_open = true;
            record.import_spec = Some(spec);
            crate::live::write_whole(&request_path, &fingerprint)?;
            self.import_writable(record, nonce).await?
        } else {
            crate::live::write_whole(&request_path, &fingerprint)?;
            let command = Self::agent_launch(&spec)?;
            let root = self.root().to_path_buf();
            let parent = native_id.clone();
            let title = if row.title.is_empty() {
                agent.clone()
            } else {
                format!("{} · 分支", row.title)
            };
            let vendor = agent.clone();
            tokio::task::spawn_blocking(move || {
                crate::gui_host::spawn_gui_host_context(
                    &root,
                    Path::new(&row.cwd),
                    &title,
                    &[command],
                    &vendor,
                    &khor_acp::Environment {
                        fork_from: Some(parent),
                        ..Default::default()
                    },
                )
            })
            .await
            .map_err(|error| error.to_string())??
        };
        let result = SessionImportReply::Imported {
            home: self.device_str().into(),
            id: id.0,
            intent: requested,
        };
        crate::live::write_whole(
            &directory.join("result.json"),
            &serde_json::to_vec(&result).map_err(|error| error.to_string())?,
        )?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_import_legacy_resume_never_uses_a_seen_id_as_write_authority() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open_hosting(root.path().to_owned(), "picker", true).unwrap();
        node.register_agent("other", &["unrelated".into()]).unwrap();
        let mut loaded = node.agents_loaded().unwrap();
        loaded
            .doc
            .set_seen(
                "other",
                &crate::AgentAnswer::Sessions {
                    home: Some(node.device().0),
                    rows: vec![crate::AgentSeen {
                        id: "already-listed".into(),
                        cwd: root.path().display().to_string(),
                        updated_at: None,
                        title: None,
                    }],
                },
            )
            .unwrap();
        loaded.store.flush(&loaded.doc).unwrap();
        drop(loaded);
        let refusal = node
            .resume_agent_session("other", "already-listed")
            .unwrap_err();
        assert!(refusal.contains("Refresh"), "{refusal}");
        assert!(Observation::all(root.path()).unwrap().is_empty());
    }
}
