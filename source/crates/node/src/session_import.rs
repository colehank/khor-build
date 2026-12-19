//! All ACP providers use this catalog and admission path. Reads do not launch
//! agents; explicit refresh and apply run only at the authenticated source home.
use crate::{AgentSpec, KindSurface, Node, SessionId};
pub use khor_core::session_import::*;
use khor_core::{ObservationNamespace, recovery::RecoveryExecution};
use khor_fslock::FileLockExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod admission;
pub(crate) mod binding;
mod discovery;
mod dsh_auth;
#[cfg(any(windows, target_os = "macos"))]
mod dsh_desktop;
pub(crate) mod exclusive;
mod external_owner;
pub(crate) use discovery::{LOGIN as IMPORT_LOGIN, history_command, public_refusal};
mod stored;
pub(crate) use stored::same_directory;

type ImportSources = std::collections::HashMap<(String, String), SessionId>;

const MAX_CACHE: usize = 4 * 1024 * 1024;
const FRESH_MS: i64 = 60_000;

pub(crate) fn audited_external_source(agent: &str, spec: &AgentSpec) -> bool {
    external_owner::audited(agent, spec).is_some()
}

/// Only the shipped, exact upstream launches qualify for an existing native
/// history reader. A user-defined agent with the same name is not that source.
pub(crate) fn native_history_agent(spec: &AgentSpec) -> Option<&'static str> {
    for (registered, native) in [
        ("claude-acp", "claude"),
        ("codex-acp", "codex"),
        ("dsh", "dsh"),
    ] {
        let official = crate::agent_registry::builtin(registered).and_then(|known| known.spec());
        if official
            .as_ref()
            .is_some_and(|official| official.command == spec.command && official.args == spec.args)
        {
            return Some(native);
        }
    }
    // Synced registrations retain the argv from the release that created
    // them. Keep the exact previously shipped pins readable without changing
    // what will launch, accepting arbitrary package versions or extra flags.
    if spec.command == "npx"
        && let [yes, package] = spec.args.as_slice()
        && yes == "-y"
    {
        return match package.as_str() {
            "@agentclientprotocol/codex-acp@1.7.0" | "@agentclientprotocol/codex-acp@2.2.2" => {
                Some("codex")
            }
            "@agentclientprotocol/claude-agent-acp@0.70.0"
            | "@agentclientprotocol/claude-agent-acp@0.94.0" => Some("claude"),
            _ => None,
        };
    }
    None
}

/// Aliases are proven by identical launch specifications. The final two names
/// are only the explicit migration bridge from Khor's old built-in adapters to
/// the exact shipped upstream ACP launches; custom overrides are never guessed.
fn agent_aliases(agent: &str, spec: &AgentSpec, agents: &[(String, AgentSpec)]) -> Vec<String> {
    let mut aliases: Vec<String> = agents
        .iter()
        .filter(|(_, other)| other == spec)
        .map(|(name, _)| name.clone())
        .collect();
    if !aliases.iter().any(|name| name == agent) {
        aliases.push(agent.into());
    }
    if let Some(native) = native_history_agent(spec) {
        aliases.push(native.into());
    }
    aliases
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    #[serde(default)]
    workspaces: std::collections::HashMap<PathBuf, String>,
    #[serde(default)]
    installation: exclusive::Installation,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    exclusive_cli: Option<String>,
    spec: AgentSpec,
    at_ms: i64,
    catalog: khor_acp::SessionCatalog,
    #[serde(default)]
    external_owners: external_owner::Owners,
}
fn snapshot_path(root: &Path, agent: &str) -> PathBuf {
    root.join(".khor/import-catalog")
        .join(format!("{}.json", blake3::hash(agent.as_bytes()).to_hex()))
}
#[derive(Serialize, Deserialize)]
struct Failure {
    spec: AgentSpec,
    at_ms: i64,
    reason: String,
}
fn read_failure(root: &Path, agent: &str, spec: &AgentSpec) -> Option<Failure> {
    let bytes = std::fs::read(snapshot_path(root, agent).with_extension("failed.json")).ok()?;
    if bytes.len() > 16 * 1024 {
        return None;
    }
    let failure: Failure = serde_json::from_slice(&bytes).ok()?;
    (failure.spec == *spec).then_some(failure)
}
fn read_snapshot(root: &Path, agent: &str, spec: &AgentSpec) -> Result<Option<Snapshot>, String> {
    let path = snapshot_path(root, agent);
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    if bytes.len() > MAX_CACHE {
        return Err("ACP import snapshot exceeds its byte budget".into());
    }
    let snapshot: Snapshot = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    Ok((snapshot.spec == *spec
        && snapshot
            .profile
            .as_ref()
            .is_none_or(|domain| exclusive::profile(root, spec).as_ref() == Some(domain)))
    .then_some(snapshot))
}

fn external_snapshot(
    root: &Path,
    agent: &str,
    spec: &AgentSpec,
    require_fresh: bool,
) -> Result<Option<Snapshot>, String> {
    let failed = snapshot_path(root, agent).with_extension("failed.json");
    let no_failure = matches!(std::fs::symlink_metadata(failed), Err(error) if error.kind() == std::io::ErrorKind::NotFound);
    if external_owner::audited(agent, spec).is_none() || !no_failure {
        return Ok(None);
    }
    let Some(snapshot) = read_snapshot(root, agent, spec)? else {
        return Ok(None);
    };
    let now = crate::live::now_ms();
    if now < snapshot.at_ms
        || require_fresh && now - snapshot.at_ms > FRESH_MS
        || !snapshot.catalog.capabilities.list
    {
        return Ok(None);
    }
    Ok(Some(snapshot))
}

