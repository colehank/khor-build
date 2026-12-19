use super::*;
use serde_json::{Value, json};
use std::io::Write;
use tempfile::TempDir;

fn chunk(role: &str, text: &str, turn: &str, id: Option<&str>) -> Value {
    let mut update = json!({"sessionUpdate":role,"content":{"type":"text","text":text}});
    if let Some(id) = id {
        update["messageId"] = id.into();
    }
    json!({"kind":"update","turn":turn,"at_ms":12,"notification":{"sessionId":"test","update":update}})
}
fn emit(file: &mut File, value: Value) -> u64 {
    serde_json::to_writer(&mut *file, &value).unwrap();
    file.write_all(b"\n").unwrap();
    file.stream_position().unwrap()
}
struct Journal {
    root: TempDir,
    path: std::path::PathBuf,
}
impl Journal {
    fn new() -> (Self, File) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("records");
        let writer = File::create(&path).unwrap();
        (Self { root, path }, writer)
    }
    fn page(&self, pos: Option<&Position>, newer: bool, len: u64) -> IndexedPage {
        page(
            self.root.path(),
            "source",
            &mut File::open(&self.path).unwrap(),
            pos,
            newer,
            len,
            &|| File::open(&self.path),
            &|| false,
        )
        .unwrap()
    }
    fn read(&self) -> IndexedPage {
        self.page(None, false, self.path.metadata().unwrap().len())
    }
}
const AGENT: &str = "agent_message_chunk";
fn text(row: &IndexedRecord) -> Option<&str> {
    row.text.as_ref()?.notification["update"]["content"]["text"].as_str()
}
fn at(start: u64) -> Position {
    Position {
        start,
        end: start,
        item: 0,
    }
}

#[test]
fn merge_respects_explicit_ids_role_turn_tool_and_prompt_boundaries() {
    let (log, mut writer) = Journal::new();
    let first_end = emit(&mut writer, chunk(AGENT, "a", "one", None));
    emit(&mut writer, chunk(AGENT, "b", "one", Some("id")));
    emit(&mut writer, chunk(AGENT, "c", "one", None));
    emit(&mut writer, chunk(AGENT, "d", "one", Some("different")));
    emit(&mut writer, chunk(AGENT, "e", "two", None));
    emit(
        &mut writer,
        chunk("agent_thought_chunk", "thinking", "two", None),
    );
    emit(
        &mut writer,
        json!({"kind":"update","turn":"two","notification":{"sessionId":"test","update":{"sessionUpdate":"tool_call","toolCallId":"tool","title":"Read"}}}),
    );
    emit(&mut writer, chunk(AGENT, "f", "two", None));
    emit(
        &mut writer,
        json!({"kind":"prompt","turn":"three","text":"again","files":[],"images":[]}),
    );
    emit(&mut writer, chunk(AGENT, "g", "three", None));
    let page = log.read();
    let words: Vec<_> = page.records.iter().map(text).collect();
    assert_eq!(
        words,
        [
            Some("abc"),
            Some("d"),
            Some("e"),
            Some("thinking"),
            None,
            Some("f"),
            None,
            Some("g")
        ]
    );
    let first = page.records[0].text.as_ref().unwrap();
    assert_eq!(first.notification["update"]["messageId"], "id");
    assert_eq!(
        (page.records[0].start, first.first_end, first.at_ms),
        (0, first_end, Some(12))
    );
}

#[test]
fn reopening_extends_the_existing_key_and_older_snapshot_remains_exact() {
    let (log, mut writer) = Journal::new();
    let first = emit(&mut writer, chunk(AGENT, "first", "one", None));
    assert_eq!(text(&log.read().records[0]), Some("first"));
    let middle = emit(&mut writer, chunk(AGENT, " plus", "one", None));
    let latest = emit(&mut writer, chunk(AGENT, " last", "one", None));
    let forward = log.page(Some(&at(first)), true, latest);
    assert_eq!(forward.records.len(), 1);
    assert_eq!(forward.records[0].start, 0);
    assert_eq!(text(&forward.records[0]), Some("first plus last"));
    let half = log.page(None, false, middle + 1);
    assert_eq!(text(&half.records[0]), Some("first plus"));
    assert_eq!(half.complete_end, middle);
    assert_eq!(text(&log.read().records[0]), Some("first plus last"));
}

