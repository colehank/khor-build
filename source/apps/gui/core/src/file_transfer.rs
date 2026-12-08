//! Per-file conversation delivery. Begin pins the execution home and registers
//! cancellation before a face stages bytes; Run never pastes into a terminal.
use crate::term::{self, DropItem, FileDelivery};
use khor_node::Node;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Job {
    owner: String,
    into: Option<String>,
    delivery: Mutex<Option<FileDelivery>>,
    started: AtomicBool,
    cancelled: AtomicBool,
    result: Mutex<Option<Result<Vec<String>, String>>>,
    created: Instant,
}
fn jobs() -> &'static Mutex<HashMap<(PathBuf, String), Arc<Job>>> {
    static JOBS: OnceLock<Mutex<HashMap<(PathBuf, String), Arc<Job>>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
fn string<'a>(request: &'a Value, name: &str) -> Result<&'a str, String> {
    request[name]
        .as_str()
        .ok_or_else(|| format!("missing file transfer {name}"))
}

fn delivery_token(token: &str) -> String {
    format!("composer-file:{token}")
}

pub fn request(root: &Path, request: &Value) -> Result<Value, String> {
    let operation = string(request, "operation")?;
    let token = string(request, "token")?;
    if !(16..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err("invalid file transfer token".into());
    }
    let id = string(request, "id")?;
    let kind = string(request, "kind")?;
    let owner = format!("{kind}:{id}");
    let key = (root.to_path_buf(), token.to_owned());
    if operation == "begin" {
        let target = match kind {
            "chat" => crate::chat::transfer_home(root, id, string(request, "lease")?)?,
            "khor" => {
                let node = Node::open(root.to_path_buf())?;
                if id == khor_node::wide::BROADCAST {
                    None
                } else {
                    let home = node.khor_conversation(id)?.home;
                    (home != node.device_str()).then_some(home)
                }
            }
            _ => return Err("invalid file transfer owner".into()),
        };
        let into = match request.get("into") {
            None | Some(Value::Null) => None,
            Some(Value::String(path)) => Some(path.clone()).filter(|path| !path.is_empty()),
            _ => return Err("invalid file transfer destination".into()),
        };
        begin(root, &owner, token, target, into)?;
        return Ok(Value::Null);
    }
    let job = lock(jobs())
        .get(&key)
        .cloned()
        .ok_or("file transfer is no longer available")?;
    if job.owner != owner {
        return Err("file transfer belongs to another conversation".into());
    }
    match operation {
        "cancel" => {
            job.cancelled.store(true, Ordering::Release);
            term::cancel_drop(root, &owner, &delivery_token(token))?;
            // A cancelled, not-yet-started job must never accept a late Run.
            if !job.started.load(Ordering::Acquire) {
                lock(&job.delivery).take();
            }
            Ok(Value::Null)
        }
        "progress" => {
            let result = lock(&job.result);
            let state = if job.cancelled.load(Ordering::Acquire) {
                "cancelled"
            } else if let Some(result) = result.as_ref() {
                if result.is_ok() {
                    "completed"
                } else {
                    "failed"
                }
            } else if job.started.load(Ordering::Acquire) {
                "transferring"
            } else {
                "queued"
            };
            let progress = if state == "completed" {
                Some(1.0)
            } else {
                term::term_drop_progress(root, &owner, &delivery_token(token))?
            };
            Ok(json!({"state":state,"progress":progress}))
        }
        "run" => {
            if job.cancelled.load(Ordering::Acquire) {
                return Err(khor_node::drops::cancelled());
            }
            if let Some(result) = lock(&job.result).as_ref() {
                return result.clone().map(|paths| json!(paths));
            }
            let items: Vec<DropItem> = serde_json::from_value(request["items"].clone())
                .map_err(|_| "invalid file transfer sources")?;
            if items.len() != 1 {
                return Err("a file transfer must own exactly one file or directory".into());
            }
            if job.started.swap(true, Ordering::AcqRel) {
                return Err("file transfer is already running".into());
            }
            let delivery = lock(&job.delivery)
                .take()
                .ok_or("file transfer was cancelled")?;
            let result = delivery.run(&items, job.into.as_deref());
            *lock(&job.result) = Some(result.clone());
            if job.cancelled.load(Ordering::Acquire) {
                return Err(khor_node::drops::cancelled());
            }
            result.map(|paths| json!(paths))
        }
        _ => Err("unknown file transfer operation".into()),
    }
}

