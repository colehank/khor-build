//! A first read of a large archive must not wait behind a linear scan. A bounded
//! suffix can already prove complete messages; unseen prefixes are indexed off the
//! request thread in restartable batches.
use super::{
    FileVersion, IndexedPage, PageError, Position, Result, SCHEMA, check, classify, ingest,
    read_page, select,
};
use rusqlite::Connection;
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) const INTERACTIVE_BYTES: u64 = 4 * 1024 * 1024;
const BATCH_BYTES: u64 = 1024 * 1024;
const RECENT_BYTES: u64 = super::SCAN_BYTES as u64;
const WORKERS: usize = 2;

struct Active {
    identity: String,
    stop: Arc<AtomicBool>,
    unproven_tail: Option<u64>,
}

#[derive(Default)]
struct Work {
    active: HashMap<PathBuf, Active>,
    // A full/read-only disk should fall back to the raw reader, rather than repeatedly
    // starting workers and telling the GUI that a message is still being indexed.
    failed: VecDeque<(PathBuf, String, Instant, PageError)>,
}
fn work() -> &'static Mutex<Work> {
    static WORK: OnceLock<Mutex<Work>> = OnceLock::new();
    WORK.get_or_init(Mutex::default)
}

pub(super) fn schedule(
    database: &Path,
    expected: &FileVersion,
    start: u64,
    target: u64,
    reopen: &dyn Fn() -> std::io::Result<File>,
) -> Result<()> {
    let mut state = work()
        .lock()
        .map_err(|_| "message index worker lock poisoned")?;
    if let Some(job) = state.active.get(database) {
        if job.identity != expected.file {
            job.stop.store(true, Ordering::Release);
            return Err(PageError::Building.into());
        }
        if job.unproven_tail == Some(target) {
            return Err(PageError::Building.into());
        }
        return Ok(());
    }
    state
        .failed
        .retain(|(_, _, at, _)| at.elapsed() < Duration::from_secs(5));
    if let Some((_, _, _, error)) = state
        .failed
        .iter()
        .find(|(path, id, _, _)| path == database && id == &expected.file)
    {
        return Err(error.clone().into());
    }
    if state.active.len() >= WORKERS {
        return Err(PageError::Building.into());
    }
    // File::try_clone shares the seek offset. Reopen from the validated journal source.
    let mut file = reopen()?;
    let version = FileVersion::of(&file)?;
    if version.file != expected.file
        || version.len < target
        || (version.len == expected.len && version.modified != expected.modified)
    {
        return Err("journal changed before opening index worker".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let key = database.to_path_buf();
    state.active.insert(
        key.clone(),
        Active {
            identity: version.file.clone(),
            stop: stop.clone(),
            unproven_tail: None,
        },
    );
    let spawn = std::thread::Builder::new()
        .name("khor-acp-index".into())
        .spawn(move || {
            struct Release(PathBuf);
            impl Drop for Release {
                fn drop(&mut self) {
                    if let Ok(mut registry) = work().lock() {
                        registry.active.remove(&self.0);
                    }
                }
            }
            let release = Release(key);
            let cancelled = || stop.load(Ordering::Acquire);
            if let Err(err) = build(&release.0, &mut file, start, target, &cancelled)
                && !cancelled()
                && let Ok(mut state) = work().lock()
            {
                state.failed.push_back((
                    release.0.clone(),
                    version.file,
                    Instant::now(),
                    classify(err),
                ));
                while state.failed.len() > 16 {
                    state.failed.pop_front();
                }
            }
        });
    if let Err(error) = spawn {
        state.active.remove(database);
        return Err(PageError::CacheUnavailable(error.to_string()).into());
    }
    Ok(())
}

pub(super) fn build(
    database: &Path,
    file: &mut File,
    mut pos: u64,
    target: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    while pos < target {
        check(cancelled)?;
        // End each transaction at a physical newline. Even a giant raw output is scanned
        // with a fixed buffer, and restarts never reparse the already committed prefix.
        let aligned = (pos + BATCH_BYTES).min(target);
        pos = next_line(file, aligned, target, cancelled)?.unwrap_or(target);
        read_page(database, file, None, false, pos, None, cancelled)?;
    }
    Ok(())
}

fn next_line(
    file: &mut File,
    from: u64,
    end: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    file.seek(SeekFrom::Start(from))?;
    let mut reader = BufReader::new(file.take(end - from));
    let mut pos = from;
    loop {
        check(cancelled)?;
        let bytes = reader.fill_buf()?;
        if bytes.is_empty() {
            return Ok(None);
        }
        if let Some(i) = bytes.iter().position(|c| *c == b'\n') {
            return Ok(Some(pos + i as u64 + 1));
        }
        let len = bytes.len();
        reader.consume(len);
        pos += len as u64;
    }
}

pub(super) fn recent(
    database: &Path,
    file: &mut File,
    boundary: Option<&Position>,
    newer: bool,
    observed: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<IndexedPage> {
    let from = observed.saturating_sub(RECENT_BYTES);
    if boundary.is_some_and(|p| p.start < from) {
        return Err(PageError::Building.into());
    }
    let unproven = || {
        if let Ok(mut registry) = work().lock()
            && let Some(active) = registry.active.get_mut(database)
        {
            active.unproven_tail = Some(observed);
        }
        PageError::Building
    };
    let start = next_line(file, from, observed, cancelled)?.ok_or_else(unproven)?;
    let mut memory = Connection::open_in_memory()?;
    memory.execute_batch(SCHEMA)?;
    let tx = memory.transaction()?;
    let complete = ingest::append(&tx, file, start, observed, cancelled)?;
    // A non-rendering update (e.g. available commands) may sit inside a spoken
    // message. Only independently proven presentation boundaries can start this suffix.
    let safe = first_boundary(&tx, file, cancelled)?;
    let safe = safe.ok_or_else(unproven)?;
    if boundary.is_some_and(|p| {
        if newer {
            p.start < safe
        } else {
            p.start <= safe
        }
    }) {
        return Err(PageError::Building.into());
    }
    tx.execute("DELETE FROM blocks WHERE start < ?1", [safe])?;
    let mut result = select(&tx, boundary, newer, complete, cancelled)?;
    if boundary.is_none() && !has_visible_record(file, &result, cancelled)? {
        return Err(unproven().into());
    }
    result.building = true;
    Ok(result)
}

fn raw_events(
    file: &mut File,
    start: u64,
    end: u64,
) -> Result<Vec<crate::session_content::ContentEvent>> {
    let len = end - start;
    if len > super::INLINE_RECORD_BYTES as u64 {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(start))?;
    let mut line = vec![0; len as usize];
    file.read_exact(&mut line)?;
    Ok(crate::session_content::journal::parse_record(
        &String::from_utf8_lossy(&line),
    ))
}

fn first_boundary(
    db: &Connection,
    file: &mut File,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<u64>> {
    use crate::session_content::ContentEvent;
    let mut rows = db.prepare("SELECT start,end,CASE WHEN template IS NOT NULL THEN message_start END FROM blocks ORDER BY start")?;
    let mut rows = rows.query([])?;
    let mut previous_text = None;
    while let Some(row) = rows.next()? {
        check(cancelled)?;
        let start = row.get(0)?;
        let end = row.get(1)?;
        if let Some(group) = row.get::<_, Option<u64>>(2)? {
            if previous_text.is_some_and(|prior| prior != group) {
                return Ok(Some(start));
            }
            previous_text = Some(group);
        } else {
            previous_text = None;
            for event in raw_events(file, start, end)? {
                let boundary = match event {
                    ContentEvent::Turn { .. } | ContentEvent::CaptureGap { .. } => true,
                    ContentEvent::Update {
                        update,
                        starts_message,
                    } => starts_message || update["update"]["sessionUpdate"] == "tool_call",
                    _ => false,
                };
                if boundary {
                    return Ok(Some(start));
                }
            }
        }
    }
    Ok(None)
}

fn has_visible_record(
    file: &mut File,
    page: &IndexedPage,
    cancelled: &impl Fn() -> bool,
) -> Result<bool> {
    use crate::session_content::ContentEvent;
    if page.records.iter().any(|row| row.text.is_some()) {
        return Ok(true);
    }
    for row in &page.records {
        check(cancelled)?;
        for event in raw_events(file, row.start, row.end)? {
            if let ContentEvent::Update { update, .. } = event
                && matches!(
                    update["update"]["sessionUpdate"].as_str(),
                    Some(
                        "agent_message_chunk"
                            | "agent_thought_chunk"
                            | "user_message_chunk"
                            | "tool_call"
                            | "tool_call_update"
                            | "plan"
                            | "compaction_update"
                            | "compaction_summary_chunk"
                    )
                )
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
