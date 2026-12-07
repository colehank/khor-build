//! Random access uses the same authenticated byte-selection request supported
//! by older peers. Only the near-side GUI knows how to turn it into a scroll position.
use super::content_binding;
use khor_node::{
    adaptor::{transcript_page::Cursor, transcript_window::INLINE_RECORD_BYTES},
    session_content::remote::Client as ContentClient,
    session_content::{ReadBinding, remote::ClientRead},
};
use std::{path::Path, sync::Arc, time::Duration};

pub(super) const FIRST_PAGE: &str = "first:";
const PROBE: u64 = INLINE_RECORD_BYTES as u64;

pub async fn history_seek(
    root: &Path,
    id: &str,
    binding: &str,
    cursor: &str,
    fraction: f64,
    request_key: &str,
) -> Result<String, String> {
    seek(
        ContentClient::new(root, None),
        true,
        id,
        binding,
        cursor,
        fraction,
        request_key,
    )
    .await
}

pub(crate) async fn history_seek_in(
    client: ContentClient<'_>,
    id: &str,
    binding: &str,
    cursor: &str,
    fraction: f64,
    request_key: &str,
) -> Result<String, String> {
    seek(client, false, id, binding, cursor, fraction, request_key).await
}

async fn seek(
    client: ContentClient<'_>,
    standalone: bool,
    id: &str,
    binding: &str,
    cursor: &str,
    fraction: f64,
    request_key: &str,
) -> Result<String, String> {
    if cursor.len() > 4096 || !(0.0..=1.0).contains(&fraction) {
        return Err("invalid history seek position".into());
    }
    let binding = content_binding(id, binding)?;
    let source = binding.source_id();
    let snapshot: Cursor =
        serde_json::from_str(cursor).map_err(|error| format!("invalid history cursor: {error}"))?;
    let len = snapshot.source_bytes();
    let target = ((len as f64 * fraction).round() as u64).min(len);
    let mut offset = target
        .saturating_sub(PROBE / 2)
        .min(len.saturating_sub(PROBE));
    let first = target == 0;
    let range = snapshot.seek_range(
        &source,
        offset,
        if first {
            offset
        } else {
            offset + PROBE.min(len - offset)
        },
    )?;
    let request = ClientRead::claim(client.root(), binding.clone(), request_key)?;
    request.check()?;
    // Only the explicit root-only API may construct a standalone owner, and
    // only after the original position/binding/request validation succeeds.
    let client = if standalone {
        ContentClient::open(client.root()).await?
    } else {
        client
    };
    let mut bytes = client.record(&request, range, offset).await?.bytes;
    let mut distance = PROBE;
    let mut left = false;
    loop {
        request.check()?;
        // A before cursor ends the page at the chosen newline. The start of
        // the file instead needs a forward page so the very first rows remain visible.
        if let Some(end) = nearest_boundary(&bytes, offset, target) {
            return encode(&snapshot.seek_range(&source, end, end)?);
        }
        if first || (offset == 0 && (left || bytes.len() as u64 == len)) {
            return Ok(format!(
                "{FIRST_PAGE}{}",
                encode(&snapshot.seek_range(&source, 0, 0)?)?
            ));
        }
        // Extremely large individual JSONL records can contain no newline in
        // a probe. Seek exponentially across that record, then try toward the
        // beginning for an unfinished tail. Never walk all intervening pages.
        if !left && offset + bytes.len() as u64 == len {
            left = true;
            distance = PROBE;
        }
        offset = if left {
            target.saturating_sub(distance).saturating_sub(PROBE)
        } else {
            target
                .saturating_add(distance)
                .min(len.saturating_sub(PROBE))
        };
        distance = distance.saturating_mul(2);
        let range = snapshot.seek_range(&source, offset, offset + PROBE.min(len - offset))?;
        bytes = another_probe(&client, &binding, &request, range, offset).await?;
    }
}

fn nearest_boundary(bytes: &[u8], offset: u64, target: u64) -> Option<u64> {
    bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .map(|(index, _)| offset + index as u64 + 1)
        .min_by_key(|end| end.abs_diff(target))
}

fn encode(cursor: &Cursor) -> Result<String, String> {
    serde_json::to_string(cursor).map_err(|error| error.to_string())
}

// Each home admission serves one bounded read. Keep the original seek
// cancellable while an additional probe is awaiting an older or remote peer.
async fn another_probe(
    client: &ContentClient<'_>,
    binding: &ReadBinding,
    parent: &Arc<ClientRead>,
    cursor: Cursor,
    from: u64,
) -> Result<Vec<u8>, String> {
    parent.check()?;
    let key = client.begin(binding).await?;
    let result = async {
        parent.check()?;
        let child = ClientRead::claim(client.root(), binding.clone(), &key)?;
        let read = client.record(&child, cursor, from);
        tokio::pin!(read);
        loop {
            tokio::select! {
                result = &mut read => return result.map(|chunk| chunk.bytes),
                _ = tokio::time::sleep(Duration::from_millis(50)) => parent.check()?,
            }
        }
    }
    .await;
    if result.is_err() {
        client.cancel(binding, &key).await?;
    }
    result
}
