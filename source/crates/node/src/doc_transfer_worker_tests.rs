//! Real filesystem work through the production admission and worker entry.
use super::{Context, Error, on_worker};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-document-worker-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join(".khor")).unwrap();
        Self(root)
    }
    fn context(&self) -> Context {
        Context {
            root: self.0.clone(),
            writer: 98123,
            local: [83; 32],
            device_reader: Default::default(),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!("retained document worker fixture: {}", self.0.display());
        } else {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}
fn publish_pin(context: &Context, name: &str) -> Result<thread::ThreadId, Error> {
    // Physical jobs retain the calling runtime's context, including Pair code.
    tokio::runtime::Handle::try_current().unwrap();
    let mut loaded = khor_sync::store::load_pile::<khor_sync::pins::PinDoc>(
        &khor_sync::pins::pins_dir(&context.root),
        context.writer,
    )?;
    loaded.doc.set(name, true)?;
    loaded.store.flush(&loaded.doc)?;
    drop(loaded);
    Ok(thread::current().id())
}
fn flush_file(context: &Context, name: &str) -> Result<(), Error> {
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(context.root.join(name))
        .map_err(Error::from_std)?;
    file.write_all(b"accepted physical work was flushed")
        .map_err(Error::from_std)?;
    file.sync_all().map_err(Error::from_std)
}

#[test]
fn real_loro_publications_keep_one_physical_worker_across_runtime_restarts() {
    let fixture = Fixture::new();
    let mut workers = Vec::new();
    for turn in 0..6 {
        let runtime = runtime();
        workers.push(
            runtime
                .block_on(on_worker(fixture.context(), move |context| {
                    publish_pin(context, &format!("real-worker-pin-{turn}"))
                }))
                .unwrap(),
        );
        drop(runtime);
    }
    eprintln!("DOC_WORKER_AFFINITY actual_loro_flushes=6 physical_workers={workers:?}");
    assert!(
        workers.iter().all(|worker| *worker == workers[0]),
        "the single admitted document lane must not spread its allocations across runtime blocking pools"
    );
}

#[cfg(unix)]
fn flock(file: &File) {
    use std::os::fd::AsRawFd;
    assert_eq!(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) }, 0);
}
#[cfg(unix)]
fn held_gate(fixture: &Fixture) -> File {
    let file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(fixture.0.join("gate"))
        .unwrap();
    flock(&file);
    file
}
#[cfg(unix)]
fn wait_at_gate(context: &Context, entered: mpsc::SyncSender<()>) -> Result<(), Error> {
    let file = File::open(context.root.join("gate")).map_err(Error::from_std)?;
    entered.send(()).unwrap();
    flock(&file);
    flush_file(context, "after-real-gate")
}

