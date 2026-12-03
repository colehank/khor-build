//! Exercise the same history_page and raw record APIs as the GUI on a local ACP journal.
use base64::Engine as _;
use khor_core::{ObservationNamespace, SessionId};
use khor_gui_core::chat::{ChatFrame, HistoryPage, history_page, history_record};
use khor_node::Node;
use khor_node::session_content::{ContentReference, ReadBinding};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append(file: &mut fs::File, value: &Value) {
    serde_json::to_writer(&mut *file, value).unwrap();
    file.write_all(b"\n").unwrap();
}

fn chunk(text: &str) -> Value {
    json!({"kind":"update","at_ms":10000,"turn":"sample",
        "notification":{"sessionId":"history-sample","update":{
        "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
}

async fn page(
    root: &Path,
    node: &Node,
    binding: &ReadBinding,
    cursor: Option<&str>,
    newer: bool,
) -> HistoryPage {
    let request = node.content_begin(binding).await.unwrap();
    history_page(
        root,
        &binding.view().0,
        &binding.encode().unwrap(),
        cursor,
        newer,
        &request,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn tail_page_returns_the_whole_chunked_reply_and_preserves_original_record() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
            "khor-gui-message-history-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    fs::create_dir(&scratch.0).unwrap();
    let node = Node::open_as(scratch.0.clone(), "history-reader").unwrap();
    let native = "history-sample";
    let binding = ReadBinding::new(
        SessionId("tui/history-sample".into()),
        ContentReference {
            home: node.device(),
            namespace: ObservationNamespace::Acp,
            agent: "test-agent".into(),
            native_id: native.into(),
        },
    )
    .unwrap();
    let key = serde_json::to_vec(&(1, node.device(), "test-agent", native)).unwrap();
    let directory = scratch
        .0
        .join(".khor/acp-journal")
        .join(blake3::hash(&key).to_hex().as_str())
        .join("current");
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("manifest.json"),
        serde_json::to_vec(&json!({
            "version":1, "identity":{"home":node.device(), "agent":"test-agent","native_id":native},
            "opening":"new", "gaps":0, "active_turn":"sample"
        }))
        .unwrap(),
    )
    .unwrap();
    let mut file = fs::File::create(directory.join("records.jsonl")).unwrap();
    append(
        &mut file,
        &json!({"kind":"prompt","at_ms":9999,"turn":"sample","text":"Test","images":[],"files":[]}),
    );
    let first_offset = file.metadata().unwrap().len();
    let mut expected = String::new();
    for i in 0..1033 {
        let text = format!("字{i}🙂");
        append(&mut file, &chunk(&text));
        expected.push_str(&text);
    }
    let tail = page(&scratch.0, &node, &binding, None, false).await;
    let key = format!("{first_offset}:0");
    let message = tail
        .entries
        .iter()
        .find(|entry| entry.key == key)
        .expect("the first page must include the beginning of the reply");
    assert!(
        !message.starts_message,
        "ordinary recorded ACP chunks retain their merge semantics"
    );
    assert!(
        matches!(&message.frame, ChatFrame::Note{update} if update["update"]["content"]["text"] == expected)
    );

    let record = message.record.as_ref().unwrap();
    let request = node.content_begin(&binding).await.unwrap();
    let original = history_record(
        &scratch.0,
        &binding.view().0,
        &binding.encode().unwrap(),
        &record.cursor,
        record.start,
        &request,
    )
    .await
    .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(original.data)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        chunk("字0🙂")
    );

    // A search worker reads forward from the exact source cursor saved in each entry.
    let positioned = page(&scratch.0, &node, &binding, Some(&record.cursor), true).await;
    assert_eq!(
        positioned.entries.first().map(|entry| &entry.key),
        Some(&key)
    );
    assert!(
        matches!(&positioned.entries[0].frame, ChatFrame::Note{update} if update["update"]["content"]["text"] == expected)
    );
}