#[test]
fn ignores_partial_tail_until_newline_and_recovers_from_cancel_and_replacement() {
    use std::cell::Cell;
    let (log, mut writer) = Journal::new();
    let first = emit(&mut writer, chunk(AGENT, "old", "one", None));
    let value = serde_json::to_vec(&chunk(AGENT, " tail", "one", None)).unwrap();
    writer.write_all(&value).unwrap();
    assert_eq!(log.read().complete_end, first);
    writer.write_all(b"\n").unwrap();
    let calls = Cell::new(0);
    let len = writer.stream_position().unwrap();
    let result = page(
        log.root.path(),
        "source",
        &mut File::open(&log.path).unwrap(),
        None,
        false,
        len,
        &|| File::open(&log.path),
        &|| {
            calls.set(calls.get() + 1);
            calls.get() >= 4
        },
    );
    assert!(result.err().unwrap().to_string().contains("cancelled"));
    assert_eq!(text(&log.read().records[0]), Some("old tail"));
    drop(writer);
    fs::rename(&log.path, log.root.path().join("previous")).unwrap();
    let mut replacement = File::create(&log.path).unwrap();
    emit(&mut replacement, chunk(AGENT, "new", "one", None));
    assert_eq!(text(&log.read().records[0]), Some("new"));
}

#[test]
fn oversized_lines_are_only_physical_ranges_and_wire_blocks_bound_escaped_text() {
    let (log, mut writer) = Journal::new();
    let end = emit(
        &mut writer,
        chunk(AGENT, &"a".repeat(INLINE_RECORD_BYTES * 3), "t", None),
    );
    let unit = "\0\t中🙂".repeat(20);
    for _ in 0..600 {
        emit(&mut writer, chunk(AGENT, &unit, "t", None));
    }
    let page = log.read();
    assert!(!page.has_more);
    assert!(page.records[0].text.is_none());
    assert_eq!(page.records[0].end, end);
    assert!(page.records.len() > 2);
    let merged = page
        .records
        .iter()
        .skip(1)
        .map(|r| {
            assert!(
                serde_json::to_vec(&r.text.as_ref().unwrap().notification)
                    .unwrap()
                    .len()
                    <= 32 * 1024
            );
            text(r).unwrap()
        })
        .collect::<String>();
    assert_eq!(merged, unit.repeat(600));
}

#[test]
fn paging_by_original_bounds_is_gap_free_in_both_directions() {
    let (log, mut writer) = Journal::new();
    for turn in 0..300 {
        emit(
            &mut writer,
            chunk(AGENT, &turn.to_string(), &turn.to_string(), None),
        );
    }
    let len = writer.stream_position().unwrap();
    let mut start = None;
    let mut older = Vec::new();
    loop {
        let result = log.page(start.as_ref(), false, len);
        start = result.records.first().map(|r| at(r.start));
        older.extend(
            result
                .records
                .iter()
                .rev()
                .map(|r| text(r).unwrap().parse::<u32>().unwrap()),
        );
        if !result.has_more {
            break;
        }
    }
    assert_eq!(older, (0..300).rev().collect::<Vec<_>>());
    let mut start = at(0);
    let mut newer = Vec::new();
    loop {
        let result = log.page(Some(&start), true, len);
        start = at(result.records.last().unwrap().end);
        newer.extend(
            result
                .records
                .iter()
                .map(|r| text(r).unwrap().parse::<u32>().unwrap()),
        );
        if !result.has_more {
            break;
        }
    }
    assert_eq!(newer, (0..300).collect::<Vec<_>>());
}

