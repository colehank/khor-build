//! Message-sized ACP history pages. Navigation uses the original journal offsets
//! so capture fences, bookmarks and exact raw-record reads keep their identities.
use super::*;
use crate::session_content::{ContentEvent, journal, message_store};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageRead {
    observation: FileVersion,
    complete_end: u64,
    records: Vec<MessageRecord>,
    forward: bool,
    reset: bool,
    more: bool,
    indexing: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MessageRecord {
    start: u64,
    end: u64,
    first_end: u64,
    message: Option<Range<u64>>,
    body: Body,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Body {
    Journal(#[serde(with = "serde_bytes")] Vec<u8>),
    Text {
        at_ms: Option<i64>,
        notification: serde_json::Value,
    },
    Reference,
}

pub(crate) fn prepare(
    root: &Path,
    file: &mut File,
    source: &str,
    cursor: Option<&Cursor>,
    newer: bool,
    reopen: &impl Fn() -> io::Result<File>,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<MessageRead>, String> {
    check_cancelled(cancelled)?;
    check_cursor(source, cursor)?;
    if newer && cursor.is_none() {
        return Err("newer history requires a cursor".into());
    }
    let observation = FileVersion::of(file).map_err(|err| err.to_string())?;
    let reset = cursor.is_some_and(|c| observation.changed(c));
    let requested = cursor;
    let cursor = cursor.filter(|_| !reset);
    let forward = newer && !reset;
    if cursor.is_some_and(|c| c.pending.is_some()) {
        return Ok(None);
    }
    let boundary = cursor.map(|c| &c.position);
    // Looking backwards from an old EOF must not include text appended to that
    // same message later. The index can read an earlier snapshot transactionally.
    let limit = if forward {
        observation.len
    } else {
        cursor.map_or(observation.len, |c| c.len)
    };
    // Growing into a second transport block also changes the first block's
    // metadata: both now belong to one seekable message. Reissue that block
    // even if its bytes fit exactly before the previously observed EOF.
    let previous_block = cursor
        .filter(|c| forward && observation.len > c.len)
        .and_then(|c| c.logical_tail_start)
        .map(|start| Position {
            start,
            end: start,
            item: 0,
        });
    let from = previous_block.as_ref().or(boundary);
    let index =
        match message_store::page(root, source, file, from, forward, limit, reopen, cancelled) {
            Ok(index) => index,
            Err(message_store::PageError::Building) => {
                return Ok(Some(MessageRead {
                    observation,
                    complete_end: 0,
                    records: Vec::new(),
                    forward,
                    reset,
                    more: false,
                    indexing: true,
                }));
            }
            Err(message_store::PageError::CacheUnavailable(_)) => return Ok(None),
            Err(message_store::PageError::Read(error)) => return Err(error),
        };
    if forward && boundary.is_some_and(|pos| pos.start > index.complete_end) {
        return Ok(None);
    }
    let mut rows = index.records;
    if let Some(pos) = boundary.filter(|_| previous_block.is_some()) {
        rows.retain(|row| {
            row.end > pos.start
                || (row.end == pos.start
                    && row
                        .text
                        .as_ref()
                        .is_some_and(|text| text.message_end > pos.start))
        });
    }
    if !forward {
        rows.reverse();
    }
    let mut records = Vec::with_capacity(rows.len());
    let mut available = transcript_window::SCAN_BYTES;
    let mut more = index.has_more;
    for row in rows {
        check_cancelled(cancelled)?;
        // A historical raw cursor (notably an attach fence) can split a logical
        // message. The raw parser enforces that exact cut. Following the latest
        // message, in contrast, refreshes its stable first key with the full text.
        if let Some(c) = cursor {
            let split_range = row.start < c.position.start && c.position.start < row.end;
            let after_first_chunk = row.start == c.position.start
                && c.position.item > 0
                && row
                    .text
                    .as_ref()
                    .is_some_and(|text| text.first_end < row.end);
            if after_first_chunk
                || (split_range
                    && !(forward
                        && c.logical_tail_start == Some(row.start)
                        && c.pending.is_none()
                        && c.position.start == c.position.end))
            {
                return Ok(None);
            }
        }
        let mut first_end = row.end;
        let mut message = None;
        let body = if let Some(text) = row.text {
            first_end = text.first_end;
            if text.message_start != row.start || text.message_end != row.end {
                message = Some(text.message_start..text.message_end);
            }
            Body::Text {
                at_ms: text.at_ms,
                notification: text.notification,
            }
        } else if row.end - row.start > transcript_window::INLINE_RECORD_BYTES as u64 {
            Body::Reference
        } else {
            let mut bytes = vec![0; (row.end - row.start) as usize];
            file.seek(SeekFrom::Start(row.start))
                .and_then(|_| file.read_exact(&mut bytes))
                .map_err(|err| err.to_string())?;
            Body::Journal(bytes)
        };
        let record = MessageRecord {
            start: row.start,
            end: row.end,
            first_end,
            message,
            body,
        };
        let size = crate::proto::encode(&record)?.len();
        if size > available {
            if records.is_empty() {
                return Err("indexed history block exceeds its wire budget".into());
            }
            more = true;
            break;
        }
        available -= size;
        records.push(record);
    }
    if !forward {
        records.reverse();
    }
    let after = FileVersion::of(file).map_err(|err| err.to_string())?;
    if after.file != observation.file
        || after.len < observation.len
        || (after.len == observation.len && after.modified != observation.modified)
    {
        return Err("journal changed while reading indexed history".into());
    }
    let read = MessageRead {
        observation,
        complete_end: index.complete_end,
        records,
        forward,
        reset,
        more,
        indexing: false,
    };
    read.validate_request(requested, newer)?;
    Ok(Some(read))
}

impl MessageRead {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.observation.file.is_empty()
            || self.observation.file.len() > 256
            || self.observation.modified.1 >= 1_000_000_000
            || self.complete_end > self.observation.len
            || (self.indexing && (!self.records.is_empty() || self.more || self.complete_end != 0))
            || self.records.len() > EVENT_LIMIT
            || (self.more && self.records.is_empty())
        {
            return Err("invalid indexed history page".into());
        }
        let mut end = 0;
        for record in &self.records {
            if record.start < end
                || record.start >= record.first_end
                || record.first_end > record.end
                || record.end > self.complete_end
                || record.message.as_ref().is_some_and(|range| {
                    range.start > record.start
                        || range.end < record.end
                        || range.end > self.complete_end
                        || !matches!(&record.body, Body::Text { .. })
                })
            {
                return Err("invalid indexed history range".into());
            }
            match &record.body {
                Body::Journal(bytes)
                    if record.end - record.start == bytes.len() as u64
                        && record.first_end == record.end
                        && bytes.len() <= transcript_window::INLINE_RECORD_BYTES
                        && bytes.last() == Some(&b'\n') => {}
                Body::Reference if record.first_end == record.end => {}
                Body::Text { notification, .. }
                    if matches!(
                        notification["update"]["sessionUpdate"].as_str(),
                        Some("agent_message_chunk" | "user_message_chunk" | "agent_thought_chunk")
                    ) && notification["update"]["content"]["type"] == "text"
                        && notification["update"]["content"]["text"].is_string() => {}
                _ => return Err("invalid indexed history record".into()),
            }
            end = record.end;
        }
        Ok(())
    }
    pub(crate) fn validate_request(
        &self,
        cursor: Option<&Cursor>,
        newer: bool,
    ) -> Result<(), String> {
        self.validate()?;
        if (self.reset || newer) && cursor.is_none() || self.forward != (newer && !self.reset) {
            return Err("invalid indexed read direction".into());
        }
        if let Some(c) = cursor {
            if self.observation.changed(c) != self.reset {
                return Err("indexed history version mismatch".into());
            }
            if !self.reset {
                let pos = &c.position;
                let valid = if self.forward {
                    self.records.first().is_none_or(|row| {
                        if row.start == pos.start {
                            return pos.item == 0 || row.first_end == row.end;
                        }
                        // Only the tail follower can replace an already-visible
                        // block. An exact attach fence must exclude the prefix.
                        row.start < pos.start
                            && (row.end > pos.start
                                || (row.end == pos.start
                                    && row
                                        .message
                                        .as_ref()
                                        .is_some_and(|range| range.end > pos.start)))
                            && c.logical_tail_start == Some(row.start)
                            && c.pending.is_none()
                            && pos.start == pos.end
                    })
                } else {
                    self.records.last().is_none_or(|row| {
                        row.end <= pos.start
                            || (row.start == pos.start && pos.item > 0 && row.first_end == row.end)
                    })
                };
                if !valid {
                    return Err("indexed history cursor mismatch".into());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn into_page(
        self,
        source: &str,
        cursor: Option<&Cursor>,
        newer: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Page<ContentEvent>, String> {
        self.validate_request(cursor, newer)?;
        let cursor = cursor.filter(|_| !self.reset);
        let at = |n| {
            self.observation.cursor(
                source,
                Position {
                    start: n,
                    end: n,
                    item: 0,
                },
            )
        };
        let mut next = if self.forward {
            at(self.complete_end)
        } else {
            cursor.cloned().unwrap_or_else(|| at(self.complete_end))
        };
        // An unchanged EOF may lie inside the now-extended final message on
        // the next poll. Only cursors issued for tail following allow refresh.
        if self.forward || cursor.is_none() {
            next.waiting_for_append = true;
            next.logical_tail_start = match self.records.last() {
                Some(row)
                    if row.end == self.complete_end && matches!(row.body, Body::Text { .. }) =>
                {
                    Some(row.start)
                }
                None => cursor.and_then(|c| c.logical_tail_start),
                _ => None,
            };
        }
        let mut rows = self.records;
        if !self.forward {
            rows.reverse();
        }
        let mut events = Vec::new();
        let mut references = Vec::new();
        let mut first = None;
        let mut message_blocks = std::collections::BTreeMap::new();
        let mut more = self.forward && self.more;
        'rows: for row in rows {
            check_cancelled(cancelled)?;
            let starts_message = row
                .message
                .as_ref()
                .is_some_and(|range| range.start == row.start);
            if matches!(row.body, Body::Text { .. }) {
                message_blocks.insert(row.start, (row.message, row.end));
            }
            let (at_ms, parsed) = match row.body {
                Body::Journal(bytes) => {
                    let line = String::from_utf8_lossy(&bytes);
                    (record_time(&line), journal::parse_record(&line))
                }
                Body::Text {
                    notification,
                    at_ms,
                } => {
                    serde_json::from_value::<agent_client_protocol::schema::v1::SessionNotification>(notification.clone())
                        .map_err(|_| "invalid ACP message notification")?;
                    (
                        at_ms,
                        vec![ContentEvent::Update {
                            update: notification,
                            starts_message,
                        }],
                    )
                }
                Body::Reference => {
                    references.push(Reference {
                        range: row.start..row.end,
                        missing_start: false,
                        missing_end: false,
                    });
                    (None, Vec::new())
                }
            };
            let mut items: Vec<_> = parsed.into_iter().enumerate().collect();
            if !self.forward {
                items.reverse();
            }
            for (item, payload) in items {
                if cursor.is_some_and(|c| {
                    c.position.start == row.start
                        && if self.forward {
                            item < c.position.item
                        } else {
                            item >= c.position.item
                        }
                }) {
                    continue;
                }
                let position = Position {
                    start: row.start,
                    end: row.first_end,
                    item,
                };
                if events.len() == EVENT_LIMIT {
                    if self.forward {
                        next = self.observation.cursor(source, position);
                        more = true;
                    }
                    break 'rows;
                }
                if !self.forward || first.is_none() {
                    first = Some(position.clone());
                }
                events.push(Event {
                    position,
                    at_ms,
                    payload,
                });
            }
            if self.forward && self.more {
                next = at(row.end);
            }
            if !self.forward && first.as_ref().is_none_or(|p| row.start < p.start) {
                first = Some(Position {
                    start: row.start,
                    end: row.first_end,
                    item: 0,
                });
            }
        }
        if !self.forward {
            events.reverse();
            references.reverse();
        }
        let older = first
            .filter(|p| p.start != 0 || p.item != 0)
            .map(|p| self.observation.cursor(source, p));
        Ok(Page {
            events,
            references,
            hidden: vec![],
            older,
            newer: next,
            has_more: more,
            indexing: self.indexing,
            reset: self.reset,
            origin: at(0),
            message_blocks,
        })
    }
}

#[cfg(test)]
#[path = "message_page/tests.rs"]
mod tests;