#[cfg(unix)]
#[test]
fn runtime_drop_waits_for_cancelled_accepted_file_work_and_its_flush() {
    let fixture = Fixture::new();
    let gate = held_gate(&fixture);
    let runtime = runtime();
    let (entered, blocked) = mpsc::sync_channel(1);
    let task = runtime.spawn(on_worker(fixture.context(), move |context| {
        wait_at_gate(context, entered)
    }));
    blocked.recv_timeout(Duration::from_secs(5)).unwrap();
    task.abort();
    runtime.block_on(async { assert!(task.await.unwrap_err().is_cancelled()) });
    let (done, complete) = mpsc::sync_channel(1);
    let dropper = thread::spawn(move || {
        drop(runtime);
        done.send(()).unwrap();
    });
    assert!(matches!(
        complete.recv_timeout(Duration::from_millis(250)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    assert!(!fixture.0.join("after-real-gate").exists());
    drop(gate);
    complete.recv_timeout(Duration::from_secs(5)).unwrap();
    dropper.join().unwrap();
    assert_eq!(
        fs::read(fixture.0.join("after-real-gate")).unwrap(),
        b"accepted physical work was flushed"
    );
    eprintln!(
        "DOC_WORKER_DRAIN actual_flock=true caller_cancelled=true runtime_waited=true actual_fsync_completed=true"
    );
}

#[cfg(unix)]
#[test]
fn cancelled_physical_work_keeps_one_seat_and_queued_cancellation_restores_eight_waiters() {
    let fixture = Fixture::new();
    let gate = held_gate(&fixture);
    let runtime = runtime();
    let (entered, blocked) = mpsc::sync_channel(1);
    let task = runtime.spawn(on_worker(fixture.context(), move |context| {
        wait_at_gate(context, entered)
    }));
    blocked.recv_timeout(Duration::from_secs(5)).unwrap();
    task.abort();
    runtime.block_on(async {
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(super::WORK.available_permits(), 0);
        let started = Arc::new(AtomicUsize::new(0));
        let mut waiters = Vec::new();
        for turn in 0..8 {
            let started = started.clone();
            waiters.push(tokio::spawn(on_worker(fixture.context(), move |context| {
                started.fetch_add(1, Ordering::SeqCst);
                flush_file(context, &format!("cancelled-queued-{turn}"))
            })));
        }
        tokio::time::timeout(Duration::from_secs(5), async {
            while super::WAITING.available_permits() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let error = on_worker(fixture.context(), |context| flush_file(context, "ninth"))
            .await
            .unwrap_err();
        assert!(matches!(error.kind, crate::proto::DocTransferFailure::Busy));
        for waiter in &waiters {
            waiter.abort();
        }
        for waiter in waiters {
            assert!(waiter.await.unwrap_err().is_cancelled());
        }
        assert_eq!(super::WAITING.available_permits(), 8);
        assert_eq!(super::WORK.available_permits(), 0);
        assert_eq!(started.load(Ordering::SeqCst), 0);
        drop(gate);
        tokio::time::timeout(Duration::from_secs(5), async {
            while super::WORK.available_permits() != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        on_worker(fixture.context(), |context| flush_file(context, "next"))
            .await
            .unwrap();
        assert_eq!(started.load(Ordering::SeqCst), 0);
    });
    drop(runtime);
    assert!(!fixture.0.join("ninth").exists());
    for turn in 0..8 {
        assert!(!fixture.0.join(format!("cancelled-queued-{turn}")).exists());
    }
    eprintln!(
        "DOC_WORKER_ADMISSION actual_flock=true physical_seat_held=true queued_cancelled=8 ninth_busy=true next_flush_completed=true"
    );
}

#[test]
fn a_panicking_file_job_reports_the_original_join_failure_and_the_next_job_flushes() {
    let fixture = Fixture::new();
    let runtime = runtime();
    runtime.block_on(async {
        let error = on_worker::<()>(fixture.context(), |context| {
            flush_file(context, "before-panic")?;
            panic!("isolated document worker panic after actual fsync")
        })
        .await
        .unwrap_err();
        assert!(error.why.starts_with("document transfer worker: "));
        assert!(error.why.contains("panic"));
        on_worker(fixture.context(), |context| {
            flush_file(context, "after-panic")
        })
        .await
        .unwrap();
    });
    drop(runtime);
    assert!(fixture.0.join("before-panic").is_file());
    assert!(fixture.0.join("after-panic").is_file());
    eprintln!("DOC_WORKER_PANIC original_join_error=true subsequent_physical_flush=true");
}

#[cfg(target_os = "linux")]
#[test]
fn the_physical_worker_keeps_the_original_default_tokio_blocking_stack() {
    fn stack_bytes() -> usize {
        unsafe {
            let mut attr = std::mem::MaybeUninit::<libc::pthread_attr_t>::uninit();
            assert_eq!(
                libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()),
                0
            );
            let mut attr = attr.assume_init();
            let mut size = 0;
            assert_eq!(libc::pthread_attr_getstacksize(&attr, &mut size), 0);
            assert_eq!(libc::pthread_attr_destroy(&mut attr), 0);
            size
        }
    }
    let fixture = Fixture::new();
    let runtime = runtime();
    let (original, physical) = runtime.block_on(async {
        let original = tokio::task::spawn_blocking(stack_bytes).await.unwrap();
        let physical = on_worker(fixture.context(), |_| Ok(stack_bytes()))
            .await
            .unwrap();
        (original, physical)
    });
    drop(runtime);
    eprintln!("DOC_WORKER_STACK original_tokio_bytes={original} physical_bytes={physical}");
    assert_eq!(
        physical, original,
        "do not hide stack faults by growing the worker stack"
    );
}
