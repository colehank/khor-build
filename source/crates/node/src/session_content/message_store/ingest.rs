use super::{Result, check};
use crate::{
    adaptor::transcript_window::INLINE_RECORD_BYTES,
    session_content::{ContentEvent, journal},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
};

// A wire page can carry several complete paragraphs. A very large paragraph may span
// multiple blocks, always breaking at an actual ACP record, never at a UTF-8 offset.
const TEXT_BLOCK_BYTES: usize = 32 * 1024;

pub(super) fn append(
    db: &Connection,
    file: &mut File,
    start: u64,
    observed_len: u64,
    cancelled: &impl Fn() -> bool,
) -> Result<u64> {
    file.seek(SeekFrom::Start(start))?;
    let mut reader = BufReader::new(file.take(observed_len - start));
    let mut line = Vec::new();
    let mut oversized = false;
    let mut complete_end = start;
    let mut offset = start;
    let mut pending = Pending::tail(db, start)?;
    let mut raw = db.prepare("INSERT INTO blocks(start,end,message_start) VALUES (?1,?2,?3)")?;
    loop {
        check(cancelled)?;
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let newline = available.iter().position(|b| *b == b'\n');
        let take = newline.map_or(available.len(), |i| i + 1);
        if !oversized {
            oversized = line.len() + take > INLINE_RECORD_BYTES;
            if !oversized {
                line.extend_from_slice(&available[..take]);
            }
        }
        reader.consume(take);
        offset += take as u64;
        if newline.is_none() {
            continue;
        }
        let input = if oversized {
            Input::Other
        } else {
            Input::parse(&line)
        };
        if let Input::Text(chunk) = input {
            let same_message = pending.as_ref().is_some_and(|p| p.same_message(&chunk));
            if let Some(block) = pending
                .as_mut()
                .filter(|p| p.end == complete_end && same_message && p.fits(&chunk))
            {
                block.extend(chunk, offset);
            } else {
                let mut next = Pending::new(chunk, complete_end, offset);
                if let Some(mut block) = pending.take() {
                    if same_message {
                        next.message_start = block.message_start;
                        if next.chunk.turn.is_none() {
                            next.chunk.turn.clone_from(&block.chunk.turn);
                        }
                        if next.effective_id.is_none() {
                            next.effective_id = block.effective_id.clone();
                        }
                    }
                    block.save(db)?;
                }
                pending = Some(next);
            }
        } else {
            if let Some(block) = &mut pending {
                block.save(db)?;
            }
            if !matches!(input, Input::Control) {
                pending = None;
            }
            raw.execute(params![
                complete_end,
                offset,
                pending.as_ref().map(|p| p.message_start)
            ])?;
        }
        complete_end = offset;
        line.clear();
        oversized = false;
    }
    if offset < observed_len {
        return Err("journal ended before its observed length".into());
    }
    if let Some(mut block) = pending {
        block.save(db)?;
    }
    Ok(complete_end)
}

struct Chunk {
    template: String,
    text: String,
    encoded: usize,
    message_id: Option<String>,
    turn: Option<String>,
    at_ms: Option<i64>,
}
enum Input {
    Text(Chunk),
    Control,
    Other,
}

impl Input {
    fn parse(bytes: &[u8]) -> Self {
        let Ok(line) = std::str::from_utf8(bytes) else {
            return Self::Other;
        };
        let mut events = journal::parse_record(line);
        let Some(ContentEvent::Update {
            update,
            starts_message: false,
        }) = events.pop()
        else {
            return Self::Other;
        };
        if !events.is_empty() {
            return Self::Other;
        }
        if matches!(
            update["update"]["sessionUpdate"].as_str(),
            Some(
                "available_commands_update"
                    | "current_mode_update"
                    | "config_option_update"
                    | "session_info_update"
                    | "usage_update"
            )
        ) {
            return Self::Control;
        }
        Chunk::from_update(line, update).map_or(Self::Other, Self::Text)
    }
}

impl Chunk {
    fn from_update(line: &str, mut update: Value) -> Option<Self> {
        let body = update.get_mut("update")?.as_object_mut()?;
        if !matches!(
            body.get("sessionUpdate")?.as_str()?,
            "agent_message_chunk" | "agent_thought_chunk" | "user_message_chunk"
        ) {
            return None;
        }
        let content = body.get_mut("content")?.as_object_mut()?;
        if content.get("type")? != "text" {
            return None;
        }
        let Value::String(text) = content.get_mut("text")?.take() else {
            return None;
        };
        if text.is_empty() {
            return None;
        }
        content.insert("text".into(), Value::String(String::new()));
        let message_id = match body.remove("messageId") {
            Some(Value::String(id)) => Some(id),
            None => None,
            _ => return None,
        };
        let template = serde_json::to_string(&update).ok()?;
        let encoded = serde_json::to_string(&text).ok()?.len() - 2;
        if template.len() + encoded + id_cost(message_id.as_deref()) > INLINE_RECORD_BYTES {
            return None;
        }
        #[derive(Deserialize)]
        struct Envelope {
            at_ms: Option<i64>,
            turn: Option<String>,
        }
        let envelope: Envelope = serde_json::from_str(line).ok()?;
        Some(Self {
            template,
            text,
            encoded,
            message_id,
            turn: envelope.turn,
            at_ms: envelope.at_ms,
        })
    }
}
fn id_cost(id: Option<&str>) -> usize {
    id.map_or(0, |id| {
        r#","messageId":"#.len() + serde_json::to_string(id).expect("string serializes").len()
    })
}

