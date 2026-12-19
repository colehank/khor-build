//! Read-only ACP observation uses the same journal encoding and rich history
//! projection, under a separate cache root. Its lease never grants execution.
use crate::{
    AgentSpec, Node, SessionId,
    session_content::{Observation, journal},
};
use khor_core::{ObservationNamespace, session_import::SessionImportReply};
use khor_fslock::FileLockExt;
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
    #[serde(default)]
    digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    configuration: Option<serde_json::Value>,
}

const RECEIPT_BYTES: u64 = 64 * 1024;
fn read_receipt(path: &Path) -> Result<Option<Receipt>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(RECEIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > RECEIPT_BYTES {
        return Err("Observation cursor receipt exceeds its byte budget".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}
fn save_receipt(path: &Path, receipt: &Receipt) -> Result<(), String> {
    let bytes = serde_json::to_vec(receipt).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > RECEIPT_BYTES {
        return Err("Observation cursor receipt exceeds its byte budget".into());
    }
    crate::live::write_whole(path, &bytes)
}

impl Node {
    #[cfg(test)]
    pub(crate) async fn observe_acp_session(
        &self,
        agent: &str,
        native: &str,
    ) -> Result<SessionImportReply, String> {
        self.open_observation(agent, native, true).await
    }

    pub(crate) async fn preview_acp_session(
        &self,
        agent: &str,
        native: &str,
    ) -> Result<SessionImportReply, String> {
        self.open_observation(agent, native, false).await
    }

    fn observation_reply(
        &self,
        record: Observation,
        publish: bool,
    ) -> Result<SessionImportReply, String> {
        if !publish {
            let locator = crate::session_content::ContentLocator::observed(
                record.id.clone(),
                &record.reference,
            )?
            .encode()?;
            return Ok(SessionImportReply::Previewed {
                home: self.device_str().into(),
                id: record.id.0,
                locator,
            });
        }
        let id = self.register_observation(record)?;
        Ok(SessionImportReply::Observed {
            home: self.device_str().into(),
            id: id.0,
            changed: true,
        })
    }

    async fn open_observation(
        &self,
        agent: &str,
        native: &str,
        publish: bool,
    ) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        // The import list prefetches visible excerpts. An ephemeral preview
        // only writes to the separate observation cache (refresh.lock), and
        // must not exclude a concurrent explicit import of the same source.
        // Publication still shares the cross-process gate with admission.
        let _admission = publish
            .then(|| admission_lock(self.root(), agent, native))
            .transpose()?;
        let (spec, row, acp_read) = self.observation_candidate(agent, native)?;
        if !acp_read {
            use crate::session_content::{NativeTranscript, Provider};
            let native_agent = crate::session_import::native_history_agent(&spec)
                .ok_or("This launch has no qualified native history reader")?;
            let provider =
                Provider::of(Some(native_agent)).ok_or("Unknown native history reader")?;
            // A cold compressed history may need a seekable snapshot. Keep
            // that disk work outside the async request and transport workers.
            let root = self.root().to_path_buf();
            let id = native.to_owned();
            let expected = row.cwd.clone();
            tokio::task::spawn_blocking(move || {
                let source = NativeTranscript::resolve(
                    &root,
                    provider,
                    &crate::live::clean_leaf(&id),
                    Some(&id),
                )
                .map_err(|reason| format!("Native session history is unavailable: {reason:?}"))?
                .ok_or("The agent listed this session but its native history is unavailable")?;
                if expected.is_absolute()
                    && source
                        .recorded_cwd(&root)
                        .is_some_and(|cwd| !crate::session_import::same_directory(&expected, &cwd))
                {
                    return Err("Session preview is unavailable: identity_conflict".into());
                }
                source.open().map(|_| ()).map_err(|error| error.to_string())
            })
            .await
            .map_err(|error| error.to_string())??;
            let record = Observation::new(
                self.device(),
                self.device(),
                ObservationNamespace::Native,
                native_agent.into(),
                native.into(),
                row.title.unwrap_or_else(|| native.into()),
                Some(row.cwd.display().to_string()),
                None,
            );
            crate::session_import::binding::registration(self.root(), &record.id, &spec)?;
            // Native and ACP observations share the ordinary bound reader.
            // This route never launches, loads, resumes or stops the agent.
            return self.observation_reply(record, publish);
        }
        let mut record = Observation::new(
            self.device(),
            self.device(),
            ObservationNamespace::Acp,
            agent.into(),
            native.into(),
            row.title.unwrap_or_else(|| native.into()),
            Some(row.cwd.display().to_string()),
            None,
        );
        crate::session_import::binding::registration(self.root(), &record.id, &spec)?;
        if let Some(previous) = Observation::read(self.root(), &record.id)? {
            if previous
                .import_spec
                .as_ref()
                .is_some_and(|old| old != &spec)
            {
                return Err("Session preview is unavailable: identity_conflict".into());
            }
            if publish
                && (previous.adopt_on_open
                    || self.live.published_observation(&record.id)?.is_some())
            {
                return Err(
                    "This session already has a control connection; open its existing session"
                        .into(),
                );
            }
            // Keep the same session identity and original admission metadata.
            record = previous;
        }
        record.import_spec = Some(spec);
        // Read first. A failed admission leaves no empty observation on the list.
        self.refresh_observation(&record).await?;
        self.observation_reply(record, publish)
    }

    pub(crate) async fn follow_acp_observation(
        &self,
        id: &SessionId,
    ) -> Result<SessionImportReply, String> {
        self.refuse_unless_hosting()?;
        let record = Observation::read(self.root(), id)?
            .ok_or_else(|| "This session is not a read-only observation".to_owned())?;
        let changed = self.refresh_observation(&record).await?;
        Ok(SessionImportReply::Observed {
            home: self.device_str().into(),
            id: id.0.clone(),
            changed,
        })
    }

    async fn refresh_observation(&self, record: &Observation) -> Result<bool, String> {
        let reference = &record.reference;
        if reference.home != self.device() || reference.namespace != ObservationNamespace::Acp {
            return Err("This observation cannot be refreshed on this home".into());
        }
        let spec = self.agent_or_refuse(&reference.agent)?;
        if record.import_spec.as_ref() != Some(&spec) {
            return Err(
                "The agent configuration changed; reopen this observation from its source".into(),
            );
        }
        let identity = journal::Identity {
            home: self.device(),
            agent: reference.agent.clone(),
            native_id: reference.native_id.clone(),
        };
        let root = cache_root(self.root());
        let directory = identity.directory(&root);
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        // One read per source across windows/processes. No provider execution
        // gate, writer lock or production Journal is touched by this cache lock.
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("refresh.lock"))
            .map_err(|e| e.to_string())?;
        lock.khor_try_lock()
            .map_err(|_| "This observation is already refreshing".to_owned())?;
        let old = journal::Source::find(&root, identity.clone())?;
        let receipt = read_receipt(&directory.join("read.json"))?;
        // A crash between appending a successful batch and saving its cursor
        // forces a complete replacement, so the suffix is never appended twice.
        let previous = receipt.filter(|receipt| {
            receipt.spec == spec
                && old.as_ref().is_some_and(|source| {
                    source.generation() == receipt.generation.as_deref()
                        && source
                            .open()
                            .and_then(|file| file.metadata())
                            .is_ok_and(|meta| meta.len() == receipt.bytes)
                })
        });
        let command = crate::session_import::history_command(self.root(), &spec)?;
        let key = serde_json::to_string(&(self.root(), &spec)).map_err(|e| e.to_string())?;
        let reader = cached_reader(&key, &command).await?;
        let mut read = reader
            .read(
                &reference.native_id,
                record.cwd.as_ref().map(PathBuf::from),
                previous
                    .as_ref()
                    .filter(|r| r.digest.is_some())
                    .and_then(|r| r.cursor.clone()),
            )
            .await
            .map_err(crate::session_import::public_refusal)?;
        let mut digest = if read.replace {
            String::new()
        } else {
            previous
                .as_ref()
                .and_then(|receipt| receipt.digest.clone())
                .unwrap_or_default()
        };
        let mut settings = if read.replace {
            khor_acp::Settings::default()
        } else {
            previous
                .as_ref()
                .and_then(|r| r.configuration.as_ref())
                .and_then(|value| khor_acp::Settings::from_snapshot(value).ok())
                .unwrap_or_default()
        };
        let mut has_settings =
            !read.replace && previous.as_ref().is_some_and(|r| r.configuration.is_some());
        for note in read.updates.iter()? {
            let note = note?;
            has_settings |= settings.observe(&note["update"]);
            let mut hash = blake3::Hasher::new();
            hash.update(digest.as_bytes());
            hash.update(&serde_json::to_vec(&note).map_err(|e| e.to_string())?);
            digest = hash.finalize().to_hex().to_string();
        }
        if let Some(configuration) = &read.configuration {
            settings
                .merge_response(configuration)
                .map_err(crate::session_import::public_refusal)?;
            has_settings = true;
        }
        let configuration = has_settings.then(|| settings.snapshot());
        if let Some(previous) = previous.as_ref().filter(|previous| {
            previous.digest.as_deref() == Some(digest.as_str())
                && (read.replace || read.updates.is_empty())
        }) {
            // A legacy full replay or cursor reset with unchanged history does
            // not create another generation or reset the user's open details.
            let receipt = Receipt {
                configuration: configuration.clone(),
                spec,
                cursor: read.cursor,
                generation: previous.generation.clone(),
                bytes: previous.bytes,
                digest: Some(digest),
            };
            save_receipt(&directory.join("read.json"), &receipt)?;
            return Ok(configuration != previous.configuration);
        }
        let replace = read.replace || previous.is_none();
        let mut writer = journal::Journal::observe(&root, identity.clone(), replace)?;
        for note in read.updates.iter()? {
            let note = note?;
            writer.note(&note)?;
        }
        if replace {
            writer.commit_base()?;
        }
        writer.sync_received_prefix()?;
        let source = journal::Source::find(&root, identity)?
            .ok_or_else(|| "Observation did not publish its history".to_owned())?;
        let receipt = Receipt {
            configuration,
            spec,
            cursor: read.cursor,
            digest: Some(digest),
            generation: source.generation().map(str::to_owned),
            bytes: source
                .open()
                .and_then(|file| file.metadata())
                .map_err(|e| e.to_string())?
                .len(),
        };
        save_receipt(&directory.join("read.json"), &receipt)?;
        Ok(true)
    }
}

