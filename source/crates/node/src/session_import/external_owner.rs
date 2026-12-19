//! Evidence about a previously observed native owner. This is not a lease:
//! every use rechecks the native lifecycle and the existing Journal fences.
use super::*;
use crate::live::proc_identity::ExternalForeground;
use std::collections::BTreeMap;

pub(super) type Owners = BTreeMap<String, Owner>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Owner {
    home: Directory,
    lifecycle: Directory,
    coordination: Option<Directory>,
    workspace: Directory,
    proof: Proof,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    path: PathBuf,
    device: u64,
    inode: u64,
}
impl Directory {
    #[cfg(unix)]
    fn read(path: &Path) -> Option<Self> {
        Self::entry(path, true)
    }
    #[cfg(unix)]
    fn entry(path: &Path, directory: bool) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let original = std::fs::symlink_metadata(path).ok()?;
        if original.file_type().is_symlink() {
            return None;
        }
        let path = path.canonicalize().ok()?;
        let metadata = std::fs::metadata(&path).ok()?;
        (metadata.is_dir() == directory && (directory || metadata.is_file()) && metadata.ino() != 0)
            .then_some(Self {
                path,
                device: metadata.dev(),
                inode: metadata.ino(),
            })
    }
    #[cfg(not(unix))]
    fn read(_: &Path) -> Option<Self> {
        // Windows needs an equally exact directory/process identity before
        // this optional external-owner qualification can be offered there.
        None
    }
    #[cfg(not(unix))]
    fn entry(_: &Path, _: bool) -> Option<Self> {
        None
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Proof {
    CodexWriter,
    ClaudeForeground { process: ExternalForeground },
}

/// Only these current, source-audited commands exclude archived sessions when
/// list omits the archive argument. Old pins, overrides and custom IDs do not.
pub(super) fn audited(agent: &str, spec: &AgentSpec) -> Option<&'static str> {
    let (native, package) = match agent {
        "codex-acp" => ("codex", "@agentclientprotocol/codex-acp@2.13.0"),
        "claude-acp" => ("claude", "@agentclientprotocol/claude-agent-acp@0.115.0"),
        _ => return None,
    };
    (spec.command == "npx"
        && matches!(spec.args.as_slice(), [yes, pin] if yes == "-y" && pin == package)
        && crate::agent_registry::builtin(agent)?.spec().as_ref() == Some(spec))
    .then_some(native)
}

pub(super) fn qualify_unarchived(
    agent: &str,
    spec: &AgentSpec,
    catalog: &mut khor_acp::SessionCatalog,
) {
    if catalog.capabilities.list && audited(agent, spec).is_some() {
        for row in &mut catalog.sessions {
            if row.archived.is_none() {
                row.archived = Some(false);
            }
        }
    }
}

fn native_home(root: &Path, native: &str) -> PathBuf {
    if native == "codex" {
        crate::adaptor::codex_home(root)
    } else {
        crate::adaptor::claude_home(root)
    }
}
fn lifecycle_stamp(home: &Path, native: &str) -> Option<(Directory, Option<Directory>)> {
    if native == "codex" {
        Some((
            Directory::read(&home.join("thread-writer-locks"))?,
            Some(Directory::entry(
                &home.join("thread-writer-locks/.coordination.lock"),
                false,
            )?),
        ))
    } else {
        Some((Directory::read(&home.join("sessions"))?, None))
    }
}

