use super::*;
use serde_json::{Value, json};
use std::io::Write;
use tempfile::TempDir;

const SOURCE: &str = "journal-fixture";

struct Journal {
    dir: TempDir,
    writer: File,
}

impl Journal {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let writer = File::create(dir.path().join("records.jsonl")).unwrap();
        Self { dir, writer }
    }
    fn file(&self) -> File {
        File::open(self.dir.path().join("records.jsonl")).unwrap()
    }
    fn append(&mut self, record: &Value) -> u64 {
        serde_json::to_writer(&mut self.writer, record).unwrap();
        self.writer.write_all(b"\n").unwrap();
        self.writer.stream_position().unwrap()
    }
    fn prepare(&self, cursor: Option<&Cursor>, forward: bool) -> Option<MessageRead> {
        prepare(
            self.dir.path(),
            &mut self.file(),
            SOURCE,
            cursor,
            forward,
            &|| File::open(self.dir.path().join("records.jsonl")),
            &|| false,
        )
        .unwrap()
    }
    fn indexed(&self, cursor: Option<&Cursor>, forward: bool) -> Page<ContentEvent> {
        self.prepare(cursor, forward)
            .expect("expected indexed page")
            .into_page(SOURCE, cursor, forward, &|| false)
            .unwrap()
    }
    fn window(&self, cursor: &Cursor, forward: bool) -> Page<ContentEvent> {
        if let Some(read) = self.prepare(Some(cursor), forward) {
            read.into_page(SOURCE, Some(cursor), forward, &|| false)
                .unwrap()
        } else {
            self.raw(Some(cursor), forward)
        }
    }
    fn raw(&self, cursor: Option<&Cursor>, forward: bool) -> Page<ContentEvent> {
        let read = prepare_read(&mut self.file(), SOURCE, cursor, forward, &|| false).unwrap();
        parse_prepared(
            read,
            SOURCE,
            cursor,
            forward,
            journal::parse_record,
            &|| false,
        )
        .unwrap()
    }
}

fn chunk(text: &str) -> Value {
    json!({"kind":"update","turn":"one","notification":{"sessionId":"s","update":{
        "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}
    }}})
}

fn texts(page: &Page<ContentEvent>) -> Vec<&str> {
    page.events
        .iter()
        .map(|e| {
            let ContentEvent::Update { update, .. } = &e.payload else {
                panic!("expected message");
            };
            update["update"]["content"]["text"].as_str().unwrap()
        })
        .collect()
}

#[test]
fn old_captures_and_chunk_bookmarks_still_select_exact_source_bytes() {
    let mut log = Journal::new();
    let first_end = log.append(&chunk("first"));
    log.append(&chunk("second"));
    let cut = capture_eof(&log.writer, &mut log.file(), SOURCE).unwrap();
    let raw = log.raw(None, false);
    let after_first = raw.cursor_after(raw.events[0].position.clone());
    let second = raw.events[1].position.clone();
    assert_eq!(second.start, first_end);
    let bookmark = raw.cursor_before(second.clone());
    let after_second = raw.cursor_after(second);

    log.append(&chunk("last"));
    let newest = log.indexed(None, false);
    assert_eq!(texts(&newest), ["firstsecondlast"]);
    assert_eq!(newest.events[0].position.end, first_end);
    assert_eq!(texts(&log.indexed(Some(&cut), false)), ["firstsecond"]);

    // Though a legacy cursor and a new cursor can both name the first
    // physical record, "after this token" and "after this message" differ.
    let after_message = newest.cursor_after(newest.events[0].position.clone());
    for (cursor, forward, expected) in [
        (&cut, true, "last"),
        (&bookmark, false, "first"),
        (&bookmark, true, "secondlast"),
        (&after_second, true, "last"),
        (&after_first, true, "secondlast"),
        (&after_first, false, "first"),
        (&after_message, true, ""),
        (&after_message, false, "firstsecondlast"),
    ] {
        assert_eq!(texts(&log.window(cursor, forward)).concat(), expected);
    }
}

