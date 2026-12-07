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
        let _admission = admission_lock(self.root(), agent, native)?;
        let (spec, row) = self.observation_candidate(agent, native)?;
        let mut record = Observation::new(self.device(), self.device(), ObservationNamespace::Acp,
            agent.into(), native.into(), row.title.unwrap_or_else(|| native.into()),
            Some(row.cwd.display().to_string()), None);
        if let Some(previous) = Observation::read(self.root(), &record.id)? {
            if previous.adopt_on_open || self.live.published_observation(&record.id)?.is_some() {
                return Err("This session already has a control connection; open its existing session".into());
            }
            // Keep the same session identity and original admission metadata.
            record = previous;
        }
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
        let command = Self::agent_launch(&spec)?;
        let key = format!("{}:{}:{}", self.root().display(), command, reference.native_id);
        let reader = cached_reader(&key, &command).await?;
        let read = reader.read(&reference.native_id,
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

// Short-lived readers are shared by nodes/windows, never by execution hosts.
// Idle transports close themselves; the bounded pool also drops expired owners.
async fn cached_reader(key: &str, command: &str) -> Result<khor_acp::Reader, String> {
    type Pool = std::collections::HashMap<String, (std::time::Instant, khor_acp::Reader)>;
    static READERS: std::sync::OnceLock<std::sync::Mutex<Pool>> = std::sync::OnceLock::new();
    let pool = READERS.get_or_init(Default::default);
    {
        let mut entries = pool.lock().map_err(|_| "Read connection cache poisoned".to_owned())?;
        entries.retain(|_,(used,reader)| !reader.is_closed() && used.elapsed().as_secs()<20);
        if let Some((used,reader)) = entries.get_mut(key) { *used=std::time::Instant::now(); return Ok(reader.clone()); }
    }
    let reader = khor_acp::Reader::connect(command).await.map_err(|e|e.said().to_owned())?;
    let mut entries = pool.lock().map_err(|_| "Read connection cache poisoned".to_owned())?;
    if entries.len()>=16 {
        if let Some(oldest)=entries.iter().min_by_key(|(_, (used,_))|*used).map(|(key,_)|key.clone()) { entries.remove(&oldest); }
    }
    entries.insert(key.into(),(std::time::Instant::now(),reader.clone()));
    Ok(reader)
}

pub(crate) fn admission_lock(root: &Path, agent: &str, native: &str) -> Result<std::fs::File, String> {
    let directory = root.join(".khor/observation-admission");
    std::fs::create_dir_all(&directory).map_err(|e|e.to_string())?;
    let key = blake3::hash(&serde_json::to_vec(&(agent,native)).map_err(|e|e.to_string())?);
    let lock=std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(directory.join(format!("{key}.lock"))).map_err(|e|e.to_string())?;
    lock.try_lock().map_err(|_|"This session connection is already changing".to_owned())?;
    Ok(lock)
}