/// Read only the immutable registration and native evidence at a recovery
/// boundary. Never initialize a Node, claim a store or create an identity.
pub(crate) fn external_recovery_ended(
    root: &Path,
    native: &crate::session_content::journal::Identity,
    expected: &AgentSpec,
    expected_cwd: &Path,
    require_fresh: bool,
    journal_ended: bool,
) -> Result<bool, String> {
    let registry = khor_sync::store::read_snapshot::<khor_sync::agents::AgentDoc>(
        &khor_sync::agents::agents_dir(root),
        0,
    )?;
    let current = registry
        .get(&native.agent)
        .or_else(|| crate::agent_registry::builtin(&native.agent).and_then(|agent| agent.spec()));
    if current.as_ref() != Some(expected) {
        return Ok(false);
    }
    let Some(snapshot) = external_snapshot(root, &native.agent, expected, require_fresh)? else {
        return Ok(false);
    };
    let Some(row) = snapshot
        .catalog
        .sessions
        .iter()
        .find(|row| row.id == native.native_id && row.archived != Some(true))
    else {
        return Ok(false);
    };
    let Ok(cwd) = expected_cwd.canonicalize() else {
        return Ok(false);
    };
    if Some(cwd) != row.cwd.canonicalize().ok()
        || !(snapshot.catalog.capabilities.resume || snapshot.catalog.capabilities.load)
    {
        return Ok(false);
    }
    if journal_ended {
        Ok(external_owner::quiescent(
            root,
            &native.agent,
            &snapshot,
            &native.native_id,
        ))
    } else {
        Ok(
            external_owner::executions(root, &native.agent, &snapshot).get(&native.native_id)
                == Some(&RecoveryExecution::Ended),
        )
    }
}

/// Missing lifecycle evidence is never interpreted as a free execution slot.
fn intent(
    caps: &khor_acp::CatalogCapabilities,
    row: &khor_acp::CatalogSession,
    execution: RecoveryExecution,
    fresh: bool,
) -> (Option<ImportIntent>, Option<String>) {
    let reason = if !fresh {
        Some("stale")
    } else if row.archived == Some(true) {
        Some("archived")
    } else if !row.cwd.is_absolute() {
        Some("directory_unknown")
    } else if !row.cwd.is_dir() {
        Some("directory_unavailable")
    } else if execution == RecoveryExecution::Ended && (caps.resume || caps.load) {
        return (Some(ImportIntent::Import), None);
    } else if caps.fork {
        let reason = if execution == RecoveryExecution::Live {
            "running_elsewhere"
        } else if caps.load || caps.resume {
            "owner_unknown"
        } else {
            "restore_unsupported"
        };
        return (Some(ImportIntent::Fork), Some(reason.into()));
    } else if execution == RecoveryExecution::Live {
        Some("running_elsewhere")
    } else if !(caps.load || caps.resume) {
        Some("restore_unsupported")
    } else {
        Some("owner_unknown")
    };
    (None, reason.map(str::to_owned))
}

pub(crate) fn seed_native_history(
    root: &Path,
    id: &SessionId,
    identity: &crate::session_content::journal::Identity,
    cwd: &Path,
    journal: &mut crate::session_content::journal::Journal,
) -> Result<(), String> {
    let record = crate::session_content::Observation::for_claim(root, id)?
        .ok_or("Missing native history admission")?;
    if identity.agent != "dsh"
        || record.reference.namespace != ObservationNamespace::Native
        || !record.adopt_on_open
        || record.reference.native_id != identity.native_id
        || record.import_spec.as_ref()
            != crate::agent_registry::builtin("dsh")
                .and_then(|known| known.spec())
                .as_ref()
    {
        return Err("Resume did not supply a verified history replay".into());
    }
    let path = crate::dsh_sessions::verified_file(
        &crate::adaptor::dsh_home(root),
        &identity.native_id,
        cwd,
    )
    .ok_or("The DSH history no longer matches the selected session")?;
    crate::dsh_sessions::seed_journal(&path, &identity.native_id, journal)
}

impl Node {
    pub(crate) fn observation_candidate(
        &self,
        agent: &str,
        native: &str,
    ) -> Result<(AgentSpec, khor_acp::CatalogSession, bool), String> {
        let spec = self.agent_or_refuse(agent)?;
        let snapshot = read_snapshot(self.root(), agent, &spec)?.ok_or_else(|| {
            "Refresh this agent's session list before opening its history".to_owned()
        })?;
        if !snapshot.catalog.capabilities.read && native_history_agent(&spec).is_none() {
            return Err("This agent does not advertise read-only session history".into());
        }
        let row = snapshot
            .catalog
            .sessions
            .into_iter()
            .find(|row| row.id == native && row.archived != Some(true))
            .ok_or_else(|| "The source session is no longer in this catalog".to_owned())?;
        Ok((spec, row, snapshot.catalog.capabilities.read))
    }
    fn import_identity(
        &self,
        agent: &str,
        native: &str,
    ) -> crate::session_content::journal::Identity {
        crate::session_content::journal::Identity {
            home: self.device(),
            agent: agent.to_owned(),
            native_id: native.to_owned(),
        }
    }