#[test]
fn multi_megabyte_message_has_one_seekable_extent_across_pages_and_snapshots() {
    let (log, mut writer) = Journal::new();
    let start = emit(
        &mut writer,
        json!({"kind":"prompt","turn":"one","text":"GO","files":[],"images":[]}),
    );
    let mut snapshot = 0;
    let mut expected = String::new();
    for i in 0..1350 {
        let part = format!("[{i:04}]{}", "中文🙂abc".repeat(150));
        expected.push_str(&part);
        let end = emit(&mut writer, chunk(AGENT, &part, "one", None));
        if i == 1200 {
            snapshot = end;
        }
    }
    let end = writer.stream_position().unwrap();
    assert!(expected.len() > 2 * 1024 * 1024);
    let next = emit(&mut writer, chunk(AGENT, "next", "two", None));
    let tail = log.read();
    assert!(tail.has_more);
    let last = tail.records.last().unwrap().text.as_ref().unwrap();
    assert_eq!((last.message_start, last.message_end), (end, next));
    let anchor = tail.records[0].text.as_ref().unwrap();
    assert_eq!((anchor.message_start, anchor.message_end), (start, end));
    let mut output = String::new();
    let mut from = at(anchor.message_start);
    while from.start < end {
        let result = log.page(Some(&from), true, next);
        for row in result.records.iter().take_while(|r| r.start < end) {
            assert_eq!(row.start, from.start);
            let text = row.text.as_ref().unwrap();
            assert_eq!((text.message_start, text.message_end), (start, end));
            output.push_str(
                text.notification["update"]["content"]["text"]
                    .as_str()
                    .unwrap(),
            );
            from = at(row.end);
        }
    }
    assert_eq!(output, expected);
    let old = log.page(None, false, snapshot);
    let block = old.records[0].text.as_ref().unwrap();
    assert_eq!((block.message_start, block.message_end), (start, snapshot));
}

#[test]
fn independent_connections_read_the_same_new_or_appended_source() {
    let (log, mut writer) = Journal::new();
    emit(&mut writer, chunk(AGENT, "before", "one", None));
    let _ = log.read();
    for _ in 0..512 {
        emit(&mut writer, chunk(AGENT, " after", "one", None));
    }
    let gate = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                gate.wait();
                let rows = log.read().records;
                assert_eq!(rows.len(), 1);
                assert_eq!(
                    text(&rows[0]).unwrap().len(),
                    "before".len() + 512 * " after".len()
                );
            });
        }
    });
}

#[test]
fn unavailable_or_corrupt_cache_is_distinct_from_cancelled_or_truncated_source() {
    let (log, mut writer) = Journal::new();
    let len = emit(&mut writer, chunk(AGENT, "ok", "turn", None));
    let run = || {
        page(
            log.root.path(),
            "source",
            &mut File::open(&log.path).unwrap(),
            None,
            false,
            len,
            &|| File::open(&log.path),
            &|| false,
        )
    };
    let hidden = log.root.path().join(".khor");
    fs::write(&hidden, b"occupied").unwrap();
    assert!(matches!(run(), Err(PageError::CacheUnavailable(_))));
    fs::remove_file(&hidden).unwrap();
    run().unwrap();
    let cache = hidden
        .join("cache/acp-messages-v2")
        .join(format!("{}.sqlite3", blake3::hash(b"source").to_hex()));
    fs::write(&cache, b"broken SQLite header").unwrap();
    assert!(matches!(run(), Err(PageError::CacheUnavailable(_))));
    fs::remove_file(cache).unwrap();
    assert!(matches!(
        page(
            log.root.path(),
            "source",
            &mut File::open(&log.path).unwrap(),
            None,
            false,
            len + 1,
            &|| File::open(&log.path),
            &|| false
        ),
        Err(PageError::Read(_))
    ));
}

