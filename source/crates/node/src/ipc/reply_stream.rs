//! Length-prefixed chunks for one typed reply, with bounded backpressure.
use super::Reply;
use std::io::{self, Read, Write};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

pub(crate) const LOG: &[u8; 9] = b"\xffKHORLOG1";
pub(crate) const AGENT: &[u8; 9] = b"\xffKHORAGT1";
pub(crate) const REGISTRY: &[u8; 9] = b"\xffKHORREG1";
pub(crate) const PLACES: &[u8; 9] = b"\xffKHORPLC1";
pub(crate) const PUBLISHED: &[u8; 9] = b"\xffKHORPUB1";
const CHUNK: usize = 64 * 1024;
const WINDOW: usize = 2;

struct ChunkWriter {
    send: mpsc::Sender<Vec<u8>>,
    current: Vec<u8>,
    by: Option<tokio::time::Instant>,
}
impl ChunkWriter {
    fn flush_chunk(&mut self) -> io::Result<()> {
        if self.send.is_closed() || crate::deadline::expired(self.by) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "conversation reader left",
            ));
        }
        if !self.current.is_empty() {
            self.send
                .blocking_send(std::mem::take(&mut self.current))
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::BrokenPipe, "conversation reader left")
                })?;
        }
        Ok(())
    }
}
impl Write for ChunkWriter {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len();
        while !bytes.is_empty() {
            if self.current.is_empty() {
                self.current = Vec::with_capacity(CHUNK);
            }
            let take = bytes.len().min(CHUNK - self.current.len());
            self.current.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.current.len() == CHUNK {
                self.flush_chunk()?;
            }
        }
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flush_chunk()
    }
}

pub(crate) async fn refuse(
    magic: &[u8; 9],
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    why: String,
) -> Result<(), String> {
    let bytes = crate::proto::encode(&Reply::Refused { why })?;
    writer.write_all(magic).await.map_err(|e| e.to_string())?;
    for chunk in bytes.chunks(CHUNK) {
        writer
            .write_u32(chunk.len() as u32)
            .await
            .map_err(|e| e.to_string())?;
        writer.write_all(chunk).await.map_err(|e| e.to_string())?;
    }
    writer.write_u32(0).await.map_err(|e| e.to_string())?;
    writer.shutdown().await.map_err(|e| e.to_string())
}

pub(crate) async fn send<T: Send + 'static>(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    magic: &[u8; 9],
    by: Option<tokio::time::Instant>,
    held: T,
    prepare: impl FnOnce(&T) -> Reply + Send + 'static,
) -> Result<(), String> {
    let (send, mut receive) = mpsc::channel(WINDOW);
    let (done, finished) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        // Keep the physical Node and seat through both reconciliation and
        // the last encoded chunk, even after the caller stops waiting.
        if done.is_closed() || send.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let reply = prepare(&held);
        let mut output = ChunkWriter {
            send,
            current: Vec::new(),
            by,
        };
        let result = rmp_serde::encode::write_named(&mut output, &reply)
            .map_err(|e| e.to_string())
            .and_then(|()| output.flush_chunk().map_err(|e| e.to_string()));
        drop(output);
        drop(reply);
        drop(held);
        let _ = done.send(result);
    });
    writer.write_all(magic).await.map_err(|e| e.to_string())?;
    while let Some(chunk) = receive.recv().await {
        writer
            .write_u32(chunk.len() as u32)
            .await
            .map_err(|e| e.to_string())?;
        writer.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    finished.await.map_err(|e| e.to_string())??;
    writer.write_u32(0).await.map_err(|e| e.to_string())?;
    writer.shutdown().await.map_err(|e| e.to_string())
}

struct ChunkReader {
    receive: mpsc::Receiver<Vec<u8>>,
    current: io::Cursor<Vec<u8>>,
}
impl Read for ChunkReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        loop {
            let count = Read::read(&mut self.current, bytes)?;
            if count != 0 {
                return Ok(count);
            }
            let Some(chunk) = self.receive.blocking_recv() else {
                return Ok(0);
            };
            self.current = io::Cursor::new(chunk);
        }
    }
}

pub(crate) async fn receive(
    stream: &mut tokio::net::TcpStream,
    tag: &[u8; 9],
    label: &'static str,
    permit: tokio::sync::SemaphorePermit<'static>,
) -> Result<Reply, String> {
    let by = crate::deadline::earlier(None);
    let mut magic = [0; 9];
    stream
        .read_exact(&mut magic)
        .await
        .map_err(|e| e.to_string())?;
    if &magic != tag {
        return Err(format!("unsupported {label} stream"));
    }
    let (send, receive) = mpsc::channel(WINDOW);
    let (done, finished) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if done.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let mut input = ChunkReader {
            receive,
            current: io::Cursor::new(Vec::new()),
        };
        let result = rmp_serde::from_read(&mut input)
            .map_err(|e| e.to_string())
            .and_then(|reply| {
                let mut extra = [0];
                if input.read(&mut extra).map_err(|e| e.to_string())? != 0 {
                    return Err(format!("trailing {label} data"));
                }
                Ok(reply)
            });
        drop(input);
        drop(_permit);
        let _ = done.send(result);
    });
    loop {
        let length = stream.read_u32().await.map_err(|e| e.to_string())? as usize;
        if length == 0 {
            break;
        }
        if length > CHUNK {
            return Err(format!("{label} chunk exceeds its wire budget"));
        }
        let mut bytes = vec![0; length];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|e| e.to_string())?;
        send.send(bytes)
            .await
            .map_err(|_| format!("invalid {label} reply"))?;
    }
    // A complete terminator and the server's EOF are required before the
    // captured reply is returned. A broken stream cannot look like success.
    match stream.read_u8().await {
        Ok(_) => return Err(format!("trailing {label} frame")),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
        Err(error) => return Err(error.to_string()),
    }
    drop(send);
    finished.await.map_err(|e| e.to_string())?
}

/// Decode one explicitly sized request body without collecting a second frame.
/// The caller authenticates and admits it before sending BODY_READY.
pub(crate) async fn receive_body<
    T: serde::de::DeserializeOwned + Send + 'static,
    H: Send + 'static,
>(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    bytes: u64,
    by: Option<tokio::time::Instant>,
    held: H,
) -> Result<T, String> {
    let (send, receive) = mpsc::channel(WINDOW);
    let (done, finished) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _physical_owner = held;
        if done.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let mut input = ChunkReader {
            receive,
            current: io::Cursor::new(Vec::new()),
        };
        let result = rmp_serde::from_read(&mut input)
            .map_err(|error| error.to_string())
            .and_then(|value| {
                let mut extra = [0];
                if input.read(&mut extra).map_err(|error| error.to_string())? != 0 {
                    return Err("trailing published request bytes".into());
                }
                Ok(value)
            });
        drop(input);
        let _ = done.send(result);
    });
    let work = async {
        let mut remaining = bytes;
        while remaining != 0 {
            let count = remaining.min(CHUNK as u64) as usize;
            let mut chunk = vec![0; count];
            reader
                .read_exact(&mut chunk)
                .await
                .map_err(|error| error.to_string())?;
            send.send(chunk)
                .await
                .map_err(|_| "invalid published request".to_owned())?;
            remaining -= count as u64;
        }
        drop(send);
        finished.await.map_err(|error| error.to_string())?
    };
    crate::deadline::wait(by, work)
        .await
        .map_err(|_| "published body deadline expired".to_owned())?
}
