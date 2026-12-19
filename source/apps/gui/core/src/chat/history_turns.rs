use super::{content_binding, content_node};
use khor_node::{
    adaptor::transcript_page::Cursor,
    session_content::{remote::ClientRead, turn_directory::Directory},
};
use serde::Serialize;
use std::path::Path;
use ts_rs::TS;

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HistoryTurn {
    pub entry: String,
    pub before: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub at_ms: Option<i64>,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reply: Option<String>,
}
#[derive(Serialize, TS)]
pub struct HistoryTurns {
    #[ts(type = r#""ready" | "building" | "unsupported" | "reset""#)]
    pub state: &'static str,
    pub turns: Vec<HistoryTurn>,
    pub older: Option<String>,
    pub snapshot: Option<String>,
}

pub async fn history_turns(
    root: &Path,
    id: &str,
    binding: &str,
    cursor: Option<&str>,
    before: Option<&str>,
    request_key: &str,
) -> Result<HistoryTurns, String> {
    fn decode(text: &str) -> Result<Cursor, String> {
        if text.len() > 4096 {
            return Err("history turn cursor too large".into());
        }
        serde_json::from_str(text).map_err(|e| format!("invalid history turn cursor: {e}"))
    }
    let binding = content_binding(id, binding)?;
    let source = binding.source_id();
    let snapshot = cursor.map(decode).transpose()?;
    let from = match (before, snapshot.as_ref()) {
        (Some(text), Some(snapshot)) => {
            let before = decode(text)?;
            if !snapshot.same_observation(&before) {
                return Err("turn directory continuation belongs to another snapshot".into());
            }
            Some(before)
        }
        (Some(_), None) => return Err("turn continuation needs its frozen snapshot".into()),
        (None, Some(snapshot)) => {
            Some(snapshot.seek_range(&source, snapshot.source_bytes(), snapshot.source_bytes())?)
        }
        (None, None) => None,
    };
    let request = ClientRead::claim(root, binding, request_key)?;
    let node = content_node(root, Some(request.clone())).await?;
    let (from, directory) = node.content_turn_directory(&request, from).await?;
    let mut out = HistoryTurns {
        state: "ready",
        turns: Vec::new(),
        older: None,
        snapshot: from
            .as_ref()
            .map(|c| {
                c.seek_range(&source, c.source_bytes(), c.source_bytes())
                    .and_then(|c| serde_json::to_string(&c).map_err(|e| e.to_string()))
            })
            .transpose()?,
    };
    match directory {
        Directory::Ready { turns, more } => {
            let snapshot = from.ok_or("missing history turn snapshot")?;
            for anchor in turns {
                let p = anchor.position;
                if more && out.turns.is_empty() {
                    out.older = Some(
                        serde_json::to_string(&snapshot.at_position(&source, p.clone())?)
                            .map_err(|e| e.to_string())?,
                    );
                }
                // A backwards page finishing at this record includes the target user entry.
                let end = snapshot.seek_range(&source, p.end, p.end)?;
                out.turns.push(HistoryTurn {
                    entry: format!("{}:{}", p.start, p.item),
                    before: serde_json::to_string(&end).map_err(|e| e.to_string())?,
                    at_ms: anchor.at_ms,
                    prompt: anchor.prompt,
                    reply: anchor.reply,
                });
            }
        }
        Directory::Building => out.state = "building",
        Directory::Unsupported => out.state = "unsupported",
        Directory::Reset => out.state = "reset",
    }
    request.check()?;
    node.check_async().await?;
    Ok(out)
}