/// Configuration is bound to the successfully published observation generation.
/// Native fallback is available only for a known provider launch, never a label.
pub(crate) fn configuration(
    root: &Path,
    identity: &journal::Identity,
    generation: Option<&str>,
) -> Option<(
    Option<serde_json::Value>,
    Option<crate::session_content::Provider>,
)> {
    use crate::session_content::Provider;
    let receipt = read_receipt(&identity.directory(&cache_root(root)).join("read.json")).ok()??;
    if receipt.generation.as_deref() != generation {
        return None;
    }
    let spec = &receipt.spec;
    let provider =
        if spec
            .args
            .iter()
            .any(|arg| arg == "_codexagent" || arg.starts_with("@agentclientprotocol/codex-acp@"))
        {
            Some(Provider::Codex)
        } else if spec.args.iter().any(|arg| {
            arg == "_cagent" || arg.starts_with("@agentclientprotocol/claude-agent-acp@")
        }) {
            Some(Provider::Claude)
        } else {
            None
        };
    Some((receipt.configuration, provider))
}

// Short-lived readers are shared by nodes/windows, never by execution hosts.
// Idle transports close themselves; the bounded pool also drops expired owners.
async fn cached_reader(key: &str, command: &str) -> Result<khor_acp::Reader, String> {
    type Cell = std::sync::Arc<tokio::sync::OnceCell<khor_acp::Reader>>;
    type Pool = std::collections::HashMap<String, (std::time::Instant, Cell)>;
    static READERS: std::sync::OnceLock<std::sync::Mutex<Pool>> = std::sync::OnceLock::new();
    let pool = READERS.get_or_init(Default::default);
    let cell = {
        let mut entries = pool
            .lock()
            .map_err(|_| "Read connection cache poisoned".to_owned())?;
        entries.retain(|_, (_, cell)| cell.get().is_none_or(|reader| !reader.is_closed()));
        if !entries.contains_key(key) && entries.len() >= 8 {
            if let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(key, _)| key.clone())
            {
                entries.remove(&oldest);
            }
        }
        let entry = entries
            .entry(key.into())
            .or_insert_with(|| (std::time::Instant::now(), Default::default()));
        entry.0 = std::time::Instant::now();
        entry.1.clone()
    };
    cell.get_or_try_init(|| async {
        khor_acp::Reader::connect(command)
            .await
            .map_err(crate::session_import::public_refusal)
    })
    .await
    .cloned()
}

