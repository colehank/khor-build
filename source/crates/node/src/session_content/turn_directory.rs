//! Owner-local turn anchors. The caller's transcript observation supplies the identity and EOF.
//! Only bounded prompt excerpts and physical record positions travel to the viewing device.
use super::{ContentEvent, message_store};
use crate::adaptor::transcript_page::{Cursor, FileVersion, Position};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs::File,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub mod activity;
mod scan;
#[cfg(test)]
mod tests;
type Parser = fn(&str) -> Vec<ContentEvent>;
type Result<T> = message_store::Result<T>;
const PAGE: usize = 128;
const PREVIEW: usize = 160;
const REPLY: usize = 240;
const BATCH: u64 = 2 * 1024 * 1024;
const SCHEMA:&str = "
CREATE TABLE IF NOT EXISTS hidden_native_record(start INTEGER PRIMARY KEY,end INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS turn_index_state(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),file TEXT NOT NULL,mtime TEXT NOT NULL,
 observed INTEGER NOT NULL,complete INTEGER NOT NULL,signature BLOB NOT NULL,context TEXT NOT NULL,limited INTEGER
);
CREATE TABLE IF NOT EXISTS turns(start INTEGER NOT NULL, item INTEGER NOT NULL, end INTEGER NOT NULL,
 at_ms INTEGER, prompt TEXT NOT NULL, PRIMARY KEY(start,item)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS turn_preview(start INTEGER NOT NULL,item INTEGER NOT NULL,as_of INTEGER NOT NULL,
 prompt TEXT NOT NULL, PRIMARY KEY(start,item,as_of)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS turn_reply(start INTEGER NOT NULL,item INTEGER NOT NULL,as_of INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(start,item,as_of)) WITHOUT ROWID;";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Anchor {
    pub position: Position,
    pub at_ms: Option<i64>,
    pub prompt: String,
    pub reply: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Directory {
    Ready { turns: Vec<Anchor>, more: bool },
    Building,
    Unsupported,
    Reset,
}
impl Directory {
    pub(crate) fn validate(&self, cursor: Option<&Cursor>) -> std::result::Result<(), String> {
        let Self::Ready { turns, more } = self else {
            return Ok(());
        };
        if turns.len() > PAGE || (*more && turns.is_empty()) {
            return Err("invalid history turn count".into());
        }
        let mut prior = None;
        for anchor in turns {
            let p = &anchor.position;
            let key = (p.start, p.item);
            if p.start >= p.end
                || p.item as u64 > p.end - p.start
                || anchor.prompt.chars().count() > PREVIEW
                || anchor
                    .reply
                    .as_ref()
                    .is_some_and(|s| s.chars().count() > REPLY)
                || prior.is_some_and(|v| v >= key)
                || cursor.is_some_and(|c| {
                    p.end > c.source_bytes()
                        || key >= (c.directory_position().start, c.directory_position().item)
                })
            {
                return Err("invalid history turn position or preview".into());
            }
            prior = Some(key);
        }
        Ok(())
    }
}

struct Checkpoint {
    file: String,
    mtime: String,
    observed: u64,
    complete: u64,
    signature: Vec<u8>,
    context: String,
    limited: Option<u64>,
}
// V6 also identifies oversized control records that have no visible body.
const ACTIVITY_VERSION: i64 = 6;

fn checkpoint(
    conn: &Connection,
    file: &mut File,
    version: &FileVersion,
) -> Result<Option<Checkpoint>> {
    if conn
        .query_row(
            "SELECT version FROM activity_version WHERE version=?1",
            [ACTIVITY_VERSION],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .ok()
        .flatten()
        != Some(ACTIVITY_VERSION)
    {
        return Ok(None);
    }
    let cp=conn.query_row("SELECT file,mtime,observed,complete,signature,context,limited FROM turn_index_state WHERE singleton=1",[],|r|Ok(Checkpoint{file:r.get(0)?,mtime:r.get(1)?,observed:r.get(2)?,complete:r.get(3)?,signature:r.get(4)?,context:r.get(5)?,limited:r.get(6)?})).optional()?;
    let Some(cp) = cp.filter(|c| {
        c.file == version.file
            && c.observed <= version.len
            && (c.observed != version.len || c.mtime == mtime(version))
    }) else {
        return Ok(None);
    };
    Ok((message_store::fingerprint(file, cp.complete)? == cp.signature).then_some(cp))
}
fn mtime(version: &FileVersion) -> String {
    format!("{}:{}", version.modified.0, version.modified.1)
}
fn select(conn: &Connection, cursor: &Cursor) -> Result<Directory> {
    let from = cursor.directory_position();
    let mut stmt=conn.prepare("SELECT t.start,t.item,t.end,t.at_ms,COALESCE(
        (SELECT p.prompt FROM turn_preview p WHERE p.start=t.start AND p.item=t.item AND p.as_of<=?3 ORDER BY p.as_of DESC LIMIT 1),t.prompt),(SELECT r.body FROM turn_reply r WHERE r.start=t.start AND r.item=t.item AND r.as_of<=?3 ORDER BY r.as_of DESC LIMIT 1)
        FROM turns t WHERE (t.start,t.item)<(?1,?2) AND t.end<=?3 ORDER BY t.start DESC,t.item DESC LIMIT ?4")?;
    let mut turns = stmt
        .query_map(
            params![from.start, from.item, cursor.source_bytes(), PAGE + 1],
            |r| {
                Ok(Anchor {
                    position: Position {
                        start: r.get(0)?,
                        item: r.get(1)?,
                        end: r.get(2)?,
                    },
                    at_ms: r.get(3)?,
                    prompt: r.get(4)?,
                    reply: r.get(5)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = turns.len() > PAGE;
    turns.truncate(PAGE);
    turns.reverse();
    Ok(Directory::Ready { turns, more })
}

pub(crate) fn read(
    root: &Path,
    source: &str,
    mut file: File,
    parse: Parser,
    acp: bool,
    cursor: &Cursor,
    cancelled: &impl Fn() -> bool,
) -> std::result::Result<Directory, String> {
    if cancelled() {
        return Err("history request cancelled".into());
    }
    let version = FileVersion::of(&file).map_err(|e| e.to_string())?;
    if version.changed(cursor) {
        return Ok(Directory::Reset);
    }
    let Ok(path) = message_store::projection_path(root, source, acp) else {
        return Ok(Directory::Unsupported);
    };
    let result = (|| -> Result<Directory> {
        let mut conn = Connection::open(&path)?;
        // A background message-index writer can be using this very same cache.
        conn.busy_timeout(Duration::from_millis(20))?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(activity::SCHEMA)?;
        let tx = conn.transaction()?;
        if let Some(cp) = checkpoint(&tx, &mut file, &version)?
            && cp.observed >= cursor.source_bytes()
        {
            if cp.limited.is_some_and(|end| end <= cursor.source_bytes()) {
                return Ok(Directory::Unsupported);
            }
            let page = select(&tx, cursor)?;
            if FileVersion::of(&file)?.changed(cursor) {
                return Ok(Directory::Reset);
            }
            return Ok(page);
        }
        drop(tx);
        drop(conn);
        if cursor.source_bytes() <= 128 * 1024 {
            build(&path, &mut file, parse, acp, cursor, cancelled)?;
            let mut conn = Connection::open(&path)?;
            let tx = conn.transaction()?;
            let observed = FileVersion::of(&file)?;
            if observed.changed(cursor) {
                return Ok(Directory::Reset);
            }
            let Some(cp) = checkpoint(&tx, &mut file, &observed)? else {
                return Ok(Directory::Reset);
            };
            if cp.observed < cursor.source_bytes() {
                return Ok(Directory::Building);
            }
            if cp.limited.is_some_and(|end| end <= cursor.source_bytes()) {
                return Ok(Directory::Unsupported);
            }
            return select(&tx, cursor);
        }
        schedule(path, file, parse, acp, cursor.clone())
    })();
    if cancelled() {
        return Err("history request cancelled".into());
    }
    match result {
        Ok(page) => Ok(page),
        Err(e) => cache_failure(e),
    }
}
fn cache_failure(
    e: Box<dyn std::error::Error + Send + Sync>,
) -> std::result::Result<Directory, String> {
    if let Some(sql) = e.downcast_ref::<rusqlite::Error>() {
        use rusqlite::ErrorCode::*;
        return match sql.sqlite_error_code() {
            Some(DatabaseBusy | DatabaseLocked) => Ok(Directory::Building),
            Some(
                PermissionDenied
                | ReadOnly
                | SystemIoFailure
                | DatabaseCorrupt
                | DiskFull
                | CannotOpen
                | FileLockingProtocolFailed
                | NotADatabase,
            ) => Ok(Directory::Unsupported),
            _ => Err(e.to_string()),
        };
    }
    Err(e.to_string())
}

#[derive(Default)]
struct Jobs {
    active: HashSet<PathBuf>,
    failed: VecDeque<(
        PathBuf,
        String,
        Instant,
        std::result::Result<Directory, String>,
    )>,
}
fn jobs() -> &'static Mutex<Jobs> {
    static JOBS: OnceLock<Mutex<Jobs>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}
fn schedule(
    path: PathBuf,
    mut file: File,
    parse: Parser,
    acp: bool,
    cursor: Cursor,
) -> Result<Directory> {
    let mut jobs_guard = jobs()
        .lock()
        .map_err(|_| "turn index worker lock poisoned")?;
    jobs_guard
        .failed
        .retain(|(_, _, t, _)| t.elapsed() < Duration::from_secs(5));
    let identity = FileVersion::of(&file)?.file;
    if let Some((_, _, _, out)) = jobs_guard
        .failed
        .iter()
        .find(|(p, id, _, _)| p == &path && id == &identity)
    {
        return out.clone().map_err(Into::into);
    }
    if jobs_guard.active.len() >= 2 || !jobs_guard.active.insert(path.clone()) {
        return Ok(Directory::Building);
    }
    let key = path.clone();
    let started = std::thread::Builder::new()
        .name("khor-turn-index".into())
        .spawn(move || {
            let result = build(&key, &mut file, parse, acp, &cursor, &|| false);
            if let Ok(mut jobs_guard) = jobs().lock() {
                jobs_guard.active.remove(&key);
                if let Err(error) = result {
                    jobs_guard.failed.push_back((
                        key,
                        identity,
                        Instant::now(),
                        cache_failure(error),
                    ));
                    if jobs_guard.failed.len() > 16 {
                        jobs_guard.failed.pop_front();
                    }
                }
            }
        });
    if let Err(error) = started {
        jobs_guard.active.remove(&path);
        return Err(error.into());
    }
    Ok(Directory::Building)
}

fn build(
    path: &Path,
    file: &mut File,
    parse: Parser,
    acp: bool,
    cursor: &Cursor,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(1000))?;
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(activity::SCHEMA)?;
    let target = cursor.source_bytes();
    loop {
        if cancelled() {
            return Err("history request cancelled".into());
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let ver = FileVersion::of(file)?;
        if ver.changed(cursor) {
            return Ok(());
        }
        let cp = checkpoint(&tx, file, &ver)?;
        if cp.as_ref().is_some_and(|p| p.observed >= target) {
            return Ok(());
        }
        if cp.is_none() {
            tx.execute_batch(activity::CLEAR)?;
            tx.execute_batch(
                "DELETE FROM turns; DELETE FROM turn_preview; DELETE FROM turn_reply; DELETE FROM hidden_native_record",
            )?;
        }
        let start = cp.as_ref().map_or(0, |p| p.complete);
        let mut context: scan::Context = cp
            .as_ref()
            .map(|p| serde_json::from_str(&p.context))
            .transpose()?
            .unwrap_or_default();
        let mut limited = cp.and_then(|p| p.limited);
        let indexed = if acp {
            message_store::trusted_extent(&tx, file, &ver)?
        } else {
            0
        };
        let (end, observed) = scan::batch(
            &tx,
            file,
            parse,
            start,
            target,
            indexed,
            &mut context,
            &mut limited,
            cancelled,
        )?;
        let after = FileVersion::of(file)?;
        if after.changed(cursor)
            || after.file != ver.file
            || (after.len == ver.len && after.modified != ver.modified)
        {
            return Ok(());
        }
        tx.execute(
            "INSERT OR REPLACE INTO turn_index_state VALUES(1,?1,?2,?3,?4,?5,?6,?7)",
            params![
                ver.file,
                mtime(&ver),
                observed,
                end,
                message_store::fingerprint(file, end)?,
                serde_json::to_string(&context)?,
                limited
            ],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO activity_version VALUES(?1)",
            [ACTIVITY_VERSION],
        )?;
        tx.commit()?;
        if observed >= target {
            return Ok(());
        }
    }
}

/// The turn index already passes over the source. Consult only committed facts from the
/// same file generation. Old/non-writable caches and a busy writer do not delay history.
pub(crate) fn hidden_records(
    root: &Path,
    source: &str,
    file: &mut File,
    version: &FileVersion,
    candidates: &[std::ops::Range<u64>],
) -> Vec<std::ops::Range<u64>> {
    fn lookup(
        root: &Path,
        source: &str,
        file: &mut File,
        version: &FileVersion,
        candidates: &[std::ops::Range<u64>],
    ) -> Result<Vec<std::ops::Range<u64>>> {
        let path = message_store::cache_file(root, source, false);
        let mut conn =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::ZERO)?;
        let tx = conn.transaction()?;
        let Some(cp) = checkpoint(&tx, file, version)? else {
            return Ok(Vec::new());
        };
        let mut stmt=tx.prepare("SELECT start,end FROM hidden_native_record WHERE start<=?1 ORDER BY start DESC LIMIT 1")?;
        let mut ranges = Vec::new();
        for candidate in candidates {
            if candidate.end > cp.complete {
                continue;
            }
            let row = stmt
                .query_row([candidate.start], |r| {
                    Ok(r.get::<_, u64>(0)?..r.get::<_, u64>(1)?)
                })
                .optional()?;
            if let Some(range) =
                row.filter(|range| range.end >= candidate.end && range.end <= cp.complete)
            {
                ranges.push(range);
            }
        }
        Ok(ranges)
    }
    // This sparse cache is an optimization; rows without a proof are left readable.
    lookup(root, source, file, version, candidates).unwrap_or_default()
}
