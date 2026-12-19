//! Bounded, opt-in read/lock timing. Labels are compile-time constants: never
//! put a path, session ID, command, credential or error text in this trace.
use std::{
    cell::Cell,
    collections::{BTreeMap, VecDeque},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

const LIMIT: usize = 512;
static NEXT: AtomicU64 = AtomicU64::new(1);
static RECORDS: Mutex<VecDeque<Record>> = Mutex::new(VecDeque::new());
static AGGREGATES: Mutex<BTreeMap<&'static str, Aggregate>> = Mutex::new(BTreeMap::new());
static LAST_EXPORT: AtomicU64 = AtomicU64::new(0);
thread_local! { static CURRENT: Cell<u64> = const { Cell::new(0) }; }
#[cfg(test)]
thread_local! { static TEST_ENABLED: Cell<bool> = const { Cell::new(false) }; }
#[cfg(test)]
pub(crate) static TEST_TRACE_SERIAL: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Aggregate {
    count: u64,
    errors: u64,
    total_us: u64,
    max_us: u64,
    total_bytes: u64,
    byte_events: u64,
    recent: VecDeque<u64>,
}

#[derive(serde::Serialize)]
pub struct StageSummary {
    pub stage: &'static str,
    pub count: u64,
    pub errors: u64,
    pub total_us: u64,
    pub max_us: u64,
    pub total_bytes: u64,
    pub byte_events: u64,
    pub samples: usize,
    pub p50_us: u64,
    pub p95_us: u64,
}

#[derive(serde::Serialize)]
pub struct Summary {
    pub schema: u8,
    pub role: &'static str,
    pub at_us: u64,
    pub stages: Vec<StageSummary>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Record {
    pub id: u64,
    pub parent: u64,
    pub stage: &'static str,
    pub event: &'static str,
    pub at_us: u64,
    pub elapsed_us: u64,
    pub related: u64,
    /// Numeric IO volume only; unrelated to owner/admission correlation.
    pub bytes: u64,
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    #[cfg(test)]
    if TEST_ENABLED.get() {
        return true;
    }
    *ON.get_or_init(|| std::env::var_os("KHOR_READ_TRACE").is_some_and(|v| v == "1"))
}

fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_micros()
        .min(u64::MAX as u128) as u64
}

fn record(row: Record) {
    // No filesystem/pipe I/O while a measured trust or metadata lease is held.
    let mut rows = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    if rows.len() == LIMIT {
        rows.pop_front();
    }
    rows.push_back(row.clone());
    drop(rows);
    if row.event != "point" && row.event != "begin" {
        let mut stages = AGGREGATES.lock().unwrap_or_else(|e| e.into_inner());
        if stages.len() < 64 || stages.contains_key(row.stage) {
            let stage = stages.entry(row.stage).or_default();
            if row.event == "bytes" {
                stage.total_bytes = stage.total_bytes.saturating_add(row.bytes);
                stage.byte_events = stage.byte_events.saturating_add(1);
                return;
            }
            stage.count = stage.count.saturating_add(1);
            stage.errors = stage.errors.saturating_add(u64::from(row.event != "ok"));
            stage.total_us = stage.total_us.saturating_add(row.elapsed_us);
            stage.max_us = stage.max_us.max(row.elapsed_us);
            if stage.recent.len() == 128 {
                stage.recent.pop_front();
            }
            stage.recent.push_back(row.elapsed_us);
        }
    }
}

/// Counters are cumulative; quantiles cover the most recent 128 completions
/// per stage. At most 64 static stages are retained, independently of the ring.
pub fn summary(role: &'static str) -> Summary {
    let stages = AGGREGATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(&stage, values)| {
            let mut samples: Vec<_> = values.recent.iter().copied().collect();
            samples.sort_unstable();
            let quantile = |percent: usize| {
                samples
                    .get((samples.len() * percent).div_ceil(100).saturating_sub(1))
                    .copied()
                    .unwrap_or(0)
            };
            StageSummary {
                stage,
                count: values.count,
                errors: values.errors,
                total_us: values.total_us,
                max_us: values.max_us,
                total_bytes: values.total_bytes,
                byte_events: values.byte_events,
                samples: samples.len(),
                p50_us: quantile(50),
                p95_us: quantile(95),
            }
        })
        .collect();
    Summary {
        schema: 1,
        role,
        at_us: clock(),
        stages,
    }
}