    fn import_sources(&self) -> Result<(ImportSources, crate::live::ImportActivity), String> {
        let mut out = ImportSources::new();
        let roster = self.roster_loaded()?;
        // Only local live rows and saved observations carry a native identity.
        // Reuse one process snapshot for both the row and its running state.
        let (rows, activity) = self.live.import_rows(|id| roster.doc.entry(id).is_some());
        let observations = crate::session_content::ObservationKind.rows(self)?;
        for row in rows.iter().chain(&observations) {
            if row.home != self.device() || !super::listed(&roster.doc, row) {
                continue;
            }
            if let Some(reference) = row
                .observation
                .as_ref()
                .filter(|reference| reference.home == self.device())
            {
                out.insert(
                    (reference.agent.clone(), reference.native_id.clone()),
                    row.id.clone(),
                );
            }
            if let Some(directory) = self.live.dir_of(&row.id) {
                if let Some(identity) = crate::session_content::journal::bound_identity(&directory)?
                    .filter(|identity| identity.home == self.device())
                {
                    out.insert((identity.agent, identity.native_id), row.id.clone());
                }
            }
            if let Some((_, identity)) = self.live.legacy_gui_source(&row.id)? {
                out.insert((identity.agent, identity.native_id), row.id.clone());
            }
        }
        Ok((out, activity))
    }

    pub(crate) fn import_execution(
        &self,
        agent: &str,
        native: &str,
        running: &std::collections::HashSet<String>,
    ) -> Result<RecoveryExecution, String> {
        let external = self.external_import_executions(agent)?.remove(native);
        self.import_execution_with_external(agent, native, running, external, false)
    }
    fn import_execution_with_external(
        &self,
        agent: &str,
        native: &str,
        running: &std::collections::HashSet<String>,
        external: Option<RecoveryExecution>,
        verified_native: bool,
    ) -> Result<RecoveryExecution, String> {
        if running.contains(native) || external == Some(RecoveryExecution::Live) {
            return Ok(RecoveryExecution::Live);
        }
        let identity = self.import_identity(agent, native);
        if self.live.observed_execution_ended(&identity)? {
            return Ok(RecoveryExecution::Ended);
        }
        if external == Some(RecoveryExecution::Ended)
            && self
                .live
                .external_recovery_unblocked(&identity, verified_native)?
        {
            return Ok(RecoveryExecution::Ended);
        }
        Ok(RecoveryExecution::Unknown)
    }
    fn external_import_executions(
        &self,
        agent: &str,
    ) -> Result<std::collections::BTreeMap<String, RecoveryExecution>, String> {
        let spec = self.agent_or_refuse(agent)?;
        let Some(snapshot) = external_snapshot(self.root(), agent, &spec, true)? else {
            return Ok(Default::default());
        };
        if snapshot.external_owners.is_empty() {
            return Ok(Default::default());
        }
        Ok(external_owner::executions(self.root(), agent, &snapshot))
    }
    #[cfg(test)]
    pub(crate) fn external_import_ended(
        &self,
        agent: &str,
        native: &str,
        expected: &AgentSpec,
        expected_cwd: &Path,
    ) -> Result<bool, String> {
        let identity = self.import_identity(agent, native);
        Ok(self.live.external_recovery_unblocked(&identity, false)?
            && external_recovery_ended(
                self.root(),
                &identity,
                expected,
                expected_cwd,
                true,
                false,
            )?)
    }

