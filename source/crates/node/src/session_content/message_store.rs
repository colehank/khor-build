//! Owner-local projection of an append-only ACP journal. All positions are byte offsets in
//! the original file. Non-text records are represented only by their ranges.
use crate::adaptor::{
    transcript_page::{EVENT_LIMIT, FileVersion, Position},
    transcript_window::{INLINE_RECORD_BYTES, SCAN_BYTES},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

mod cold;
mod ingest;
#[cfg(test)]
mod tests;

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Debug)]
pub(crate) enum PageError {
    Building,
    CacheUnavailable(String),
    Read(String),
}

impl std::fmt::Display for PageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Building => f.write_str("ACP message index is being prepared"),
            Self::CacheUnavailable(reason) => write!(f, "ACP message cache unavailable: {reason}"),
            Self::Read(reason) => f.write_str(reason),
        }
    }
}
impl std::error::Error for PageError {}
impl From<PageError> for String {
    fn from(error: PageError) -> Self {
        error.to_string()
    }
}

fn classify(error: Box<dyn std::error::Error + Send + Sync>) -> PageError {
    use rusqlite::ErrorCode::*;
    let error = match error.downcast::<PageError>() {
        Ok(cache) => return *cache,
        Err(other) => other,
    };
    if error.downcast_ref::<rusqlite::Error>().is_some_and(|sql| {
        matches!(
            sql.sqlite_error_code(),
            Some(
                PermissionDenied
                    | DatabaseBusy
                    | DatabaseLocked
                    | ReadOnly
                    | SystemIoFailure
                    | DatabaseCorrupt
                    | DiskFull
                    | CannotOpen
                    | FileLockingProtocolFailed
                    | NotADatabase
            )
        )
    }) {
        PageError::CacheUnavailable(error.to_string())
    } else {
        PageError::Read(error.to_string())
    }
}

