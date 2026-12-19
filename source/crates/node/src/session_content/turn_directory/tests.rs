use super::*;
use crate::session_content::{Provider, journal};
use serde_json::{Value, json};
use std::{fs::OpenOptions, io::Write};
fn append(file: &Path, value: Value) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    writeln!(file, "{value}").unwrap();
}
fn snap(path: &Path) -> Cursor {
    FileVersion::of(&File::open(path).unwrap())
        .unwrap()
        .end_cursor("sample")
}
fn page(root: &Path, path: &Path, cursor: &Cursor, parse: Parser, acp: bool) -> Directory {
    read(
        root,
        "sample",
        File::open(path).unwrap(),
        parse,
        acp,
        cursor,
        &|| false,
    )
    .unwrap()
}
fn ready(page: Directory) -> Vec<Anchor> {
    let Directory::Ready { turns, .. } = page else {
        panic!("directory not ready: {page:?}")
    };
    turns
}
fn codex(role: &str, text: &str) -> Value {
    json!({"timestamp":"2026-01-01T12:00:00Z","type":"event_msg","payload":{"type":role,"message":text}})
}
fn update(role: &str, text: &str, id: &str) -> Value {
    json!({"kind":"update","notification":{"sessionId":"test","update":{"sessionUpdate":role,"messageId":id,"content":{"type":"text","text":text}}}})
}

#[test]
fn warm_native_directory_is_bounded_and_original_snapshot_survives_append() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("history");
    let parse = Provider::Codex.content_parser();
    for i in 0..130 {
        append(&path, codex("user_message", &format!("turn-{i}")));
        append(
            &path,
            codex(
                "agent_message",
                &"答".repeat(if i == 129 { 280 } else { 3 }),
            ),
        );
    }
    let frozen = snap(&path);
    let Directory::Ready { turns, more: true } = page(root, &path, &frozen, parse, false) else {
        panic!()
    };
    assert_eq!(turns.len(), 128);
    assert_eq!(turns[0].prompt, "turn-2");
    assert_eq!(turns[127].reply.as_ref().unwrap().chars().count(), 240);
    assert!(turns.iter().all(|row| row.at_ms == Some(1767268800000)));
    let bound = frozen
        .at_position("sample", turns[0].position.clone())
        .unwrap();
    let before = ready(page(root, &path, &bound, parse, false));
    assert_eq!(before.len(), 2);
    assert_eq!(before[0].prompt, "turn-0");
    append(&path, codex("user_message", "new"));
    let newer = snap(&path);
    assert_eq!(
        ready(page(root, &path, &newer, parse, false))
            .last()
            .unwrap()
            .prompt,
        "new"
    );
    // A warm lookup invokes no record parser, even on reopening the cache.
    fn unexpected(_: &str) -> Vec<ContentEvent> {
        panic!("warm outline reparsed transcript")
    }
    assert_eq!(
        ready(page(root, &path, &frozen, unexpected, false))
            .last()
            .unwrap()
            .prompt,
        "turn-129"
    );
    assert_eq!(
        read(
            root,
            "sample",
            File::open(&path).unwrap(),
            parse,
            false,
            &frozen,
            &|| true
        )
        .unwrap_err(),
        "history request cancelled"
    );
    let replacement = root.join("replacement");
    append(&replacement, codex("user_message", "different"));
    std::fs::rename(&replacement, &path).unwrap();
    assert!(matches!(
        page(root, &path, &frozen, parse, false),
        Directory::Reset
    ));
    assert_eq!(
        ready(page(root, &path, &snap(&path), parse, false))[0].prompt,
        "different"
    );
}

