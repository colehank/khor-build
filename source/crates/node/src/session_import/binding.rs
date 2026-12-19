//! The observation ID predates provider profiles. Keep it stable for existing
//! names and pins, but never use that ID alone to resume a different store.
use super::*;
use crate::session_content::{Observation, read_metadata, write_metadata};

const CONFLICT: &str = "Session import is unavailable: identity_conflict";

#[derive(Serialize, Deserialize)]
struct Source {
    registration: String,
    fingerprint: String,
    workspace: String,
}

/// The spelling alone survives a symlink retarget or a store replaced at
/// the same path. Pin the physical directory too, without persisting its name.
pub(super) fn directory_key(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let canonical = path.canonicalize().ok()?;
    let metadata = canonical.metadata().ok()?;
    if !metadata.is_dir() {
        return None;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(canonical.as_os_str().as_encoded_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hash.update(&metadata.dev().to_le_bytes());
        hash.update(&metadata.ino().to_le_bytes());
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
            GetFileInformationByHandle,
        };
        let file = std::fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(canonical)
            .ok()?;
        // SAFETY: the directory handle and output pointer are valid for
        // the duration of the call, and only successful output is used.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return None;
        }
        hash.update(&info.dwVolumeSerialNumber.to_le_bytes());
        hash.update(&info.nFileIndexHigh.to_le_bytes());
        hash.update(&info.nFileIndexLow.to_le_bytes());
    }
    Some(hash.finalize().to_hex().to_string())
}

pub(super) fn workspaces(
    catalog: &khor_acp::SessionCatalog,
) -> std::collections::HashMap<PathBuf, String> {
    let mut directories = std::collections::HashMap::new();
    for row in &catalog.sessions {
        directories
            .entry(row.cwd.clone())
            .or_insert_with(|| directory_key(&row.cwd));
    }
    directories
        .into_iter()
        .filter_map(|(path, key)| Some((path, key?)))
        .collect()
}

fn path(root: &Path, id: &SessionId) -> PathBuf {
    root.join(".khor/import-sources")
        .join(format!("{}.json", blake3::hash(id.0.as_bytes()).to_hex()))
}

/// Keep both command arguments and configuration paths out of action receipts.
pub(super) fn fingerprint(root: &Path, spec: &AgentSpec) -> Result<String, String> {
    let profile = exclusive::profile(root, spec);
    let key = match &spec.origin {
        Some(khor_sync::agents::Origin::Builtin { id }) => {
            serde_json::to_vec(&("builtin", id, profile))
        }
        _ => serde_json::to_vec(&("command", spec, profile)),
    }
    .map_err(|e| e.to_string())?;
    Ok(blake3::hash(&key).to_hex().to_string())
}

pub(crate) fn registration(
    root: &Path,
    id: &SessionId,
    spec: &AgentSpec,
) -> Result<Option<String>, String> {
    let Some(bytes) = read_metadata(&path(root, id))? else {
        return Ok(None);
    };
    let source: Source = serde_json::from_slice(&bytes).map_err(|_| CONFLICT.to_owned())?;
    if source.fingerprint != fingerprint(root, spec)? || source.registration.is_empty() {
        return Err(CONFLICT.into());
    }
    Ok(Some(source.registration))
}

/// Caller holds the execution home's per-source admission lock. Binding can
/// survive a failed or interrupted start, but never publishes a session.
pub(super) fn bind(
    root: &Path,
    id: &SessionId,
    agent: &str,
    spec: &AgentSpec,
    workspace: &str,
) -> Result<(), String> {
    if registration(root, id, spec)?.is_some() {
        return check_workspace(root, id, workspace);
    }
    let source = Source {
        workspace: workspace.to_owned(),
        registration: agent.into(),
        fingerprint: fingerprint(root, spec)?,
    };
    write_metadata(
        &path(root, id),
        &serde_json::to_vec(&source).map_err(|e| e.to_string())?,
    )
}

fn check_workspace(root: &Path, id: &SessionId, workspace: &str) -> Result<(), String> {
    let bytes = read_metadata(&path(root, id))?.ok_or(CONFLICT)?;
    let source: Source = serde_json::from_slice(&bytes).map_err(|_| CONFLICT.to_owned())?;
    if source.workspace != workspace {
        return Err(CONFLICT.into());
    }
    Ok(())
}

pub(crate) fn require_native(root: &Path, record: &Observation) -> Result<String, String> {
    let workspace =
        directory_key(Path::new(record.cwd.as_deref().ok_or(CONFLICT)?)).ok_or(CONFLICT)?;
    check_workspace(root, &record.id, &workspace)?;
    let spec = record.import_spec.as_ref().ok_or(CONFLICT)?;
    registration(root, &record.id, spec)?.ok_or_else(|| CONFLICT.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_import_receipts_hide_arguments_and_reject_profile_changes() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let id = SessionId("observe/fake".into());
        let mut spec =
            AgentSpec::from_argv(&["agent".into(), "synthetic-private-argument".into()]).unwrap();
        bind(root, &id, "custom", &spec, "directory").unwrap();
        let bytes = std::fs::read_to_string(path(root, &id)).unwrap();
        assert!(!bytes.contains("synthetic-private-argument"));
        assert_eq!(
            registration(root, &id, &spec).unwrap().as_deref(),
            Some("custom")
        );
        spec.args.push("--another-account".into());
        assert!(bind(root, &id, "custom", &spec, "directory").is_err());
        assert_eq!(std::fs::read_to_string(path(root, &id)).unwrap(), bytes);
        assert!(Observation::all(root).unwrap().is_empty());
    }

    #[test]
    fn session_import_same_path_replacement_does_not_inherit_the_workspace_binding() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let work = root.join("workspace");
        std::fs::create_dir(&work).unwrap();
        let key = directory_key(&work).unwrap();
        let id = SessionId("observe/domain".into());
        let spec = AgentSpec::from_argv(&["custom".into()]).unwrap();
        bind(root, &id, "custom", &spec, &key).unwrap();
        std::fs::rename(&work, root.join("previous")).unwrap();
        std::fs::create_dir(&work).unwrap();
        let replacement = directory_key(&work).unwrap();
        assert_ne!(key, replacement);
        assert!(bind(root, &id, "custom", &spec, &replacement).is_err());
        assert!(bind(root, &id, "custom", &spec, &key).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn session_import_store_retarget_does_not_transfer_the_original_claim() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let id = SessionId("observe/native".into());
        let spec = crate::agent_registry::builtin("codex-acp")
            .unwrap()
            .spec()
            .unwrap();
        for name in ["one", "two"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let link = root.join(".codex");
        symlink(root.join("one"), &link).unwrap();
        bind(root, &id, "alias", &spec, "directory").unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(root.join("two"), &link).unwrap();
        assert!(registration(root, &id, &spec).is_err());
    }
}