fn begin(
    root: &Path,
    owner: &str,
    token: &str,
    target: Option<String>,
    into: Option<String>,
) -> Result<(), String> {
    // Explicit conversation delivery always lands a local pick in the receive
    // directory, even when the selection is an app-owned native path.
    let into = if target.is_none() && into.is_none() {
        Some(
            Node::open(root.to_path_buf())?
                .receive_dir()?
                .display()
                .to_string(),
        )
    } else {
        into
    };
    let mut all = lock(jobs());
    all.retain(|_, job| {
        job.created.elapsed() < Duration::from_secs(600)
            || job.started.load(Ordering::Acquire) && lock(&job.result).is_none()
    });
    let key = (root.to_path_buf(), token.to_owned());
    if let Some(job) = all.get(&key) {
        return if job.owner == owner {
            Ok(())
        } else {
            Err("file transfer token is already owned".into())
        };
    }
    if all.len() >= 128 {
        return Err("too many file transfers; cancel an existing transfer first".into());
    }
    all.insert(
        key,
        Arc::new(Job {
            owner: owner.to_owned(),
            into,
            delivery: Mutex::new(Some(FileDelivery::begin(
                root,
                owner,
                &delivery_token(token),
                target,
            ))),
            started: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            result: Mutex::new(None),
            created: Instant::now(),
        }),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("khor-file-transfer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }
    fn message(id: &str, token: &str, operation: &str) -> Value {
        json!({"kind":"khor","id":id,"token":token,"operation":operation})
    }
    #[test]
    fn cancellation_before_run_rejects_a_late_delivery() {
        let root = root("late");
        let token = "cancel-before-run-12345678";
        begin(
            &root,
            "khor:owned",
            token,
            None,
            Some(root.join("landed").display().to_string()),
        )
        .unwrap();
        assert!(request(&root, &message("other", token, "cancel")).is_err());
        request(&root, &message("owned", token, "cancel")).unwrap();
        let mut run = message("owned", token, "run");
        run["items"] = json!([{"path":"/not-read-after-cancel","from":null,"keep":true}]);
        assert_eq!(
            request(&root, &run).unwrap_err(),
            khor_node::drops::cancelled()
        );
        assert!(!root.join("landed").exists());
        assert_eq!(
            request(&root, &message("owned", token, "progress")).unwrap()["state"],
            "cancelled"
        );
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn one_file_has_one_receipt_and_cannot_be_redirected_by_retry() {
        let root = root("receipt");
        let token = "confirmed-file-receipt-123456";
        let src =
            term::term_drop_stage(&root, "notes.md", &mut "# confirmed\n".as_bytes()).unwrap();
        let into = root.join("confirmed");
        std::fs::create_dir_all(&into).unwrap();
        begin(
            &root,
            "khor:owned",
            token,
            None,
            Some(into.display().to_string()),
        )
        .unwrap();
        let mut run = message("owned", token, "run");
        run["items"] = json!([{"path":src,"from":null,"keep":true}]);
        let first = request(&root, &run).unwrap();
        let path = Path::new(first[0].as_str().unwrap());
        assert_eq!(path.parent(), Some(into.as_path()));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "# confirmed\n");
        run["items"] = json!([{"path":"/not-a-second-copy","from":null,"keep":true}]);
        assert_eq!(request(&root, &run).unwrap(), first);
        assert_eq!(
            request(&root, &message("owned", token, "progress")).unwrap()["state"],
            "completed"
        );
        assert!(request(&root, &message("other", token, "progress")).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn invalid_chat_attachment_cannot_begin_a_transfer() {
        let root = root("authority");
        assert!(request(&root,&json!({"operation":"begin","kind":"chat","id":"gui/absent","lease":"not-a-view","token":"unowned-chat-transfer-123456"})).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