#[test]
fn acp_directory_obeys_prompt_origin_chunk_boundaries_and_frozen_previews() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("journal");
    append(
        &path,
        json!({"kind":"prompt","at_ms":32,"turn":"t","text":"","images":[],"files":[["read.md","private content"]]}),
    );
    let mut echo = update("user_message_chunk", "duplicate", "u");
    echo["turn"] = json!("t");
    append(&path, echo);
    append(&path, update("agent_message_chunk", "early", "a"));
    let frozen = snap(&path);
    assert_eq!(
        ready(page(root, &path, &frozen, journal::parse_record, true))[0]
            .reply
            .as_deref(),
        Some("early")
    );
    append(&path, update("agent_message_chunk", " later", "a"));
    append(&path, update("user_message_chunk", "AI", "user2"));
    let cut = snap(&path);
    append(&path, update("user_message_chunk", " model", "user2"));
    let all = ready(page(root, &path, &snap(&path), journal::parse_record, true));
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].position.item, 1);
    assert!(all[0].prompt.ends_with("/read.md"));
    assert_eq!(all[0].reply.as_deref(), Some("early later"));
    assert_eq!(all[1].prompt, "AI model");
    assert_eq!(
        ready(page(root, &path, &frozen, journal::parse_record, true))[0]
            .reply
            .as_deref(),
        Some("early")
    );
    assert_eq!(
        ready(page(root, &path, &cut, journal::parse_record, true))[1].prompt,
        "AI"
    );
}

#[test]
fn cold_giant_attachments_keep_prompt_and_reload_with_an_exact_byte_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("journal");
    append(
        &path,
        json!({"kind":"prompt","turn":"media","text":"","images":[["image/png","P".repeat(3*1024*1024)]],"files":[]}),
    );
    append(&path, update("agent_message_chunk", "visible reply", "a"));
    let snap = snap(&path);
    assert!(matches!(
        page(root, &path, &snap, journal::parse_record, true),
        Directory::Building
    ));
    let deadline = Instant::now() + Duration::from_secs(15);
    let turns = loop {
        match page(root, &path, &snap, journal::parse_record, true) {
            Directory::Ready { turns, .. } => break turns,
            Directory::Building if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].prompt, "image/png");
    assert_eq!(turns[0].position.item, 1);
    assert_eq!(turns[0].position.start, 0);
    assert_eq!(turns[0].reply.as_deref(), Some("visible reply"));
}
#[test]
fn native_claude_tools_and_dsh_user_roles_are_distinct() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, parse, prompt, answer) in [
        (
            "claude",
            Provider::Claude.content_parser(),
            json!({"type":"user","message":{"content":[{"type":"text","text":"visible"}]}}),
            json!({"type":"assistant","message":{"content":"answer"}}),
        ),
        (
            "dsh",
            Provider::Dsh.content_parser(),
            json!({"type":"user/message","data":{"content":[{"type":"text","text":"visible"}]}}),
            json!({"type":"assistant/message","data":{"message":{"content":[{"type":"text","text":"answer"}]}}}),
        ),
    ] {
        let root = tmp.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let path = root.join("records");
        append(
            &path,
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"x","content":"private output"}]}}),
        );
        append(&path, prompt);
        append(&path, answer);
        let rows = ready(page(&root, &path, &snap(&path), parse, false));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].prompt, "visible");
        assert_eq!(rows[0].reply.as_deref(), Some("answer"));
    }
}

#[test]
fn verified_acp_blocks_supply_bounded_replies_without_reparsing_assistant_chunks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("journal");
    append(
        &path,
        json!({"kind":"prompt","turn":"t","text":"Question","images":[],"files":[]}),
    );
    for _ in 0..300 {
        append(&path, update("agent_message_chunk", "hi", "same"));
    }
    let cursor = snap(&path);
    message_store::page(
        root,
        "sample",
        &mut File::open(&path).unwrap(),
        None,
        false,
        cursor.source_bytes(),
        &|| File::open(&path),
        &|| false,
    )
    .unwrap();
    fn prompt_only(line: &str) -> Vec<ContentEvent> {
        assert!(
            !line.contains("agent_message_chunk"),
            "folded text was redundantly read"
        );
        journal::parse_record(line)
    }
    let all = ready(page(root, &path, &cursor, prompt_only, true));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].reply.as_deref(), Some("hi".repeat(120).as_str()));
}