pub(crate) struct IndexedRecord {
    /// The first physical record, and EOF after the last contributing complete record.
    pub start: u64,
    pub end: u64,
    pub text: Option<IndexedText>,
}
pub(crate) struct IndexedText {
    pub first_end: u64,
    pub message_start: u64,
    pub message_end: u64,
    pub at_ms: Option<i64>,
    pub notification: serde_json::Value,
}
pub(crate) struct IndexedPage {
    pub building: bool,
    pub records: Vec<IndexedRecord>,
    pub complete_end: u64,
    pub has_more: bool,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS checkpoint (
  singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
  file TEXT NOT NULL, observed INTEGER NOT NULL, modified TEXT NOT NULL,
  complete INTEGER NOT NULL, signature BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS blocks (
  start INTEGER PRIMARY KEY, end INTEGER NOT NULL UNIQUE,
  first_end INTEGER, at_ms INTEGER, template TEXT, turn_id TEXT, message_id TEXT,
  body TEXT, encoded_body_bytes INTEGER, message_start INTEGER, effective_id TEXT
);
CREATE INDEX IF NOT EXISTS message_extent ON blocks(message_start, end);";

pub(crate) fn page(
    root: &Path,
    source_id: &str,
    file: &mut File,
    boundary: Option<&Position>,
    newer: bool,
    observed_len: u64,
    reopen: &impl Fn() -> std::io::Result<File>,
    cancelled: &impl Fn() -> bool,
) -> std::result::Result<IndexedPage, PageError> {
    let database = database_path(root, source_id).map_err(classify)?;
    read_page(
        &database,
        file,
        boundary,
        newer,
        observed_len,
        Some(reopen),
        cancelled,
    )
    .map_err(classify)
}

fn check(cancelled: &impl Fn() -> bool) -> Result<()> {
    if cancelled() {
        return Err("history request cancelled".into());
    }
    Ok(())
}

fn database_path(root: &Path, source_id: &str) -> Result<std::path::PathBuf> {
    projection_path(root, source_id, true)
}
pub(super) fn projection_path(
    root: &Path,
    source_id: &str,
    acp: bool,
) -> Result<std::path::PathBuf> {
    let path = cache_file(root, source_id, acp);
    let dir = path.parent().expect("cache path has a directory");
    let mut directory = fs::DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory
        .create(&dir)
        .map_err(|e| PageError::CacheUnavailable(e.to_string()))?;
    Ok(path)
}
pub(super) fn cache_file(root: &Path, source_id: &str, acp: bool) -> std::path::PathBuf {
    let dir = root.join(".khor/cache").join(if acp {
        "acp-messages-v2"
    } else {
        // Native tool media no longer contributes standalone message slots.
        "native-turns-v2"
    });
    dir.join(format!(
        "{}.sqlite3",
        blake3::hash(source_id.as_bytes()).to_hex()
    ))
}

fn read_page(
    database: &Path,
    file: &mut File,
    boundary: Option<&Position>,
    newer: bool,
    observed_len: u64,
    reopen: Option<&dyn Fn() -> std::io::Result<File>>,
    cancelled: &impl Fn() -> bool,
) -> Result<IndexedPage> {
    check(cancelled)?;
    if newer && boundary.is_none() {
        return Err("forward history requires a cursor".into());
    }
    let mut conn = Connection::open(database)?;
    conn.execute_batch(SCHEMA)?;

    // A reader pins the rows and their checkpoint in the same SQLite snapshot.
    let tx = conn.transaction()?;
    let version = FileVersion::of(file)?;
    let modified = format!("{}:{}", version.modified.0, version.modified.1);
    if version.len < observed_len {
        return Err("journal was truncated while reading".into());
    }
    let saved = checkpoint(&tx)?;
    if let Some(saved) = &saved
        && saved.file == version.file
        && saved.observed == observed_len
        && saved.modified == modified
    {
        return select(&tx, boundary, newer, saved.complete, cancelled);
    }
    if let Some(reopen) = reopen {
        let indexed =
            verified_prefix(saved.as_ref(), &version, &modified, file)?.map_or(0, |s| s.complete);
        if observed_len.saturating_sub(indexed) > cold::INTERACTIVE_BYTES {
            tx.rollback()?;
            drop(conn);
            cold::schedule(database, &version, indexed, observed_len, reopen)?;
            return cold::recent(database, file, boundary, newer, observed_len, cancelled);
        }
    }
    tx.rollback()?;

    // Another reader may have populated or extended the index while we waited to write.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    check(cancelled)?;
    let version = FileVersion::of(file)?;
    if version.len < observed_len {
        return Err("journal was truncated while reading".into());
    }
    let modified = format!("{}:{}", version.modified.0, version.modified.1);
    let saved = checkpoint(&tx)?;
    let same_file = verified_prefix(saved.as_ref(), &version, &modified, file)?;
    let intact = same_file.is_some();
    if reopen.is_none()
        && let Some(saved) = same_file.filter(|s| s.observed >= observed_len)
    {
        // A writer in another process has already committed this batch.
        return Ok(IndexedPage {
            building: false,
            records: vec![],
            has_more: false,
            complete_end: saved.complete,
        });
    }
    let mut complete = if intact {
        same_file.expect("checked checkpoint").complete
    } else {
        tx.execute("DELETE FROM blocks", [])?;
        0
    };
    // Two requests can capture different EOFs before either obtains the writer lock.
    // Project the older snapshot inside this transaction, then roll it back.
    let historical = intact && same_file.is_some_and(|s| s.observed > observed_len);
    if historical && complete > observed_len {
        tx.execute("DELETE FROM blocks WHERE end > ?1", [observed_len])?;
        complete = tx.query_row("SELECT COALESCE(MAX(end),0) FROM blocks", [], |r| r.get(0))?;
    }
    if complete < observed_len {
        complete = ingest::append(&tx, file, complete, observed_len, cancelled)?;
    }
    let after = FileVersion::of(file)?;
    if after.file != version.file
        || after.len < version.len
        || (after.len == version.len && after.modified != version.modified)
    {
        return Err("journal changed while indexing".into());
    }
    check(cancelled)?;
    let result = if reopen.is_some() {
        select(&tx, boundary, newer, complete, cancelled)?
    } else {
        IndexedPage {
            building: false,
            records: vec![],
            has_more: false,
            complete_end: complete,
        }
    };
    if !historical {
        tx.execute(
            "INSERT OR REPLACE INTO checkpoint VALUES (1,?1,?2,?3,?4,?5)",
            params![
                version.file,
                observed_len,
                modified,
                complete,
                fingerprint(file, complete)?
            ],
        )?;
        tx.commit()?;
    }
    Ok(result)
}

struct Checkpoint {
    file: String,
    observed: u64,
    modified: String,
    complete: u64,
    signature: Vec<u8>,
}
fn verified_prefix<'a>(
    saved: Option<&'a Checkpoint>,
    version: &FileVersion,
    modified: &str,
    file: &mut File,
) -> Result<Option<&'a Checkpoint>> {
    let Some(saved) = saved.filter(|s| {
        s.file == version.file
            && s.observed <= version.len
            && (s.observed != version.len || s.modified == modified)
    }) else {
        return Ok(None);
    };
    Ok((fingerprint(file, saved.complete)? == saved.signature).then_some(saved))
}