pub(crate) fn admission_lock(
    root: &Path,
    agent: &str,
    native: &str,
) -> Result<std::fs::File, String> {
    let directory = root.join(".khor/observation-admission");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let key = blake3::hash(&serde_json::to_vec(&(agent, native)).map_err(|e| e.to_string())?);
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join(format!("{key}.lock")))
        .map_err(|e| e.to_string())?;
    lock.khor_try_lock()
        .map_err(|_| "This session connection is already changing".to_owned())?;
    Ok(lock)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::session_content::{ContentReference, ReadBinding};
    use std::io::Read;
    fn bytes(source: &journal::Source) -> String {
        let mut text = String::new();
        source.open().unwrap().read_to_string(&mut text).unwrap();
        text
    }
    #[tokio::test]
    async fn observation_read_retains_identity_failed_view_and_generation_without_claiming_execution()
     {
        let root = tempfile::tempdir().unwrap();
        let script = root.path().join("observer.py");
        std::fs::write(&script,r#"import json,sys,pathlib
root=pathlib.Path(sys.argv[1])
def send(value):
 print(json.dumps(value),flush=True)
for line in sys.stdin:
 q=json.loads(line); method=q.get('method'); p=q.get('params',{}); result={}
 with (root/'wire.jsonl').open('a') as f: f.write(json.dumps(q)+'\n')
 if method=='initialize': result={'protocolVersion':1,'agentCapabilities':{'loadSession':True,'sessionCapabilities':{'list':{}}},'_meta':{'sessionRead':{'supported':True}}}
 elif method=='session/list': result={'sessions':[{'sessionId':'native-original','cwd':str(root),'title':'Original','archived':False}]}
 elif method=='_session/read':
  cursor=p['replayFrom']['type']=='cursor'
  fail=(root/'fail').exists(); invalid=cursor and (root/'invalidate').exists()
  text='FAILED PREFIX' if fail or invalid else ('suffix' if cursor else 'base')
  send({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':p['sessionId'],'update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':text}}}})
  if fail or invalid:
   if invalid: (root/'invalidate').unlink()
   send({'jsonrpc':'2.0','id':q['id'],'error':{'code':-32602 if invalid else -32603,'message':'invalid cursor' if invalid else 'source failed','data':{'reason':'invalid_cursor' if invalid else 'unavailable'}}});continue
  result={'cursorId':'cursor-next'}
 else:
  raise RuntimeError('An observer attempted '+str(method))
 send({'jsonrpc':'2.0','id':q['id'],'result':result})
"#).unwrap();
        let node = Node::open_hosting(root.path().to_path_buf(), "observer-test", true).unwrap();
        node.register_agent(
            "fixture-reader",
            &[
                "python3".into(),
                script.display().to_string(),
                root.path().display().to_string(),
            ],
        )
        .unwrap();
        node.refresh_import_here("fixture-reader").await.unwrap();
        // Simulate a second window holding the writer gate. An excerpt is
        // still readable, while both publication paths must stay exclusive.
        let importing = admission_lock(root.path(), "fixture-reader", "native-original").unwrap();
        let SessionImportReply::Previewed {
            id: preview,
            locator,
            ..
        } = node
            .preview_acp_session("fixture-reader", "native-original")
            .await
            .unwrap()
        else {
            panic!("previewed")
        };
        assert!(
            Observation::read(root.path(), &SessionId(preview.clone()))
                .unwrap()
                .is_none(),
            "ACP preview writes only the read cache, never the session list"
        );
        assert_eq!(
            crate::session_content::ContentLocator::decode(&locator, &SessionId(preview.clone()))
                .unwrap()
                .home(),
            node.device()
        );
        assert!(admission_lock(root.path(), "fixture-reader", "native-original").is_err());
        assert!(matches!(
            node.observe_acp_session("fixture-reader", "native-original").await,
            Err(message) if message == "This session connection is already changing"
        ));
        drop(importing);
        let SessionImportReply::Observed { id, .. } = node
            .observe_acp_session("fixture-reader", "native-original")
            .await
            .unwrap()
        else {
            panic!("observed")
        };
        let id = SessionId(id);
        assert_eq!(preview, id.0);
        let record = Observation::read(root.path(), &id).unwrap().unwrap();
        assert_eq!(record.reference.native_id, "native-original");
        assert!(!record.adopt_on_open);
        let identity = journal::Identity {
            home: node.device(),
            agent: "fixture-reader".into(),
            native_id: "native-original".into(),
        };
        assert!(
            journal::Source::find(root.path(), identity.clone())
                .unwrap()
                .is_none()
        );
        let cache = cache_root(root.path());
        let first = journal::Source::find(&cache, identity.clone())
            .unwrap()
            .unwrap();
        let binding = ReadBinding::new(id.clone(), ContentReference::observed(&record.reference))
            .unwrap()
            .with_journal_generation(first.generation())
            .unwrap()
            .with_observation_cache(true)
            .unwrap();
        assert!(binding.refreshes_observation());
        let initial = bytes(&first);
        assert!(initial.contains("base"));
        node.follow_acp_observation(&id).await.unwrap();
        let appended = journal::Source::find(&cache, identity.clone())
            .unwrap()
            .unwrap();
        assert_eq!(first.generation(), appended.generation());
        assert!(bytes(&appended).starts_with(&initial));
        let before_failure = bytes(&appended);
        std::fs::write(root.path().join("fail"), "").unwrap();
        assert!(node.follow_acp_observation(&id).await.is_err());
        assert_eq!(before_failure, bytes(&appended));
        assert!(!bytes(&appended).contains("FAILED PREFIX"));
        std::fs::remove_file(root.path().join("fail")).unwrap();
        std::fs::write(root.path().join("invalidate"), "").unwrap();
        node.follow_acp_observation(&id).await.unwrap();
        let replaced = journal::Source::find(&cache, identity.clone())
            .unwrap()
            .unwrap();
        assert_ne!(first.generation(), replaced.generation());
        assert!(!bytes(&replaced).contains("FAILED PREFIX"));
        assert!(
            binding
                .resolve_exact(root.path(), node.device())
                .unwrap()
                .is_some()
        );
        assert!(
            journal::Source::find(root.path(), identity)
                .unwrap()
                .is_none()
        );
        // A pending handoff is an intention, not ownership. The current
        // watching connection remains read-only until an actual host claims it.
        let mut pending = record.clone();
        pending.adopt_on_open = true;
        pending.save(root.path()).unwrap();
        node.follow_acp_observation(&id).await.unwrap();
        assert!(!pending.session().can_control);
        let wire = std::fs::read_to_string(root.path().join("wire.jsonl")).unwrap();
        for line in wire.lines() {
            let q: serde_json::Value = serde_json::from_str(line).unwrap();
            assert!(matches!(
                q["method"].as_str(),
                Some("initialize" | "session/list" | "_session/read")
            ));
        }
    }
}
