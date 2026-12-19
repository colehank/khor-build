//! Small, snapshot-bound tool facts. Bodies remain in their original records.
use super::{Parser, Result, message_store};
use crate::{
    adaptor::{
        claude::Utterance,
        transcript_page::{Cursor, Position},
    },
    session_content::{ContentEvent, journal},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{fs::File, path::Path};
use ts_rs::TS;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS activity_media(start INTEGER NOT NULL,item INTEGER NOT NULL,count INTEGER NOT NULL,PRIMARY KEY(start,item)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS activity_labels(start INTEGER NOT NULL,item INTEGER NOT NULL,presentation TEXT NOT NULL,PRIMARY KEY(start,item)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS activity_sources(start INTEGER PRIMARY KEY,end INTEGER NOT NULL,tools_only INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS activity_version(version INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS activity_groups(kind INTEGER NOT NULL,start INTEGER NOT NULL,item INTEGER NOT NULL,end INTEGER NOT NULL,closed_end INTEGER,PRIMARY KEY(kind,start,item)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS activity_calls(start INTEGER NOT NULL,item INTEGER NOT NULL,end INTEGER NOT NULL,scope INTEGER NOT NULL,id TEXT NOT NULL,gstart INTEGER NOT NULL,gitem INTEGER NOT NULL,sstart INTEGER NOT NULL,sitem INTEGER NOT NULL,PRIMARY KEY(start,item)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS activity_id ON activity_calls(id,start DESC,item DESC);
CREATE INDEX IF NOT EXISTS activity_group ON activity_calls(gstart,gitem,start,item);
CREATE INDEX IF NOT EXISTS activity_span ON activity_calls(sstart,sitem,start,item);
CREATE TABLE IF NOT EXISTS activity_records(start INTEGER NOT NULL,item INTEGER NOT NULL,end INTEGER NOT NULL,cstart INTEGER NOT NULL,citem INTEGER NOT NULL,title TEXT,kind TEXT,status TEXT,detail INTEGER NOT NULL,PRIMARY KEY(start,item)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS activity_call_records ON activity_records(cstart,citem,start,item);";
pub(super) const CLEAR: &str = "DELETE FROM activity_media;DELETE FROM activity_labels;DELETE FROM activity_sources;DELETE FROM activity_calls;DELETE FROM activity_groups;DELETE FROM activity_records;DELETE FROM activity_version;";
const PAGE: usize = 128;
// The latest content-bearing update wins; status-only updates leave it alone.
const MEDIA_SQL: &str = "COALESCE((SELECT m.count FROM activity_media m JOIN activity_records r ON r.start=m.start AND r.item=m.item WHERE r.cstart=c.start AND r.citem=c.item AND r.end<=?3 ORDER BY m.start DESC,m.item DESC LIMIT 1),0)";
fn public_media(block: &serde_json::Value) -> bool {
    if block["annotations"]["audience"]
        .as_array()
        .is_some_and(|roles| !roles.iter().any(|r| r == "user"))
    {
        return false;
    }
    let mime = block["mimeType"]
        .as_str()
        .or_else(|| block["resource"]["mimeType"].as_str())
        .unwrap_or("");
    matches!(block["type"].as_str(), Some("image" | "audio"))
        || mime.starts_with("image/")
        || mime.starts_with("audio/")
        || mime.starts_with("video/")
}
fn media_patch(body: &serde_json::Value) -> Option<usize> {
    let raw = &body["rawOutput"];
    let content = body["content"].as_array().map(|rows| {
        rows.iter()
            .filter_map(|b| b.get("content"))
            .filter(|b| public_media(b))
            .count()
    });
    if content.is_some_and(|n| n > 0) {
        return content;
    }
    if raw["type"] == "imageGeneration"
        && raw["result"].as_str().is_some_and(|data| !data.is_empty())
    {
        return Some(1);
    }
    if raw["type"] == "mcpToolCall" {
        if let Some(rows) = raw["result"]["content"].as_array() {
            return Some(rows.iter().filter(|b| public_media(b)).count());
        }
    }
    if body.get("content").is_some_and(|v| !v.is_null()) {
        return Some(content.unwrap_or(0));
    }
    None
}

#[derive(Clone, Debug, Serialize, Deserialize, TS, PartialEq, Eq)]
pub struct ToolPosition {
    #[ts(type = "number")]
    pub start: u64,
    #[ts(type = "number")]
    pub end: u64,
    pub item: usize,
}
impl ToolPosition {
    pub fn position(&self) -> Position {
        Position {
            start: self.start,
            end: self.end,
            item: self.item,
        }
    }
    fn valid(&self, limit: u64) -> bool {
        self.start < self.end && self.end <= limit && self.item as u64 <= self.end - self.start
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActivityQuery {
    Ranges {
        positions: Vec<ToolPosition>,
    },
    Locate {
        positions: Vec<ToolPosition>,
    },
    Tools {
        group: ToolPosition,
        contiguous: bool,
        #[serde(default)]
        #[ts(as = "Option<bool>", optional)]
        media_only: bool,
        #[serde(default)]
        backwards: bool,
        after: Option<ToolPosition>,
    },
    Records {
        call: ToolPosition,
        after: Option<ToolPosition>,
    },
}
impl ActivityQuery {
    pub fn validate(&self, limit: u64) -> std::result::Result<(), String> {
        let positions = match self {
            Self::Locate { positions } | Self::Ranges { positions } => {
                if positions.len() > PAGE {
                    return Err("too many activity positions".into());
                }
                positions.iter().collect::<Vec<_>>()
            }
            Self::Tools { group, after, .. } => {
                std::iter::once(group).chain(after.iter()).collect()
            }
            Self::Records { call, after } => std::iter::once(call).chain(after.iter()).collect(),
        };
        if positions.iter().any(|p| !p.valid(limit)) {
            return Err("invalid activity position".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, TS, PartialEq, Eq)]
pub struct ToolPresentation {
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locations: Option<Vec<String>>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location_lines: Option<std::collections::BTreeMap<String, u32>>,
    pub action: String,
    pub subject: Option<String>,
}
impl ToolPresentation {
    fn valid(&self) -> bool {
        matches!(
            self.action.as_str(),
            "read" | "listFiles" | "search" | "edit" | "imageView" | "imageGeneration" | "other"
        ) && self.name.as_ref().is_none_or(|s| s.chars().count() <= 240)
            && self.locations.as_ref().is_none_or(|rows| {
                rows.len() <= 16 && rows.iter().all(|s| s.chars().count() <= 1024)
            })
            && self.location_lines.as_ref().is_none_or(|lines| {
                lines.len() <= 16
                    && lines
                        .iter()
                        .all(|(path, line)| path.chars().count() <= 1024 && *line > 0)
            })
            && self
                .subject
                .as_ref()
                .is_none_or(|s| s.chars().count() <= 1024)
    }
}
fn presentation(body: &serde_json::Value) -> Option<ToolPresentation> {
    let raw = &body["rawOutput"];
    let name = body["name"].as_str().map(|s| s.chars().take(240).collect());
    let locations: Vec<String> = body["locations"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
        .filter_map(|p| p["path"].as_str().map(|s| s.chars().take(1024).collect()))
        .collect();
    let location_lines: std::collections::BTreeMap<String, u32> = body["locations"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
        .filter_map(|p| {
            Some((
                p["path"].as_str()?.chars().take(1024).collect(),
                u32::try_from(p["line"].as_u64()?)
                    .ok()
                    .filter(|line| *line > 0)?,
            ))
        })
        .collect();
    let vendor = (|| -> Option<(&str, Option<&str>)> {
        Some(match raw["type"].as_str()? {
            "commandExecution" => {
                let actions = raw["commandActions"].as_array()?;
                if actions.len() != 1 {
                    return None;
                }
                let a = &actions[0];
                let kind = a["type"].as_str()?;
                let subject = match kind {
                    "read" => a["name"].as_str().or(a["path"].as_str()),
                    "listFiles" => a["path"].as_str(),
                    "search" => a["query"].as_str().or(a["path"].as_str()),
                    _ => return None,
                };
                (kind, subject)
            }
            "fileChange" => (
                "edit",
                raw["changes"]
                    .as_array()
                    .filter(|a| a.len() == 1)
                    .and_then(|a| a[0]["path"].as_str()),
            ),
            "imageView" => ("imageView", raw["path"].as_str()),
            "imageGeneration" => ("imageGeneration", None),
            _ => return None,
        })
    })();
    let (action, subject) = match vendor {
        Some(fact) => fact,
        None if name.is_some() || !locations.is_empty() => ("other", None),
        None => return None,
    };
    Some(ToolPresentation {
        name,
        location_lines: (!location_lines.is_empty()).then_some(location_lines),
        locations: (!locations.is_empty()).then_some(locations),
        action: action.into(),
        subject: subject.map(|s| s.chars().take(1024).collect()),
    })
}
fn merge_presentation(
    prior: Option<&ToolPresentation>,
    body: &serde_json::Value,
) -> Option<ToolPresentation> {
    let next = presentation(body);
    let mut merged = prior.cloned().or_else(|| next.clone())?;
    if body["name"].as_str().is_some() {
        merged.name = next.as_ref().and_then(|p| p.name.clone());
    }
    if body["locations"].is_array() {
        merged.locations = next.as_ref().and_then(|p| p.locations.clone());
        merged.location_lines = next.as_ref().and_then(|p| p.location_lines.clone());
    }
    if matches!(
        body["rawOutput"]["type"].as_str(),
        Some("commandExecution" | "fileChange" | "imageView" | "imageGeneration")
    ) {
        merged.action = next
            .as_ref()
            .map_or_else(|| "other".into(), |p| p.action.clone());
        merged.subject = next.and_then(|p| p.subject);
    }
    Some(merged)
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
pub struct ToolPreview {
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation: Option<ToolPresentation>,
    pub id: String,
    pub title: String,
    pub kind: String,
    pub status: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
pub struct ToolGroup {
    #[ts(as = "Option<usize>", optional)]
    #[serde(default)]
    pub media_count: usize,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_revision: Option<ToolPosition>,
    pub latest: Option<ToolPreview>,
    pub position: ToolPosition,
    pub count: usize,
    pub closed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
pub struct ToolSummary {
    #[ts(as = "Option<usize>", optional)]
    #[serde(default)]
    pub media_count: usize,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_revision: Option<ToolPosition>,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presentation: Option<ToolPresentation>,
    pub position: ToolPosition,
    pub id: String,
    pub title: String,
    pub kind: String,
    pub status: String,
    pub detail: bool,
    pub group: ToolGroup,
    pub span: ToolGroup,
    /// The selected record can be an update whose original call is outside the window.
    pub selected: ToolPosition,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActivityState {
    Ready,
    Building,
    Unsupported,
    Reset,
}
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
pub struct ActivityRead {
    pub state: ActivityState,
    #[serde(serialize_with = "serialize_calls")]
    pub calls: Vec<ToolSummary>,
    pub records: Vec<ToolPosition>,
    pub handled: Vec<ToolPosition>,
    pub more: bool,
}

// Compact MessagePack structs are positional. Omitting a missing presentation
// shifts the call ID into its slot, including in group.latest and span.latest.
// Use named fields for these sparse trees on both the peer and resident hops.
// Serde still accepts legacy positional structs. Materialize just one bounded
// summary at a time and keep JSON, cursors and other frames unchanged.
fn serialize_calls<S: serde::Serializer>(
    calls: &[ToolSummary],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    if serializer.is_human_readable() {
        return calls.serialize(serializer);
    }
    let mut seq = serializer.serialize_seq(Some(calls.len()))?;
    for call in calls {
        let named = serde_json::to_value(call).map_err(serde::ser::Error::custom)?;
        seq.serialize_element(&named)?;
    }
    seq.end()
}

impl ActivityRead {
    pub fn state(state: ActivityState) -> Self {
        Self {
            state,
            calls: vec![],
            records: vec![],
            handled: vec![],
            more: false,
        }
    }
    pub fn validate(&self, limit: u64) -> std::result::Result<(), String> {
        if self.handled.len() > PAGE
            || self.calls.len() > PAGE
            || self.records.len() > PAGE
            || self.more && self.calls.is_empty() && self.records.is_empty()
        {
            return Err("invalid activity result count".into());
        }
        for call in &self.calls {
            if !call.position.valid(limit)
                || !call.selected.valid(limit)
                || !call.group.position.valid(limit)
                || !call.span.position.valid(limit)
                || call.id.len() > 1024
                || call.title.chars().count() > 240
                || call.kind.len() > 64
                || call.status.len() > 64
                || call.media_count as u64 > limit
                || call
                    .media_revision
                    .as_ref()
                    .is_some_and(|p| !p.valid(limit))
                || call.group.count == 0
                || call.span.count == 0
                || call.presentation.as_ref().is_some_and(|p| !p.valid())
            {
                return Err("invalid activity metadata".into());
            }
        }
        if self
            .records
            .iter()
            .chain(&self.handled)
            .any(|p| !p.valid(limit))
        {
            return Err("invalid activity record".into());
        }
        for group in self.calls.iter().flat_map(|call| [&call.group, &call.span]) {
            if group.latest.as_ref().is_some_and(|p| {
                p.presentation.as_ref().is_some_and(|p| !p.valid())
                    || p.id.len() > 1024
                    || p.title.chars().count() > 240
                    || p.kind.len() > 64
                    || p.status.len() > 64
            }) {
                return Err("invalid activity preview".into());
            }
        }
        if self.state != ActivityState::Ready
            && (!self.calls.is_empty()
                || !self.records.is_empty()
                || !self.handled.is_empty()
                || self.more)
        {
            return Err("activity state contains records".into());
        }
        Ok(())
    }
    pub fn validate_for(
        &self,
        query: &ActivityQuery,
        limit: u64,
    ) -> std::result::Result<(), String> {
        self.validate(limit)?;
        let valid = match query {
            ActivityQuery::Locate { positions } => {
                self.records.is_empty()
                    && self.handled.is_empty()
                    && !self.more
                    && self
                        .calls
                        .iter()
                        .all(|call| positions.contains(&call.selected))
            }
            ActivityQuery::Ranges { positions } => {
                self.records.is_empty()
                    && self.handled.iter().all(|range| {
                        positions
                            .iter()
                            .any(|p| range.start <= p.start && range.end >= p.end)
                    })
                    && self.calls.iter().all(|call| {
                        self.handled.iter().any(|range| {
                            call.selected.start >= range.start && call.selected.end <= range.end
                        })
                    })
            }
            ActivityQuery::Tools {
                group,
                contiguous,
                after,
                backwards,
                media_only,
            } => {
                self.records.is_empty()
                    && self.handled.is_empty()
                    && self.calls.iter().all(|call| {
                        let selected = if *contiguous { &call.span } else { &call.group };
                        selected.position == *group
                            && (!*media_only || call.media_count > 0)
                            && after.as_ref().is_none_or(|p| {
                                if *backwards {
                                    (call.position.start, call.position.item) < (p.start, p.item)
                                } else {
                                    (call.position.start, call.position.item) > (p.start, p.item)
                                }
                            })
                    })
            }
            ActivityQuery::Records { call, after } => {
                self.calls.is_empty()
                    && self.handled.is_empty()
                    && self.records.iter().all(|p| {
                        (p.start, p.item) >= (call.start, call.item)
                            && after
                                .as_ref()
                                .is_none_or(|a| (p.start, p.item) > (a.start, a.item))
                    })
            }
        };
        if !valid {
            return Err("activity result does not match request".into());
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Context {
    scope: u64,
    group: Option<ToolPosition>,
    span: Option<ToolPosition>,
    pub(super) limited: bool,
}
impl Context {
    fn close(&mut self, db: &Connection, end: u64, all: bool) -> Result<()> {
        if let Some(p) = self.span.take() {
            db.execute("UPDATE activity_groups SET closed_end=COALESCE(closed_end,?1) WHERE kind=1 AND start=?2 AND item=?3",params![end,p.start,p.item])?;
        }
        if all {
            if let Some(p) = self.group.take() {
                db.execute("UPDATE activity_groups SET closed_end=COALESCE(closed_end,?1) WHERE kind=0 AND start=?2 AND item=?3",params![end,p.start,p.item])?;
            }
        }
        Ok(())
    }
    pub(super) fn barrier(&mut self, db: &Connection, end: u64, all: bool) -> Result<()> {
        self.close(db, end, all)
    }
    pub(super) fn event(
        &mut self,
        db: &Connection,
        start: u64,
        end: u64,
        item: usize,
        event: &ContentEvent,
    ) -> Result<()> {
        if self.limited {
            return Ok(());
        }
        let native;
        let body = match event {
            ContentEvent::Update { update, .. } => &update["update"],
            ContentEvent::Native(Utterance::Tool(v)) => {
                native = crate::replayed_update(Utterance::Tool(v.clone()))
                    .map(serde_json::to_value)
                    .transpose()?;
                native.as_ref().unwrap_or(&serde_json::Value::Null)
            }
            ContentEvent::Native(Utterance::ToolDone(v)) => {
                native = crate::replayed_update(Utterance::ToolDone(v.clone()))
                    .map(serde_json::to_value)
                    .transpose()?;
                native.as_ref().unwrap_or(&serde_json::Value::Null)
            }
            ContentEvent::Native(Utterance::User(_) | Utterance::Content { user: true, .. }) => {
                self.close(db, end, true)?;
                self.scope = start;
                return Ok(());
            }
            ContentEvent::Native(Utterance::Agent(t)) => {
                if !t.trim().is_empty() {
                    self.close(db, end, true)?
                }
                return Ok(());
            }
            ContentEvent::Native(Utterance::Content { user: false, block })
                if block["type"] == "text"
                    && block["_meta"]["io.khor.message"]["kind"] != "reasoning_summary" =>
            {
                self.close(db, end, true)?;
                return Ok(());
            }
            ContentEvent::Native(_) => {
                self.close(db, end, false)?;
                return Ok(());
            }
            ContentEvent::Turn { .. } | ContentEvent::CaptureGap { .. } => {
                self.close(db, end, true)?;
                self.scope = end;
                return Ok(());
            }
            _ => return Ok(()),
        };
        let role = body["sessionUpdate"].as_str().unwrap_or("");
        if !matches!(role, "tool_call" | "tool_call_update") {
            match role {
                "user_message_chunk" => {
                    self.close(db, end, true)?;
                    self.scope = start;
                }
                "agent_message_chunk"
                    if body["content"]["text"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty()) =>
                {
                    self.close(db, end, true)?
                }
                "agent_thought_chunk" | "plan" => self.close(db, end, false)?,
                _ => {}
            }
            return Ok(());
        }
        let Some(id) = body["toolCallId"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 1024)
        else {
            self.limited = true;
            return Ok(());
        };
        let prior: Option<(u64, usize)> = if role == "tool_call" {
            db.query_row("SELECT start,item FROM activity_calls WHERE id=?1 AND scope=?2 ORDER BY start DESC,item DESC LIMIT 1",params![id,self.scope],|r|Ok((r.get(0)?,r.get(1)?))).optional()?
        } else {
            db.query_row("SELECT start,item FROM activity_calls WHERE id=?1 ORDER BY start DESC,item DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?))).optional()?
        };
        let (origin, ordinal) = if let Some(p) = prior {
            p
        } else {
            let p = ToolPosition { start, end, item };
            let group = self.group.get_or_insert_with(|| p.clone());
            let span = self.span.get_or_insert_with(|| p.clone());
            for (kind, key) in [(0, &*group), (1, &*span)] {
                db.execute("INSERT OR IGNORE INTO activity_groups(kind,start,item,end) VALUES(?1,?2,?3,?4)",params![kind,key.start,key.item,key.end])?;
            }
            db.execute(
                "INSERT INTO activity_calls VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    start,
                    item,
                    end,
                    self.scope,
                    id,
                    group.start,
                    group.item,
                    span.start,
                    span.item
                ],
            )?;
            (start, item)
        };
        let short = |name: &str, limit: usize| {
            body.get(name)
                .and_then(|v| v.as_str())
                .map(|s| s.chars().take(limit).collect::<String>())
        };
        let prior = read_presentation(db, origin, ordinal, end)?;
        if let Some(fact) = merge_presentation(prior.as_ref(), body) {
            if prior.as_ref() != Some(&fact) {
                db.execute(
                    "INSERT INTO activity_labels VALUES(?1,?2,?3)",
                    params![start, item, serde_json::to_string(&fact)?],
                )?;
            }
        }
        if let Some(count) = media_patch(body) {
            db.execute(
                "INSERT INTO activity_media VALUES(?1,?2,?3)",
                params![start, item, count],
            )?;
        }
        let detail = body.get("rawInput").is_some_and(|v| !v.is_null())
            || body.get("rawOutput").is_some_and(|v| !v.is_null())
            || body["content"].as_array().is_some_and(|v| !v.is_empty());
        db.execute(
            "INSERT INTO activity_records VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                start,
                item,
                end,
                origin,
                ordinal,
                short("title", 240),
                short("kind", 32),
                short("status", 32),
                detail
            ],
        )?;
        Ok(())
    }
}

pub(super) fn record(db: &Connection, start: u64, end: u64, events: &[ContentEvent]) -> Result<()> {
    let tools_only = !events.is_empty()
        && events.iter().all(|event| match event {
            ContentEvent::Native(Utterance::Tool(_) | Utterance::ToolDone(_)) => true,
            ContentEvent::Update { update, .. } => matches!(
                update["update"]["sessionUpdate"].as_str(),
                Some("tool_call" | "tool_call_update")
            ),
            _ => false,
        });
    // A validated, complete control notification has no transcript body.
    // Mark its physical range handled with zero tools so large command and
    // config inventories never enter the bounded message preview decoder.
    // Unknown, mixed and malformed records still go through the normal reader.
    let control_only = end - start > crate::adaptor::transcript_window::INLINE_RECORD_BYTES as u64
        && match events {
            [ContentEvent::Update { update, .. }] => journal::is_control_update(update),
            [ContentEvent::LiveOnlyNotice] => true,
            _ => false,
        };
    if tools_only || control_only {
        db.execute(
            "INSERT INTO activity_sources VALUES(?1,?2,?3)",
            params![start, end, tools_only],
        )?;
    }
    Ok(())
}
fn read_presentation(
    db: &Connection,
    start: u64,
    item: usize,
    limit: u64,
) -> Result<Option<ToolPresentation>> {
    let text:Option<String>=db.query_row("SELECT l.presentation FROM activity_labels l JOIN activity_records r ON r.start=l.start AND r.item=l.item WHERE r.cstart=?1 AND r.citem=?2 AND r.end<=?3 ORDER BY l.start DESC,l.item DESC LIMIT 1",params![start,item,limit],|r|r.get(0)).optional()?;
    text.map(|text| serde_json::from_str(&text).map_err(Into::into))
        .transpose()
}
fn media_revision(
    db: &Connection,
    start: u64,
    item: usize,
    contiguous: Option<bool>,
    limit: u64,
) -> Result<Option<ToolPosition>> {
    let condition = match contiguous {
        Some(true) => "c.sstart=?1 AND c.sitem=?2",
        Some(false) => "c.gstart=?1 AND c.gitem=?2",
        None => "c.start=?1 AND c.item=?2",
    };
    Ok(db.query_row(&format!("SELECT m.start,r.end,m.item FROM activity_media m JOIN activity_records r ON r.start=m.start AND r.item=m.item JOIN activity_calls c ON c.start=r.cstart AND c.item=r.citem WHERE {condition} AND m.count>0 AND r.end<=?3 ORDER BY m.start DESC,m.item DESC LIMIT 1"),params![start,item,limit],|r|Ok(ToolPosition{start:r.get(0)?,end:r.get(1)?,item:r.get(2)?})).optional()?)
}
fn preview(db: &Connection, start: u64, item: usize, limit: u64) -> Result<ToolPreview> {
    let id: String = db.query_row(
        "SELECT id FROM activity_calls WHERE start=?1 AND item=?2",
        params![start, item],
        |r| r.get(0),
    )?;
    let field = |name: &str| -> Result<Option<String>> {
        Ok(db.query_row(&format!("SELECT {name} FROM activity_records WHERE cstart=?1 AND citem=?2 AND end<=?3 AND {name} IS NOT NULL ORDER BY start DESC,item DESC LIMIT 1"),params![start,item,limit],|r|r.get(0)).optional()?)
    };
    Ok(ToolPreview {
        presentation: read_presentation(db, start, item, limit)?,
        title: field("title")?.unwrap_or_else(|| id.clone()),
        id,
        kind: field("kind")?.unwrap_or_else(|| "other".into()),
        status: field("status")?.unwrap_or_else(|| "pending".into()),
    })
}
fn group(
    db: &Connection,
    start: u64,
    item: usize,
    contiguous: bool,
    limit: u64,
) -> Result<ToolGroup> {
    let (gstart, gitem) = if contiguous {
        ("sstart", "sitem")
    } else {
        ("gstart", "gitem")
    };
    let count = db.query_row(
        &format!(
            "SELECT COUNT(*) FROM activity_calls WHERE {gstart}=?1 AND {gitem}=?2 AND end<=?3"
        ),
        params![start, item, limit],
        |r| r.get(0),
    )?;
    let (end, closed) = db.query_row(
        "SELECT end,closed_end FROM activity_groups WHERE kind=?1 AND start=?2 AND item=?3",
        params![i64::from(contiguous), start, item],
        |r| Ok((r.get(0)?, r.get::<_, Option<u64>>(1)?)),
    )?;
    let latest=db.query_row(&format!("SELECT start,item FROM activity_calls WHERE {gstart}=?1 AND {gitem}=?2 AND end<=?3 ORDER BY start DESC,item DESC LIMIT 1"),params![start,item,limit],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,usize>(1)?))).optional()?.map(|(s,i)|preview(db,s,i,limit)).transpose()?;
    let media_count=db.query_row(&format!("SELECT COALESCE(SUM({MEDIA_SQL}),0) FROM activity_calls c WHERE {gstart}=?1 AND {gitem}=?2 AND c.end<=?3"),params![start,item,limit],|r|r.get(0))?;
    Ok(ToolGroup {
        media_revision: media_revision(db, start, item, Some(contiguous), limit)?,
        media_count,
        latest,
        position: ToolPosition { start, end, item },
        count,
        closed: closed.is_some_and(|v| v <= limit),
    })
}
fn call(
    db: &Connection,
    start: u64,
    item: usize,
    limit: u64,
    selected: Option<ToolPosition>,
) -> Result<ToolSummary> {
    let (end,id,gs,gi,ss,si):(u64,String,u64,usize,u64,usize)=db.query_row("SELECT end,id,gstart,gitem,sstart,sitem FROM activity_calls WHERE start=?1 AND item=?2 AND end<=?3",params![start,item,limit],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)))?;
    let field = |name: &str| -> Result<Option<String>> {
        Ok(db.query_row(&format!("SELECT {name} FROM activity_records WHERE cstart=?1 AND citem=?2 AND end<=?3 AND {name} IS NOT NULL ORDER BY start DESC,item DESC LIMIT 1"),params![start,item,limit],|r|r.get(0)).optional()?)
    };
    let detail=db.query_row("SELECT COALESCE(MAX(detail),0) FROM activity_records WHERE cstart=?1 AND citem=?2 AND end<=?3",params![start,item,limit],|r|r.get(0))?;
    let position = ToolPosition { start, end, item };
    let media_count = db.query_row(
        &format!("SELECT {MEDIA_SQL} FROM activity_calls c WHERE c.start=?1 AND c.item=?2"),
        params![start, item, limit],
        |r| r.get(0),
    )?;
    Ok(ToolSummary {
        media_revision: media_revision(db, start, item, None, limit)?,
        media_count,
        presentation: read_presentation(db, start, item, limit)?,
        selected: selected.unwrap_or_else(|| position.clone()),
        position,
        title: field("title")?.unwrap_or_else(|| id.clone()),
        id,
        kind: field("kind")?.unwrap_or_else(|| "other".into()),
        status: field("status")?.unwrap_or_else(|| "pending".into()),
        detail,
        group: group(db, gs, gi, false, limit)?,
        span: group(db, ss, si, true, limit)?,
    })
}
fn select(db: &Connection, query: &ActivityQuery, limit: u64) -> Result<ActivityRead> {
    let mut out = ActivityRead::state(ActivityState::Ready);
    match query {
        ActivityQuery::Ranges { positions } => {
            let mut seen = std::collections::HashSet::new();
            let mut q = db.prepare(
                "SELECT start,end FROM activity_sources WHERE start<=?1 AND end>=?2 AND end<=?3 AND tools_only IN (0,1) ORDER BY start DESC LIMIT 1",
            )?;
            for p in positions {
                if let Some((start, end)) = q
                    .query_row(params![p.start, p.end, limit], |r| {
                        Ok((r.get::<_, u64>(0)?, r.get::<_, u64>(1)?))
                    })
                    .optional()?
                {
                    out.handled.push(ToolPosition {
                        start,
                        end,
                        item: 0,
                    });
                    let mut q=db.prepare("SELECT start,end,item,cstart,citem FROM activity_records WHERE start=?1 AND end=?2 ORDER BY item LIMIT ?3")?;
                    let rows = q
                        .query_map(params![start, end, PAGE + 1], |r| {
                            Ok((
                                r.get::<_, u64>(0)?,
                                r.get::<_, u64>(1)?,
                                r.get::<_, usize>(2)?,
                                r.get::<_, u64>(3)?,
                                r.get::<_, usize>(4)?,
                            ))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    for (s, e, i, cs, ci) in rows {
                        if out.calls.len() == PAGE {
                            out.more = true;
                            break;
                        }
                        if seen.insert((cs, ci)) {
                            out.calls.push(call(
                                db,
                                cs,
                                ci,
                                limit,
                                Some(ToolPosition {
                                    start: s,
                                    end: e,
                                    item: i,
                                }),
                            )?)
                        }
                    }
                }
            }
        }
        ActivityQuery::Locate { positions } => {
            for p in positions {
                if let Some((start,item))=db.query_row("SELECT cstart,citem FROM activity_records WHERE start=?1 AND item=?2 AND end=?3 AND end<=?4",params![p.start,p.item,p.end,limit],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,usize>(1)?))).optional()?{out.calls.push(call(db,start,item,limit,Some(p.clone()))?);}
            }
        }
        ActivityQuery::Tools {
            group,
            contiguous,
            backwards,
            media_only,
            after,
        } => {
            let (gs, gi) = if *contiguous {
                ("sstart", "sitem")
            } else {
                ("gstart", "gitem")
            };
            let after = after.as_ref().map_or(
                if *backwards {
                    (limit, i64::MAX)
                } else {
                    (0, -1i64)
                },
                |p| (p.start, p.item as i64),
            );
            let (compare, order) = if *backwards {
                ("<", "DESC")
            } else {
                (">", "ASC")
            };
            let mut q=db.prepare(&format!("SELECT c.start,c.item FROM activity_calls c WHERE {gs}=?1 AND {gi}=?2 AND c.end<=?3 AND (c.start,c.item){compare}(?4,?5) AND (?7=0 OR {MEDIA_SQL}>0) ORDER BY c.start {order},c.item {order} LIMIT ?6"))?;
            let rows = q
                .query_map(
                    params![
                        group.start,
                        group.item,
                        limit,
                        after.0,
                        after.1,
                        PAGE + 1,
                        media_only
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?
                .collect::<rusqlite::Result<Vec<(u64, usize)>>>()?;
            out.more = rows.len() > PAGE;
            let mut rows: Vec<_> = rows.into_iter().take(PAGE).collect();
            if *backwards {
                rows.reverse();
            }
            for (start, item) in rows {
                out.calls.push(call(db, start, item, limit, None)?);
            }
        }
        ActivityQuery::Records { call, after } => {
            let after = after
                .as_ref()
                .map_or((0, -1i64), |p| (p.start, p.item as i64));
            let mut q=db.prepare("SELECT start,end,item FROM activity_records WHERE cstart=?1 AND citem=?2 AND end<=?3 AND (start,item)>(?4,?5) ORDER BY start,item LIMIT ?6")?;
            out.records = q
                .query_map(
                    params![call.start, call.item, limit, after.0, after.1, PAGE + 1],
                    |r| {
                        Ok(ToolPosition {
                            start: r.get(0)?,
                            end: r.get(1)?,
                            item: r.get(2)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?;
            out.more = out.records.len() > PAGE;
            out.records.truncate(PAGE);
        }
    }
    Ok(out)
}
pub(crate) fn read(
    root: &Path,
    source: &str,
    mut file: File,
    parse: Parser,
    acp: bool,
    cursor: &Cursor,
    query: &ActivityQuery,
    cancelled: &impl Fn() -> bool,
) -> std::result::Result<ActivityRead, String> {
    query.validate(cursor.source_bytes())?;
    let state = super::read(
        root,
        source,
        file.try_clone().map_err(|e| e.to_string())?,
        parse,
        acp,
        cursor,
        cancelled,
    )?;
    let state = match state {
        super::Directory::Building => Some(ActivityState::Building),
        super::Directory::Unsupported => Some(ActivityState::Unsupported),
        super::Directory::Reset => Some(ActivityState::Reset),
        _ => None,
    };
    if let Some(state) = state {
        return Ok(ActivityRead::state(state));
    }
    let result = (|| -> Result<ActivityRead> {
        let path = message_store::projection_path(root, source, acp)?;
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_millis(20))?;
        let tx = conn.transaction()?;
        let version = crate::adaptor::transcript_page::FileVersion::of(&file)?;
        if version.changed(cursor) {
            return Ok(ActivityRead::state(ActivityState::Reset));
        }
        let Some(cp) = super::checkpoint(&tx, &mut file, &version)? else {
            return Ok(ActivityRead::state(ActivityState::Reset));
        };
        if cp.observed < cursor.source_bytes() {
            return Ok(ActivityRead::state(ActivityState::Building));
        }
        let context: super::scan::Context = serde_json::from_str(&cp.context)?;
        if context.activity.limited {
            return Ok(ActivityRead::state(ActivityState::Unsupported));
        }
        let result = select(&tx, query, cursor.source_bytes())?;
        result.validate_for(query, cursor.source_bytes())?;
        Ok(result)
    })();
    if cancelled() {
        return Err("history request cancelled".into());
    }
    match result {
        Ok(read) => Ok(read),
        Err(error) => super::cache_failure(error).map(|state| {
            ActivityRead::state(match state {
                super::Directory::Building => ActivityState::Building,
                _ => ActivityState::Unsupported,
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs::OpenOptions, io::Write};
    fn append(path: &Path, mut body: serde_json::Value) -> ToolPosition {
        // ACP requires a title on each initial tool call.
        if body["sessionUpdate"] == "tool_call" && body.get("title").is_none() {
            body["title"] = json!("Tool");
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        let start = file.metadata().unwrap().len();
        writeln!(
            file,
            "{}",
            json!({"kind":"update","notification":{"sessionId":"sample","update":body}})
        )
        .unwrap();
        ToolPosition {
            start,
            end: file.metadata().unwrap().len(),
            item: 0,
        }
    }
    fn snapshot(path: &Path) -> Cursor {
        crate::adaptor::transcript_page::FileVersion::of(&File::open(path).unwrap())
            .unwrap()
            .end_cursor("sample")
    }
    fn read_at(root: &Path, path: &Path, cursor: &Cursor, query: ActivityQuery) -> ActivityRead {
        let result = read(
            root,
            "sample",
            File::open(path).unwrap(),
            crate::session_content::journal::parse_record,
            true,
            cursor,
            &query,
            &|| false,
        )
        .unwrap();
        assert_eq!(result.state, ActivityState::Ready);
        result
    }

    #[test]
    fn large_startup_controls_are_handled_without_hiding_message_bodies() {
        let command = json!({"name":"test","description":"d".repeat(600)});
        let commands = json!({
            "sessionUpdate":"available_commands_update","availableCommands":vec![command; 150]
        });
        let config = json!({
            "sessionUpdate":"config_option_update","configOptions":[],
            "_meta":{"details":vec!["m".repeat(600); 150]}
        });
        let message = json!({
            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"t".repeat(80000)}
        });
        let unknown = json!({"sessionUpdate":"unknown_update","body":"x".repeat(80000)});
        let malformed = json!({
            "sessionUpdate":"available_commands_update","availableCommands":"x".repeat(80000)
        });
        let partial = json!({
            "sessionUpdate":"config_option_update","configOptions":[{"invalid":"x".repeat(80000)}]
        });
        for (body, handled) in [
            (commands, true),
            (config, true),
            (message, false),
            (unknown, false),
            (malformed, false),
            (partial, false),
        ] {
            // Each file exceeds the inline limit but fits a synchronous index build.
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history");
            let position = append(&path, body);
            assert!(position.end > 64 * 1024 && position.end <= 128 * 1024);
            let result = read_at(
                dir.path(),
                &path,
                &snapshot(&path),
                ActivityQuery::Ranges {
                    positions: vec![position.clone()],
                },
            );
            assert!(result.calls.is_empty());
            assert_eq!(
                result.handled,
                if handled { vec![position] } else { vec![] }
            );
        }
    }

    #[test]
    fn public_media_has_a_separate_complete_directory_and_snapshot_bound_clears() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let first = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"plain"}),
        );
        let image = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"image","content":[{"type":"content","content":{"type":"image","mimeType":"image/png","data":"aGVsbG8="}}]}),
        );
        append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"image","status":"completed"}),
        );
        append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"internal","content":[{"type":"content","content":{"type":"image","mimeType":"image/png","data":"aGVsbG8=","annotations":{"audience":["assistant"]}}}]}),
        );
        let before = snapshot(&path);
        let directory = read_at(
            dir.path(),
            &path,
            &before,
            ActivityQuery::Tools {
                group: first.clone(),
                contiguous: false,
                media_only: true,
                backwards: false,
                after: None,
            },
        );
        assert_eq!(directory.calls.len(), 1);
        assert_eq!(directory.calls[0].position, image);
        assert_eq!(directory.calls[0].media_count, 1);
        assert_eq!(directory.calls[0].group.count, 3);
        assert_eq!(directory.calls[0].group.media_count, 1);
        append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"image","content":[]}),
        );
        let now = snapshot(&path);
        assert!(
            read_at(
                dir.path(),
                &path,
                &now,
                ActivityQuery::Tools {
                    group: first.clone(),
                    contiguous: false,
                    media_only: true,
                    backwards: false,
                    after: None
                }
            )
            .calls
            .is_empty()
        );
        let frozen = read_at(
            dir.path(),
            &path,
            &before,
            ActivityQuery::Locate {
                positions: vec![image],
            },
        );
        assert_eq!(frozen.calls[0].media_count, 1);
        assert_eq!(
            media_patch(
                &json!({"content":[],"rawOutput":{"type":"imageGeneration","result":"aGVsbG8="}})
            ),
            Some(1)
        );
        assert_eq!(
            media_patch(
                &json!({"content":[{"type":"content","content":{"type":"resource","resource":{"uri":"resource://clip","mimeType":"video/mp4","blob":"aGVsbG8="}}}]})
            ),
            Some(1)
        );
    }
    #[test]
    fn partial_loaded_calls_know_full_count_and_old_snapshots_do_not_leak_future_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let mut calls = vec![];
        for i in 0..2 {
            calls.push(append(&path,json!({"sessionUpdate":"tool_call","toolCallId":format!("call-{i}"),"title":format!("Tool {i}"),"rawInput":{"command":"secret payload"}})));
        }
        let old = snapshot(&path);
        for i in 2..9 {
            calls.push(append(&path,json!({"sessionUpdate":"tool_call","toolCallId":format!("call-{i}"),"title":format!("Tool {i}")})));
        }
        append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"call-0","status":"completed","rawOutput":"x".repeat(70000)}),
        );
        append(
            &path,
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done"}}),
        );
        let now = snapshot(&path);
        let result = read_at(
            dir.path(),
            &path,
            &now,
            ActivityQuery::Locate {
                positions: calls[..2].to_vec(),
            },
        );
        assert_eq!(result.calls.len(), 2);
        assert!(
            result
                .calls
                .iter()
                .all(|c| c.group.count == 9 && c.span.count == 9 && c.group.closed)
        );
        assert_eq!(result.calls[0].status, "completed");
        assert!(result.calls[0].detail);
        assert!(
            !serde_json::to_string(&result)
                .unwrap()
                .contains("secret payload")
        );
        assert!(serde_json::to_vec(&result).unwrap().len() < 4096);
        let previous = read_at(
            dir.path(),
            &path,
            &old,
            ActivityQuery::Locate {
                positions: calls[..2].to_vec(),
            },
        );
        assert!(
            previous
                .calls
                .iter()
                .all(|c| c.group.count == 2 && !c.group.closed)
        );
        assert_eq!(previous.calls[0].status, "pending");
    }
    #[test]
    fn group_directory_and_detail_record_positions_page_independently() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let mut positions = vec![];
        for i in 0..260 {
            positions.push(append(
                &path,
                json!({"sessionUpdate":"tool_call","toolCallId":format!("call-{i}")}),
            ));
        }
        for _ in 0..130 {
            append(
                &path,
                json!({"sessionUpdate":"tool_call_update","toolCallId":"call-0","status":"in_progress"}),
            );
        }
        let cursor = snapshot(&path);
        // Larger sources build in the same bounded background scanner as turns.
        for _ in 0..200 {
            let r = read(
                dir.path(),
                "sample",
                File::open(&path).unwrap(),
                crate::session_content::journal::parse_record,
                true,
                &cursor,
                &ActivityQuery::Locate {
                    positions: positions[..1].to_vec(),
                },
                &|| false,
            )
            .unwrap();
            if r.state == ActivityState::Ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let group = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Locate {
                positions: positions[..1].to_vec(),
            },
        )
        .calls
        .remove(0)
        .group;
        assert_eq!(group.count, 260);
        let first = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Tools {
                group: group.position.clone(),
                contiguous: false,
                media_only: false,
                backwards: false,
                after: None,
            },
        );
        assert_eq!(first.calls.len(), 128);
        assert!(first.more);
        let second = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Tools {
                group: group.position.clone(),
                contiguous: false,
                media_only: false,
                backwards: false,
                after: Some(first.calls.last().unwrap().position.clone()),
            },
        );
        assert_eq!(second.calls.len(), 128);
        assert!(second.more);
        let backwards = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Tools {
                group: group.position.clone(),
                contiguous: false,
                media_only: false,
                backwards: true,
                after: Some(second.calls[0].position.clone()),
            },
        );
        assert_eq!(backwards.calls.len(), 128);
        assert!(!backwards.more);
        assert_eq!(backwards.calls[0].position, positions[0]);
        assert_eq!(backwards.calls[127].position, positions[127]);
        let records = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Records {
                call: positions[0].clone(),
                after: None,
            },
        );
        assert_eq!(records.records.len(), 128);
        assert!(records.more);
        let tail = read_at(
            dir.path(),
            &path,
            &cursor,
            ActivityQuery::Records {
                call: positions[0].clone(),
                after: records.records.last().cloned(),
            },
        );
        assert_eq!(tail.records.len(), 3);
        assert!(!tail.more);
    }
    #[test]
    fn duplicate_updates_reused_ids_and_thought_boundaries_have_real_membership() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let a = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"same"}),
        );
        append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"same","status":"in_progress"}),
        );
        append(
            &path,
            json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Thinking"}}),
        );
        let b = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"other"}),
        );
        append(
            &path,
            json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"Next"}}),
        );
        let c = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"same"}),
        );
        let late = append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"other","status":"completed"}),
        );
        let result = read_at(
            dir.path(),
            &path,
            &snapshot(&path),
            ActivityQuery::Locate {
                positions: vec![a, b, c, late],
            },
        );
        assert_eq!(result.calls[0].group.count, 2);
        assert_eq!(result.calls[0].span.count, 1);
        assert_eq!(result.calls[1].span.count, 1);
        assert_eq!(result.calls[2].group.count, 1);
        assert_eq!(result.calls[1].position, result.calls[3].position);
        assert_eq!(result.calls[3].status, "completed");
    }
    #[test]
    fn collapsed_labels_preserve_explicit_source_actions_without_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let a = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"a","title":"exec","rawOutput":{"type":"commandExecution","commandActions":[{"type":"read","name":"README.md"}],"aggregatedOutput":"secret"}}),
        );
        let b = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"b","title":"fileChange","rawOutput":{"type":"fileChange","changes":[{"path":"/work/file","diff":"secret patch"}]}}),
        );
        let c = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"c","title":"imageGeneration","rawOutput":{"type":"imageGeneration","result":"secret pixels"}}),
        );
        let read = read_at(
            dir.path(),
            &path,
            &snapshot(&path),
            ActivityQuery::Locate {
                positions: vec![a, b, c],
            },
        );
        assert_eq!(read.calls[0].presentation.as_ref().unwrap().action, "read");
        assert_eq!(
            read.calls[0]
                .presentation
                .as_ref()
                .unwrap()
                .subject
                .as_deref(),
            Some("README.md")
        );
        assert_eq!(read.calls[1].presentation.as_ref().unwrap().action, "edit");
        assert_eq!(
            read.calls[2]
                .group
                .latest
                .as_ref()
                .unwrap()
                .presentation
                .as_ref()
                .unwrap()
                .action,
            "imageGeneration"
        );
        assert!(!serde_json::to_string(&read).unwrap().contains("secret"));
        assert!(presentation(&json!({"rawOutput":{"type":"commandExecution","commandActions":[{"type":"read"},{"type":"unknown"}]}})).is_none());
    }
    #[test]
    fn any_acp_agent_preserves_programmatic_name_and_locations_in_summaries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let position = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"any-agent","title":"Read configuration","name":"read_file","kind":"read","locations":[{"path":"/work/config.json","line":12}]}),
        );
        let read = read_at(
            dir.path(),
            &path,
            &snapshot(&path),
            ActivityQuery::Locate {
                positions: vec![position],
            },
        );
        let fact = read.calls[0].presentation.as_ref().unwrap();
        assert_eq!(fact.name.as_deref(), Some("read_file"));
        assert_eq!(
            fact.location_lines
                .as_ref()
                .unwrap()
                .get("/work/config.json"),
            Some(&12)
        );
        assert_eq!(
            fact.locations.as_ref().unwrap(),
            &vec!["/work/config.json".to_string()]
        );
        assert_eq!(read.calls[0].title, "Read configuration");
        append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"any-agent","locations":[]}),
        );
        append(
            &path,
            json!({"sessionUpdate":"tool_call_update","toolCallId":"any-agent","status":"completed"}),
        );
        let refreshed = read_at(
            dir.path(),
            &path,
            &snapshot(&path),
            ActivityQuery::Locate {
                positions: vec![read.calls[0].position.clone()],
            },
        );
        let fact = refreshed.calls[0].presentation.as_ref().unwrap();
        assert_eq!(fact.name.as_deref(), Some("read_file"));
        assert!(
            fact.location_lines.is_none(),
            "Location lines clear with their locations"
        );
        assert!(
            fact.locations.is_none(),
            "Explicit clears survive an unrelated status patch"
        );
    }
    #[test]
    fn compact_payloads_do_not_merge_distinct_escaped_opaque_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let a = format!("{}a", "\0".repeat(1023));
        let b = format!("{}b", "\0".repeat(1023));
        let first = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":a,"title":"A","rawOutput":"x".repeat(70000)}),
        );
        let second = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":b,"title":"B"}),
        );
        let result = read_at(
            dir.path(),
            &path,
            &snapshot(&path),
            ActivityQuery::Locate {
                positions: vec![first, second],
            },
        );
        assert_eq!(result.calls.len(), 2);
        assert_ne!(result.calls[0].id, result.calls[1].id);
        assert!(result.calls.iter().all(|c| c.group.count == 2));
    }
    #[test]
    fn native_codex_and_claude_share_metadata_without_loading_tool_bodies() {
        use crate::session_content::Provider;
        for (provider, rows) in [
            (
                Provider::Codex,
                vec![
                    json!({"type":"response_item","payload":{"type":"function_call","call_id":"native","name":"shell","arguments":"{\"command\":\"ls\"}"}}),
                    json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"native","output":"private output"}}),
                ],
            ),
            (
                Provider::Claude,
                vec![
                    json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Checking"},{"type":"tool_use","id":"native","name":"Bash","input":{"command":"ls"}}]}}),
                    json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"native","content":"private output","is_error":false}]}}),
                ],
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("history");
            let parse = provider.content_parser();
            let mut positions = vec![];
            for row in rows {
                let line = row.to_string();
                let mut f = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .unwrap();
                let start = f.metadata().unwrap().len();
                writeln!(f, "{line}").unwrap();
                let end = f.metadata().unwrap().len();
                for (item, event) in parse(&line).iter().enumerate() {
                    if matches!(
                        event,
                        ContentEvent::Native(Utterance::Tool(_) | Utterance::ToolDone(_))
                    ) {
                        positions.push(ToolPosition { start, end, item });
                    }
                }
            }
            assert_eq!(positions.len(), 2);
            let cursor = snapshot(&path);
            let read = read(
                dir.path(),
                "sample",
                File::open(&path).unwrap(),
                parse,
                false,
                &cursor,
                &ActivityQuery::Locate {
                    positions: positions.clone(),
                },
                &|| false,
            )
            .unwrap();
            assert_eq!(read.state, ActivityState::Ready);
            assert_eq!(read.calls.len(), 2);
            assert!(
                read.calls
                    .iter()
                    .all(|call| call.group.count == 1 && call.status == "completed")
            );
            assert_eq!(read.calls[0].position, read.calls[1].position);
            assert!(
                !serde_json::to_string(&read)
                    .unwrap()
                    .contains("private output")
            );
            let proof = read_at_with_parser(
                dir.path(),
                &path,
                &cursor,
                parse,
                ActivityQuery::Ranges {
                    positions: vec![positions[0].clone()],
                },
            );
            assert_eq!(
                !proof.handled.is_empty(),
                provider == Provider::Codex,
                "A mixed Claude record must retain its prose"
            );
        }
    }
    fn read_at_with_parser(
        root: &Path,
        path: &Path,
        cursor: &Cursor,
        parse: Parser,
        query: ActivityQuery,
    ) -> ActivityRead {
        read(
            root,
            "sample",
            File::open(path).unwrap(),
            parse,
            false,
            cursor,
            &query,
            &|| false,
        )
        .unwrap()
    }
    #[test]
    fn cancellation_replacement_and_derived_schema_upgrade_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        let p = append(
            &path,
            json!({"sessionUpdate":"tool_call","toolCallId":"one"}),
        );
        let cursor = snapshot(&path);
        let query = ActivityQuery::Locate { positions: vec![p] };
        read_at(dir.path(), &path, &cursor, query.clone());
        let db =
            Connection::open(message_store::projection_path(dir.path(), "sample", true).unwrap())
                .unwrap();
        db.execute("DELETE FROM activity_version", []).unwrap();
        drop(db);
        assert_eq!(
            read_at(dir.path(), &path, &cursor, query.clone())
                .calls
                .len(),
            1
        );
        assert!(
            read(
                dir.path(),
                "sample",
                File::open(&path).unwrap(),
                crate::session_content::journal::parse_record,
                true,
                &cursor,
                &query,
                &|| true
            )
            .is_err()
        );
        std::fs::write(&path, b"{}\n").unwrap();
        assert_eq!(
            read(
                dir.path(),
                "sample",
                File::open(&path).unwrap(),
                crate::session_content::journal::parse_record,
                true,
                &cursor,
                &query,
                &|| false
            )
            .unwrap()
            .state,
            ActivityState::Reset
        );
    }
}