#[test]
fn cancellation_mid_record_rolls_back_partial_index_and_an_unavailable_cache_is_explicit() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("records");
    append(&path, codex("user_message", "record first"));
    append(&path, codex("agent_message", &"x".repeat(512 * 1024)));
    let cursor = snap(&path);
    let database = message_store::projection_path(root, "sample", false).unwrap();
    let conn = Connection::open(&database).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let checks = AtomicUsize::new(0);
    let err = build(
        &database,
        &mut File::open(&path).unwrap(),
        Provider::Codex.content_parser(),
        false,
        &cursor,
        &|| checks.fetch_add(1, Ordering::Relaxed) > 4,
    )
    .unwrap_err();
    assert!(err.to_string().contains("cancelled"));
    assert_eq!(
        conn.query_row("SELECT count(*) FROM turns", [], |r| r.get::<_, usize>(0))
            .unwrap(),
        0
    );
    let blocked = root.join("blocked");
    std::fs::create_dir(&blocked).unwrap();
    std::fs::write(blocked.join(".khor"), b"occupied").unwrap();
    assert!(matches!(
        page(
            &blocked,
            &path,
            &cursor,
            Provider::Codex.content_parser(),
            false
        ),
        Directory::Unsupported
    ));
}

#[test]
fn native_metadata_projection_uses_only_verified_sparse_rows_and_tolerates_old_or_busy_caches() {
    use crate::adaptor::transcript_page::{native::NativeWindow, prepare_read};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let path = root.join("native");
    append(&path, codex("user_message", "keep question"));
    append(
        &path,
        json!({"type":"compacted","payload":{"replacement_history":[{"text":"x".repeat(3*1024*1024)}]}}),
    );
    append(&path, codex("agent_message", "public reply"));
    let database = message_store::projection_path(root, "sample", false).unwrap();
    let db = Connection::open(&database).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    let snapshot = snap(&path);
    build(
        &database,
        &mut File::open(&path).unwrap(),
        Provider::Codex.content_parser(),
        false,
        &snapshot,
        &|| false,
    )
    .unwrap();
    let render = |position, path: &Path, cursor: &Cursor| {
        let mut file = File::open(path).unwrap();
        let at = cursor.seek_range("sample", position, position).unwrap();
        let raw = prepare_read(&mut file, "sample", Some(&at), false, &|| false).unwrap();
        let window =
            NativeWindow::prepare(root, "sample", &mut file, raw, Some(&at), &|| false).unwrap();
        window
            .into_page(
                "sample",
                Some(&at),
                false,
                Provider::Codex.content_parser(),
                &|| false,
            )
            .unwrap()
    };
    let middle = 1_800_000;
    let warm = render(middle, &path, &snapshot);
    assert!(!warm.references.is_empty());
    assert!(
        !warm.hidden.is_empty(),
        "deep seek exceeds the bounded cold lookaround"
    );
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let busy = render(middle, &path, &snapshot);
    assert!(busy.hidden.is_empty());
    assert_eq!(busy.references, warm.references);
    db.execute_batch("ROLLBACK").unwrap();
    // A pre-upgrade turn cache has a real checkpoint and turn rows, without this optional table.
    db.execute_batch("DROP TABLE hidden_native_record").unwrap();
    assert!(
        render(middle, &path, &snapshot).hidden.is_empty(),
        "no proof must leave old data readable"
    );
    // Read-only archives can keep their pre-upgrade SQLite file. Rendering must
    // not depend on a write to migrate it, including when the table is absent.
    #[cfg(unix)]
    {
        let original = std::fs::metadata(&database).unwrap().permissions();
        let mut readonly = original.clone();
        readonly.set_readonly(true);
        std::fs::set_permissions(&database, readonly).unwrap();
        let readonly_page = render(middle, &path, &snapshot);
        std::fs::set_permissions(&database, original).unwrap();
        assert!(readonly_page.hidden.is_empty());
        assert_eq!(readonly_page.references, warm.references);
    }
    assert_eq!(
        ready(page(
            root,
            &path,
            &snapshot,
            Provider::Codex.content_parser(),
            false
        ))[0]
            .prompt,
        "keep question"
    );
    assert!(
        db.query_row("SELECT count(*) FROM hidden_native_record", [], |r| r
            .get::<_, usize>(0))
            .is_ok()
    );
    // A recycled path must never inherit a hidden range from the previous file generation.
    let next = root.join("new");
    append(
        &next,
        json!({"type":"response_item","payload":{"type":"function_call_output","output":"v".repeat(3*1024*1024),"call_id":"keep"}}),
    );
    std::fs::rename(&next, &path).unwrap();
    let replaced = render(middle, &path, &snap(&path));
    assert!(replaced.hidden.is_empty());
    assert!(!replaced.references.is_empty());
}