struct Pending {
    chunk: Chunk,
    start: u64,
    first_end: u64,
    message_start: u64,
    effective_id: Option<String>,
    end: u64,
    dirty: bool,
}
impl Pending {
    fn tail(db: &Connection, end: u64) -> rusqlite::Result<Option<Self>> {
        // A reopened reader can extend exactly the same message and keep its first source key.
        db.query_row(
            "SELECT start,first_end,at_ms,template,turn_id,message_id,body,encoded_body_bytes,message_start,effective_id,end
            FROM blocks WHERE message_start=(SELECT message_start FROM blocks WHERE end=?1)
             AND end<=?1 AND template IS NOT NULL ORDER BY end DESC LIMIT 1",
            [end],
            |row| {
                Ok(Self {
                    start: row.get(0)?,
                    first_end: row.get(1)?,
                    message_start: row.get(8)?,
                    effective_id: row.get(9)?,
                    end: row.get(10)?,
                    dirty: false,
                    chunk: Chunk {
                        at_ms: row.get(2)?,
                        template: row.get(3)?,
                        turn: row.get(4)?,
                        message_id: row.get(5)?,
                        text: row.get(6)?,
                        encoded: row.get(7)?,
                    },
                })
            },
        )
        .optional()
    }
    fn new(chunk: Chunk, start: u64, end: u64) -> Self {
        Self {
            effective_id: chunk.message_id.clone(),
            chunk,
            start,
            end,
            first_end: end,
            message_start: start,
            dirty: true,
        }
    }
    fn same_message(&self, chunk: &Chunk) -> bool {
        if self
            .chunk
            .turn
            .as_ref()
            .zip(chunk.turn.as_ref())
            .is_some_and(|(a, b)| a != b)
            || self
                .effective_id
                .as_ref()
                .zip(chunk.message_id.as_ref())
                .is_some_and(|(a, b)| a != b)
        {
            return false;
        }
        if self.chunk.template == chunk.template {
            return true;
        }
        // ACP annotations can change inside one message. Preserve them in distinct
        // blocks while keeping those blocks addressable as the same text body.
        let (Ok(left), Ok(right)) = (
            serde_json::from_str::<Value>(&self.chunk.template),
            serde_json::from_str::<Value>(&chunk.template),
        ) else {
            return false;
        };
        left["sessionId"] == right["sessionId"]
            && left["update"]["sessionUpdate"] == right["update"]["sessionUpdate"]
    }
    fn fits(&self, chunk: &Chunk) -> bool {
        self.chunk.template == chunk.template
            && self.chunk.template.len()
                + self.chunk.encoded
                + chunk.encoded
                + id_cost(
                    self.chunk
                        .message_id
                        .as_deref()
                        .or(chunk.message_id.as_deref()),
                )
                <= TEXT_BLOCK_BYTES
    }
    fn extend(&mut self, chunk: Chunk, end: u64) {
        self.chunk.text.push_str(&chunk.text);
        self.chunk.encoded += chunk.encoded;
        if chunk.turn.is_some() {
            self.chunk.turn = chunk.turn;
        }
        if chunk.message_id.is_some() {
            self.effective_id.clone_from(&chunk.message_id);
            self.chunk.message_id = chunk.message_id;
        }
        self.end = end;
        self.dirty = true;
    }
    fn save(&mut self, db: &Connection) -> rusqlite::Result<()> {
        if self.dirty {
            db.execute(
                "INSERT OR REPLACE INTO blocks
                (start,end,first_end,at_ms,template,turn_id,message_id,body,encoded_body_bytes,message_start,effective_id)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    self.start,
                    self.end,
                    self.first_end,
                    self.chunk.at_ms,
                    self.chunk.template,
                    self.chunk.turn,
                    self.chunk.message_id,
                    self.chunk.text,
                    self.chunk.encoded,
                    self.message_start,
                    self.effective_id
                ],
            )?;
            self.dirty = false;
        }
        Ok(())
    }
}
