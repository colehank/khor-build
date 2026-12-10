//! **A session made at most once per token** (round NET-7, from ux's
//! first-run walk): the phone asked the Mac for a session, the Mac quit
//! before the answer came back, the phone said 「studio 没有响应」 — and
//! the session had been started. Its row arrived when the Mac was back,
//! by which time the person may have pressed 创建 again and had two.
//!
//! So a create carries a token the asker chose before asking
//! (`proto::Request::OpenOnce`, `OpenAgentOnce`), and the machine that
//! makes the session keeps which session each token made, **on disk**,
//! beside its registry: a retry after a lost answer — the same press,
//! or the asker's own second ask — is answered with the session the
//! first one made, across a restart of either end. Stripe's
//! `Idempotency-Key` (<https://docs.stripe.com/api/idempotent_requests>)
//! is the same arrangement for the same failure ("the
//! server … saves the resulting status code and body of the first
//! request … subsequent requests with the same key return the same
//! result").
//!
//! One token at a time per process (`lock`): two retries in flight wait
//! for each other, and the second finds what the first made.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use serde::{Deserialize, Serialize};

/// How long a token's record is kept. A retry is seconds to minutes
/// after the first ask; a day covers a machine that was off overnight.
const KEPT_MS: u64 = 24 * 60 * 60 * 1000;

