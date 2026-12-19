//! Tool metadata travels independently from its lazily read original records.
use super::{HistoryRecordRef, content_binding, content_node};
use khor_node::{
    adaptor::transcript_page::Cursor,
    session_content::{
        remote::ClientRead,
        turn_directory::activity::{ActivityQuery, ActivityRead, ToolSummary},
    },
};
use serde::Serialize;
use std::path::Path;
use ts_rs::TS;

#[derive(Serialize, TS)]
pub struct HistoryTool {
    pub summary: ToolSummary,
    pub cursor: String,
    pub selected_cursor: String,
}
#[derive(Serialize, TS)]
pub struct HistoryActivity {
    pub read: ActivityRead,
    pub tools: Vec<HistoryTool>,
    pub snapshot: String,
    pub records: Vec<HistoryRecordRef>,
}
pub async fn history_activity(
    root: &Path,
    id: &str,
    binding: &str,
    cursor: &str,
    query: ActivityQuery,
    request_key: &str,
) -> Result<HistoryActivity, String> {
    if cursor.len() > 4096 {
        return Err("activity cursor exceeds its byte budget".into());
    }
    let cursor: Cursor =
        serde_json::from_str(cursor).map_err(|e| format!("invalid activity cursor: {e}"))?;
    let binding = content_binding(id, binding)?;
    let source = binding.source_id();
    let request = ClientRead::claim(root, binding, request_key)?;
    let node = content_node(root, Some(request.clone())).await?;
    let read = node
        .content_activity(&request, cursor.clone(), query)
        .await?;
    request.check()?;
    let records = read
        .records
        .iter()
        .map(|p| {
            Ok(HistoryRecordRef {
                start: p.start,
                end: p.end,
                item: Some(p.item),
                missing_start: false,
                missing_end: false,
                cursor: serde_json::to_string(&cursor.at_position(&source, p.position())?)
                    .map_err(|e| e.to_string())?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let tools = read
        .calls
        .iter()
        .cloned()
        .map(|summary| {
            Ok(HistoryTool {
                selected_cursor: serde_json::to_string(
                    &cursor.at_position(&source, summary.selected.position())?,
                )
                .map_err(|e| e.to_string())?,
                cursor: serde_json::to_string(
                    &cursor.at_position(&source, summary.position.position())?,
                )
                .map_err(|e| e.to_string())?,
                summary,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    node.check_async().await?;
    Ok(HistoryActivity {
        tools,
        read,
        snapshot: serde_json::to_string(&cursor).map_err(|e| e.to_string())?,
        records,
    })
}
