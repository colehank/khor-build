//! Negative evidence only. The ACP profile can resume an original even
//! when it has no model credential. Never claim that a login succeeded.
use serde::{Deserialize, de::IgnoredAny};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{Metadata, OpenOptions},
    io::Read,
    path::Path,
};

const LIMIT: u64 = 64 * 1024;

/// Only the execution machine's vendor settings select the profile.
/// Neither a catalog row nor the caller can supply a credential path.
pub(super) fn missing(root: &Path) -> bool {
    missing_in(
        &crate::adaptor::dsh_home(root),
        std::env::var_os("DEEPSEEK_API_KEY").as_deref(),
    )
}

fn missing_in(home: &Path, env_key: Option<&OsStr>) -> bool {
    // A stored key can override the environment. A nonblank environment
    // value prevents a missing-key diagnosis, but never proves validity.
    if env_key.is_some_and(|s| s.to_str().is_none_or(|v| !v.trim().is_empty())) {
        return false;
    }
    // DSH also supports a profile-level dotenv fallback. Never inspect
    // its contents or probe a project's .env through a submitted cwd.
    if home
        .join(".env")
        .symlink_metadata()
        .is_ok_and(|m| regular(&m) && m.len() > 0)
    {
        return false;
    }
    let path = home.join(".credentials.yaml");
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
    };
    if !regular(&meta) || meta.len() == 0 {
        return true;
    }
    // Unknown or changing documents are left to DSH. Bound the read and
    // never include a value, parser error or file fragment in any reply.
    if meta.len() > LIMIT
        || !home.is_absolute()
        || !home
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !reparse(&m))
    {
        return false;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        if meta.nlink() != 1 {
            return false;
        }
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let Ok(file) = options.open(&path) else {
        return false;
    };
    let stable = |m: &Metadata| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if m.dev() != meta.dev() || m.ino() != meta.ino() || m.nlink() != 1 {
                return false;
            }
        }
        regular(m) && m.len() == meta.len() && m.modified().ok() == meta.modified().ok()
    };
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let missing = file.metadata().is_ok_and(|m| stable(&m))
        && file.take(LIMIT + 1).read_to_end(&mut bytes).is_ok()
        && bytes.len() as u64 == meta.len()
        && path.symlink_metadata().is_ok_and(|m| stable(&m))
        && std::str::from_utf8(&bytes).is_ok_and(empty_document);
    bytes.fill(0);
    missing
}

fn regular(meta: &Metadata) -> bool {
    meta.is_file() && !reparse(meta)
}

fn reparse(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

// @deepseek-ai/dsh-credentials-local's parseCredentialsDocument treats
// an empty store as unversioned. In v1 both refs and records can bind
// credentials. Never infer that a nonempty mapping is irrelevant.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    #[serde(default)]
    refs: BTreeMap<String, IgnoredAny>,
    #[serde(default)]
    records: BTreeMap<String, IgnoredAny>,
}

fn empty_document(raw: &str) -> bool {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim();
    if text.starts_with('{') {
        return serde_json::from_str::<BTreeMap<String, IgnoredAny>>(text)
            .is_ok_and(|m| m.is_empty())
            || serde_json::from_str::<Document>(text)
                .is_ok_and(|d| d.version == 1 && d.refs.is_empty() && d.records.is_empty());
    }
    // Recognize only the literal empty forms. No general YAML parsing,
    // value extraction, migration or interpretation of alternate layouts.
    let mut version = false;
    let mut refs = false;
    let mut records = false;
    let mut empty_map = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        match line {
            "{}" if !empty_map => empty_map = true,
            "version: 1" if !version => version = true,
            "refs: {}" if !refs => refs = true,
            "records: {}" if !records => records = true,
            _ => return false,
        }
    }
    if version {
        !empty_map
    } else {
        !refs && !records
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn dsh_auth_only_recognizes_definitely_empty_stores() {
        for text in [
            "",
            "# no credentials\n  # next",
            "\u{feff}  \n",
            "{}",
            "{  }",
            "# comment\n{}\n",
            "version: 1\nrefs: {}\nrecords: {}\n",
            "version: 1\r\n# comment\r\nrecords: {}\r\n",
            r#"{"version":1,"refs":{},"records":{}}"#,
        ] {
            assert!(empty_document(text));
        }
        for text in [
            "version: 1\nrefs:\n  DEEPSEEK_API_KEY: synthetic",
            "version: 2\nrefs: {}",
            "version: 1\nrecords:\n  deepseek-account-platform/default:\n    kind: grant",
            "version: 1\nrefs: {}\nrefs: {}",
            "version: 1\ncustom: {}",
            "refs: {}",
            "DEEPSEEK_API_KEY: synthetic",
            "version: 1\nrefs: &alias {}",
            "[]",
            "{",
            r#"{"version":1,"refs":{"OTHER":"synthetic"}}"#,
            r#"{"version":1,"records":{"account":{"kind":"grant"}}}"#,
            r#"{"version":1,"refs":null}"#,
            r#"{"version":1,"unknown":{}}"#,
            r#"{"version":1,"refs":{"OTHER":1},"refs":{}}"#,
        ] {
            assert!(!empty_document(text));
        }
    }

    #[test]
    fn dsh_auth_rechecks_sources_after_repair_without_writing_them() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let path = home.join(".credentials.yaml");
        assert!(missing_in(home, None));
        fs::write(&path, "# empty\n").unwrap();
        assert!(missing_in(home, Some(OsStr::new("   "))));
        assert!(!missing_in(home, Some(OsStr::new("fixture"))));
        assert_eq!(fs::read_to_string(&path).unwrap(), "# empty\n");
        fs::write(&path, "version: 1\nrefs:\n  DEEPSEEK_API_KEY: synthetic\n").unwrap();
        assert!(!missing_in(home, None));
        fs::write(&path, "{}").unwrap();
        assert!(missing_in(home, None));
        fs::write(home.join(".env"), "DEEPSEEK_API_KEY=synthetic").unwrap();
        assert!(!missing_in(home, None));
        fs::remove_file(home.join(".env")).unwrap();
        fs::write(&path, vec![b' '; LIMIT as usize + 1]).unwrap();
        assert!(!missing_in(home, None));
    }

    #[cfg(unix)]
    #[test]
    fn dsh_auth_never_follows_a_credential_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".credentials.yaml");
        let other = tmp.path().join("unrelated");
        fs::write(&other, "version: 1\nrefs:\n  OTHER: synthetic").unwrap();
        std::os::unix::fs::symlink(other, path).unwrap();
        assert!(missing_in(tmp.path(), None));
    }
}
