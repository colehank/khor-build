//! Display classification for large Codex records. Physical windows and their cursors
//! remain exactly the same as legacy reads. These facts affect only deferred GUI rows.
use super::*;
use crate::adaptor::transcript_window::{Record, SCAN_BYTES};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const EDGE_BYTES: u64 = 2 * SCAN_BYTES as u64;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativeWindow {
    pub(crate) read: PreparedRead,
    hidden: Vec<Range<u64>>,
}

fn is_hidden(line: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(line)
        .is_ok_and(|event| crate::adaptor::codex::is_replay_metadata(&event))
}

fn edges(record: Record<'_>) -> Option<(Range<u64>, bool, bool)> {
    match record {
        Record::Inline { .. } => None,
        Record::Oversized { range } => Some((range, false, false)),
        Record::Fragment {
            range,
            missing_start,
            missing_end,
        } => Some((range, missing_start, missing_end)),
    }
}

impl NativeWindow {
    pub(crate) fn legacy(read: PreparedRead) -> Self {
        let hidden = read.window.as_ref().map_or_else(Vec::new, |window| {
            window
                .records()
                .filter_map(|r| {
                    if let Record::Oversized { range } = r
                        && is_hidden(window.bytes_of(&range))
                    {
                        Some(range)
                    } else {
                        None
                    }
                })
                .collect()
        });
        Self { read, hidden }
    }

    fn frozen_limit(read: &PreparedRead, cursor: Option<&Cursor>) -> u64 {
        if read.forward || read.reset {
            return read.observation.len;
        }
        cursor.map_or(read.observation.len, Cursor::source_bytes)
    }

    pub(crate) fn validate_request(
        &self,
        cursor: Option<&Cursor>,
        newer: bool,
    ) -> Result<(), String> {
        self.read.validate_request(cursor, newer)?;
        let limit = Self::frozen_limit(&self.read, cursor);
        if self.hidden.iter().any(|r| r.end > limit) {
            return Err("native metadata postdates its frozen history".into());
        }
        Ok(())
    }

