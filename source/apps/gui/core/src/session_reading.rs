//! Coalesce an in-flight list, scoped by the initialized reader and arrangement.
//! Completed answers are never lookup candidates: the next poll really reads.
use crate::SessionRow;
use khor_node::read_service::Reader;
use std::sync::{
    Arc, Condvar, Mutex, Weak,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const LIMIT: usize = 64;
static PENDING: Mutex<Vec<Weak<Reading>>> = Mutex::new(Vec::new());
struct Reading {
    reader: Reader,
    by: String,
    result: Mutex<Option<Result<Vec<SessionRow>, String>>>,
    changed: Condvar,
    completed: AtomicBool,
    users: AtomicUsize,
}
struct Joining(Arc<Reading>);
impl Drop for Joining {
    fn drop(&mut self) {
        self.0.users.fetch_sub(1, Ordering::Relaxed);
    }
}

/// An import may publish new rows even if its reply is lost. Callers
/// already waiting on a list still own that request. Later requests must
/// read the post-import state, including after partial batch success.
pub(super) struct ImportBoundary(std::path::PathBuf);

impl ImportBoundary {
    pub(super) fn enter(root: &std::path::Path) -> Result<Self, String> {
        root.canonicalize()
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl Drop for ImportBoundary {
    fn drop(&mut self) {
        // Resolve the root before the write, never under this lock. Keep
        // temporary strong references until after releasing the index.
        let mut retained = Vec::new();
        let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
        pending.retain(|weak| {
            let Some(entry) = weak.upgrade() else {
                return false;
            };
            let other_root = !entry.reader.is_root(&self.0);
            retained.push(entry);
            other_root
        });
        drop(pending);
    }
}

pub(super) fn shared(
    reader: &Reader,
    by: &str,
    read: impl FnOnce() -> Result<Vec<SessionRow>, String>,
) -> Result<Vec<SessionRow>, String> {
    let (reading, owner) = {
        let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
        pending.retain(|entry| {
            entry
                .upgrade()
                .is_some_and(|entry| !entry.completed.load(Ordering::Acquire))
        });
        if let Some(reading) = pending
            .iter()
            .filter_map(Weak::upgrade)
            .find(|entry| entry.by == by && entry.reader.shares_generation(reader))
        {
            reading
                .users
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |users| {
                    (users < LIMIT).then_some(users + 1)
                })
                .map_err(|_| "session reader waiter quota exceeded".to_owned())?;
            (reading, false)
        } else {
            if pending.len() >= LIMIT {
                return Err("session reader query quota exceeded".into());
            }
            let reading = Arc::new(Reading {
                reader: reader.clone(),
                by: by.into(),
                result: Mutex::new(None),
                changed: Condvar::new(),
                completed: AtomicBool::new(false),
                users: AtomicUsize::new(1),
            });
            pending.push(Arc::downgrade(&reading));
            (reading, true)
        }
    };
    let _joining = Joining(reading.clone());
    if owner {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            khor_node::read_trace::measure("session_list_query", || reader.finish(read()))
        }));
        let value = match &outcome {
            Ok(value) => value.clone(),
            Err(_) => Err("session list reader failed".into()),
        };
        *reading
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(value.clone());
        reading.completed.store(true, Ordering::Release);
        reading.changed.notify_all();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
        value
    } else {
        khor_node::read_trace::Span::event("session_list_joined", 0);
        let mut result = reading
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while result.is_none() {
            result = reading
                .changed
                .wait(result)
                .unwrap_or_else(|error| error.into_inner());
        }
        let value = result.as_ref().unwrap().clone();
        drop(result);
        reader.finish(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "khor-shared-list-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn simultaneous_lists_join_once_but_the_next_poll_does_new_work() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let (first_reader, first_calls) = (reader.clone(), calls.clone());
        let first = std::thread::spawn(move || {
            shared(&first_reader, "recent", || {
                first_calls.fetch_add(1, Ordering::Relaxed);
                started.send(()).unwrap();
                wait_release.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(vec![])
            })
        });
        wait_started.recv_timeout(Duration::from_secs(3)).unwrap();
        let (second_reader, second_calls) = (reader.clone(), calls.clone());
        let second = std::thread::spawn(move || {
            shared(&second_reader, "recent", || {
                second_calls.fetch_add(1, Ordering::Relaxed);
                Ok(vec![])
            })
        });
        let until = Instant::now() + Duration::from_secs(2);
        let mut joined = false;
        while Instant::now() < until {
            joined = PENDING
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .filter_map(Weak::upgrade)
                .any(|entry| {
                    entry.reader.shares_generation(&reader)
                        && entry.users.load(Ordering::Relaxed) == 2
                });
            if joined {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        release.send(()).unwrap();
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        assert!(joined);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        shared(&reader, "recent", || {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a completed result is not a cache"
        );
    }

    #[tokio::test]
    async fn session_import_retirement_does_not_join_old_rows_or_clear_another_root() {
        use crate::import::{ImportIntent, SessionImportAction, session_import};
        let first = Fixture::new();
        let other = Fixture::new();
        let a = khor_node::read_service::open(&first.0).unwrap();
        let b = khor_node::read_service::open(&other.0).unwrap();
        let hold = |reader: Reader| {
            let (started, entered) = mpsc::channel();
            let (release, wait) = mpsc::channel();
            let task = std::thread::spawn(move || {
                shared(&reader, "recent", || {
                    started.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).unwrap();
                    Ok(vec![])
                })
            });
            entered.recv_timeout(Duration::from_secs(5)).unwrap();
            (task, release)
        };
        let (first_query, release_a) = hold(a.clone());
        let (other_query, release_b) = hold(b.clone());
        let indexed = |reader: &Reader| {
            PENDING
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter_map(Weak::upgrade)
                .any(|query| query.reader.shares_generation(reader))
        };
        assert!(indexed(&a) && indexed(&b));
        assert!(ImportBoundary::enter(&first.0.join("absent")).is_err());
        assert!(indexed(&a) && indexed(&b));
        // The source registration is deliberately absent. Each attempt must
        // independently reserve its caller's token, then fail before any
        // command can launch. A refused write also retires its in-flight list.
        let tokens = ["first-request-0001", "other-request-0002"];
        let submit = |token: &str| {
            session_import(
                &first.0,
                a.device_str(),
                SessionImportAction::Apply {
                    agent: "unregistered-test-provider".into(),
                    native_id: "same-source".into(),
                    intent: ImportIntent::Import,
                    token: token.into(),
                },
            )
        };
        let (one, two) = tokio::join!(submit(tokens[0]), submit(tokens[1]));
        assert!(one.is_err() && two.is_err());
        for token in tokens {
            assert!(first.0.join(".khor/import-actions").join(token).is_dir());
            assert!(!other.0.join(".khor/import-actions").join(token).exists());
        }
        assert!(!indexed(&a) && indexed(&b));
        let mut fresh = false;
        let result = shared(&a, "recent", || {
            fresh = true;
            Ok(vec![])
        });
        release_a.send(()).unwrap();
        release_b.send(()).unwrap();
        first_query.join().unwrap().unwrap();
        other_query.join().unwrap().unwrap();
        assert!(result.is_ok());
        assert!(fresh);
    }

    #[test]
    fn session_import_retirement_keeps_committed_rows_after_partial_batch_failure() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let id = khor_node::SessionId("shell/import-retirement".into());
        // Finish the one-time legacy roster migration before staging an
        // ordinary unlisted terminal. No shell or provider is launched.
        let before = crate::list_sessions(&fixture.0, "recent").unwrap();
        assert!(!before.iter().any(|row| row.id == id.0));
        let live = khor_node::live::LiveKind::new(fixture.0.clone(), reader.device());
        live.register(&id, "shell", "import retirement", None, None)
            .unwrap();
        live.record_exit(&id, 0).unwrap();
        let old = reader.clone();
        let (started, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let pending = std::thread::spawn(move || {
            shared(&old, "recent", || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(15)).unwrap();
                Ok(before)
            })
        });
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let ids = [id.0.clone(), "shell/not-a-real-candidate".into()];
        assert!(crate::import::import_sessions(&fixture.0, &ids).is_err());
        assert!(reader.shares_generation(&khor_node::read_service::open(&fixture.0).unwrap()));
        let after = crate::list_sessions(&fixture.0, "recent");
        release.send(()).unwrap();
        let old_rows = pending.join().unwrap().unwrap();
        assert!(!old_rows.iter().any(|row| row.id == id.0));
        let after = after.unwrap();
        assert_eq!(after.iter().filter(|row| row.id == id.0).count(), 1);
        assert!(!after.iter().any(|row| row.id == ids[1]));
    }

    #[test]
    fn session_import_retirement_cannot_resurrect_an_unauthorized_reader() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let owner = fixture.0.join(".khor/owner");
        let original = std::fs::read(&owner).unwrap();
        let read = shared(&reader, "recent", || {
            let _write = ImportBoundary::enter(&fixture.0).unwrap();
            std::fs::write(&owner, b"another owner").unwrap();
            Ok(vec![])
        });
        assert!(read.is_err());
        std::fs::write(&owner, original).unwrap();
        assert!(reader.check().is_err());
        khor_node::read_service::open(&fixture.0)
            .unwrap()
            .check()
            .unwrap();
    }

    #[test]
    fn arrangements_are_separate_queries_and_failed_work_does_not_poison_next_read() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let first_reader = reader.clone();
        let first = std::thread::spawn(move || {
            shared(&first_reader, "recent", || {
                started.send(()).unwrap();
                wait_release.recv_timeout(Duration::from_secs(3)).unwrap();
                Err("controlled read failure".into())
            })
        });
        wait_started.recv_timeout(Duration::from_secs(3)).unwrap();
        let other = shared(&reader, "category", || Ok(vec![]));
        release.send(()).unwrap();
        assert!(first.join().unwrap().is_err());
        assert!(other.is_ok());
        shared(&reader, "recent", || Ok(vec![])).unwrap();
    }
}