enum Probe {
    Codex(crate::adaptor::codex::Codex),
    Claude {
        registrations: BTreeMap<String, Vec<crate::adaptor::claude::ExternalSession>>,
        captured: BTreeMap<u32, ExternalForeground>,
        processes: crate::adaptor::Procs,
    },
}
impl Probe {
    fn read(root: &Path, native: &str) -> Option<Self> {
        if native == "codex" {
            Some(Self::Codex(crate::adaptor::codex::Codex::at(native_home(
                root, native,
            ))))
        } else {
            let mut registrations: BTreeMap<String, Vec<crate::adaptor::claude::ExternalSession>> =
                BTreeMap::new();
            let mut captured = BTreeMap::new();
            for row in crate::adaptor::claude::Claude::at(native_home(root, native))
                .external_sessions()
                .ok()?
            {
                if let Some(process) = ExternalForeground::capture(row.pid) {
                    captured.insert(row.pid, process);
                }
                registrations
                    .entry(row.native_id.clone())
                    .or_default()
                    .push(row);
            }
            Some(Self::Claude {
                registrations,
                captured,
                processes: crate::adaptor::Procs::snapshot(),
            })
        }
    }
    fn current(&self, id: &str, workspace: &Directory) -> Option<Proof> {
        match self {
            Self::Codex(codex) => codex
                .import_writer_owned(id)
                .ok()?
                .then_some(Proof::CodexWriter),
            Self::Claude {
                registrations,
                captured,
                processes,
            } => {
                let matches = registrations.get(id)?;
                let row = matches.first()?;
                if matches.len() != 1 || Directory::read(&row.cwd).as_ref() != Some(workspace) {
                    return None;
                }
                let candidate = processes.alive_since(row.pid, row.started_ms)?;
                if !crate::adaptor::process_name_matches(&candidate.name, "claude") {
                    return None;
                }
                if candidate.cwd.as_deref().and_then(Directory::read).as_ref() != Some(workspace) {
                    return None;
                }
                // This stamp predates the one complete process snapshot; its
                // exact birth must still be present afterward. PID reuse in
                // between cannot borrow the previous process's name/cwd.
                let process = captured.get(&row.pid)?.clone();
                process
                    .present()
                    .then_some(Proof::ClaudeForeground { process })
            }
        }
    }
    fn may_retain(&self, id: &str) -> bool {
        match self {
            Self::Codex(_) => true,
            Self::Claude { registrations, .. } => !registrations.contains_key(id),
        }
    }
    fn execution(&self, id: &str, proof: &Proof) -> RecoveryExecution {
        match (self, proof) {
            (Self::Codex(codex), Proof::CodexWriter) => match codex.import_writer_owned(id) {
                Ok(true) => RecoveryExecution::Live,
                Ok(false) => RecoveryExecution::Ended,
                Err(_) => RecoveryExecution::Unknown,
            },
            (Self::Claude { registrations, .. }, Proof::ClaudeForeground { process }) => {
                if registrations.contains_key(id) {
                    // A leftover/changed registration is not a clean release,
                    // even if its former PID has disappeared.
                    if process.present() {
                        RecoveryExecution::Live
                    } else {
                        RecoveryExecution::Unknown
                    }
                } else if process.absent() {
                    RecoveryExecution::Ended
                } else if process.present() {
                    RecoveryExecution::Live
                } else {
                    RecoveryExecution::Unknown
                }
            }
            _ => RecoveryExecution::Unknown,
        }
    }
}

/// One complete native registration/process scan per successful provider list,
/// not one directory/process-table scan per listed session.
pub(super) fn collect(
    root: &Path,
    native: &str,
    catalog: &khor_acp::SessionCatalog,
    previous: Option<&Snapshot>,
) -> Owners {
    let Some(home) = Directory::read(&native_home(root, native)) else {
        return Owners::new();
    };
    let Some((lifecycle, coordination)) = lifecycle_stamp(&home.path, native) else {
        return Owners::new();
    };
    let Some(probe) = Probe::read(root, native) else {
        return Owners::new();
    };
    catalog
        .sessions
        .iter()
        .filter_map(|row| {
            if row.archived != Some(false) {
                return None;
            }
            let workspace = Directory::read(&row.cwd)?;
            let previous = previous
                .and_then(|snapshot| snapshot.external_owners.get(&row.id))
                .filter(|owner| {
                    owner.home == home
                        && owner.workspace == workspace
                        && owner.lifecycle == lifecycle
                        && owner.coordination == coordination
                });
            let proof = probe.current(&row.id, &workspace).or_else(|| {
                probe
                    .may_retain(&row.id)
                    .then(|| previous.map(|owner| owner.proof.clone()))
                    .flatten()
            })?;
            Some((
                row.id.clone(),
                Owner {
                    home: home.clone(),
                    lifecycle: lifecycle.clone(),
                    coordination: coordination.clone(),
                    workspace,
                    proof,
                },
            ))
        })
        .collect()
}

