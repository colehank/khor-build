//! Mechanism probe only: no Khor node, product policy, or resource gate changes.
use serde_json::{json, Value};
use std::{
    fs,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Barrier,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const THREAD_NAME: &str = "khor-idleproof";

fn sample(mode: &str, phase: &str, index: usize, done: &AtomicUsize, epoch: Instant) -> usize {
    let mut named = Vec::<Value>::new();
    for entry in fs::read_dir("/proc/self/task").unwrap().flatten() {
        let path = entry.path();
        if fs::read_to_string(path.join("comm")).is_ok_and(|s| s.trim() == THREAD_NAME) {
            if let Ok(stat) = fs::read_to_string(path.join("stat")) {
                let fields: Vec<_> = stat
                    .rsplit_once(')')
                    .unwrap()
                    .1
                    .split_whitespace()
                    .collect();
                named.push(
                    json!({"tid": entry.file_name().to_string_lossy(), "birth": fields[19],
                    "state": fields[0], "cpuTicks": fields[11].parse::<u64>().unwrap()
                        + fields[12].parse::<u64>().unwrap()}),
                );
            }
        }
    }
    named.sort_by_key(|row| row["tid"].as_str().unwrap().parse::<u32>().unwrap());
    let count = named.len();
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    println!(
        "{}",
        json!({"mode": mode, "phase": phase, "index": index,
        "pid": std::process::id(), "birth": fields[19],
        "unixMilliseconds": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis(),
        "elapsedMilliseconds": epoch.elapsed().as_millis(),
        "completedJobs": done.load(Ordering::SeqCst), "namedThreads": count, "threadRows": named,
        "availableParallelism": thread::available_parallelism().unwrap().get(),
        "processCpuTicks": fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap(),
        "declaredKeepAliveMilliseconds": if mode == "keep_alive_1s" { Some(1000) } else { None },
        "defaultWorkerCountAndThreadStack": true})
    );
    count
}

fn one(runtime: &tokio::runtime::Runtime, done: &Arc<AtomicUsize>) {
    let done = done.clone();
    runtime
        .block_on(runtime.spawn_blocking(move || {
            done.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap();
}

fn main() {
    let mode = std::env::args()
        .nth(1)
        .expect("original_default or keep_alive_1s");
    assert!(matches!(
        mode.as_str(),
        "original_default" | "keep_alive_1s"
    ));
    let epoch = Instant::now();
    let done = Arc::new(AtomicUsize::new(0));
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.thread_name(THREAD_NAME).enable_all();
    if mode == "keep_alive_1s" {
        builder.thread_keep_alive(Duration::from_secs(1));
    }
    let runtime = builder.build().unwrap();
    sample(&mode, "created", 0, &done, epoch);
    for index in 0..3 {
        one(&runtime, &done);
        thread::sleep(Duration::from_millis(1200));
        sample(&mode, "baseline", index, &done, epoch);
        thread::sleep(Duration::from_millis(800));
    }
    let barrier = Arc::new(Barrier::new(5));
    let mut burst = Vec::new();
    for _ in 0..4 {
        let barrier = barrier.clone();
        let done = done.clone();
        burst.push(runtime.spawn_blocking(move || {
            barrier.wait();
            done.fetch_add(1, Ordering::SeqCst);
        }));
    }
    barrier.wait();
    for child in burst {
        runtime.block_on(child).unwrap();
    }
    assert_eq!(done.load(Ordering::SeqCst), 7);
    thread::sleep(Duration::from_millis(1200));
    sample(&mode, "burst_completed", 0, &done, epoch);
    thread::sleep(Duration::from_millis(800));
    for index in 0..10 {
        one(&runtime, &done);
        thread::sleep(Duration::from_millis(1200));
        sample(&mode, "steady", index, &done, epoch);
        thread::sleep(Duration::from_millis(800));
    }
    assert_eq!(done.load(Ordering::SeqCst), 17);
    runtime.shutdown_timeout(Duration::from_secs(5));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(sample(&mode, "shutdown", 0, &done, epoch), 0);
}