    pub(crate) fn prepare(
        root: &Path,
        source: &str,
        file: &mut File,
        read: PreparedRead,
        cursor: Option<&Cursor>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, String> {
        let Some(window) = read.window.as_ref() else {
            return Ok(Self {
                read,
                hidden: vec![],
            });
        };
        let candidates: Vec<_> = window.records().filter_map(edges).collect();
        let fragments: Vec<_> = candidates
            .iter()
            .filter(|(_, left, right)| *left || *right)
            .map(|(r, _, _)| r.clone())
            .collect();
        let mut hidden = if fragments.is_empty() {
            vec![]
        } else {
            crate::session_content::turn_directory::hidden_records(
                root,
                source,
                file,
                &read.observation,
                &fragments,
            )
        };
        let limit = Self::frozen_limit(&read, cursor);
        hidden.retain(|r| r.end <= limit);
        for (range, left, right) in candidates {
            check_cancelled(cancelled)?;
            if hidden
                .iter()
                .any(|r| r.start <= range.start && r.end >= range.end)
            {
                continue;
            }
            if !left && !right {
                if is_hidden(window.bytes_of(&range)) {
                    hidden.push(range);
                }
            } else if let Some(full) =
                bounded_hidden(file, window, &range, left, right, limit, cancelled)?
            {
                hidden.push(full)
            }
        }
        if !hidden.is_empty() {
            let after = FileVersion::of(file).map_err(|e| e.to_string())?;
            if after.file != read.observation.file
                || after.len < read.observation.len
                || (after.len == read.observation.len
                    && after.modified != read.observation.modified)
            {
                return Err("native transcript changed while classifying source records".into());
            }
        }
        hidden.sort_by_key(|r| r.start);
        hidden.dedup();
        Ok(Self { read, hidden })
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.read.validate()?;
        if self.hidden.len() > SCAN_BYTES / transcript_window::INLINE_RECORD_BYTES + 2 {
            return Err("too many native record facts".into());
        }
        let mut prior = 0;
        for span in &self.hidden {
            let Some(w) = self.read.window.as_ref() else {
                return Err("native record fact has no source window".into());
            };
            if span.start < prior
                || span.start >= span.end
                || span.end > w.observed_len
                || !w.records().filter_map(edges).any(|(r, left, right)| {
                    r.start == span.start.max(w.range.start)
                        && r.end == span.end.min(w.range.end)
                        && (left || r.start == span.start)
                        && (right || r.end == span.end)
                })
            {
                return Err("native record fact does not match source bytes".into());
            }
            prior = span.end;
        }
        Ok(())
    }

    pub(crate) fn into_page<T>(
        self,
        source: &str,
        cursor: Option<&Cursor>,
        newer: bool,
        parser: fn(&str) -> Vec<T>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Page<T>, String> {
        let mut page = parse_prepared(self.read, source, cursor, newer, parser, cancelled)?;
        page.hidden = self.hidden;
        Ok(page)
    }
}

// A cold cache gets a bounded local look on each open edge. Use the bytes already in
// the window for its middle. Never walk an unbounded source to decide whether to hide
// one row; when a complete record cannot be proved, its reference remains available.
fn bounded_hidden(
    file: &mut File,
    window: &transcript_window::TranscriptWindow,
    r: &Range<u64>,
    left: bool,
    right: bool,
    limit: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Range<u64>>, String> {
    if right && r.end >= limit {
        return Ok(None);
    }
    const STEP: u64 = 16 * 1024;
    let mut start = r.start;
    let mut pieces = Vec::new();
    if left {
        let limit = start.saturating_sub(EDGE_BYTES);
        while start > 0 {
            let from = start.saturating_sub(STEP).max(limit);
            if from == start {
                return Ok(None);
            }
            let mut chunk = read_span(file, from..start, cancelled)?;
            if let Some(i) = chunk.iter().rposition(|c| *c == b'\n') {
                start = from + i as u64 + 1;
                pieces.push(chunk.split_off(i + 1));
                break;
            }
            start = from;
            pieces.push(chunk);
        }
    }
    let mut bytes = Vec::with_capacity((r.end - start) as usize);
    for chunk in pieces.into_iter().rev() {
        bytes.extend_from_slice(&chunk)
    }
    bytes.extend_from_slice(window.bytes_of(r));
    let mut end = r.end;
    if right {
        let limit = end.saturating_add(EDGE_BYTES).min(limit);
        loop {
            if end >= limit {
                return Ok(None);
            }
            let chunk = read_span(file, end..(end + STEP).min(limit), cancelled)?;
            if let Some(i) = chunk.iter().position(|c| *c == b'\n') {
                end += i as u64 + 1;
                bytes.extend_from_slice(&chunk[..=i]);
                break;
            }
            end += chunk.len() as u64;
            bytes.extend(chunk);
        }
    }
    Ok(is_hidden(&bytes).then_some(start..end))
}
fn read_span(
    file: &mut File,
    r: Range<u64>,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    check_cancelled(cancelled)?;
    file.seek(SeekFrom::Start(r.start))
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![0; (r.end - r.start) as usize];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adaptor::{claude::Utterance, codex};
    use serde_json::{Value, json};
    use std::io::Write;
    fn line_of_size(mut value: Value, pointer: &str, bytes: usize) -> Vec<u8> {
        let remaining = bytes - serde_json::to_vec(&value).unwrap().len() - 1;
        *value.pointer_mut(pointer).unwrap() = Value::String("x".repeat(remaining));
        let mut result = serde_json::to_vec(&value).unwrap();
        result.push(b'\n');
        assert_eq!(result.len(), bytes);
        result
    }
    fn get(root: &Path, file: &mut File, cursor: Option<&Cursor>, forward: bool) -> Page {
        let raw = prepare_read(file, "src", cursor, forward, &|| false).unwrap();
        let wrapped = NativeWindow::prepare(root, "src", file, raw, cursor, &|| false).unwrap();
        wrapped.validate().unwrap();
        wrapped
            .into_page("src", cursor, forward, codex::utterances_of, &|| false)
            .unwrap()
    }
    #[test]
    fn cold_metadata_across_windows_is_absent_in_both_directions_but_compaction_and_tools_survive()
    {
        let dir = tempfile::tempdir().unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let compact = line_of_size(
            json!({"type":"compacted","payload":{"message":"","replacement_history":[{"text":""}]}}),
            "/payload/replacement_history/0/text",
            294096,
        );
        let state = line_of_size(
            json!({"type":"world_state","payload":{"full":true,"state":{"agents_md":""}}}),
            "/payload/state/agents_md",
            54218,
        );
        let done = line_of_size(
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"ContextCompaction","id":"compact-done"},"padding":""}}),
            "/payload/padding",
            353,
        );
        let tool = line_of_size(
            json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"tool","output":""}}),
            "/payload/output",
            90_000,
        );
        let media = line_of_size(
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_image","image_url":"data:image/png;base64,data"}],"padding":""}}),
            "/payload/padding",
            80_000,
        );
        for bytes in [&compact, &state, &done, &tool, &media] {
            file.write_all(bytes).unwrap();
        }
        let version = FileVersion::of(&file).unwrap();
        let frozen = version.end_cursor("src");
        let mut cursor = Some(frozen.seek_range("src", 0, 0).unwrap());
        for forward in [true, false] {
            if !forward {
                cursor = None
            }
            let mut public = Vec::new();
            let mut refs = Vec::new();
            for _ in 0..8 {
                let page = get(dir.path(), &mut file, cursor.as_ref(), forward);
                public.extend(page.events.into_iter().map(|e| e.payload));
                refs.extend(page.references.into_iter().map(|r| r.range).filter(|span| {
                    !page
                        .hidden
                        .iter()
                        .any(|h| h.start <= span.start && span.end <= h.end)
                }));
                if forward {
                    if !page.has_more {
                        break;
                    }
                    cursor = Some(page.newer)
                } else {
                    cursor = page.older;
                    if cursor.is_none() {
                        break;
                    }
                }
            }
            assert_eq!(public, vec![Utterance::Compaction("compact-done".into())]);
            let tool_at = (compact.len() + state.len() + done.len()) as u64;
            assert!(
                refs.iter().all(|r| r.start >= tool_at),
                "{forward}: {refs:?}"
            );
            assert!(refs.iter().any(|r| r.start == tool_at));
            assert!(refs.iter().any(|r| r.end == version.len));
        }
        let mid = frozen.seek_range("src", 170000, 170000).unwrap();
        let mid_page = get(dir.path(), &mut file, Some(&mid), false);
        assert_eq!(mid_page.hidden, [0..compact.len() as u64]);
        assert!(!mid_page.references.is_empty());
        // Explicit record export still reads the original bytes, independent of the GUI facts.
        let original = frozen.seek_range("src", 0, compact.len() as u64).unwrap();
        assert_eq!(
            read_record_chunk(&mut file, "src", &original, 0, &|| false)
                .unwrap()
                .bytes,
            compact[..transcript_window::INLINE_RECORD_BYTES]
        );
    }
    #[test]
    fn a_proven_middle_fragment_keeps_the_entire_physical_file_change_chain() {
        let root = tempfile::tempdir().unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let bytes = line_of_size(
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"FileChange","id":"edit","changes":""}}}),
            "/payload/item/changes",
            1_198_831,
        );
        file.write_all(&bytes).unwrap();
        let frozen = FileVersion::of(&file).unwrap().end_cursor("src");
        let mut seen = (false, false);
        for forward in [false, true] {
            for offset in [0, 240000, 460000, 720000, 960000, bytes.len() as u64] {
                let cursor = frozen.seek_range("src", offset, offset).unwrap();
                let raw =
                    prepare_read(&mut file, "src", Some(&cursor), forward, &|| false).unwrap();
                let legacy = parse_prepared(
                    raw,
                    "src",
                    Some(&cursor),
                    forward,
                    codex::utterances_of,
                    &|| false,
                )
                .unwrap();
                let page = get(root.path(), &mut file, Some(&cursor), forward);
                assert_eq!(page.references, legacy.references);
                if page.references.is_empty() {
                    continue;
                }
                if page.hidden.is_empty() {
                    seen.0 = true;
                } else {
                    assert_eq!(page.hidden, [0..bytes.len() as u64]);
                    seen.1 = true;
                }
            }
        }
        assert_eq!(
            seen,
            (true, true),
            "the same cold record must have both proved and unproved windows"
        );
    }

    #[test]
    fn a_later_newline_cannot_reclassify_an_older_incomplete_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let mut file = tempfile::tempfile().unwrap();
        let private = line_of_size(
            json!({"type":"compacted","payload":{"message":""}}),
            "/payload/message",
            120000,
        );
        file.write_all(&private[..100000]).unwrap();
        let incomplete = FileVersion::of(&file).unwrap().end_cursor("src");
        file.write_all(&private[100000..]).unwrap();
        let old = get(root.path(), &mut file, Some(&incomplete), false);
        assert!(old.hidden.is_empty());
        assert!(!old.references.is_empty());
        let new = get(root.path(), &mut file, None, false);
        assert_eq!(new.hidden, [0..private.len() as u64]);
        assert!(!new.references.is_empty());
    }

    #[test]
    fn startup_session_metadata_is_not_a_message_or_an_export_warning() {
        let mut file = tempfile::tempfile().unwrap();
        for key in ["id", "session_id"] {
            let meta = json!({"type":"session_meta","payload":{
                (key):"session", "cwd":"/work",
                "dynamic_tools":vec!["tool description".repeat(34); 140]
            }});
            writeln!(file, "{meta}").unwrap();
        }
        let raw = prepare_read(&mut file, "src", None, false, &|| false).unwrap();
        let window = NativeWindow::legacy(raw);
        window.validate().unwrap();
        assert_eq!(window.hidden.len(), 2);
        assert!(!codex::is_replay_metadata(
            &json!({"type":"session_meta","payload":{}})
        ));
    }

    #[test]
    fn legacy_complete_metadata_is_hidden_while_unknown_giant_records_remain_readable() {
        let mut file = tempfile::tempfile().unwrap();
        let private = line_of_size(
            json!({"type":"compacted","payload":{"message":""}}),
            "/payload/message",
            70000,
        );
        let unknown = line_of_size(
            json!({"type":"response_item","payload":{"type":"ContextCompaction","future":""}}),
            "/payload/future",
            76000,
        );
        for bytes in [&private, &unknown] {
            file.write_all(bytes).unwrap();
        }
        let raw = prepare_read(&mut file, "src", None, false, &|| false).unwrap();
        let mut annotated = NativeWindow::legacy(raw);
        assert_eq!(annotated.hidden, [0..70000]);
        annotated.validate().unwrap();
        let page = annotated
            .clone()
            .into_page("src", None, false, codex::utterances_of, &|| false)
            .unwrap();
        assert_eq!(page.hidden, [0..70000]);
        assert_eq!(
            page.references
                .iter()
                .map(|r| r.range.clone())
                .collect::<Vec<_>>(),
            [0..70000, 70000..146000]
        );
        annotated.hidden = vec![0..90000];
        assert!(annotated.validate().is_err());
    }
}
