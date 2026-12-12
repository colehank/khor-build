use super::*;
use serde_json::json;
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn until(rt: &tokio::runtime::Runtime, mut done: impl FnMut() -> bool) {
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    });
}

struct ReadStall {
    path: PathBuf,
    guardian: Option<fs::File>,
}
impl ReadStall {
    fn new(path: PathBuf) -> Self {
        let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let guardian = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .unwrap();
        Self {
            path,
            guardian: Some(guardian),
        }
    }
    fn readers_started(&self) -> bool {
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .filter(|entry| fs::read_link(entry.path()).is_ok_and(|p| p == self.path))
            .count()
            > 1
    }
    fn release(&mut self) {
        if let Some(mut guardian) = self.guardian.take() {
            fs::remove_file(&self.path).unwrap();
            fs::write(&self.path, "published-metadata").unwrap();
            guardian.write_all(b"published-metadata").unwrap();
        }
    }
}
impl Drop for ReadStall {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn physical_read_retains_its_seat_after_inherited_deadline_and_bounds_waiters() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    let mut stall = ReadStall::new(root.path().join("endpoint.json"));
    let path = stall.path.clone();
    let began = Instant::now();
    let first = rt.spawn(crate::deadline::scope(
        began + Duration::from_millis(400),
        read_until(None, move || {
            fs::read_to_string(path).map_err(|e| e.to_string())
        }),
    ));
    until(&rt, || {
        stall.readers_started() && READING.available_permits() == 0
    });
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticking = ticks.clone();
    let timer = rt.spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            ticking.fetch_add(1, Ordering::Relaxed);
        }
    });
    let expired = rt.block_on(first).unwrap().is_err();
    let elapsed = began.elapsed();
    let still_reading = stall.readers_started() && READING.available_permits() == 0;
    let mut waiters = Vec::new();
    for _ in 0..8 {
        let path = stall.path.clone();
        waiters.push(rt.spawn(read(move || {
            fs::read_to_string(path).map_err(|e| e.to_string())
        })));
    }
    until(&rt, || WAITING.available_permits() == 0);
    let busy = rt.block_on(read(|| Ok(()))).unwrap_err();
    let cancelled = waiters.pop().unwrap();
    cancelled.abort();
    assert!(rt.block_on(cancelled).unwrap_err().is_cancelled());
    until(&rt, || WAITING.available_permits() == 1);
    for waiter in waiters {
        waiter.abort();
        assert!(rt.block_on(waiter).unwrap_err().is_cancelled());
    }
    timer.abort();
    let timer_ticks = ticks.load(Ordering::Relaxed);
    stall.release();
    until(&rt, || {
        READING.available_permits() == 1 && WAITING.available_permits() == 8
    });
    let path = stall.path.clone();
    let recovered = rt
        .block_on(read(move || {
            fs::read_to_string(path).map_err(|e| e.to_string())
        }))
        .unwrap();
    eprintln!(
        "LOCAL_METADATA {}",
        json!({"case":"physical-deadline-and-waiters","inheritedDeadline":expired,"callerElapsedMs":elapsed.as_millis(),"timerTicks":timer_ticks,"actualReadAndSeatRetained":still_reading,"eightWaitersAndNinthBusy":busy=="too many pending local resident metadata reads","cancelledWaitersReturned":true,"actualIoEndedAndNextReadRecovered":recovered=="published-metadata"})
    );
    assert!(expired && elapsed < Duration::from_millis(1400));
    assert!(timer_ticks >= 3 && still_reading);
    assert_eq!(busy, "too many pending local resident metadata reads");
    assert_eq!(recovered, "published-metadata");
}

#[test]
fn cancelled_read_queued_in_actual_blocking_pool_never_starts_late() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (release, blocked) = std::sync::mpsc::channel();
    struct Unblock(Option<std::sync::mpsc::Sender<()>>);
    impl Drop for Unblock {
        fn drop(&mut self) {
            if let Some(sender) = self.0.take() {
                let _ = sender.send(());
            }
        }
    }
    let guard = Unblock(Some(release));
    let (started, running) = std::sync::mpsc::channel();
    let blocker = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        blocked.recv().unwrap();
    });
    running.recv_timeout(Duration::from_secs(3)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("read-started");
    let path = marker.clone();
    let queued = rt.spawn(read(move || {
        fs::write(path, b"read-started").map_err(|e| e.to_string())
    }));
    until(&rt, || READING.available_permits() == 0);
    queued.abort();
    assert!(rt.block_on(queued).unwrap_err().is_cancelled());
    let seat_retained = READING.available_permits() == 0;
    drop(guard);
    rt.block_on(blocker).unwrap();
    until(&rt, || READING.available_permits() == 1);
    let never_started = !marker.exists();
    let path = marker.clone();
    rt.block_on(read(move || {
        fs::write(path, b"next-read").map_err(|e| e.to_string())
    }))
    .unwrap();
    let recovered = fs::read(&marker).unwrap() == b"next-read";
    eprintln!(
        "LOCAL_METADATA {}",
        json!({"case":"actual-blocking-pool-cancellation","queuedSeatRetained":seat_retained,"cancelledIoNeverStarted":never_started,"nextPhysicalOperationRecovered":recovered})
    );
    assert!(seat_retained && never_started && recovered);
}

#[test]
fn uncapped_startup_read_keeps_waiting_beyond_the_local_control_budget() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    let mut stall = ReadStall::new(root.path().join("endpoint.json"));
    let path = stall.path.clone();
    let began = Instant::now();
    let mut caller = rt.spawn(read_until(None, move || {
        fs::read_to_string(path).map_err(|e| e.to_string())
    }));
    until(&rt, || stall.readers_started());
    let early = rt
        .block_on(async {
            tokio::time::timeout(
                crate::ipc::DEADLINE_LOCAL + Duration::from_millis(200),
                &mut caller,
            )
            .await
        })
        .ok();
    let still_waiting = early.is_none() && stall.readers_started();
    stall.release();
    let result = match early {
        Some(result) => result,
        None => rt.block_on(caller),
    }
    .unwrap()
    .unwrap();
    until(&rt, || READING.available_permits() == 1);
    eprintln!(
        "LOCAL_METADATA {}",
        json!({"case":"uncapped-startup","actualReadStillPendingBeyondLocalBudget":still_waiting,"elapsedMs":began.elapsed().as_millis(),"originalReadCompleted":result=="published-metadata"})
    );
    assert!(still_waiting);
    assert_eq!(result, "published-metadata");
}
