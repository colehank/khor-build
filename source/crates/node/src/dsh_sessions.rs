//! The conversations DeepSeek Harness already has on this machine.
//!
//! DSH stores one directory per session under a directory per project:
//!
//! ```text
//! ~/.dsh/sessions/<project>/<session>/session.v4.jsonl.zstd
//! ```
//!
//! The file is a sequence of zstd frames (one per flush), each holding JSON
//! lines. The **first line is the session header** — `{type:"session", id,
//! createdAt, cwd, parentSession?, origin?}` — and a later
//! `{"type":"session/title","data":{"title":…}}` line carries the name the
//! person sees. A subagent's session has `{"type":"subagent/descriptor",
//! "data":{"label":…}}` instead, which is the closest thing it has to a
//! title.
//!
//! The bounded scan includes explicit renames and the first visible user
//! text. Compressed input and decoded output are streamed with separate limits.
//!
//! # Why `ruzstd`
//!
//! Decompression only, in Rust, no C toolchain: a build dependency that
//! needs a C compiler would put a toolchain requirement on every platform
//! khor ships to, for a read this crate does not otherwise need.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

/// How much decompressed text one session may contribute to the listing.
const SCAN: usize = 512 * 1024;

/// How much of a conversation is read at all. Four times the listing's
/// budget: a transcript is meant to be read, a name is not.
const WHOLE: usize = 4 * 1024 * 1024;

/// One DSH session, as its own events state it.
#[derive(Clone, Debug, serde::Serialize)]
pub struct DshSession {
    /// `session-<uuid>` in newer stores, a bare uuid in older ones.
    pub id: String,
    /// The directory the session was recorded in — its project, for khor.
    pub cwd: String,
    pub created_at_ms: i64,
    /// What the person sees: the last `session/title` event, or a
    /// subagent's `descriptor.label`. `None` when the file has neither —
    /// a conversation that was started and never named.
    pub title: Option<String>,
    /// A subagent's session names the session it was delegated from.
    pub parent: Option<String>,
    /// `origin` when DSH wrote one (`"subagent"` today).
    pub origin: Option<String>,
    /// Where the file is, for a later reader.
    pub path: String,
}

/// The header line's fields this cares about. Unknown fields are ignored
/// — DSH's own format is the authority and it grows.
#[derive(serde::Deserialize)]
struct Header {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    #[serde(default)]
    version: u32,
    #[serde(rename = "isSeeded", default)]
    seeded: bool,
    #[serde(rename = "createdAt", default)]
    created_at: i64,
    cwd: String,
    #[serde(rename = "parentSession", default)]
    parent_session: Option<String>,
    #[serde(default)]
    origin: Option<String>,
}

/// What one file's early events said.
#[derive(Default)]
struct Scan {
    header: Option<Header>,
    /// The last title seen, and whether a provider wrote it (better than
    /// the fallback title, which is just the first message's opening).
    title: Option<String>,
    titled_by_provider: bool,
    renamed: Option<String>,
    first_user: Option<String>,
    label: Option<String>,
}

impl Scan {
    /// The best name this session has: a provider title, then a subagent
    /// label, then DSH's fallback title.
    fn name(&self) -> Option<String> {
        if let Some(title) = &self.renamed {
            return Some(title.clone());
        }
        if self.titled_by_provider {
            return self.title.clone();
        }
        self.label
            .clone()
            .or_else(|| self.title.clone())
            .or_else(|| self.first_user.clone())
    }
}

/// Every session in this machine's DSH home, newest first.
///
/// `DSH_HOME` decides the home when it is set (the CLI honours it, so a
/// person running an isolated profile sees that profile); otherwise
/// `~/.dsh`. A missing home is an empty list, not an error: most machines
/// do not run DSH at all.
pub fn sessions() -> Result<Vec<DshSession>, String> {
    let Some(home) = home() else {
        return Ok(Vec::new());
    };
    sessions_in(&home)
}