#[test]
fn ordered_inline_record_and_later_metadata_keep_one_message_without_repeating_an_omitted_id() {
    let (log, mut writer) = Journal::new();
    emit(&mut writer, chunk(AGENT, "short", "turn", Some("one")));
    let large_body = "x".repeat(40 * 1024);
    emit(&mut writer, chunk(AGENT, &large_body, "turn", None));
    let first_end = emit(&mut writer, chunk(AGENT, "after", "turn", None));
    let first = log.read();
    assert_eq!(first.records.len(), 3);
    for row in &first.records {
        let text = row.text.as_ref().unwrap();
        assert_eq!((text.message_start, text.message_end), (0, first_end));
    }
    assert!(
        first.records[1].text.as_ref().unwrap().notification["update"]
            .get("messageId")
            .is_none()
    );
    let mut metadata = chunk(AGENT, "remark", "turn", None);
    metadata["notification"]["update"]["content"]["annotations"] =
        json!({"audience":["assistant"]});
    let remark_end = emit(&mut writer, metadata);
    emit(&mut writer, chunk(AGENT, "new", "turn", Some("two")));
    let rows = log.read().records;
    let remark = rows[3].text.as_ref().unwrap();
    assert_eq!((remark.message_start, remark.message_end), (0, remark_end));
    assert_eq!(
        remark.notification["update"]["content"]["annotations"]["audience"][0],
        "assistant"
    );
    assert_eq!(rows[4].text.as_ref().unwrap().message_start, remark_end);
}

#[test]
fn detects_in_place_truncation_and_regrowth_past_the_old_length() {
    let (log, mut writer) = Journal::new();
    emit(&mut writer, chunk(AGENT, "before", "turn", None));
    let _ = log.read();
    writer.set_len(0).unwrap();
    writer.seek(SeekFrom::Start(0)).unwrap();
    emit(
        &mut writer,
        chunk(AGENT, "completely different", "turn", None),
    );
    emit(&mut writer, chunk(AGENT, " tail", "turn", None));
    let rows = log.read().records;
    assert_eq!(rows.len(), 1);
    assert_eq!(text(&rows[0]), Some("completely different tail"));
}

fn write_cold_prefix(writer: &mut File) {
    let mut record = serde_json::to_vec(&chunk(AGENT, "short delta", "large", None)).unwrap();
    record.push(b'\n');
    let repeat = cold::INTERACTIVE_BYTES as usize / record.len() + 500;
    writer.write_all(&record.repeat(repeat)).unwrap();
}

