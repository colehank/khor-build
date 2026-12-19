use super::{BATCH, PREVIEW, Parser, Result};
use crate::{
    adaptor::{claude::Utterance, transcript_page::record_time},
    session_content::ContentEvent,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Context {
    #[serde(default)]
    pub(super) activity: super::activity::Context,
    #[serde(default)]
    reply_for: Option<(u64, usize)>,
    #[serde(default)]
    reply: String,
    #[serde(default)]
    reply_id: Option<String>,
    #[serde(default)]
    replying: bool,
    anchor: Option<(u64, usize)>,
    message_id: Option<String>,
    text: String,
    resource: bool,
}

impl Context {
    fn user(
        &mut self,
        db: &Connection,
        start: u64,
        end: u64,
        item: usize,
        at: Option<i64>,
        text: &str,
        resource: bool,
        fresh: bool,
        id: Option<&str>,
    ) -> Result<()> {
        if text.is_empty() && !resource {
            return Ok(());
        }
        let available = PREVIEW.saturating_sub(self.text.chars().count());
        let different = self
            .message_id
            .as_deref()
            .zip(id)
            .is_some_and(|(a, b)| a != b);
        let attach_then_text = self.resource && !resource;
        if self.anchor.is_none() || ((fresh || different) && !attach_then_text) {
            let preview: String = text.chars().take(PREVIEW).collect();
            db.execute(
                "INSERT INTO turns(start,item,end,at_ms,prompt) VALUES(?1,?2,?3,?4,?5)",
                params![start, item, end, at, preview],
            )?;
            let activity = std::mem::take(&mut self.activity);
            *self = Self {
                activity,
                anchor: Some((start, item)),
                message_id: id.map(str::to_owned),
                text: preview,
                resource,
                reply_for: Some((start, item)),
                ..Self::default()
            };
            return Ok(());
        }
        if resource {
            return Ok(());
        }
        if attach_then_text || available > 0 {
            if attach_then_text {
                self.text.clear();
            }
            self.text.extend(
                text.chars()
                    .take(PREVIEW.saturating_sub(self.text.chars().count())),
            );
            let (origin, ordinal) = self.anchor.expect("current turn");
            db.execute(
                "INSERT OR REPLACE INTO turn_preview VALUES(?1,?2,?3,?4)",
                params![origin, ordinal, end, self.text],
            )?;
        }
        self.resource = false;
        if let Some(id) = id {
            self.message_id = Some(id.to_owned())
        }
        Ok(())
    }
    fn boundary(&mut self) {
        let origin = self.reply_for;
        let activity = std::mem::take(&mut self.activity);
        *self = Self {
            activity,
            reply_for: origin,
            ..Self::default()
        };
    }
    fn agent(
        &mut self,
        db: &Connection,
        end: u64,
        text: &str,
        id: Option<&str>,
        fresh: bool,
    ) -> Result<()> {
        let Some((start, item)) = self.reply_for else {
            return Ok(());
        };
        self.anchor = None;
        if fresh
            || !self.replying
            || self
                .reply_id
                .as_deref()
                .zip(id)
                .is_some_and(|(a, b)| a != b)
        {
            self.reply.clear();
            self.reply_id = None;
        }
        self.replying = true;
        if let Some(id) = id {
            self.reply_id = Some(id.to_owned());
        }
        let old = self.reply.len();
        self.reply.extend(
            text.chars()
                .take(super::REPLY.saturating_sub(self.reply.chars().count())),
        );
        if self.reply.len() != old && !self.reply.trim().is_empty() {
            db.execute(
                "INSERT OR REPLACE INTO turn_reply VALUES(?1,?2,?3,?4)",
                params![start, item, end, self.reply],
            )?;
        }
        Ok(())
    }
    fn block(
        &mut self,
        db: &Connection,
        start: u64,
        end: u64,
        item: usize,
        at: Option<i64>,
        block: &Value,
        fresh: bool,
        id: Option<&str>,
    ) -> Result<()> {
        if block["type"] == "text" {
            if let Some(t) = block["text"].as_str() {
                self.user(db, start, end, item, at, t, false, fresh, id)?
            }
        } else if self.anchor.is_none() || fresh {
            let name = block["name"]
                .as_str()
                .or(block["resource"]["uri"].as_str())
                .or(block["uri"].as_str())
                .or(block["mimeType"].as_str())
                .unwrap_or("…");
            self.user(db, start, end, item, at, name, true, fresh, id)?;
        }
        Ok(())
    }
    fn record(
        &mut self,
        db: &Connection,
        parse: Parser,
        start: u64,
        end: u64,
        line: &str,
    ) -> Result<()> {
        let events = parse(line);
        super::activity::record(db, start, end, &events)?;
        // Small complete records already go through the normal replay parser. Preserve a
        // whole-source range for large known metadata so an arbitrary seek inside it
        // never needs to find both distant record boundaries.
        if events.is_empty()
            && end - start >= crate::adaptor::transcript_window::INLINE_RECORD_BYTES as u64
            && serde_json::from_str::<Value>(line)
                .is_ok_and(|row| crate::adaptor::codex::is_replay_metadata(&row))
        {
            db.execute(
                "INSERT INTO hidden_native_record VALUES(?1,?2)",
                params![start, end],
            )?;
        }
        let at = if events.is_empty() {
            None
        } else {
            record_time(line)
        };
        let mut record_user = false;
        for (item, event) in events.into_iter().enumerate() {
            self.activity.event(db, start, end, item, &event)?;
            match event {
                ContentEvent::Native(Utterance::User(text)) => {
                    self.user(db, start, end, item, at, &text, false, !record_user, None)?;
                    record_user = true;
                }
                ContentEvent::Native(Utterance::Content { user: true, block }) => {
                    self.block(db, start, end, item, at, &block, false, None)?;
                    record_user = true;
                }
                ContentEvent::Native(Utterance::Agent(text)) => {
                    self.agent(db, end, &text, None, true)?
                }
                ContentEvent::Native(Utterance::Content { user: false, block })
                    if block["type"] == "text"
                        && block["_meta"]["io.khor.message"]["kind"] != "reasoning_summary" =>
                {
                    if let Some(text) = block["text"].as_str() {
                        self.agent(db, end, text, None, true)?;
                    }
                }
                ContentEvent::Native(_) => self.boundary(),
                ContentEvent::Turn { .. } | ContentEvent::CaptureGap { .. } => {
                    *self = Self {
                        activity: std::mem::take(&mut self.activity),
                        ..Self::default()
                    }
                }
                ContentEvent::Update {
                    update,
                    starts_message,
                } => {
                    let body = &update["update"];
                    match body["sessionUpdate"].as_str() {
                        Some("user_message_chunk") => {
                            if starts_message {
                                *self = Self {
                                    activity: std::mem::take(&mut self.activity),
                                    ..Self::default()
                                };
                            }
                            self.block(
                                db,
                                start,
                                end,
                                item,
                                at,
                                &body["content"],
                                starts_message,
                                body["messageId"].as_str(),
                            )?;
                        }
                        Some("agent_message_chunk") if body["content"]["type"] == "text" => {
                            if let Some(t) = body["content"]["text"].as_str() {
                                self.agent(db, end, t, body["messageId"].as_str(), starts_message)?
                            }
                        }
                        Some(
                            "agent_message_chunk"
                            | "agent_thought_chunk"
                            | "tool_call"
                            | "tool_call_update"
                            | "plan",
                        ) => self.boundary(),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// Keep an exact JSONL record when it is small. For giant records the existing provider parser
// needs the structure and a short prefix of each string, never a full base64 image or tool log.
// Structural overflow is recorded explicitly, so a limited index cannot claim completeness.
#[derive(Default)]
struct Record {
    bytes: Vec<u8>,
    compact: Option<Compact>,
}
const INLINE: usize = 64 * 1024;
const STRUCTURE: usize = 1024 * 1024;
fn string_budget() -> usize {
    // Keep every supported opaque call ID intact even when all its bytes
    // were escaped. A truncated payload must not make two IDs look equal.
    (PREVIEW * 12 + 32).max(1024 * 12 + 32)
} // escaped UTF-16 surrogate pairs count as one scalar
#[derive(Default)]
struct Compact {
    out: Vec<u8>,
    string: Vec<u8>,
    inside: bool,
    escaped: bool,
    truncated: bool,
    limited: bool,
}
impl Compact {
    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.limited {
                return;
            }
            if self.inside {
                if !self.escaped && b == b'"' {
                    if self.truncated {
                        // Trim an incomplete UTF-8 scalar, escape, or surrogate pair.
                        for _ in 0..13 {
                            self.string.push(b'"');
                            if serde_json::from_slice::<String>(&self.string).is_ok() {
                                break;
                            }
                            self.string.pop();
                            self.string.pop();
                        }
                        self.out.extend_from_slice(&self.string);
                    } else {
                        self.out.extend_from_slice(&self.string);
                        self.out.push(b'"')
                    }
                    self.string.clear();
                    self.truncated = false;
                    self.inside = false;
                } else {
                    if self.string.len() < string_budget() {
                        self.string.push(b)
                    } else {
                        self.truncated = true
                    }
                    self.escaped = !self.escaped && b == b'\\';
                }
            } else if b == b'"' {
                self.inside = true;
                self.string.push(b);
            } else {
                self.out.push(b)
            }
            if self.out.len() > STRUCTURE {
                self.limited = true
            }
        }
    }
}
impl Record {
    fn push(&mut self, bytes: &[u8]) {
        if self.compact.is_none() && self.bytes.len() + bytes.len() <= INLINE {
            self.bytes.extend_from_slice(bytes);
            return;
        }
        let compact = self.compact.get_or_insert_with(|| {
            let mut c = Compact::default();
            c.feed(&self.bytes);
            c
        });
        compact.feed(bytes)
    }
    fn line(&self) -> Option<&str> {
        let bytes = match &self.compact {
            None => &self.bytes,
            Some(c) if !c.limited => &c.out,
            Some(_) => return None,
        };
        Some(std::str::from_utf8(bytes).unwrap_or(""))
    }
}

pub(super) fn batch(
    db: &Connection,
    file: &mut File,
    parse: Parser,
    start: u64,
    target: u64,
    indexed: u64,
    ctx: &mut Context,
    limited: &mut Option<u64>,
    cancelled: &impl Fn() -> bool,
) -> Result<(u64, u64)> {
    let until = target.min(start.saturating_add(BATCH));
    // These byte extents already have a checked non-user role in the ACP message projection.
    // A new native source or a pre-index ACP cache simply uses the canonical parser.
    let mut skip = VecDeque::new();
    if indexed > start {
        let mut q=db.prepare("SELECT start,end,CASE WHEN json_extract(template,'$.update.sessionUpdate')='agent_message_chunk' THEN substr(body,1,240) END,message_start FROM blocks WHERE start>=?1 AND start<?2 AND end<=?3 AND template IS NOT NULL AND json_extract(template,'$.update.sessionUpdate') IN ('agent_message_chunk','agent_thought_chunk') ORDER BY start")?;
        skip = q
            .query_map(params![start, until, indexed.min(target)], |r| {
                Ok((
                    r.get::<_, u64>(0)?,
                    r.get::<_, u64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, u64>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
    }
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    reader.seek(SeekFrom::Start(start))?;
    let mut ofs = start;
    let mut complete = start;
    let mut record = Record::default();
    while ofs < target {
        if cancelled() {
            return Err("history request cancelled".into());
        }
        if skip.front().is_some_and(|(from, _, _, _)| *from == ofs) {
            let (_, end, body, origin) = skip.pop_front().expect("matched agent block");
            reader.seek(SeekFrom::Start(end))?;
            ofs = end;
            complete = end;
            if let Some(text) = body {
                if !text.trim().is_empty() {
                    ctx.activity.barrier(db, end, true)?;
                }
                ctx.agent(db, end, &text, Some(&origin.to_string()), false)?
            } else {
                ctx.activity.barrier(db, end, false)?;
                ctx.boundary()
            }
            if ofs >= until {
                break;
            }
            continue;
        }
        let buf = reader.fill_buf()?;
        let n = (target - ofs).min(buf.len() as u64) as usize;
        if n == 0 {
            return Err("transcript ended while building turn directory".into());
        }
        let newline = buf[..n].iter().position(|&c| c == b'\n');
        let taken = newline.map_or(n, |p| p + 1);
        record.push(&buf[..taken]);
        reader.consume(taken);
        ofs += taken as u64;
        if newline.is_some() {
            if let Some(line) = record.line() {
                ctx.record(db, parse, complete, ofs, line)?;
            } else if limited.is_none() {
                *limited = Some(ofs)
            }
            complete = ofs;
            if ofs >= until {
                break;
            }
            record.bytes.clear();
            record.compact = None;
        }
    }
    Ok((complete, ofs))
}