/// A token is what a face makes (`crypto.randomUUID()`): letters, digits
/// and dashes, long enough not to meet another by chance, short enough
/// to be a file name everywhere.
pub(crate) fn valid(token: &str) -> bool {
    (16..=64).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn dir(root: &Path) -> PathBuf {
    root.join(".khor").join("opened")
}

/// The session this token made, if it made one.
pub(crate) fn made(root: &Path, token: &str) -> Option<String> {
    read_receipt(root, token).ok().flatten()
}

pub(crate) fn read_receipt(root: &Path, token: &str) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(dir(root).join(token)) {
        Ok(id) if !id.trim().is_empty() => Ok(Some(id.trim().to_owned())),
        Ok(_) => Err(std::io::Error::other("empty session creation receipt")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Records what this token made, and forgets records older than
/// [`KEPT_MS`] while it is there.
pub(crate) fn note(root: &Path, token: &str, id: &str) -> Result<(), String> {
    let d = dir(root);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let now = std::time::SystemTime::now();
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age.as_millis() as u64 > KEPT_MS);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    crate::live::write_whole(&d.join(token), id.as_bytes())
}

type Locks = Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>;
static LOCKS: std::sync::OnceLock<Locks> = std::sync::OnceLock::new();

/// Holds `token` for this process until the guard drops.
pub(crate) async fn lock(token: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let one = {
        let mut locks = LOCKS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        // Both held guards and queued lock_owned futures keep their mutex alive.
        locks.retain(|_, lock| lock.strong_count() != 0);
        match locks.get(token).and_then(Weak::upgrade) {
            Some(one) => one,
            None => {
                let one = Arc::new(tokio::sync::Mutex::new(()));
                locks.insert(token.to_owned(), Arc::downgrade(&one));
                one
            }
        }
    };
    one.lock_owned().await
}

#[cfg(test)]
#[path = "once_lock_tests.rs"]
mod lock_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_a_safe_file_name_and_only_that() {
        assert!(valid("3f2b9c1e-8a7d-4e5f-9b0c-1d2e3f4a5b6c"));
        for bad in [
            "short",
            "../../etc/passwd-xxxxxxxx",
            "a b c d e f g h i j",
            &"x".repeat(65),
        ] {
            assert!(!valid(bad), "{bad:?}");
        }
    }

    #[test]
    fn what_a_token_made_is_found_again() {
        let root = std::env::temp_dir().join(format!("khor-once-{}", std::process::id()));
        let token = "3f2b9c1e-8a7d-4e5f-9b0c-1d2e3f4a5b6c";
        assert_eq!(made(&root, token), None);
        note(&root, token, "shell/abc").unwrap();
        assert_eq!(made(&root, token).as_deref(), Some("shell/abc"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

pub(crate) fn publish(path: &Path, receipt: &impl Serialize) -> Result<(), String> {
    let directory = path.parent().ok_or("Invalid creation receipt path")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(receipt).map_err(|error| error.to_string())?;
    temporary
        .write_all(&bytes)
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temporary.persist(path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    File::open(directory)
        .and_then(|parent| parent.sync_all())
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ShellPhase {
    #[default]
    Legacy,
    Reserved,
    Starting,
    Ready,
    Failed(String),
}

#[derive(Deserialize, Serialize)]
struct ShellReceipt {
    fingerprint: String,
    session: String,
    #[serde(default)]
    phase: ShellPhase,
}

/// The execution worker owns the token file lock until it records the outcome.
pub(crate) struct ShellClaim {
    _lock: File,
    path: PathBuf,
    receipt: ShellReceipt,
}

impl ShellClaim {
    pub(crate) fn id(&self) -> crate::SessionId {
        crate::SessionId(self.receipt.session.clone())
    }

    pub(crate) fn phase(&self) -> &ShellPhase {
        &self.receipt.phase
    }

    pub(crate) fn record(&mut self, phase: ShellPhase) -> Result<(), String> {
        self.receipt.phase = phase;
        publish(&self.path, &self.receipt)
    }
}

/// Bind a token to its arguments and one identity, or adopt a verified older receipt.
pub(crate) fn claim_shell(
    root: &Path,
    token: &str,
    fingerprint: &str,
    legacy_id: Option<&str>,
) -> Result<ShellClaim, String> {
    if !valid(token) {
        return Err("Invalid shell creation token".into());
    }
    let directory = root.join(".khor").join("shell-opened");
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let lock = crate::remote_cancel::gate(&directory.join(format!("{token}.lock")))?;
    let path = directory.join(format!("{token}.json"));
    let receipt = match std::fs::read(&path) {
        Ok(bytes) => {
            let mut receipt: ShellReceipt =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if receipt.fingerprint != fingerprint {
                return Err("Shell creation token already names different arguments".into());
            }
            if let Some(legacy) = legacy_id {
                if legacy != receipt.session {
                    return Err("Shell creation token already names another session".into());
                }
                if !matches!(receipt.phase, ShellPhase::Ready) {
                    receipt.phase = ShellPhase::Ready;
                    publish(&path, &receipt)?;
                }
            }
            receipt
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let id = match legacy_id {
                Some(id)
                    if id.starts_with("shell/") && id.len() > "shell/".len() && id.len() <= 512 =>
                {
                    id.to_owned()
                }
                Some(_) => return Err("Invalid legacy shell identity".into()),
                None => format!("shell/{}", crate::link::fresh_leaf()?),
            };
            let receipt = ShellReceipt {
                fingerprint: fingerprint.to_owned(),
                session: id,
                phase: if legacy_id.is_some() {
                    ShellPhase::Ready
                } else {
                    ShellPhase::Reserved
                },
            };
            publish(&path, &receipt)?;
            receipt
        }
        Err(error) => return Err(error.to_string()),
    };
    Ok(ShellClaim {
        _lock: lock,
        path,
        receipt,
    })
}

#[cfg(test)]
mod shell_claim_tests {
    use super::{ShellPhase, claim_shell};

    #[test]
    fn an_adopted_legacy_identity_cannot_be_rebound_or_overwritten() {
        let root = crate::testdir::TempTree::fresh("shell-claim-adopted");
        let token = "shell-legacy-adopt-token";
        let original = "shell/already-started";
        let claim = claim_shell(&root, token, "original", Some(original)).unwrap();
        assert_eq!(claim.id().0, original);
        drop(claim);
        let retry = claim_shell(&root, token, "original", None).unwrap();
        assert_eq!(retry.id().0, original);
        assert!(matches!(retry.phase(), ShellPhase::Ready));
        drop(retry);
        assert!(claim_shell(&root, token, "original", Some("shell/another")).is_err());
        assert!(claim_shell(&root, token, "changed", Some(original)).is_err());
        assert_eq!(
            claim_shell(&root, token, "original", None).unwrap().id().0,
            original
        );
    }

    #[test]
    fn shell_identity_is_argument_bound_and_survives_another_claimant() {
        let root = crate::testdir::TempTree::fresh("shell-claim");
        let token = "shell-create-token-12345";
        let mut claim = claim_shell(&root, token, "original", None).unwrap();
        let id = claim.id();
        assert!(matches!(claim.phase(), ShellPhase::Reserved));
        assert!(claim_shell(&root, token, "original", None).is_err());
        claim.record(ShellPhase::Starting).unwrap();
        drop(claim);
        let retry = claim_shell(&root, token, "original", None).unwrap();
        assert_eq!(id, retry.id());
        assert!(matches!(retry.phase(), ShellPhase::Starting));
        drop(retry);
        assert!(claim_shell(&root, token, "different", None).is_err());
    }
}