pub(super) fn executions(
    root: &Path,
    agent: &str,
    snapshot: &Snapshot,
) -> BTreeMap<String, RecoveryExecution> {
    let Some(native) = audited(agent, &snapshot.spec) else {
        return BTreeMap::new();
    };
    let Some(home) = Directory::read(&native_home(root, native)) else {
        return BTreeMap::new();
    };
    let Some((lifecycle, coordination)) = lifecycle_stamp(&home.path, native) else {
        return BTreeMap::new();
    };
    let Some(probe) = Probe::read(root, native) else {
        return BTreeMap::new();
    };
    snapshot
        .catalog
        .sessions
        .iter()
        .filter_map(|row| {
            let owner = snapshot.external_owners.get(&row.id)?;
            if row.archived != Some(false)
                || owner.home != home
                || owner.lifecycle != lifecycle
                || owner.coordination != coordination
                || Directory::read(&row.cwd).as_ref() != Some(&owner.workspace)
            {
                return None;
            }
            let execution = probe.execution(&row.id, &owner.proof);
            if Directory::read(&native_home(root, native)).as_ref() != Some(&owner.home)
                || lifecycle_stamp(&home.path, native).as_ref()
                    != Some(&(owner.lifecycle.clone(), owner.coordination.clone()))
            {
                return None;
            }
            Some((row.id.clone(), execution))
        })
        .collect()
}

