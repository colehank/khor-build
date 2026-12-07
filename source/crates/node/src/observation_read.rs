//! Read-only ACP observation uses the same journal encoding and rich history
//! projection, under a separate cache root. Its lease never grants execution.
use crate::{session_content::{journal, Observation}, AgentSpec, Node, SessionId};
use khor_core::{ObservationNamespace, session_import::SessionImportReply};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(crate) fn cache_root(root: &Path) -> PathBuf {
    root.join(".khor/readonly-observations")
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    spec: AgentSpec,
    cursor: Option<String>,
    generation: Option<String>,
    bytes: u64,
}

impl Node {
    pub(crate) async fn observe_acp_session(&self, agent: &str, native: &str) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        let (spec, row) = self.observation_candidate(agent, native)?;
        let mut record = Observation::new(self.device(), self.device(), ObservationNamespace::Acp,
            agent.into(), native.into(), row.title.unwrap_or_else(|| native.into()),
            Some(row.cwd.display().to_string()), None);
        record.import_spec = Some(spec);
        // Read first. A failed admission leaves no empty observation on the list.
        self.refresh_observation(&record).await?;
        let id = self.register_observation(record)?;
        Ok(SessionImportReply::Observed { home:self.device_str().into(),id:id.0,changed:true })
    }

    pub(crate) async fn follow_acp_observation(&self, id: &SessionId) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        let record = Observation::read(self.root(), id)?
            .ok_or_else(|| "This session is not a read-only observation".to_owned())?;
        let changed = self.refresh_observation(&record).await?;
        Ok(SessionImportReply::Observed { home:self.device_str().into(),id:id.0.clone(),changed })
    }

    async fn refresh_observation(&self, record: &Observation) -> Result<bool, String> {
        let reference = &record.reference;
        if reference.home != self.device() || reference.namespace != ObservationNamespace::Acp || record.adopt_on_open {
            return Err("This observation cannot be refreshed on this home".into());
        }
        let spec = self.agent_or_refuse(&reference.agent)?;
        if record.import_spec.as_ref() != Some(&spec) {
            return Err("The agent configuration changed; reopen this observation from its source".into());
        }
        let identity = journal::Identity { home:self.device(),agent:reference.agent.clone(),native_id:reference.native_id.clone() };
        let root = cache_root(self.root());
        let directory = identity.directory(&root);
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        // One read per source across windows/processes. No provider execution
        // gate, writer lock or production Journal is touched by this cache lock.
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
            .open(directory.join("refresh.lock")).map_err(|e|e.to_string())?;
        lock.try_lock().map_err(|_| "This observation is already refreshing".to_owned())?;
        let old = journal::Source::find(&root, identity.clone())?;
        let receipt = crate::session_content::read_metadata(&directory.join("read.json"))?
            .map(|bytes| serde_json::from_slice::<Receipt>(&bytes).map_err(|e|e.to_string())).transpose()?;
        // A crash between appending a successful batch and saving its cursor
        // forces a complete replacement, so the suffix is never appended twice.
        let previous = receipt.filter(|receipt| receipt.spec == spec && old.as_ref().is_some_and(|source| {
            source.generation() == receipt.generation.as_deref()
                && source.open().and_then(|file|file.metadata()).is_ok_and(|meta|meta.len()==receipt.bytes)
        }));
        let read = khor_acp::read_session(&Self::agent_launch(&spec)?, &reference.native_id,
            record.cwd.as_ref().map(PathBuf::from), previous.as_ref().and_then(|r|r.cursor.clone()))
            .await.map_err(|e|e.said().to_owned())?;
        if read.updates.is_empty() && !read.replace && previous.as_ref().is_some_and(|r|r.cursor==read.cursor) {
            return Ok(false);
        }
        let mut writer = journal::Journal::observe(&root, identity.clone(), read.replace || previous.is_none())?;
        for note in &read.updates { writer.note(note)?; }
        writer.commit_base()?;
        writer.sync_received_prefix()?;
        let source = journal::Source::find(&root, identity)?
            .ok_or_else(|| "Observation did not publish its history".to_owned())?;
        let receipt = Receipt { spec,cursor:read.cursor,generation:source.generation().map(str::to_owned),
            bytes:source.open().and_then(|file|file.metadata()).map_err(|e|e.to_string())?.len() };
        crate::session_content::write_metadata(&directory.join("read.json"),
            &serde_json::to_vec(&receipt).map_err(|e|e.to_string())?)?;
        Ok(true)
    }
}
