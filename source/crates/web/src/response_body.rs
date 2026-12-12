use std::collections::VecDeque;
use std::convert::Infallible;
use std::io::{self, Write};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use hyper::body::{Body, Frame, SizeHint};
use tokio::sync::OwnedSemaphorePermit;

const JSON_CHUNK: usize = 64 * 1024;

/// A completely captured reply. Encoding errors still precede HTTP headers;
/// chunks avoid a second whole-file allocation in the allocator's arenas.
pub(super) struct ReplyBody {
    chunks: VecDeque<Vec<u8>>,
    length: u64,
}

impl From<Vec<u8>> for ReplyBody {
    fn from(bytes: Vec<u8>) -> Self {
        let length = bytes.len() as u64;
        let chunks = if bytes.is_empty() {
            VecDeque::new()
        } else {
            VecDeque::from([bytes])
        };
        Self { chunks, length }
    }
}

impl ReplyBody {
    pub(super) fn json(value: &impl serde::Serialize) -> Result<Self, String> {
        let mut writer = ChunkWriter::default();
        serde_json::to_writer(&mut writer, value).map_err(|error| error.to_string())?;
        writer.finish_chunk();
        Ok(Self {
            chunks: writer.chunks,
            length: writer.length,
        })
    }

    pub(super) fn into_http(self, permit: Option<OwnedSemaphorePermit>) -> ResponseBody {
        ResponseBody {
            chunks: self.chunks,
            remaining: self.length,
            permit: permit.map(Arc::new),
        }
    }
}

#[derive(Default)]
struct ChunkWriter {
    chunks: VecDeque<Vec<u8>>,
    current: Vec<u8>,
    length: u64,
}

impl ChunkWriter {
    fn finish_chunk(&mut self) {
        if !self.current.is_empty() {
            self.chunks.push_back(std::mem::take(&mut self.current));
        }
    }
}

impl Write for ChunkWriter {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let written = bytes.len();
        while !bytes.is_empty() {
            if self.current.is_empty() {
                self.current = Vec::with_capacity(JSON_CHUNK);
            }
            let take = bytes.len().min(JSON_CHUNK - self.current.len());
            self.current.extend_from_slice(&bytes[..take]);
            self.length += take as u64;
            bytes = &bytes[take..];
            if self.current.len() == JSON_CHUNK {
                self.finish_chunk();
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) struct ResponseBody {
    chunks: VecDeque<Vec<u8>>,
    remaining: u64,
    permit: Option<Arc<OwnedSemaphorePermit>>,
}

struct LeasedChunk {
    bytes: Vec<u8>,
    _permit: Arc<OwnedSemaphorePermit>,
}

impl AsRef<[u8]> for LeasedChunk {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Body for ResponseBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let this = self.get_mut();
        let Some(bytes) = this.chunks.pop_front() else {
            this.permit.take();
            return Poll::Ready(None);
        };
        this.remaining -= bytes.len() as u64;
        // Hyper's write buffer can keep this frame after dropping the body.
        // Every outstanding chunk and the unsent body share the original seat.
        let bytes = match &this.permit {
            Some(permit) => Bytes::from_owner(LeasedChunk {
                bytes,
                _permit: permit.clone(),
            }),
            None => Bytes::from(bytes),
        };
        if this.chunks.is_empty() {
            this.permit.take();
        }
        Poll::Ready(Some(Ok(Frame::data(bytes))))
    }

    fn is_end_stream(&self) -> bool {
        self.chunks.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.remaining)
    }
}

#[cfg(test)]
#[path = "response_body_tests.rs"]
mod tests;