/// [`sessions`] against a stated home, so the scan is testable without
/// this machine's own DSH deciding the answer.
pub(crate) fn sessions_in(home: &Path) -> Result<Vec<DshSession>, String> {
    let root = home.join("sessions");
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for project in dirs(&root) {
        for session in dirs(&project) {
            // Newer stores name the file `session.v4.jsonl.zstd`; a
            // directory without one is not a session.
            let Some(file) = file_in(&session) else {
                continue;
            };
            let Ok(scan) = read_session(&file) else {
                // **A file this cannot read is skipped, not fatal.** One
                // corrupt or newer-format session must not hide the rest,
                // and there is no sentence a list could show per file that
                // would be worth more than the other fifteen rows.
                continue;
            };
            let Some(ref header) = scan.header else {
                continue;
            };
            if header.kind != "session" {
                continue;
            }
            out.push(DshSession {
                id: header.id.clone(),
                cwd: header.cwd.clone(),
                created_at_ms: header.created_at,
                title: scan.name(),
                parent: header.parent_session.clone(),
                origin: header.origin.clone(),
                path: file.display().to_string(),
            });
        }
    }
    out.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
    Ok(out)
}

/// The whole conversation behind one session id, decompressed.
///
/// Answers the text the transcript reader parses: every frame, up to
/// [`WHOLE`] decompressed bytes — a session longer than that is truncated
/// rather than refused, because half a conversation is still readable and
/// the alternative is nothing.
pub fn conversation(native_id: &str) -> Result<String, String> {
    let file = file_for(native_id)
        .ok_or_else(|| format!("this machine has no DSH session {native_id}"))?;
    transcript_at(&file)
}

/// Where one session's file is.
///
/// **The directory is named after the session id** (newer stores
/// `session-<uuid>`, older ones a bare uuid), so the usual lookup is one
/// path probe per project and needs no decompression at all. A store that
/// ever names directories differently falls back to matching the headers
/// — the same scan [`sessions`] does.
pub(crate) fn file_for(native_id: &str) -> Option<PathBuf> {
    file_for_in(&home()?, native_id)
}
pub(crate) fn file_for_in(home: &Path, native_id: &str) -> Option<PathBuf> {
    if native_id.is_empty() || native_id.contains(['/', '\\']) || native_id.contains("..") {
        return None;
    }
    let root = home.join("sessions");
    for project in dirs(&root) {
        if let Some(file) = file_in(&project.join(native_id)) {
            return Some(file);
        }
    }
    for project in dirs(&root) {
        for session in dirs(&project) {
            let Some(file) = file_in(&session) else {
                continue;
            };
            let Ok(scan) = read_session(&file) else {
                continue;
            };
            if scan
                .header
                .as_ref()
                .is_some_and(|header| header.id == native_id)
            {
                return Some(file);
            }
        }
    }
    None
}

/// A directory name alone is insufficient for writing. Recheck the
/// header, including project identity and the top-level session role.
pub(crate) fn verified_file(home: &Path, id: &str, cwd: &Path) -> Option<PathBuf> {
    if id.is_empty() || id.contains(['/', '\\']) || id.contains("..") {
        return None;
    }
    let mut matches = dirs(&home.join("sessions"))
        .into_iter()
        .filter_map(|project| file_in(&project.join(id)));
    let file = matches.next()?;
    if matches.next().is_some()
        || !file.symlink_metadata().ok()?.is_file()
        || !file
            .canonicalize()
            .ok()?
            .starts_with(home.join("sessions").canonicalize().ok()?)
    {
        return None;
    }
    let header = read_header(&file)?;
    (header.kind == "session"
        && header.id == id
        && header.parent_session.is_none()
        && header.origin.as_deref() != Some("subagent")
        && Path::new(&header.cwd).is_absolute()
        && Path::new(&header.cwd).canonicalize().ok()? == cwd.canonicalize().ok()?)
    .then_some(file)
}