/// Explicit call sites are after the measured operation released all storage
/// leases. GUI export is throttled to 5s; a CLI list exports before returning.
pub fn export(role: &'static str, final_read: bool) {
    if !std::env::var_os("KHOR_READ_TRACE").is_some_and(|v| v == "1") {
        return;
    }
    let now = clock().max(1);
    let previous = LAST_EXPORT.load(Ordering::Relaxed);
    if !final_read && previous != 0 && now.saturating_sub(previous) < 5_000_000 {
        return;
    }
    if LAST_EXPORT
        .compare_exchange(previous, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    if let Ok(json) = serde_json::to_string(&summary(role)) {
        eprintln!("KHOR_READ_METRICS {json}");
    }
}

#[cfg(test)]
pub(crate) struct TestTrace(bool);
#[cfg(test)]
pub(crate) fn test_trace() -> TestTrace {
    TestTrace(TEST_ENABLED.replace(true))
}
#[cfg(test)]
impl Drop for TestTrace {
    fn drop(&mut self) {
        TEST_ENABLED.set(self.0);
    }
}

/// A snapshot is bounded and contains timing/anonymous correlation only.
pub fn snapshot() -> Vec<Record> {
    RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Synchronous stage only. Never retain a span across an await or move it to
/// another thread; async callers create one inside their blocking worker.
pub struct Span {
    id: u64,
    parent: u64,
    stage: &'static str,
    started: u64,
    outcome: &'static str,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Span {
    pub fn new(stage: &'static str) -> Self {
        let id = if enabled() {
            NEXT.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        let parent = if id != 0 { CURRENT.replace(id) } else { 0 };
        let started = if id != 0 { clock() } else { 0 };
        if id != 0 {
            record(Record {
                id,
                parent,
                stage,
                event: "begin",
                at_us: started,
                elapsed_us: 0,
                related: 0,
                bytes: 0,
            });
        }
        Self {
            id,
            parent,
            stage,
            started,
            outcome: "uncompleted",
            _thread: std::marker::PhantomData,
        }
    }
    pub fn current() -> u64 {
        CURRENT.get()
    }
    pub fn outcome(&mut self, outcome: &'static str) {
        self.outcome = outcome;
    }
    pub fn event(stage: &'static str, related: u64) {
        if enabled() {
            record(Record {
                id: CURRENT.get(),
                parent: 0,
                stage,
                event: "point",
                at_us: clock(),
                elapsed_us: 0,
                related,
                bytes: 0,
            });
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if self.id == 0 {
            return;
        }
        CURRENT.set(self.parent);
        let now = clock();
        record(Record {
            id: self.id,
            parent: self.parent,
            stage: self.stage,
            event: self.outcome,
            at_us: now,
            elapsed_us: now.saturating_sub(self.started),
            related: 0,
            bytes: 0,
        });
    }
}

/// Record actual bytes read by a synchronous stage, without IO or identifiers.
/// Pair with `measure`/`timed` using the same static stage. Byte records do not
/// increment completion/error counts or enter duration quantiles.
pub fn bytes(stage: &'static str, value: u64) {
    if enabled() {
        record(Record {
            id: CURRENT.get(),
            parent: 0,
            stage,
            event: "bytes",
            at_us: clock(),
            elapsed_us: 0,
            related: 0,
            bytes: value,
        });
    }
}

pub fn measure<T, E>(stage: &'static str, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let mut span = Span::new(stage);
    let result = run();
    span.outcome(if result.is_ok() { "ok" } else { "error" });
    result
}

pub fn timed<T>(stage: &'static str, run: impl FnOnce() -> T) -> T {
    let mut span = Span::new(stage);
    let value = run();
    span.outcome("ok");
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trace_is_bounded_and_correlates_nested_stages() {
        let _serial = TEST_TRACE_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _capture = test_trace();
        let mut outer = Span::new("trace_test_outer");
        let id = Span::current();
        measure("trace_test_inner", || Ok::<_, ()>(())).unwrap();
        outer.outcome("ok");
        drop(outer);
        let rows = snapshot();
        assert!(
            rows.iter()
                .any(|r| r.stage == "trace_test_inner" && r.parent == id && r.event == "ok")
        );
        for _ in 0..LIMIT + 1 {
            Span::event("trace_test_point", 0);
        }
        assert_eq!(snapshot().len(), LIMIT);
    }

    #[test]
    fn byte_counts_preserve_completion_counts_and_duration_quantiles() {
        let _serial = TEST_TRACE_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let _capture = test_trace();
        measure("trace_bytes_test", || {
            bytes("trace_bytes_test", 13);
            bytes("trace_bytes_test", 29);
            Ok::<_, ()>(())
        })
        .unwrap();
        let summary = summary("test");
        let stage = summary
            .stages
            .iter()
            .find(|stage| stage.stage == "trace_bytes_test")
            .unwrap();
        assert_eq!((stage.total_bytes, stage.byte_events), (42, 2));
        assert_eq!((stage.count, stage.errors, stage.samples), (1, 0, 1));
        let rows = snapshot();
        let done = rows
            .iter()
            .find(|row| row.stage == "trace_bytes_test" && row.event == "ok")
            .unwrap();
        assert!(
            rows.iter()
                .filter(|row| row.stage == "trace_bytes_test" && row.event == "bytes")
                .all(|row| row.id == done.id && row.related == 0)
        );
    }

    #[test]
    fn summaries_keep_cumulative_counts_and_bounded_recent_quantiles() {
        let _serial = TEST_TRACE_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for n in 1..=200 {
            record(Record {
                id: 0,
                parent: 0,
                stage: "trace_summary_test",
                event: "ok",
                at_us: n,
                elapsed_us: n,
                related: 0,
                bytes: 0,
            });
        }
        let summary = summary("test");
        let stage = summary
            .stages
            .iter()
            .find(|stage| stage.stage == "trace_summary_test")
            .unwrap();
        assert_eq!(stage.count, 200);
        assert_eq!(stage.samples, 128);
        assert_eq!((stage.p50_us, stage.p95_us, stage.max_us), (136, 194, 200));
        assert_eq!(stage.total_us, 20100);
    }
}
