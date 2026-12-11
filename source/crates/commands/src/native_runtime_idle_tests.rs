//! Exercise the native command engine's actual runtime in its own process.
use super::CommandRuntime;
use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const NAME: &str = "native_runtime_idle_tests::periodic_native_work_retires_idle_peak_without_cancelling_active_io";
const CHILD: &str = "KHOR_NATIVE_RUNTIME_IDLE_TEST_CHILD";

fn sample(phase: &str, index: usize, completed: &AtomicUsize, epoch: Instant) -> usize {
    let mut threads = Vec::<Value>::new();
    for entry in fs::read_dir("/proc/self/task").unwrap().flatten() {
        let path = entry.path();
        if fs::read_to_string(path.join("comm")).is_ok_and(|name| name.trim() == "tokio-runtime-w")
        {
            if let Ok(stat) = fs::read_to_string(path.join("stat")) {
                let fields: Vec<_> = stat
                    .rsplit_once(')')
                    .unwrap()
                    .1
                    .split_whitespace()
                    .collect();
                threads
                    .push(json!({"tid": entry.file_name().to_string_lossy(), "birth": fields[19]}));
            }
        }
    }
    threads.sort_by_key(|row| row["tid"].as_str().unwrap().parse::<u32>().unwrap());
    let count = threads.len();
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    std::println!(
        "NATIVE_RUNTIME_IDLE_SAMPLE={}",
        json!({"phase": phase, "index": index, "pid": std::process::id(), "birth": fields[19],
            "elapsedMilliseconds": epoch.elapsed().as_millis(),
            "completedJobs": completed.load(Ordering::SeqCst), "namedThreads": count,
            "threads": threads, "availableParallelism": thread::available_parallelism().unwrap().get()})
    );
    count
}

fn one(runtime: &tokio::runtime::Runtime, completed: &Arc<AtomicUsize>) {
    let completed = completed.clone();
    runtime
        .block_on(runtime.spawn_blocking(move || {
            completed.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap();
}

fn exercise() {
    let epoch = Instant::now();
    let completed = Arc::new(AtomicUsize::new(0));
    let CommandRuntime::Standalone(runtime) = super::rt().unwrap() else {
        panic!("the isolated native entry must own its runtime");
    };
    assert_eq!(
        runtime.metrics().num_workers(),
        thread::available_parallelism().unwrap().get(),
        "keep the default worker count"
    );
    let mut baseline = Vec::new();
    for index in 0..3 {
        one(&runtime, &completed);
        thread::sleep(Duration::from_millis(1200));
        baseline.push(sample("baseline", index, &completed, epoch));
        thread::sleep(Duration::from_millis(800));
    }

    // Hold four actual jobs beyond the proposed idle lifetime. Active physical
    // I/O must finish normally; retirement applies only after it becomes idle.
    let barrier = Arc::new(Barrier::new(5));
    let (release, released) = mpsc::channel::<()>();
    let mut jobs = Vec::new();
    let (started, starting) = mpsc::channel();
    let done = completed.clone();
    let ready = barrier.clone();
    jobs.push(runtime.spawn_blocking(move || {
        ready.wait();
        started.send(()).unwrap();
        released.recv().unwrap();
        done.fetch_add(1, Ordering::SeqCst);
    }));
    for _ in 0..3 {
        let ready = barrier.clone();
        let done = completed.clone();
        jobs.push(runtime.spawn_blocking(move || {
            ready.wait();
            done.fetch_add(1, Ordering::SeqCst);
        }));
    }
    barrier.wait();
    starting.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::sleep(Duration::from_millis(1500));
    assert!(completed.load(Ordering::SeqCst) <= 6);
    std::println!("NATIVE_RUNTIME_ACTIVE_IO heldMilliseconds=1500 released=false");
    release.send(()).unwrap();
    for job in jobs {
        runtime.block_on(job).unwrap();
    }
    assert_eq!(completed.load(Ordering::SeqCst), 7);
    thread::sleep(Duration::from_millis(1200));
    sample("burst_completed", 0, &completed, epoch);
    thread::sleep(Duration::from_millis(800));

    let mut steady = Vec::new();
    for index in 0..10 {
        one(&runtime, &completed);
        thread::sleep(Duration::from_millis(1200));
        steady.push(sample("steady", index, &completed, epoch));
        thread::sleep(Duration::from_millis(800));
    }
    assert_eq!(completed.load(Ordering::SeqCst), 17);
    runtime.shutdown_timeout(Duration::from_secs(5));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(sample("shutdown", 0, &completed, epoch), 0);
    let range = |values: &[usize]| (*values.iter().min().unwrap(), *values.iter().max().unwrap());
    let before = range(&baseline);
    let after = range(&steady[6..]);
    std::println!(
        "NATIVE_RUNTIME_IDLE_RESULT={}",
        json!({"baselineRange": [before.0, before.1], "lateSteadyRange": [after.0, after.1],
            "completedJobs": 17, "activeIoSurvivedIdleLifetime": true, "allOwnedThreadsExited": true})
    );
    assert!(
        after.0 >= before.0 && after.1 <= before.1,
        "periodic native work retained the burst's idle workers: baseline={before:?}, late={after:?}"
    );
}

#[test]
#[ignore = "native runtime lifetime fixture; run in a private Linux process"]
fn periodic_native_work_retires_idle_peak_without_cancelling_active_io() {
    if std::env::var_os(CHILD).is_some_and(|value| value == "yes") {
        exercise();
        return;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            NAME,
            "--exact",
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD, "yes")
        .output()
        .unwrap();
    std::println!(
        "NATIVE_RUNTIME_IDLE_CHILD_STDOUT={}",
        serde_json::to_string(&String::from_utf8_lossy(&output.stdout)).unwrap()
    );
    std::println!(
        "NATIVE_RUNTIME_IDLE_CHILD_STDERR={}",
        serde_json::to_string(&String::from_utf8_lossy(&output.stderr)).unwrap()
    );
    assert!(
        output.status.success(),
        "native runtime child returned {}",
        output.status
    );
}