/// One session file, decompressed. The reader's half of
/// [`conversation`], split out so a caller that already has the path (a
/// content source resolving by id) does not scan the store twice.
pub(crate) fn transcript_at(file: &Path) -> Result<String, String> {
    let bytes = decompress(file, WHOLE)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The adapter owns the DSH write lease before this read starts. Stream
/// whole frames, preserving a line across frame boundaries. A corrupt or
/// oversize record aborts the unpublished Journal rather than silently
/// presenting a truncated history as the base of a writable conversation.
pub(crate) fn seed_journal(
    file: &Path,
    id: &str,
    journal: &mut crate::session_content::journal::Journal,
) -> Result<(), String> {
    use agent_client_protocol::schema::v1::{SessionId, SessionNotification};
    const MAX_LINE: usize = 16 * 1024 * 1024;
    const MAX_REPLAY: usize = 512 * 1024 * 1024;
    let mut input = BufReader::new(std::fs::File::open(file).map_err(|e| e.to_string())?);
    let mut line = Vec::new();
    let mut header = false;
    let mut total = 0usize;
    let session = SessionId::new(id.to_owned());
    while !input.fill_buf().map_err(|e| e.to_string())?.is_empty() {
        let decoder =
            ruzstd::decoding::StreamingDecoder::new(&mut input).map_err(|e| e.to_string())?;
        let mut decoded = BufReader::new(decoder);
        loop {
            let limit = (MAX_LINE + 1 - line.len()) as u64;
            let count = decoded
                .by_ref()
                .take(limit)
                .read_until(b'\n', &mut line)
                .map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            total += count;
            if line.len() > MAX_LINE || total > MAX_REPLAY {
                return Err("DSH history exceeds the writable replay budget".into());
            }
            if !line.ends_with(b"\n") {
                continue;
            }
            let text = std::str::from_utf8(&line).map_err(|e| e.to_string())?;
            let event: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
            if !header {
                if event["type"] != "session" || event["id"] != id {
                    return Err("DSH history identity changed during resume".into());
                }
                header = true;
            } else if event["type"] == "session" {
                return Err("Multiple DSH session headers".into());
            } else {
                for update in crate::adaptor::dsh::utterances_of(text)
                    .into_iter()
                    .filter_map(crate::cagent::replayed)
                {
                    journal.note(&SessionNotification::new(session.clone(), update))?;
                }
            }
            line.clear();
        }
    }
    if !header || !line.is_empty() {
        return Err("DSH history is incomplete".into());
    }
    Ok(())
}

/// The directory one session recorded, from its header frame alone.
pub(crate) fn cwd_of(file: &Path) -> Option<String> {
    read_header(file).map(|header| header.cwd)
}

fn read_header(file: &Path) -> Option<Header> {
    // A catalog ownership check needs only the first header. Never inflate
    // half a megabyte per row just to decide whether to show an action.
    let first = decompress(file, 16 * 1024).ok()?;
    let end = first.iter().position(|byte| *byte == b'\n')?;
    let header: Header = serde_json::from_slice(&first[..end]).ok()?;
    (header.kind == "session").then_some(header)
}

/// One session by id, for a caller that has the id and needs its facts
/// (an import naming a candidate): the same locator, one small read.
pub(crate) fn session_of(native_id: &str) -> Option<DshSession> {
    let file = file_for(native_id)?;
    let scan = read_session(&file).ok()?;
    let header = scan.header.as_ref()?;
    if header.kind != "session" {
        return None;
    }
    Some(DshSession {
        id: header.id.clone(),
        cwd: header.cwd.clone(),
        created_at_ms: header.created_at,
        title: scan.name(),
        parent: header.parent_session.clone(),
        origin: header.origin.clone(),
        path: file.display().to_string(),
    })
}

fn home() -> Option<PathBuf> {
    if let Some(told) = std::env::var_os("DSH_HOME") {
        return Some(PathBuf::from(told));
    }
    std::env::home_dir().map(|home| home.join(".dsh"))
}

fn dirs(path: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    read.filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

fn file_in(session: &Path) -> Option<PathBuf> {
    let read = std::fs::read_dir(session).ok()?;
    read.filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("session.") && name.ends_with(".jsonl.zstd"))
        })
}

/// The header and the name, from the first [`SCAN`] decompressed bytes.
fn read_session(file: &Path) -> Result<Scan, String> {
    let text = decompress(file, SCAN)?;
    let mut scanned = scan(&String::from_utf8_lossy(&text), &mut |_| false);
    if text.len() == SCAN
        && let Some(header) = scanned.header.as_ref()
        && let Some(title) = projected_title(file, header)
    {
        // DSH's own projection can include a later user rename outside
        // the bounded prefix. A short complete log is always authoritative.
        scanned.renamed = Some(title);
    }
    Ok(scanned)
}

