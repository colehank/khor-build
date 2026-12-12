//! Exercise the native command engine's actual runtime in its own process.
use super::CommandRuntime;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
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

fn kernel_threads() -> Vec<(u32, u64, String)> {
    let mut threads = Vec::new();
    for entry in fs::read_dir("/proc/self/task").unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        // A thread may exit between directory enumeration and reading stat.
        if let Ok(stat) = fs::read_to_string(path.join("stat")) {
            let (identity, fields) = stat.rsplit_once(')').unwrap();
            let fields: Vec<_> = fields.split_whitespace().collect();
            let name = identity.split_once('(').unwrap().1.to_owned();
            threads.push((
                entry.file_name().to_str().unwrap().parse().unwrap(),
                fields[19].parse().unwrap(),
                name,
            ));
        }
    }
    threads.sort_by_key(|row| row.0);
    threads
}

fn sample(
    pre_runtime_threads: &BTreeSet<(u32, u64)>,
    phase: &str,
    index: usize,
    completed: &AtomicUsize,
    epoch: Instant,
) -> usize {
    let threads: Vec<Value> = kernel_threads()
        .into_iter()
        .filter(|(tid, birth, _)| !pre_runtime_threads.contains(&(*tid, *birth)))
        .map(|(tid, birth, name)| json!({"tid": tid, "birth": birth, "name": name}))
        .collect();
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
            "completedJobs": completed.load(Ordering::SeqCst), "ownedRuntimeThreads": count,
            "preRuntimeThreads": pre_runtime_threads, "threads": threads,
            "availableParallelism": thread::available_parallelism().unwrap().get()})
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
    let pre_runtime_threads = kernel_threads()
        .into_iter()
        .map(|(tid, birth, _)| (tid, birth))
        .collect();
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
        let count = sample(&pre_runtime_threads, "baseline", index, &completed, epoch);
        assert!(
            count >= runtime.metrics().num_workers(),
            "runtime threads must be observed"
        );
        baseline.push(count);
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
    sample(
        &pre_runtime_threads,
        "burst_completed",
        0,
        &completed,
        epoch,
    );
    thread::sleep(Duration::from_millis(800));

    let mut steady = Vec::new();
    for index in 0..10 {
        one(&runtime, &completed);
        thread::sleep(Duration::from_millis(1200));
        steady.push(sample(
            &pre_runtime_threads,
            "steady",
            index,
            &completed,
            epoch,
        ));
        thread::sleep(Duration::from_millis(800));
    }
    assert_eq!(completed.load(Ordering::SeqCst), 17);
    runtime.shutdown_timeout(Duration::from_secs(5));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        sample(&pre_runtime_threads, "shutdown", 0, &completed, epoch),
        0
    );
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