    fn import_catalog_here(&self) -> Result<ImportCatalog, String> {
        let now = crate::live::now_ms();
        let mut out = ImportCatalog {
            home: self.device_str().into(),
            at_ms: now,
            agents: Vec::new(),
            rows: Vec::new(),
        };
        let (existing, activity) = self.import_sources()?;
        let agents = self.agents()?;
        let compressed = std::cell::OnceCell::new();
        let dsh_missing = std::cell::OnceCell::new();
        let mut workspace_keys = std::collections::HashMap::new();
        let mut sources: std::collections::HashMap<(String, String), (usize, i64)> =
            std::collections::HashMap::new();
        for (agent, spec) in &agents {
            let snapshot = read_snapshot(self.root(), agent, spec)?;
            let failure = read_failure(self.root(), agent, spec);
            let external = self.external_import_executions(agent)?;
            let caps = snapshot
                .as_ref()
                .map(|snapshot| snapshot.catalog.capabilities.clone())
                .unwrap_or_default();
            let provider = native_history_agent(spec);
            use khor_sync::agents::Origin;
            let source = match &spec.origin {
                Some(Origin::Builtin { .. }) => "builtin",
                Some(Origin::Registry { .. }) => "registry",
                Some(Origin::Custom) => "custom",
                None => "legacy",
            };
            out.agents.push(ImportAgent {
                agent: agent.clone(),
                source: Some(source.into()),
                version: caps.version.clone(),
                cli: snapshot.as_ref().and_then(|s| s.installation.cli),
                desktop: snapshot.as_ref().and_then(|s| s.installation.desktop),
                cli_version: snapshot.as_ref().and_then(|s| s.exclusive_cli.clone()),
                history: snapshot.as_ref().map(|s| !s.catalog.sessions.is_empty()),
                authenticated: match &failure {
                    Some(failure) => (failure.reason == discovery::LOGIN).then_some(false),
                    None => snapshot.as_ref().and_then(|s| s.installation.authenticated),
                },
                create: snapshot.as_ref().map(|_| caps.initialized),
                release: snapshot.as_ref().map(|_| caps.close),
                at_ms: failure
                    .as_ref()
                    .map(|f| f.at_ms)
                    .or_else(|| snapshot.as_ref().map(|s| s.at_ms)),
                status: if failure.is_some() {
                    "failed"
                } else if snapshot.is_none() {
                    "unasked"
                } else if !caps.list {
                    "cannot"
                } else {
                    "sessions"
                }
                .into(),
                reason: failure.as_ref().map(|f| f.reason.clone()),
                load: caps.load,
                resume: caps.resume,
                fork: caps.fork,
                archive: caps.archive,
                read: caps.read || provider.is_some(),
            });
            let Some(snapshot) = snapshot else {
                continue;
            };
            let aliases = agent_aliases(agent, spec, &agents);
            let packed = (provider == Some("codex") && !caps.read).then(|| {
                compressed.get_or_init(|| {
                    crate::adaptor::codex::Codex::at(crate::adaptor::codex_home(self.root()))
                        .compressed_ids()
                })
            });
            let signature = serde_json::to_string(spec).map_err(|error| error.to_string())?;
            let fresh =
                failure.is_none() && now >= snapshot.at_ms && now - snapshot.at_ms <= FRESH_MS;
            let exclusive_provider = exclusive::provider(&snapshot);
            for native_id in snapshot.catalog.conflicts {
                out.rows.push(ImportRow {
                    agent: agent.clone(),
                    native_id,
                    title: stored::display_title(None, None),
                    cwd: String::new(),
                    updated_at: None,
                    intent: None,
                    reason: Some("identity_conflict".into()),
                    execution: Some(RecoveryExecution::Unknown),
                    existing_id: None,
                    preview: Some(false),
                    legacy_readonly: Some(false),
                    takeover: Some(false),
                    preview_on_demand: None,
                });
            }
            for row in snapshot.catalog.sessions {
                if row.archived == Some(true) {
                    continue;
                }
                let source = (signature.clone(), row.id.clone());
                if sources
                    .get(&source)
                    .is_some_and(|(_, at)| *at >= snapshot.at_ms)
                {
                    continue;
                }
                let identity_agent = exclusive_provider.unwrap_or(agent);
                let execution = self.import_execution_with_external(
                    identity_agent,
                    &row.id,
                    &activity.running,
                    exclusive_provider
                        .map(|provider| exclusive::execution(self.root(), provider, &row))
                        .or_else(|| external.get(&row.id).copied()),
                    exclusive_provider.is_some(),
                )?;
                let (mut intent, mut reason) = intent(&caps, &row, execution, fresh);
                let existing_id = provider
                    .and_then(|name| activity.owner(name, &row.id))
                    .or_else(|| {
                        aliases
                            .iter()
                            .find_map(|alias| existing.get(&(alias.clone(), row.id.clone())))
                    })
                    .map(|id| id.0.clone());
                let legacy = if let Some(id) = existing_id.as_ref().map(|id| SessionId(id.clone()))
                {
                    self.live.published_observation(&id)?.is_none()
                        && crate::session_content::Observation::read(self.root(), &id)?.is_some()
                } else {
                    false
                };
                if existing_id.is_some() && !legacy {
                    intent = None;
                    reason = Some("already_managed".into());
                } else if snapshot.installation.authenticated == Some(false)
                    || failure
                        .as_ref()
                        .is_some_and(|f| f.reason == discovery::LOGIN)
                    || (exclusive_provider == Some("dsh")
                        && *dsh_missing.get_or_init(|| dsh_auth::missing(self.root())))
                {
                    intent = None;
                    reason = Some("auth_required".into());
                } else if intent == Some(ImportIntent::Import)
                    && exclusive_provider.is_none()
                    && (provider.is_some() || !caps.load)
                {
                    // Claude currently accepts two concurrent loads. A historical
                    // PID release cannot prevent its next external writer.
                    intent = None;
                    reason = Some("owner_unknown".into());
                }
                if intent == Some(ImportIntent::Import) {
                    let current = workspace_keys
                        .entry(row.cwd.clone())
                        .or_insert_with(|| binding::directory_key(&row.cwd));
                    match snapshot.workspaces.get(&row.cwd) {
                        Some(key) if current.as_ref() == Some(key) => (),
                        saved => {
                            intent = None;
                            reason = Some(
                                if saved.is_some() {
                                    "identity_conflict"
                                } else {
                                    "stale"
                                }
                                .into(),
                            );
                        }
                    }
                }
                let conflict = existing_id.as_ref().is_some_and(|id| {
                    binding::registration(self.root(), &SessionId(id.clone()), spec).is_err()
                });
                if conflict {
                    intent = None;
                    reason = Some("identity_conflict".into());
                }
                let candidate = ImportRow {
                    agent: agent.clone(),
                    preview: Some(!conflict && (caps.read || provider.is_some())),
                    legacy_readonly: Some(!conflict && legacy),
                    takeover: Some(intent == Some(ImportIntent::Import)),
                    preview_on_demand: packed
                        .is_some_and(|ids| ids.contains(&row.id))
                        .then_some(true),
                    native_id: row.id,
                    title: stored::display_title(row.title, row.updated_at.as_deref()),
                    cwd: row.cwd.display().to_string(),
                    updated_at: row.updated_at,
                    intent,
                    reason,
                    execution: Some(execution),
                    existing_id: existing_id.filter(|_| !conflict),
                };
                if let Some((index, at)) = sources.get_mut(&source) {
                    out.rows[*index] = candidate;
                    *at = snapshot.at_ms;
                } else {
                    sources.insert(source, (out.rows.len(), snapshot.at_ms));
                    out.rows.push(candidate);
                }
            }
        }
        out.rows.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.agent.cmp(&b.agent))
                .then_with(|| a.native_id.cmp(&b.native_id))
        });
        Ok(out)
    }

    pub(crate) async fn refresh_import_here(&self, agent: &str) -> Result<(), String> {
        self.refuse_unless_hosting()?;
        let spec = self.agent_or_refuse(agent)?;
        let result = self.refresh_import_snapshot(agent).await;
        let path = snapshot_path(self.root(), agent).with_extension("failed.json");
        match &result {
            Ok(()) => {
                let _ = std::fs::remove_file(path);
            }
            Err(reason) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let failure = Failure {
                    spec,
                    at_ms: crate::live::now_ms(),
                    reason: reason.chars().take(2048).collect(),
                };
                crate::live::write_whole(
                    &path,
                    &serde_json::to_vec(&failure).map_err(|e| e.to_string())?,
                )?;
            }
        }
        result
    }
    async fn refresh_import_snapshot(&self, agent: &str) -> Result<(), String> {
        self.refuse_unless_hosting()?;
        // Serialize this provider's small atomic snapshot publication across
        // processes. This gate is separate from the execution reservation.
        let path = snapshot_path(self.root(), agent);
        std::fs::create_dir_all(path.parent().expect("catalog directory"))
            .map_err(|error| error.to_string())?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))
            .map_err(|error| error.to_string())?;
        lock.khor_try_lock()
            .map_err(|_| "This source is already refreshing its catalog".to_owned())?;
        let spec = self.agent_or_refuse(agent)?;
        let initial_profile = exclusive::profile(self.root(), &spec);
        let discovery::Discovery {
            mut catalog,
            verified_adapter,
        } = discovery::Discovery::list(self, &spec).await?;
        let external_owners = if verified_adapter && catalog.capabilities.list {
            if let Some(native) = external_owner::audited(agent, &spec) {
                // The two exact audited upstream pins exclude archived rows
                // by default. Do not apply this fact to older or custom argv.
                external_owner::qualify_unarchived(agent, &spec, &mut catalog);
                let previous = read_snapshot(self.root(), agent, &spec)?;
                let root = self.root().to_path_buf();
                let listed = catalog.clone();
                tokio::task::spawn_blocking(move || {
                    external_owner::collect(&root, native, &listed, previous.as_ref())
                })
                .await
                .map_err(|error| error.to_string())?
            } else {
                Default::default()
            }
        } else {
            Default::default()
        };
        // Preserve the existing recovery source lookup as well as the richer
        // import snapshot. A fresh catalog never changes a provider identity.
        let answer = if catalog.capabilities.list {
            crate::AgentAnswer::Sessions {
                home: Some(self.device().0),
                rows: catalog
                    .sessions
                    .iter()
                    .map(|row| crate::AgentSeen {
                        id: row.id.clone(),
                        cwd: row.cwd.display().to_string(),
                        title: row.title.clone(),
                        updated_at: row.updated_at.clone(),
                    })
                    .collect(),
            }
        } else {
            crate::AgentAnswer::Cannot {
                home: Some(self.device().0),
            }
        };
        let exclusive_cli = if verified_adapter {
            exclusive::verified_cli(&spec).await
        } else {
            None
        };
        let installation = exclusive::installation(self.root(), &spec, verified_adapter).await;
        if self.agent_or_refuse(agent)? != spec
            || initial_profile.is_some()
                && initial_profile != exclusive::profile(self.root(), &spec)
        {
            return Err("The agent configuration changed during discovery".into());
        }
        let mut loaded = self.agents_loaded()?;
        loaded.doc.set_seen(agent, &answer)?;
        loaded.store.flush(&loaded.doc)?;
        let snapshot = Snapshot {
            workspaces: binding::workspaces(&catalog),
            installation,
            profile: exclusive::profile(self.root(), &spec),
            exclusive_cli,
            spec,
            at_ms: crate::live::now_ms(),
            catalog,
            external_owners,
        };
        let bytes = serde_json::to_vec(&snapshot).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_CACHE {
            return Err("ACP import snapshot exceeds its byte budget".into());
        }
        crate::live::write_whole(&path, &bytes)
    }

    pub(crate) async fn session_import_here(
        &self,
        action: SessionImportAction,
    ) -> Result<SessionImportReply, String> {
        if serde_json::to_vec(&action)
            .map_err(|error| error.to_string())?
            .len()
            > 16 * 1024
        {
            return Err("Import request exceeds its metadata budget".into());
        }
        match action {
            SessionImportAction::Inventory => Ok(SessionImportReply::Inventory {
                home: self.device_str().into(),
                value: crate::agent_fleet::inventory(),
            }),
            SessionImportAction::Observe { .. } => {
                Err("Saving read-only imports is no longer supported. Use a temporary preview or update the client.".into())
            }
            SessionImportAction::Preview { agent, native_id } => {
                self.preview_acp_session(&agent, &native_id).await
            }
            SessionImportAction::Follow { id } => self.follow_acp_observation(&SessionId(id)).await,
            SessionImportAction::Read => Ok(SessionImportReply::Catalog {
                value: self.import_catalog_here()?,
            }),
            SessionImportAction::Refresh { agent } => {
                self.refresh_import_here(&agent).await?;
                Ok(SessionImportReply::Catalog {
                    value: self.import_catalog_here()?,
                })
            }
            SessionImportAction::Apply {
                agent,
                native_id,
                intent: requested,
                token,
            } => {
                self.apply_import(agent,native_id,requested,token).await
            }
        }
    }

    pub(crate) fn import_recovery_support(
        &self,
        agent: &str,
        native: &str,
    ) -> Option<khor_core::recovery::RecoverySupport> {
        let spec = self.agent(agent).ok().flatten()?;
        let snapshot = read_snapshot(self.root(), agent, &spec).ok().flatten()?;
        if !snapshot
            .catalog
            .sessions
            .iter()
            .any(|row| row.id == native && row.archived != Some(true))
        {
            return None;
        }
        if snapshot.catalog.capabilities.resume {
            Some(khor_core::recovery::RecoverySupport::Resume)
        } else if snapshot.catalog.capabilities.load {
            Some(khor_core::recovery::RecoverySupport::Load)
        } else {
            None
        }
    }
    pub(crate) fn import_recovery_metadata(
        &self,
        agent: &str,
        native: &str,
    ) -> Option<crate::AgentSeen> {
        let spec = self.agent(agent).ok().flatten()?;
        let snapshot = read_snapshot(self.root(), agent, &spec).ok().flatten()?;
        let row = snapshot
            .catalog
            .sessions
            .into_iter()
            .find(|row| row.id == native && row.archived != Some(true))?;
        Some(crate::AgentSeen {
            id: row.id,
            cwd: row.cwd.display().to_string(),
            title: row.title,
            updated_at: row.updated_at,
        })
    }
    pub(crate) async fn recheck_import_recovery(
        &self,
        agent: &str,
        native: &str,
    ) -> Result<(), String> {
        self.refresh_import_here(agent).await?;
        if self.import_recovery_support(agent, native).is_none() {
            return Err("The source no longer offers this unarchived recoverable session".into());
        }
        if self.import_execution(agent, native, &self.live.import_running_ids())?
            != RecoveryExecution::Ended
        {
            return Err("The original execution is no longer confirmed ended".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_import_aliases_require_an_identical_launch_and_never_titles() {
        let spec = AgentSpec::from_argv(&["fixture-acp".into(), "--acp".into()]).unwrap();
        let other = AgentSpec::from_argv(&["different-acp".into()]).unwrap();
        let agents = vec![
            ("one".into(), spec.clone()),
            ("alias".into(), spec.clone()),
            ("other".into(), other),
        ];
        let aliases = agent_aliases("one", &spec, &agents);
        assert!(aliases.iter().any(|name| name == "alias"));
        assert!(
            !aliases
                .iter()
                .any(|name| name == "other" || name == "claude" || name == "codex")
        );
        let official = crate::agent_registry::builtin("codex-acp")
            .unwrap()
            .argv
            .unwrap();
        let official =
            AgentSpec::from_argv(&official.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .unwrap();
        assert!(
            agent_aliases("codex-acp", &official, &[])
                .iter()
                .any(|name| name == "codex")
        );
    }

    #[test]
    fn session_import_keeps_shipped_pins_but_not_custom_launches() {
        let launch = |package: &str| {
            AgentSpec::from_argv(&["npx".into(), "-y".into(), package.into()]).unwrap()
        };
        for (package, provider) in [
            ("@agentclientprotocol/codex-acp@1.7.0", "codex"),
            ("@agentclientprotocol/codex-acp@2.2.2", "codex"),
            ("@agentclientprotocol/codex-acp@2.13.0", "codex"),
            ("@agentclientprotocol/claude-agent-acp@0.70.0", "claude"),
            ("@agentclientprotocol/claude-agent-acp@0.94.0", "claude"),
            ("@agentclientprotocol/claude-agent-acp@0.115.0", "claude"),
        ] {
            let mut spec = launch(package);
            assert_eq!(native_history_agent(&spec), Some(provider));
            spec.args.push("--profile=other".into());
            assert_eq!(native_history_agent(&spec), None);
        }
        for package in [
            "@agentclientprotocol/codex-acp@latest",
            "@agentclientprotocol/codex-acp@2.2.20",
            "@other/codex-acp@2.2.2",
        ] {
            assert_eq!(native_history_agent(&launch(package)), None);
        }
    }

    #[test]
    fn session_import_catalog_keeps_existing_full_id_without_merging_same_titles() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(root.path().to_path_buf()).unwrap();
        node.register_agent("generic", &["must-not-run".into()])
            .unwrap();
        node.register_agent("alias", &["must-not-run".into()])
            .unwrap();
        let spec = node.agent("generic").unwrap().unwrap();
        for (agent, at_ms) in [
            ("generic", crate::live::now_ms()),
            ("alias", crate::live::now_ms() - 120_000),
        ] {
            let mut rows = vec![record(), record(), record()];
            rows[1].id = "a-different-full-id".into();
            rows[2].id = "archived".into();
            rows[2].archived = Some(true);
            let snapshot = Snapshot {
                workspaces: Default::default(),
                profile: None,
                exclusive_cli: None,
                installation: Default::default(),
                external_owners: Default::default(),
                spec: spec.clone(),
                at_ms,
                catalog: khor_acp::SessionCatalog {
                    conflicts: Default::default(),
                    capabilities: khor_acp::CatalogCapabilities {
                        list: true,
                        fork: true,
                        ..Default::default()
                    },
                    sessions: rows,
                },
            };
            let path = snapshot_path(root.path(), agent);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        }
        let existing = node
            .register_observation(crate::session_content::Observation::new(
                node.device(),
                node.device(),
                ObservationNamespace::Acp,
                "alias".into(),
                record().id,
                "same name".into(),
                None,
                None,
            ))
            .unwrap();
        let catalog = node.import_catalog_here().unwrap();
        assert_eq!(catalog.rows.len(), 2);
        let other = catalog
            .rows
            .iter()
            .find(|row| row.native_id == "a-different-full-id")
            .unwrap();
        assert_eq!(
            other.agent, "generic",
            "the freshest proven alias supplies the action"
        );
        assert_eq!(other.intent, Some(ImportIntent::Fork));
        assert_eq!(other.existing_id, None);
        assert_eq!(other.execution, Some(RecoveryExecution::Unknown));
        let imported = catalog
            .rows
            .iter()
            .find(|row| row.native_id == record().id)
            .unwrap();
        assert_eq!(imported.existing_id.as_deref(), Some(existing.0.as_str()));
    }

    #[tokio::test]
    async fn session_import_native_history_fallback_never_launches_or_controls_the_source() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open_hosting(root.path().to_path_buf(), "native-history", true).unwrap();
        // A synced installation keeps the launch pinned at registration.
        let argv = ["npx", "-y", "@agentclientprotocol/claude-agent-acp@0.70.0"];
        node.register_agent(
            "qualified-alias",
            &argv.iter().map(|part| part.to_string()).collect::<Vec<_>>(),
        )
        .unwrap();
        let spec = node.agent("qualified-alias").unwrap().unwrap();
        assert_eq!(native_history_agent(&spec), Some("claude"));
        let custom = AgentSpec::from_argv(&["unrelated-program".into()]).unwrap();
        assert_eq!(native_history_agent(&custom), None);
        let native = "12345678-1234-4234-8234-123456789abc";
        let transcript = crate::adaptor::claude_home(root.path())
            .join("projects/private")
            .join(format!("{native}.jsonl"));
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        let original = format!(
            "{{\"type\":\"user\",\"sessionId\":\"{native}\",\"cwd\":\"/private\",\"message\":{{\"role\":\"user\",\"content\":\"Native history\"}}}}\n"
        );
        std::fs::write(&transcript, &original).unwrap();
        let crashed = crate::adaptor::claude_home(root.path()).join("sessions");
        std::fs::create_dir_all(&crashed).unwrap();
        std::fs::write(
            crashed.join("4294967294.json"),
            serde_json::to_vec(&serde_json::json!({
                "pid":4294967294u32,"sessionId":native,"name":"Crashed source","cwd":"/private",
                "status":"busy","statusUpdatedAt":crate::live::now_ms()
            }))
            .unwrap(),
        )
        .unwrap();
        let mut row = record();
        row.cwd = PathBuf::from("/private");
        row.id = native.into();
        let snapshot = Snapshot {
            workspaces: Default::default(),
            profile: None,
            exclusive_cli: None,
            installation: Default::default(),
            external_owners: Default::default(),
            spec,
            at_ms: crate::live::now_ms(),
            catalog: khor_acp::SessionCatalog {
                conflicts: Default::default(),
                capabilities: khor_acp::CatalogCapabilities {
                    list: true,
                    ..Default::default()
                },
                sessions: vec![row],
            },
        };
        let path = snapshot_path(root.path(), "qualified-alias");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        let catalog = node.import_catalog_here().unwrap();
        assert_ne!(
            catalog
                .rows
                .iter()
                .find(|row| row.native_id == native)
                .unwrap()
                .execution,
            Some(RecoveryExecution::Live),
            "a fresh crash record is not a running external host"
        );
        assert!(
            catalog
                .agents
                .iter()
                .find(|agent| agent.agent == "qualified-alias")
                .unwrap()
                .read
        );
        let SessionImportReply::Previewed {
            id: preview,
            locator,
            ..
        } = node
            .preview_acp_session("qualified-alias", native)
            .await
            .unwrap()
        else {
            panic!("previewed")
        };
        assert!(
            crate::session_content::Observation::read(root.path(), &SessionId(preview.clone()))
                .unwrap()
                .is_none(),
            "a native preview publishes neither observation metadata nor a roster entry"
        );
        let locator =
            crate::session_content::ContentLocator::decode(&locator, &SessionId(preview.clone()))
                .unwrap();
        assert_eq!(locator.home(), node.device());
        let SessionImportReply::Observed { id, .. } = node
            .observe_acp_session("qualified-alias", native)
            .await
            .unwrap()
        else {
            panic!("observed")
        };
        let record = crate::session_content::Observation::read(root.path(), &SessionId(id.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(record.reference.namespace, ObservationNamespace::Native);
        assert_eq!(record.reference.agent, "claude");
        assert_eq!(record.reference.native_id, native);
        assert!(!record.adopt_on_open);
        assert!(!record.session().can_control);
        assert_eq!(
            preview, id,
            "confirmation imports the exact previewed source"
        );
        assert_eq!(std::fs::read_to_string(&transcript).unwrap(), original);
        let SessionImportReply::Observed { id: second, .. } = node
            .observe_acp_session("qualified-alias", native)
            .await
            .unwrap()
        else {
            panic!("observed")
        };
        assert_eq!(id, second);
        assert!(
            node.observe_acp_session("qualified-alias", "missing-full-id")
                .await
                .is_err()
        );
    }

    fn record() -> khor_acp::CatalogSession {
        khor_acp::CatalogSession {
            id: "provider/full/id".into(),
            cwd: std::env::temp_dir(),
            title: Some("same name".into()),
            updated_at: None,
            archived: Some(false),
        }
    }
    #[test]
    fn session_import_policy_never_treats_absence_as_a_free_owner() {
        let caps = khor_acp::CatalogCapabilities {
            list: true,
            resume: true,
            ..Default::default()
        };
        assert_eq!(
            intent(&caps, &record(), RecoveryExecution::Unknown, true)
                .1
                .as_deref(),
            Some("owner_unknown")
        );
        assert_eq!(
            intent(&caps, &record(), RecoveryExecution::Ended, true).0,
            Some(ImportIntent::Import)
        );
        assert_eq!(
            intent(&caps, &record(), RecoveryExecution::Live, true)
                .1
                .as_deref(),
            Some("running_elsewhere")
        );
        assert_eq!(
            intent(&caps, &record(), RecoveryExecution::Ended, false)
                .1
                .as_deref(),
            Some("stale")
        );
    }
    #[test]
    fn missing_archive_status_neither_grants_nor_blocks_control() {
        let caps = khor_acp::CatalogCapabilities {
            list: true,
            load: true,
            ..Default::default()
        };
        let mut row = record();
        row.archived = None;
        assert_eq!(
            intent(&caps, &row, RecoveryExecution::Ended, true).0,
            Some(ImportIntent::Import)
        );
        assert_eq!(
            intent(&caps, &row, RecoveryExecution::Live, true)
                .1
                .as_deref(),
            Some("running_elsewhere")
        );
        assert_eq!(
            intent(&caps, &row, RecoveryExecution::Unknown, true)
                .1
                .as_deref(),
            Some("owner_unknown")
        );
        row.cwd.push("this-khor-import-directory-is-absent");
        assert_eq!(
            intent(&caps, &row, RecoveryExecution::Ended, true)
                .1
                .as_deref(),
            Some("directory_unavailable")
        );
        row.archived = Some(true);
        assert_eq!(intent(&caps, &row, RecoveryExecution::Ended, true).0, None);
    }

    #[test]
    fn session_import_archive_and_fork_are_capabilities_not_agent_names() {
        let caps = khor_acp::CatalogCapabilities {
            list: true,
            fork: true,
            ..Default::default()
        };
        assert_eq!(
            intent(&caps, &record(), RecoveryExecution::Live, true).0,
            Some(ImportIntent::Fork)
        );
        let mut unknown = record();
        unknown.archived = None;
        assert_eq!(
            intent(&caps, &unknown, RecoveryExecution::Live, true)
                .1
                .as_deref(),
            Some("running_elsewhere")
        );
        unknown.archived = Some(true);
        assert_eq!(
            intent(&caps, &unknown, RecoveryExecution::Ended, true).0,
            None
        );
    }
    #[tokio::test]
    async fn session_import_catalog_includes_defaults_without_spawning_or_importing() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(root.path().to_path_buf()).unwrap();
        node.register_agent("generic-acp", &["this-executable-must-never-start".into()])
            .unwrap();
        let SessionImportReply::Catalog { value } = node
            .session_import_here(SessionImportAction::Read)
            .await
            .unwrap()
        else {
            panic!("catalog")
        };
        assert!(
            value
                .agents
                .iter()
                .any(|agent| agent.agent == "dsh" && agent.status == "unasked")
        );
        for name in ["claude-acp", "codex-acp"] {
            assert!(
                value
                    .agents
                    .iter()
                    .any(|agent| agent.agent == name && agent.status == "unasked")
            );
        }
        assert!(
            value
                .agents
                .iter()
                .any(|agent| agent.agent == "generic-acp" && agent.status == "unasked")
        );
        assert!(value.rows.is_empty());
        assert!(!root.path().join(".khor/import-actions").exists());
    }
    #[test]
    fn session_import_snapshot_does_not_survive_a_different_launch() {
        let root = tempfile::tempdir().unwrap();
        let path = snapshot_path(root.path(), "generic");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spec = AgentSpec {
            origin: None,
            command: "first".into(),
            args: Vec::new(),
        };
        let snapshot = Snapshot {
            workspaces: Default::default(),
            profile: None,
            exclusive_cli: None,
            installation: Default::default(),
            external_owners: Default::default(),
            spec: spec.clone(),
            at_ms: 1,
            catalog: khor_acp::SessionCatalog {
                conflicts: Default::default(),
                capabilities: Default::default(),
                sessions: Vec::new(),
            },
        };
        std::fs::write(path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert!(
            read_snapshot(root.path(), "generic", &spec)
                .unwrap()
                .is_some()
        );
        assert!(
            read_snapshot(
                root.path(),
                "generic",
                &AgentSpec {
                    origin: None,
                    command: "second".into(),
                    args: Vec::new()
                }
            )
            .unwrap()
            .is_none()
        );
    }
    #[test]
    fn session_import_recovery_uses_local_catalog_even_when_synced_seen_has_another_home() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(root.path().to_path_buf()).unwrap();
        node.register_agent("generic", &["must-not-run".into()])
            .unwrap();
        let spec = node.agent("generic").unwrap().unwrap();
        let mut record = crate::session_content::Observation::new(
            node.device(),
            node.device(),
            ObservationNamespace::Acp,
            "generic".into(),
            record().id,
            "same name".into(),
            Some(root.path().display().to_string()),
            None,
        );
        record.adopt_on_open = true;
        record.import_spec = Some(spec.clone());
        let id = node.register_observation(record).unwrap();
        let snapshot = Snapshot {
            workspaces: Default::default(),
            profile: None,
            exclusive_cli: None,
            installation: Default::default(),
            external_owners: Default::default(),
            spec,
            at_ms: crate::live::now_ms(),
            catalog: khor_acp::SessionCatalog {
                conflicts: Default::default(),
                capabilities: khor_acp::CatalogCapabilities {
                    list: true,
                    resume: true,
                    ..Default::default()
                },
                sessions: vec![self::record()],
            },
        };
        let path = snapshot_path(root.path(), "generic");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        {
            let loaded = node.agents_loaded().unwrap();
            loaded
                .doc
                .set_seen(
                    "generic",
                    &crate::AgentAnswer::Sessions {
                        home: Some([3; 32]),
                        rows: vec![],
                    },
                )
                .unwrap();
            let mut store = loaded.store;
            store.flush(&loaded.doc).unwrap();
        }
        let offer = node
            .session_recovery_here(node.device(), &id, None)
            .unwrap();
        assert_eq!(offer.execution, RecoveryExecution::Unknown);
        assert_eq!(
            offer.native.unwrap().support,
            khor_core::recovery::RecoverySupport::Resume
        );
        node.register_agent("generic", &["changed-launch".into()])
            .unwrap();
        assert!(
            node.session_recovery_here(node.device(), &id, None)
                .is_err(),
            "an override cannot silently adopt another source"
        );
    }
}