#[test]
fn polling_waits_for_newline_then_refreshes_the_stable_message_key() {
    let mut log = Journal::new();
    log.append(&chunk("one"));
    let first = log.indexed(None, false);
    serde_json::to_writer(&mut log.writer, &chunk("two")).unwrap();
    let incomplete = log.indexed(Some(&first.newer), true);
    assert!(incomplete.events.is_empty());
    assert!(incomplete.references.is_empty());
    assert!(!incomplete.reset);
    log.writer.write_all(b"\n").unwrap();
    let next = log.indexed(Some(&incomplete.newer), true);
    assert_eq!(texts(&next), ["onetwo"]);
    assert_eq!(next.events[0].position, first.events[0].position);
    assert!(log.indexed(Some(&next.newer), true).events.is_empty());
}

#[test]
fn shorter_and_same_length_rewrites_reset_the_cursor_and_derived_rows() {
    let mut log = Journal::new();
    log.append(&chunk("original"));
    let original = log.indexed(None, false);
    log.writer.set_len(0).unwrap();
    log.writer.seek(SeekFrom::Start(0)).unwrap();
    log.append(&chunk("new"));
    let shorter = log.indexed(Some(&original.newer), true);
    assert!(shorter.reset);
    assert_eq!(texts(&shorter), ["new"]);

    let time = log.writer.metadata().unwrap().modified().unwrap();
    log.writer.seek(SeekFrom::Start(0)).unwrap();
    log.append(&chunk("two"));
    log.writer
        .set_modified(time + std::time::Duration::from_secs(2))
        .unwrap();
    let replaced = log.indexed(Some(&shorter.newer), true);
    assert!(replaced.reset);
    assert_eq!(texts(&replaced), ["two"]);
    assert!(
        read_record_chunk(
            &mut log.file(),
            SOURCE,
            &shorter.cursor_before(shorter.events[0].position.clone()),
            0,
            &|| false
        )
        .is_err()
    );
}

#[test]
fn one_prompt_with_many_items_paginates_in_both_directions_exactly_once() {
    let mut log = Journal::new();
    let empty = log.indexed(None, false);
    let files: Vec<_> = (0..(EVENT_LIMIT * 2 + 3))
        .map(|index| [format!("file-{index}"), format!("body-{index}")])
        .collect();
    let end =
        log.append(&json!({"kind":"prompt","turn":"one","text":"begin","files":files,"images":[]}));
    let count = files.len() + 1;
    let mut tail = log.indexed(None, false);
    let mut backwards = Vec::new();
    loop {
        assert!(tail.events.len() <= EVENT_LIMIT);
        for e in tail.events.iter().rev() {
            assert_eq!((e.position.start, e.position.end), (0, end));
            backwards.push(e.position.item);
        }
        let Some(cursor) = tail.older else {
            break;
        };
        assert!(backwards.len() < count);
        tail = log.indexed(Some(&cursor), false);
    }
    assert_eq!(backwards, (0..count).rev().collect::<Vec<_>>());

    let mut forward = Vec::new();
    let mut cursor = empty.newer;
    loop {
        let page = log.indexed(Some(&cursor), true);
        assert!(page.events.len() <= EVENT_LIMIT);
        forward.extend(page.events.iter().map(|e| e.position.item));
        cursor = page.newer;
        if !page.has_more {
            break;
        }
        assert!(forward.len() < count);
    }
    assert_eq!(forward, (0..count).collect::<Vec<_>>());
    assert!(log.indexed(Some(&cursor), true).events.is_empty());
}