#[test]
fn cold_archive_serves_the_complete_recent_turn_before_indexing_the_prefix() {
    let (log, mut writer) = Journal::new();
    write_cold_prefix(&mut writer);
    emit(
        &mut writer,
        json!({"kind":"prompt","turn":"new","text":"latest?","files":[],"images":[]}),
    );
    let start = writer.stream_position().unwrap();
    emit(&mut writer, chunk(AGENT, "complete ", "new", None));
    let end = emit(&mut writer, chunk(AGENT, "answer", "new", None));
    let len = emit(
        &mut writer,
        json!({"kind":"turn","turn":"new","outcome":"ended","detail":null}),
    );
    let started = std::time::Instant::now();
    let result = log.page(None, false, len);
    assert!(result.building);
    assert_eq!(result.records.len(), 3);
    assert_eq!(text(&result.records[1]), Some("complete answer"));
    assert_eq!(
        (result.records[1].start, result.records[1].end),
        (start, end)
    );
    let limit = started + std::time::Duration::from_secs(30);
    loop {
        let ready = log.page(None, false, len);
        if !ready.building {
            let head = log.page(Some(&at(0)), true, len);
            assert!(text(&head.records[0]).unwrap().starts_with("short delta"));
            assert_eq!(
                text(ready.records.iter().find(|r| r.start == start).unwrap()),
                Some("complete answer")
            );
            break;
        }
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn cold_suffix_with_only_an_unproven_text_tail_and_end_turn_waits_for_the_complete_body() {
    let (log, mut writer) = Journal::new();
    write_cold_prefix(&mut writer);
    emit(
        &mut writer,
        json!({"kind":"update","turn":"large","notification":{"sessionId":"test","update":{
            "sessionUpdate":"available_commands_update","availableCommands":[]
        }}}),
    );
    emit(
        &mut writer,
        chunk(AGENT, "fragment after invisible metadata", "large", None),
    );
    let end = emit(
        &mut writer,
        json!({"kind":"turn","turn":"large","outcome":"ended","detail":null}),
    );
    let database = database_path(log.root.path(), "source").unwrap();
    let result = cold::recent(
        &database,
        &mut File::open(&log.path).unwrap(),
        None,
        false,
        end,
        &|| false,
    );
    assert!(matches!(result.map_err(classify), Err(PageError::Building)));
}

#[test]
fn cancelled_background_scan_resumes_from_a_durable_complete_line() {
    let (log, mut writer) = Journal::new();
    write_cold_prefix(&mut writer);
    let total = writer.stream_position().unwrap();
    let db = database_path(log.root.path(), "source").unwrap();
    let observer = Connection::open(&db).unwrap();
    observer.execute_batch(SCHEMA).unwrap();
    let checks = std::cell::Cell::new(0u32);
    let cancel = || {
        checks.set(checks.get() + 1);
        checks.get() % 128 == 0 && checkpoint(&observer).unwrap().is_some()
    };
    let mut file = File::open(&log.path).unwrap();
    let err = cold::build(&db, &mut file, 0, total, &cancel).unwrap_err();
    assert!(err.to_string().contains("cancelled"));
    let progress = checkpoint(&observer).unwrap().unwrap().complete;
    assert!(progress > 0 && progress < total);
    cold::build(&db, &mut file, progress, total, &|| false).unwrap();
    assert_eq!(checkpoint(&observer).unwrap().unwrap().complete, total);
    let rows = log.read();
    assert!(!rows.building);
    assert!(
        rows.records
            .iter()
            .all(|r| r.text.as_ref().unwrap().message_start == 0)
    );
}

#[test]
fn message_continues_across_pages_of_control_records_but_not_across_a_new_tool() {
    let (log, mut writer) = Journal::new();
    let left_end = emit(&mut writer, chunk(AGENT, "left", "one", Some("a")));
    let controls = EVENT_LIMIT + 9;
    for _ in 0..controls {
        emit(
            &mut writer,
            json!({"kind":"update","turn":"one","notification":{"sessionId":"test","update":{
                "sessionUpdate":"available_commands_update","availableCommands":[]
            }}}),
        );
    }
    let controls_end = writer.stream_position().unwrap();
    // Persist while the last physical line is a control. Reopening must recover the
    // grouping state without including trailing metadata as part of the old text.
    let first = log.page(Some(&at(0)), true, controls_end);
    assert_eq!(
        first.records[0].text.as_ref().unwrap().message_end,
        left_end
    );
    let right_end = emit(&mut writer, chunk(AGENT, "right", "one", None));
    let tool_end = emit(
        &mut writer,
        json!({"kind":"update","turn":"one","notification":{"sessionId":"test","update":{
            "sessionUpdate":"tool_call","toolCallId":"t","title":"Read"
        }}}),
    );
    let end = emit(&mut writer, chunk(AGENT, "after tool", "one", Some("a")));
    let mut cursor = at(0);
    let mut physical = 0;
    let mut spoken = Vec::new();
    while cursor.start < end {
        let page = log.page(Some(&cursor), true, end);
        assert!(!page.records.is_empty());
        for r in page.records {
            assert_eq!(
                r.start, cursor.start,
                "a control is never dropped, reordered, or duplicated"
            );
            cursor = at(r.end);
            physical += 1;
            if let Some(block) = r.text {
                spoken.push((r.start, r.end, block.message_start, block.message_end));
            }
        }
    }
    assert_eq!(physical, controls + 4);
    assert_eq!(
        spoken,
        [
            (0, left_end, 0, right_end),
            (controls_end, right_end, 0, right_end),
            (tool_end, end, tool_end, end)
        ]
    );
}