/// DSH stores v7 title checkpoints by session slot. The ID alone survives
/// deletion and recreation. Accept only the same unseeded v4 lifecycle.
/// A projection supplies display text only, never a transcript or access.
fn projected_title(file: &Path, header: &Header) -> Option<String> {
    const MAX_PROJECTION: u64 = 256 * 1024;
    if header.version != 4
        || header.created_at <= 0
        || header.seeded
        || header.parent_session.is_some()
        || header.origin.as_deref() == Some("subagent")
        || header.id.is_empty()
        || !header
            .id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        || file.parent()?.file_name()?.to_str()? != header.id
    {
        return None;
    }
    let sessions = file.parent()?.parent()?.parent()?;
    if sessions.file_name()? != "sessions" {
        return None;
    }
    let home = sessions.parent()?;
    let cache = home
        .join("storages/session_projcache/sessions")
        .join(format!("{}.json", header.id));
    let metadata = cache.symlink_metadata().ok()?;
    if !metadata.is_file()
        || metadata.len() > MAX_PROJECTION
        || metadata.modified().ok()? < file.metadata().ok()?.modified().ok()?
        || !cache
            .canonicalize()
            .ok()?
            .starts_with(home.canonicalize().ok()?)
    {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(cache)
        .ok()?
        .take(MAX_PROJECTION + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 != metadata.len() {
        return None;
    }
    let checkpoint: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let identity = &checkpoint["record"]["identity"];
    let title = &checkpoint["record"]["rows"]["title"];
    if checkpoint["version"] != 7
        || identity["formatVersion"] != 4
        || identity["createdAt"] != header.created_at
        || identity["cwd"] != header.cwd
        || identity["isSeeded"] != false
        || identity["inheritedEventCount"] != 0
        || title["ver"] != 1
        || title["seq"].as_u64()? == 0
    {
        return None;
    }
    let title = title["val"].as_str()?.trim();
    (!title.is_empty() && title.len() <= 4096 && !title.chars().any(char::is_control))
        .then(|| title.to_owned())
}

/// Reads lines out of `text` into a [`Scan`], calling `stop` after each one
/// to ask whether enough was read.
///
/// Split from decompression so the reading rules are testable on plain
/// text: which title wins, and when a scan may stop, are the decisions
/// here — not the zstd frames.
fn scan(text: &str, stop: &mut impl FnMut(&Scan) -> bool) -> Scan {
    let mut found = Scan::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match event.get("type").and_then(|t| t.as_str()) {
            Some("session") if found.header.is_none() => {
                if let Ok(header) = serde_json::from_value::<Header>(event) {
                    found.header = Some(header);
                }
            }
            Some("user/message") if found.first_user.is_none() => {
                found.first_user = crate::adaptor::dsh::user_text(&event)
                    .next()
                    .map(|text| text.trim().chars().take(100).collect());
            }
            Some("session/title") => {
                let Some(title) = event
                    .pointer("/data/title")
                    .and_then(|t| t.as_str())
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                else {
                    continue;
                };
                match event.pointer("/data/source/kind").and_then(|k| k.as_str()) {
                    Some("user") => found.renamed = Some(title.to_owned()),
                    Some("provider") => {
                        found.titled_by_provider = true;
                        found.title = Some(title.to_owned());
                    }
                    Some("fallback") | None if !found.titled_by_provider => {
                        found.title = Some(title.to_owned());
                    }
                    _ => {}
                }
            }
            Some("subagent/descriptor") => {
                if let Some(label) = event.pointer("/data/label").and_then(|l| l.as_str()) {
                    found.label = Some(label.to_owned());
                }
            }
            _ => {}
        }
        if stop(&found) {
            break;
        }
    }
    found
}

/// All frames, up to `limit` decompressed bytes.
///
/// The file is a sequence of frames; reading one stops at its end, so this
/// walks the file frame by frame and asks the decoder how far it got.
fn decompress(file: &Path, limit: usize) -> Result<Vec<u8>, String> {
    // Limit even empty or malformed frames. Do not allocate the entire
    // compressed history just to find its header and original name.
    let input = std::fs::File::open(file).map_err(|error| error.to_string())?;
    let mut input = BufReader::new(input.take((limit as u64) * 2));
    let mut out = Vec::new();
    while out.len() < limit && !input.fill_buf().map_err(|e| e.to_string())?.is_empty() {
        let decoder = ruzstd::decoding::StreamingDecoder::new(&mut input)
            .map_err(|error| error.to_string())?;
        let remaining = limit - out.len();
        if decoder
            .take(remaining as u64)
            .read_to_end(&mut out)
            .is_err()
        {
            // A tail frame can still be in progress. Use complete events only.
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"{"type":"session","version":4,"id":"session-0b5f9684","createdAt":1794729585272,"cwd":"F:\\#Gong\\#AI4S\\khor","parentSession":"session-1d61","isSeeded":false,"origin":"subagent","agentPreset":"standard"}"#;
    const FALLBACK_TITLE: &str = r#"{"type":"session/title","seq":14,"time":1,"data":{"title":"You are a talented Windows","messageSeqs":[8],"source":{"kind":"fallback"}}}"#;
    const PROVIDER_TITLE: &str = r#"{"type":"session/title","seq":18,"time":2,"data":{"title":"Clarifying questions for agent-delete safety design","messageSeqs":[8],"source":{"kind":"provider","provider":"session-title-all-prompts-llm"}}}"#;
    const LABEL: &str = r#"{"type":"subagent/descriptor","seq":0,"time":1,"data":{"version":3,"mode":"continuable","label":"Design doc buildability check"}}"#;

    #[test]
    fn dsh_resume_seeds_exact_public_history_or_refuses_an_incomplete_base() {
        use crate::session_content::journal::{Identity, Journal, Opening, Source};
        let root = tempfile::tempdir().unwrap();
        let key = Identity {
            home: khor_core::DeviceId([4; 32]),
            agent: "dsh".into(),
            native_id: "original".into(),
        };
        let file = root.path().join("session.v4.jsonl.zstd");
        let pack = |text: &str| {
            let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
            let size = text.len() as u32;
            frame.extend(size.to_le_bytes());
            frame.extend_from_slice(&((size << 3) | 1).to_le_bytes()[..3]);
            frame.extend_from_slice(text.as_bytes());
            frame
        };
        let header =
            serde_json::json!({"type":"session","id":"original","version":4,"cwd":root.path()})
                .to_string()
                + "\n";
        let event = |kind: &str, text: &str| {
            serde_json::json!({"type":"user/message","data":{"source":{"kind":kind},"content":[{"type":"text","text":text}]}}).to_string()+"\n"
        };
        let text = header.clone()
            + &event("runtime-context", "hidden context")
            + &event("user", "visible marker");
        let middle = text.len() - 6;
        std::fs::write(
            &file,
            [pack(&text[..middle]), pack(&text[middle..])].concat(),
        )
        .unwrap();
        let mut journal = Journal::open(root.path(), key.clone(), Opening::Resume).unwrap();
        assert!(journal.is_pending());
        assert!(seed_journal(&file, "another", &mut journal).is_err());
        seed_journal(&file, "original", &mut journal).unwrap();
        journal.commit_base().unwrap();
        drop(journal);
        let source = Source::find(root.path(), key.clone()).unwrap().unwrap();
        let mut data = String::new();
        source.open().unwrap().read_to_string(&mut data).unwrap();
        assert_eq!(data.matches("visible marker").count(), 1);
        assert!(!data.contains("hidden context"));
        for broken in [
            pack(&text[..middle]),
            vec![1, 2, 3],
            pack(&(text.clone() + &text)),
        ] {
            std::fs::write(&file, broken).unwrap();
            let mut pending = Journal::open(root.path(), key.clone(), Opening::Load).unwrap();
            assert!(seed_journal(&file, "original", &mut pending).is_err());
            pending.abort_base().unwrap();
        }
        // A valid JSON object split across zstd frames. The braces and
        // padding occupy exactly 16 MiB, so the terminating LF is byte
        // 16 MiB + 1. Each single-block RLE frame encodes at most 64 KiB
        // of spaces in 13 bytes. No oversized fixture on disk.
        let mut oversized = pack(&header);
        oversized.extend(pack("{"));
        for i in 0..256 {
            let padding: u32 = if i == 255 { 65_534 } else { 65_536 };
            oversized.extend([0x28, 0xb5, 0x2f, 0xfd, 0xa0]);
            oversized.extend(padding.to_le_bytes());
            oversized.extend_from_slice(&((padding << 3) | 3).to_le_bytes()[..3]);
            oversized.push(b' ');
        }
        oversized.extend(pack("}\n"));
        std::fs::write(&file, oversized).unwrap();
        let mut pending = Journal::open(root.path(), key.clone(), Opening::Load).unwrap();
        assert_eq!(
            seed_journal(&file, "original", &mut pending).unwrap_err(),
            "DSH history exceeds the writable replay budget"
        );
        pending.abort_base().unwrap();
        drop(pending);
        let mut after = String::new();
        source.open().unwrap().read_to_string(&mut after).unwrap();
        assert_eq!(after, data);
    }

    fn scan_all(text: &str) -> Scan {
        scan(text, &mut |_| false)
    }

    /// The header is parsed from its fields, not by position: DSH adds
    /// fields over time and a reader that assumed an order would break on
    /// the next release.
    #[test]
    fn dsh_projection_title_requires_the_exact_log_lifecycle() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let log = root.join("sessions/project/abc/session.v4.jsonl.zstd");
        let index = root.join("storages/session_projcache/sessions/abc.json");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(&log, []).unwrap();
        let header: Header = serde_json::from_value(serde_json::json!({
            "type":"session", "id":"abc", "cwd":root, "version":4, "createdAt":1000
        }))
        .unwrap();
        let record = serde_json::json!({"version":7,"record":{
            "identity":{"formatVersion":4,"cwd":root,"createdAt":1000,"isSeeded":false,"inheritedEventCount":0},
            "rows":{"title":{"ver":1,"seq":5,"val":"Last rename"}}
        }});
        std::fs::write(&index, record.to_string()).unwrap();
        assert_eq!(
            projected_title(&log, &header).as_deref(),
            Some("Last rename")
        );
        for (field, changed) in [
            ("formatVersion", serde_json::json!(3)),
            ("cwd", serde_json::json!("other")),
            ("createdAt", serde_json::json!(1001)),
            ("isSeeded", serde_json::json!(true)),
            ("inheritedEventCount", serde_json::json!(1)),
        ] {
            let mut other = record.clone();
            other["record"]["identity"][field] = changed;
            std::fs::write(&index, other.to_string()).unwrap();
            assert!(projected_title(&log, &header).is_none(), "{field}");
        }
        std::fs::write(&index, b"incomplete").unwrap();
        assert!(projected_title(&log, &header).is_none());
    }

    #[test]
    fn a_header_is_read_from_its_fields() {
        let header = scan_all(HEADER).header.expect("a real header shape");
        assert_eq!(header.kind, "session");
        assert_eq!(header.id, "session-0b5f9684");
        assert_eq!(header.created_at, 1794729585272);
        assert_eq!(header.cwd, r"F:\#Gong\#AI4S\khor");
        assert_eq!(header.parent_session.as_deref(), Some("session-1d61"));
        assert_eq!(header.origin.as_deref(), Some("subagent"));
    }

    #[test]
    fn original_name_and_user_text_require_visible_evidence() {
        let event = |kind: &str| {
            serde_json::json!({"type":"user/message","data":{
                "source":{"kind":kind},"content":[{"type":"text","text":"same words"}]
            }})
            .to_string()
        };
        let injected = event("time-context");
        assert!(scan_all(&injected).name().is_none());
        let visible = event("user");
        assert_eq!(
            scan_all(&format!("{injected}\n{visible}"))
                .name()
                .as_deref(),
            Some("same words")
        );
        let rename =
            r#"{"type":"session/title","data":{"source":{"kind":"user"},"title":"New name"}}"#;
        let events =
            format!("{HEADER}\n{PROVIDER_TITLE}\n{rename}\n{FALLBACK_TITLE}\n{PROVIDER_TITLE}");
        assert_eq!(scan_all(&events).name().as_deref(), Some("New name"));
    }

    /// A provider title is the name; it wins over the fallback even though
    /// the scan sees the fallback first.
    #[test]
    fn the_provider_title_is_the_name() {
        let found = scan_all(&format!("{HEADER}\n{FALLBACK_TITLE}\n{PROVIDER_TITLE}"));
        assert_eq!(
            found.name().as_deref(),
            Some("Clarifying questions for agent-delete safety design")
        );
    }

    /// A subagent has no title, and its descriptor's label is the closest
    /// thing it has to one.
    #[test]
    fn a_subagents_label_stands_in_for_a_title() {
        let found = scan_all(&format!("{HEADER}\n{LABEL}\n{FALLBACK_TITLE}"));
        assert_eq!(
            found.name().as_deref(),
            Some("Design doc buildability check")
        );
    }

    /// A conversation that was started and never named has no name — the
    /// scan says so rather than inventing one from the id.
    #[test]
    fn an_unnamed_session_has_no_name() {
        assert!(scan_all(HEADER).name().is_none());
    }

    /// The scan may stop early, and the stop is asked after every event.
    #[test]
    fn the_scan_stops_when_asked() {
        let mut seen = 0;
        let found = scan(
            &format!("{HEADER}\n{PROVIDER_TITLE}\n{FALLBACK_TITLE}"),
            &mut |scan| {
                seen += 1;
                scan.titled_by_provider
            },
        );
        assert_eq!(
            seen, 2,
            "asked once per event, and stopped at the provider title"
        );
        assert_eq!(
            found.name().as_deref(),
            Some("Clarifying questions for agent-delete safety design")
        );
    }
}

/// End-to-end against **this machine's own DSH store**: an import, the row
/// it makes, and the content the reader resolves. Ignored by default —
/// CI has no DSH store — and run with:
///
/// ```text
/// KHOR_DSH_E2E=1 cargo test -p khor-node --lib dsh_observation_e2e -- --ignored --nocapture
/// ```
#[cfg(test)]
mod dsh_observation_e2e {
    use super::*;

    #[test]
    #[ignore = "needs a real DSH store on this machine"]
    fn a_conversation_imports_as_an_observation_and_resolves_to_a_readable_transcript() {
        if std::env::var_os("KHOR_DSH_E2E").is_none() {
            return;
        }
        let root = std::env::temp_dir().join(format!("khor-dsh-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let node = crate::Node::open(root.clone()).expect("node");
        let sessions = sessions().expect("this machine's DSH store");
        let session = sessions
            .iter()
            .find(|session| session.title.is_some())
            .expect("a named conversation");
        let candidate = format!("{}{}", crate::DSH_CANDIDATE, session.id);
        let row = node.import(&candidate).expect("import the candidate");

        // The row is the observation: its own title, its project, and the
        // category the content road keys on.
        let views = node.every_session().expect("every session");
        let view = views
            .into_iter()
            .find(|view| view.session.id == row)
            .expect("the imported row is on the list");
        assert_eq!(Some(view.session.title.clone()), session.title.clone());
        assert_eq!(view.session.place.as_deref(), Some(session.cwd.as_str()));
        assert_eq!(view.session.category.as_deref(), Some("dsh"));

        // The content road answers Available, and the snapshot it wrote
        // parses into lines with the conversation's own speaker.
        assert!(matches!(
            node.session_content(&row, None).expect("content"),
            crate::session_content::Availability::Available { .. }
        ));
        let snapshot = std::fs::read_dir(root.join(".khor/cache/dsh"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
            .expect("a published DSH snapshot");
        let text = std::fs::read_to_string(&snapshot).expect("decompressed snapshot");
        let lines = crate::adaptor::dsh::lines_of(&text);
        assert!(!lines.is_empty(), "the snapshot has no readable lines");
        assert!(
            lines
                .iter()
                .any(|line| line.who == "user" || line.who == "assistant"),
            "the transcript has a speaker"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