#[test]
fn oversized_tool_output_keeps_an_exact_chunk_readable_reference() {
    let mut log = Journal::new();
    let start = log.append(&chunk("before"));
    let large = json!({"kind":"update","turn":"one","notification":{"sessionId":"s","update":{
        "sessionUpdate":"tool_call_update","toolCallId":"tool","rawOutput":"X".repeat(transcript_window::SCAN_BYTES * 2)
    }}});
    let mut expected = serde_json::to_vec(&large).unwrap();
    expected.push(b'\n');
    let end = log.append(&large);
    log.append(&chunk("after"));
    let read = log.prepare(None, false).unwrap();
    assert!(crate::proto::encode(&read).unwrap().len() < transcript_window::INLINE_RECORD_BYTES);
    let page = read.into_page(SOURCE, None, false, &|| false).unwrap();
    assert_eq!(texts(&page), ["before", "after"]);
    assert_eq!(
        page.references,
        [Reference {
            range: start..end,
            missing_start: false,
            missing_end: false
        }]
    );
    let cursor = page.cursor_before(Position {
        start,
        end,
        item: 0,
    });
    let mut offset = start;
    let mut bytes = Vec::new();
    loop {
        let chunk = read_record_chunk(&mut log.file(), SOURCE, &cursor, offset, &|| false).unwrap();
        assert_eq!(chunk.offset, offset);
        assert!(chunk.bytes.len() <= transcript_window::INLINE_RECORD_BYTES);
        bytes.extend(chunk.bytes);
        let Some(next) = chunk.next else {
            break;
        };
        assert!(next > offset);
        offset = next;
    }
    assert_eq!(bytes, expected);

    // A bookmark issued by an old owner can also sit in the middle of
    // this giant raw record. The first page after upgrade must join that cut.
    let tail = log.raw(None, false);
    let legacy = log.raw(Some(tail.older.as_ref().unwrap()), false);
    let fragment = legacy
        .references
        .first()
        .expect("raw page inside the giant tool");
    let cut = legacy.cursor_before(Position {
        start: fragment.range.start,
        end: fragment.range.end,
        item: 0,
    });
    assert!(fragment.missing_start && fragment.range.start > start);
    let previous = log.window(&cut, false);
    let preceding = previous.references.last().unwrap();
    assert_eq!(preceding.range.end, fragment.range.start);
    assert!(preceding.missing_end);
}

#[test]
fn a_tail_refresh_cannot_be_replayed_as_the_suffix_after_an_attach_fence() {
    let mut log = Journal::new();
    log.append(&chunk("captured"));
    let tail = log.indexed(None, false);
    let cut = capture_eof(&log.writer, &mut log.file(), SOURCE).unwrap();
    log.append(&chunk("live"));
    let refresh = log
        .prepare(Some(&tail.newer), true)
        .expect("active tail refresh");
    refresh.validate_request(Some(&tail.newer), true).unwrap();
    assert!(refresh.validate_request(Some(&cut), true).is_err());
}

#[test]
fn empty_indexed_polls_preserve_raw_tail_and_unterminated_record_continuations() {
    for waiting_for_newline in [false, true] {
        let mut log = Journal::new();
        log.append(&chunk("A"));
        let cutoff = log.append(&chunk("B"));
        if waiting_for_newline {
            serde_json::to_writer(&mut log.writer, &chunk("C")).unwrap();
        }
        let raw = log.raw(None, false);
        assert_eq!(texts(&raw), ["A", "B"]);
        if waiting_for_newline {
            assert!(raw.newer.waiting_for_append);
            assert_eq!(raw.newer.position.start, cutoff);
        }

        let idle = log.indexed(Some(&raw.newer), true);
        assert!(idle.events.is_empty());
        if waiting_for_newline {
            log.writer.write_all(b"\n").unwrap();
        } else {
            log.append(&chunk("C"));
        }
        assert!(
            log.prepare(Some(&idle.newer), true).is_none(),
            "the legacy reader still needs only the raw suffix"
        );
        let suffix = log.window(&idle.newer, true);
        assert_eq!(texts(&suffix), ["C"]);
        assert_eq!(suffix.events[0].position.start, cutoff);
        assert!(log.window(&suffix.newer, true).events.is_empty());
    }
}

#[test]
fn a_tail_marker_for_an_earlier_text_block_cannot_replace_the_current_block() {
    let mut log = Journal::new();
    log.append(&chunk("earlier"));
    log.append(&json!({"kind":"prompt","turn":"one","text":"next","images":[],"files":[]}));
    let start = log.writer.stream_position().unwrap();
    log.append(&chunk("A"));
    log.append(&chunk("B"));
    let tail = log.indexed(None, false);
    let mut stale = serde_json::to_value(&tail.newer).unwrap();
    assert_eq!(stale["logical_tail_start"].as_u64(), Some(start));
    stale["logical_tail_start"] = 0.into();
    let stale: Cursor = serde_json::from_value(stale).unwrap();
    log.append(&chunk("C"));

    let refresh = log.prepare(Some(&tail.newer), true).unwrap();
    refresh.validate_request(Some(&tail.newer), true).unwrap();
    assert!(refresh.validate_request(Some(&stale), true).is_err());
    assert_eq!(texts(&log.window(&tail.newer, true)), ["ABC"]);
    assert_eq!(texts(&log.window(&stale, true)), ["C"]);
}