/// A confirmed Khor Journal exit is already positive predecessor evidence.
/// It still cannot override a current native writer or an incomplete scan.
pub(super) fn quiescent(root: &Path, agent: &str, snapshot: &Snapshot, id: &str) -> bool {
    let Some(native) = audited(agent, &snapshot.spec) else {
        return false;
    };
    let Some(home) = Directory::read(&native_home(root, native)) else {
        return false;
    };
    let Some(lifecycle) = lifecycle_stamp(&home.path, native) else {
        return false;
    };
    if let Some(owner) = snapshot.external_owners.get(id) {
        let Some(row) = snapshot.catalog.sessions.iter().find(|row| row.id == id) else {
            return false;
        };
        if owner.home != home
            || owner.lifecycle != lifecycle.0
            || owner.coordination != lifecycle.1
            || Directory::read(&row.cwd).as_ref() != Some(&owner.workspace)
        {
            return false;
        }
    }
    let quiet = match Probe::read(root, native) {
        Some(Probe::Codex(codex)) => matches!(codex.import_writer_owned(id), Ok(false)),
        Some(Probe::Claude { registrations, .. }) => !registrations.contains_key(id),
        None => false,
    };
    quiet
        && Directory::read(&native_home(root, native)).as_ref() == Some(&home)
        && lifecycle_stamp(&home.path, native).as_ref() == Some(&lifecycle)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::{File, OpenOptions};

    const ID: &str = "12345678-1234-7234-8234-123456789abc";

    fn spec(agent: &str) -> AgentSpec {
        crate::agent_registry::builtin(agent)
            .unwrap()
            .spec()
            .unwrap()
    }
    fn catalog(cwd: &Path) -> khor_acp::SessionCatalog {
        khor_acp::SessionCatalog {
            conflicts: Default::default(),
            capabilities: khor_acp::CatalogCapabilities {
                list: true,
                load: true,
                resume: true,
                ..Default::default()
            },
            sessions: vec![khor_acp::CatalogSession {
                id: ID.into(),
                cwd: cwd.to_owned(),
                title: Some("Native original".into()),
                updated_at: None,
                archived: Some(false),
            }],
        }
    }
    fn writer(root: &Path) -> File {
        let directory = native_home(root, "codex").join("thread-writer-locks");
        std::fs::create_dir_all(&directory).unwrap();
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(".coordination.lock"))
            .unwrap();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(format!("{ID}.lock")))
            .unwrap();
        file.khor_try_lock().unwrap();
        file
    }
    fn snapshot(root: &Path, previous: Option<&Snapshot>) -> Snapshot {
        let catalog = catalog(root);
        Snapshot {
            workspaces: Default::default(),
            profile: None,
            exclusive_cli: None,
            installation: Default::default(),
            spec: spec("codex-acp"),
            at_ms: crate::live::now_ms(),
            external_owners: collect(root, "codex", &catalog, previous),
            catalog,
        }
    }
    fn save(node: &Node, snapshot: &Snapshot) {
        // A real successful refresh publishes AgentDoc.seen as well as the
        // private admission snapshot. A read-only observation resolves its
        // source from that catalog; saving only Snapshot fabricated an
        // incomplete refresh and fell through to a nonexistent Journal.
        let mut loaded = node.agents_loaded().unwrap();
        loaded
            .doc
            .set_seen(
                "codex-acp",
                &crate::AgentAnswer::Sessions {
                    home: Some(node.device().0),
                    rows: snapshot
                        .catalog
                        .sessions
                        .iter()
                        .map(|row| crate::AgentSeen {
                            id: row.id.clone(),
                            cwd: row.cwd.display().to_string(),
                            title: row.title.clone(),
                            updated_at: row.updated_at.clone(),
                        })
                        .collect(),
                },
            )
            .unwrap();
        loaded.store.flush(&loaded.doc).unwrap();
        let path = snapshot_path(node.root(), "codex-acp");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(snapshot).unwrap()).unwrap();
    }

    #[test]
    fn session_import_external_archive_default_is_only_the_current_exact_audited_list() {
        let root = tempfile::tempdir().unwrap();
        for agent in ["codex-acp", "claude-acp"] {
            let launch = spec(agent);
            let mut listed = catalog(root.path());
            listed.sessions[0].archived = None;
            let mut custom = listed.clone();
            qualify_unarchived("custom-work", &launch, &mut custom);
            assert_eq!(custom.sessions[0].archived, None);
            let mut changed = launch.clone();
            changed.args.push("--different-profile".into());
            let mut override_list = listed.clone();
            qualify_unarchived(agent, &changed, &mut override_list);
            assert_eq!(override_list.sessions[0].archived, None);
            qualify_unarchived(agent, &launch, &mut listed);
            assert_eq!(listed.sessions[0].archived, Some(false));
            listed.sessions[0].archived = Some(true);
            qualify_unarchived(agent, &launch, &mut listed);
            assert_eq!(
                listed.sessions[0].archived,
                Some(true),
                "explicit archive always wins"
            );
        }
    }

    #[test]
    fn session_import_external_writer_requires_a_real_observed_release_and_rechecks_reacquisition()
    {
        let root = tempfile::tempdir().unwrap();
        let held_writer = writer(root.path());
        let held = snapshot(root.path(), None);
        assert_eq!(held.external_owners.len(), 1);
        assert_eq!(
            executions(root.path(), "codex-acp", &held)[ID],
            RecoveryExecution::Live
        );
        drop(held_writer);
        let lock = native_home(root.path(), "codex").join(format!("thread-writer-locks/{ID}.lock"));
        std::fs::remove_file(&lock).unwrap();
        let released = snapshot(root.path(), Some(&held));
        assert_eq!(
            executions(root.path(), "codex-acp", &released)[ID],
            RecoveryExecution::Ended
        );
        assert!(
            snapshot(root.path(), None).external_owners.is_empty(),
            "a coordination file plus missing writer is not evidence"
        );
        let new_writer = writer(root.path());
        assert_eq!(
            executions(root.path(), "codex-acp", &released)[ID],
            RecoveryExecution::Live
        );
        drop(new_writer);
        let coordination = File::open(
            native_home(root.path(), "codex").join("thread-writer-locks/.coordination.lock"),
        )
        .unwrap();
        coordination.khor_try_lock().unwrap();
        assert_eq!(
            executions(root.path(), "codex-acp", &released)[ID],
            RecoveryExecution::Unknown
        );
        drop(coordination);
        assert_eq!(
            executions(root.path(), "codex-acp", &released)[ID],
            RecoveryExecution::Ended
        );
    }

    #[test]
    fn session_import_external_source_identity_and_explicit_journal_ambiguity_remain_fenced() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(root.path().to_owned()).unwrap();
        let file = writer(root.path());
        let held = snapshot(root.path(), None);
        drop(file);
        save(&node, &snapshot(root.path(), Some(&held)));
        let none = Default::default();
        assert_eq!(
            node.import_execution("codex-acp", ID, &none).unwrap(),
            RecoveryExecution::Ended
        );
        let spec = spec("codex-acp");
        assert!(
            node.external_import_ended("codex-acp", ID, &spec, root.path())
                .unwrap()
        );
        assert!(audited("custom-work", &spec).is_none());
        let mut changed = spec.clone();
        changed.args.push("--other-home".into());
        assert!(audited("codex-acp", &changed).is_none());
        let old = AgentSpec::from_argv(&[
            "npx".into(),
            "-y".into(),
            "@agentclientprotocol/codex-acp@2.2.2".into(),
        ])
        .unwrap();
        assert!(audited("codex-acp", &old).is_none());
        let failed = Failure {
            spec: spec.clone(),
            at_ms: crate::live::now_ms(),
            reason: "authentication refused".into(),
        };
        let failure_path = snapshot_path(root.path(), "codex-acp").with_extension("failed.json");
        std::fs::write(&failure_path, serde_json::to_vec(&failed).unwrap()).unwrap();
        assert!(
            !node
                .external_import_ended("codex-acp", ID, &spec, root.path())
                .unwrap()
        );
        std::fs::remove_file(failure_path).unwrap();
        let mut stale = snapshot(root.path(), Some(&held));
        stale.at_ms -= FRESH_MS + 1;
        save(&node, &stale);
        assert!(
            !node
                .external_import_ended("codex-acp", ID, &spec, root.path())
                .unwrap()
        );
        save(&node, &snapshot(root.path(), Some(&held)));
        // An explicit unresolved legacy row defeats external release evidence.
        let alias = crate::adaptor::id_for(ID);
        node.live
            .register(&alias, khor_core::kind::GUI, "Unresolved owner", None, None)
            .unwrap();
        assert_eq!(
            node.import_execution("codex-acp", ID, &none).unwrap(),
            RecoveryExecution::Unknown
        );
        assert!(
            !node
                .external_import_ended("codex-acp", ID, &spec, root.path())
                .unwrap()
        );
    }

    #[test]
    fn session_import_external_evidence_does_not_survive_directory_or_coordinator_replacement() {
        let root = tempfile::tempdir().unwrap();
        let file = writer(root.path());
        let held = snapshot(root.path(), None);
        drop(file);
        let directory = native_home(root.path(), "codex").join("thread-writer-locks");
        std::fs::rename(
            directory.join(".coordination.lock"),
            directory.join("previous-coordinator"),
        )
        .unwrap();
        File::create(directory.join(".coordination.lock")).unwrap();
        assert!(executions(root.path(), "codex-acp", &held).is_empty());
        assert!(
            snapshot(root.path(), Some(&held))
                .external_owners
                .is_empty()
        );
        std::fs::remove_file(directory.join(format!("{ID}.lock"))).unwrap();
        let original = native_home(root.path(), "codex");
        std::fs::rename(&original, original.with_extension("previous")).unwrap();
        std::fs::create_dir_all(&directory).unwrap();
        File::create(directory.join(".coordination.lock")).unwrap();
        assert!(executions(root.path(), "codex-acp", &held).is_empty());
    }

    #[test]
    fn session_import_external_release_only_qualifies_explicitly_admitted_observations() {
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(root.path().to_owned()).unwrap();
        let file = writer(root.path());
        let held = snapshot(root.path(), None);
        drop(file);
        save(&node, &snapshot(root.path(), Some(&held)));
        let mut record = crate::session_content::Observation::new(
            node.device(),
            node.device(),
            ObservationNamespace::Acp,
            "codex-acp".into(),
            ID.into(),
            "Native original".into(),
            Some(root.path().display().to_string()),
            None,
        );
        record.import_spec = Some(spec("codex-acp"));
        let id = node.register_observation(record.clone()).unwrap();
        let offer = node
            .session_recovery_here(node.device(), &id, None)
            .unwrap();
        assert_eq!(offer.action, khor_core::recovery::RecoveryAction::None);
        record.adopt_on_open = true;
        node.register_observation(record).unwrap();
        let offer = node
            .session_recovery_here(node.device(), &id, None)
            .unwrap();
        assert_eq!(offer.action, khor_core::recovery::RecoveryAction::Adopt);
        let mut stale = snapshot(root.path(), Some(&held));
        stale.at_ms -= FRESH_MS + 1;
        save(&node, &stale);
        assert_eq!(
            node.session_recovery_here(node.device(), &id, None)
                .unwrap()
                .action,
            khor_core::recovery::RecoveryAction::Adopt,
            "an admitted stale source must still expose a recheck entry"
        );
        assert!(
            !node
                .external_import_ended("codex-acp", ID, &spec("codex-acp"), root.path())
                .unwrap(),
            "the read-only offer does not authorize stale execution"
        );
        let failure = snapshot_path(root.path(), "codex-acp").with_extension("failed.json");
        std::fs::write(&failure, b"incomplete source failure").unwrap();
        assert_eq!(
            node.session_recovery_here(node.device(), &id, None)
                .unwrap()
                .action,
            khor_core::recovery::RecoveryAction::None,
            "a failed source cannot reuse the older owner for recovery"
        );
        std::fs::remove_file(failure).unwrap();
        save(&node, &snapshot(root.path(), Some(&held)));
        let active = writer(root.path());
        assert_eq!(
            node.session_recovery_here(node.device(), &id, None)
                .unwrap()
                .action,
            khor_core::recovery::RecoveryAction::None
        );
        drop(active);
    }

    #[test]
    fn session_import_external_confirmed_journal_exit_does_not_depend_on_old_external_owner_cache()
    {
        let root = tempfile::tempdir().unwrap();
        let held_writer = writer(root.path());
        drop(held_writer);
        let mut listed = snapshot(root.path(), None);
        assert!(listed.external_owners.is_empty());
        let path = snapshot_path(root.path(), "codex-acp");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec(&listed).unwrap()).unwrap();
        let native = crate::session_content::journal::Identity {
            home: khor_core::DeviceId([9; 32]),
            agent: "codex-acp".into(),
            native_id: ID.into(),
        };
        let check = |fresh, journal| {
            super::super::external_recovery_ended(
                root.path(),
                &native,
                &spec("codex-acp"),
                root.path(),
                fresh,
                journal,
            )
            .unwrap()
        };
        assert!(
            !check(true, false),
            "plain absence is never predecessor evidence"
        );
        assert!(
            check(true, true),
            "the caller's confirmed Journal exit supplies the predecessor"
        );
        assert!(
            !root.path().join(".khor/identity.key").exists(),
            "qualification must not initialize a Node"
        );
        let active = writer(root.path());
        assert!(
            !check(true, true),
            "a new writer still blocks an ended Journal"
        );
        drop(active);
        listed.at_ms -= FRESH_MS + 1;
        std::fs::write(&path, serde_json::to_vec(&listed).unwrap()).unwrap();
        assert!(!check(true, true));
        assert!(
            check(false, true),
            "stale offers can recheck without granting execution"
        );
        std::fs::write(path.with_extension("failed.json"), b"failed").unwrap();
        assert!(
            !check(false, true),
            "even offers cannot reuse a failed listing"
        );
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn session_import_external_claude_without_display_status_requires_exact_foreground_exit() {
        use std::os::unix::process::CommandExt;
        struct Child(std::process::Child);
        impl Drop for Child {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let root = tempfile::tempdir().unwrap();
        let mut child = Child(
            std::process::Command::new("/bin/sleep")
                .arg("60")
                .process_group(0)
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        let started = crate::live::now_ms();
        let directory = native_home(root.path(), "claude").join("sessions");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("{pid}.json"));
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "pid":pid,"sessionId":ID,"cwd":root.path(),"startedAt":started,
                "kind":"interactive","entrypoint":"sdk-cli"
            }))
            .unwrap(),
        )
        .unwrap();
        let registrations = crate::adaptor::claude::Claude::at(native_home(root.path(), "claude"))
            .external_sessions()
            .unwrap();
        assert_eq!(
            registrations.len(),
            1,
            "missing display status does not mean no owner"
        );
        // Only the vendor process table name is synthetic; birth, group and
        // actual exit are read from the owned OS child, never forged stamps.
        let live = Probe::Claude {
            registrations: BTreeMap::from([(ID.into(), registrations)]),
            captured: BTreeMap::from([(pid, ExternalForeground::capture(pid).unwrap())]),
            processes: crate::adaptor::Procs::of([(
                pid,
                crate::adaptor::Proc {
                    name: "claude".into(),
                    started_ms: started,
                    cwd: Some(root.path().to_owned()),
                    ppid: Some(std::process::id()),
                },
            )]),
        };
        let proof = live
            .current(ID, &Directory::read(root.path()).unwrap())
            .expect("real group leader captured");
        assert_eq!(live.execution(ID, &proof), RecoveryExecution::Live);
        let empty = Probe::Claude {
            registrations: BTreeMap::new(),
            captured: BTreeMap::new(),
            processes: Default::default(),
        };
        assert_eq!(
            empty.execution(ID, &proof),
            RecoveryExecution::Live,
            "registration absence is not process exit"
        );
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        assert_eq!(
            live.execution(ID, &proof),
            RecoveryExecution::Unknown,
            "leftover registration is not a clean release"
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(empty.execution(ID, &proof), RecoveryExecution::Ended);
    }

    #[test]
    fn session_import_external_claude_partial_or_conflicting_registrations_invalidate_previous_proof()
     {
        let root = tempfile::tempdir().unwrap();
        let directory = native_home(root.path(), "claude").join("sessions");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("42.json");
        std::fs::write(&path,br#"{"pid":43,"sessionId":"original","cwd":"/private","startedAt":1,"kind":"interactive","entrypoint":"sdk-cli"}"#).unwrap();
        let claude = crate::adaptor::claude::Claude::at(native_home(root.path(), "claude"));
        assert!(
            claude.external_sessions().is_err(),
            "filename and recorded PID must agree"
        );
        std::fs::write(&path, b"{").unwrap();
        assert!(
            claude.external_sessions().is_err(),
            "partial directory reading cannot establish absence"
        );
        let rows = vec![
            crate::adaptor::claude::ExternalSession {
                native_id: ID.into(),
                pid: 42,
                cwd: root.path().into(),
                started_ms: 1,
            },
            crate::adaptor::claude::ExternalSession {
                native_id: ID.into(),
                pid: 43,
                cwd: root.path().into(),
                started_ms: 1,
            },
        ];
        let conflict = Probe::Claude {
            registrations: BTreeMap::from([(ID.into(), rows)]),
            captured: BTreeMap::new(),
            processes: Default::default(),
        };
        assert!(
            conflict
                .current(ID, &Directory::read(root.path()).unwrap())
                .is_none()
        );
        assert!(
            !conflict.may_retain(ID),
            "a new/ambiguous registration cannot retain an older owner's proof"
        );
    }
}