fn checkpoint(conn: &Connection) -> rusqlite::Result<Option<Checkpoint>> {
    conn.query_row(
        "SELECT file, observed, modified, complete, signature FROM checkpoint WHERE singleton=1",
        [],
        |row| {
            Ok(Checkpoint {
                file: row.get(0)?,
                observed: row.get(1)?,
                modified: row.get(2)?,
                complete: row.get(3)?,
                signature: row.get(4)?,
            })
        },
    )
    .optional()
}

// Detect a truncate-and-regrow between observations, in addition to normal file identity
// and mtime checks. The journal writer only appends to a published generation.
pub(super) fn fingerprint(file: &mut File, end: u64) -> Result<Vec<u8>> {
    let size = end.min(1024) as usize;
    let mut sample = [0_u8; 1024];
    let mut hash = blake3::Hasher::new();
    for offset in [0, end - size as u64] {
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut sample[..size])?;
        hash.update(&sample[..size]);
    }
    Ok(hash.finalize().as_bytes().to_vec())
}

fn select(
    conn: &Connection,
    boundary: Option<&Position>,
    newer: bool,
    complete_end: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<IndexedPage> {
    let sql = if newer {
        "SELECT start,end,first_end,at_ms,template,message_id,body,message_start,
          (SELECT MAX(end) FROM blocks AS part WHERE part.message_start=b.message_start AND part.template IS NOT NULL)
         FROM blocks AS b WHERE end > ?1 ORDER BY end LIMIT ?2"
    } else {
        "SELECT start,end,first_end,at_ms,template,message_id,body,message_start,
          (SELECT MAX(end) FROM blocks AS part WHERE part.message_start=b.message_start AND part.template IS NOT NULL)
         FROM blocks AS b WHERE start < ?1 ORDER BY start DESC LIMIT ?2"
    };
    let offset = boundary.map_or(complete_end, |pos| {
        pos.start.saturating_add(u64::from(!newer && pos.item > 0))
    });
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query(params![offset, EVENT_LIMIT + 1])?;
    let mut records = Vec::new();
    let mut cost = 0;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        check(cancelled)?;
        let start: u64 = row.get(0)?;
        let end: u64 = row.get(1)?;
        let template: Option<String> = row.get(4)?;
        let (text, size) = if let Some(template) = template {
            let mut notification: serde_json::Value = serde_json::from_str(&template)?;
            let body: String = row.get(6)?;
            notification["update"]["content"]["text"] = body.into();
            if let Some(id) = row.get::<_, Option<String>>(5)? {
                notification["update"]["messageId"] = id.into();
            }
            let size = serde_json::to_vec(&notification)?.len();
            let text = IndexedText {
                first_end: row.get(2)?,
                message_start: row.get(7)?,
                message_end: row.get(8)?,
                at_ms: row.get(3)?,
                notification,
            };
            (Some(text), size)
        } else {
            let size = end - start;
            (
                None,
                if size <= INLINE_RECORD_BYTES as u64 {
                    size as usize
                } else {
                    0
                },
            )
        };
        // Include room for each record's metadata on the existing bounded peer wire.
        cost += size + 128;
        if records.len() == EVENT_LIMIT || (!records.is_empty() && cost > SCAN_BYTES) {
            has_more = true;
            break;
        }
        records.push(IndexedRecord { start, end, text });
    }
    if !newer {
        records.reverse();
    }
    Ok(IndexedPage {
        building: false,
        records,
        complete_end,
        has_more,
    })
}

/// Safe extent in which folded agent-only blocks can be skipped by the turn directory.
pub(super) fn trusted_extent(
    conn: &Connection,
    file: &mut File,
    version: &FileVersion,
) -> Result<u64> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='checkpoint')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(0);
    }
    let saved = checkpoint(conn)?;
    let modified = format!("{}:{}", version.modified.0, version.modified.1);
    Ok(verified_prefix(saved.as_ref(), version, &modified, file)?.map_or(0, |s| s.complete))
}
