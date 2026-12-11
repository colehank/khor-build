//! One complete typed value, streamed without a total control-frame cap.
//! Input ends at its terminator; output additionally requires the server EOF.
use serde::{Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot},
};

const CHUNK: usize = 64 * 1024;
const WINDOW: usize = 2;
const IDLE: std::time::Duration = crate::ipc::DEADLINE_LOCAL;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_chat_files_codec_tests.rs"]
mod tests;

struct FramedWriter<W> {
    output: W,
    current: Vec<u8>,
}
impl<W: Write> FramedWriter<W> {
    fn chunk(&mut self) -> io::Result<()> {
        if !self.current.is_empty() {
            self.output
                .write_all(&(self.current.len() as u32).to_be_bytes())?;
            self.output.write_all(&self.current)?;
            self.current.clear();
        }
        Ok(())
    }
    fn finish(mut self) -> io::Result<()> {
        self.chunk()?;
        self.output.write_all(&0u32.to_be_bytes())
    }
}
impl<W: Write> Write for FramedWriter<W> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len();
        while !bytes.is_empty() {
            let take = bytes.len().min(CHUNK - self.current.len());
            self.current.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.current.len() == CHUNK {
                self.chunk()?;
            }
        }
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.chunk()
    }
}

pub(crate) fn write<T: Serialize + ?Sized>(value: &T, output: impl Write) -> Result<(), String> {
    let mut output = FramedWriter {
        output,
        current: Vec::with_capacity(CHUNK),
    };
    rmp_serde::encode::write_named(&mut output, value).map_err(|error| error.to_string())?;
    output.finish().map_err(|error| error.to_string())
}

struct FramedReader<R> {
    input: R,
    current: io::Cursor<Vec<u8>>,
    ended: bool,
}
impl<R: Read> Read for FramedReader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            let count = Read::read(&mut self.current, output)?;
            if count != 0 || self.ended {
                return Ok(count);
            }
            let mut bytes = [0; 4];
            self.input.read_exact(&mut bytes)?;
            let length = u32::from_be_bytes(bytes) as usize;
            if length == 0 {
                self.ended = true;
                return Ok(0);
            }
            if length > CHUNK {
                return Err(io::Error::other("Chat file chunk exceeds its wire budget"));
            }
            let mut bytes = vec![0; length];
            self.input.read_exact(&mut bytes)?;
            self.current = io::Cursor::new(bytes);
        }
    }
}

fn complete<T: DeserializeOwned>(input: &mut impl Read) -> Result<T, String> {
    let value = rmp_serde::from_read(&mut *input).map_err(|error| error.to_string())?;
    if input.read(&mut [0]).map_err(|error| error.to_string())? != 0 {
        return Err("trailing Chat file value".into());
    }
    Ok(value)
}

pub(crate) fn read<T: DeserializeOwned>(input: impl Read) -> Result<T, String> {
    complete(&mut FramedReader {
        input,
        current: io::Cursor::new(Vec::new()),
        ended: false,
    })
}

struct ChannelReader {
    receive: mpsc::Receiver<Vec<u8>>,
    current: io::Cursor<Vec<u8>>,
}
impl Read for ChannelReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            let count = Read::read(&mut self.current, output)?;
            if count != 0 {
                return Ok(count);
            }
            let Some(bytes) = self.receive.blocking_recv() else {
                return Ok(0);
            };
            self.current = io::Cursor::new(bytes);
        }
    }
}

pub(crate) async fn receive<T: DeserializeOwned + Send + 'static>(
    input: &mut (impl AsyncRead + Unpin),
    held: impl Send + 'static,
) -> Result<T, String> {
    let (send, receive) = mpsc::channel(WINDOW);
    let (done, finished) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _held = held;
        if done.is_closed() {
            return;
        }
        let result: Result<T, String> = complete(&mut ChannelReader {
            receive,
            current: io::Cursor::new(Vec::new()),
        });
        let _ = done.send(result);
    });
    loop {
        let length = tokio::time::timeout(IDLE, input.read_u32())
            .await
            .map_err(|_| "Chat file input stopped making progress")?
            .map_err(|error| error.to_string())? as usize;
        if length == 0 {
            break;
        }
        if length > CHUNK {
            return Err("Chat file chunk exceeds its wire budget".into());
        }
        let mut bytes = vec![0; length];
        tokio::time::timeout(IDLE, input.read_exact(&mut bytes))
            .await
            .map_err(|_| "Chat file input stopped making progress")?
            .map_err(|error| error.to_string())?;
        send.send(bytes)
            .await
            .map_err(|_| "invalid Chat file input")?;
    }
    drop(send);
    finished.await.map_err(|error| error.to_string())?
}

struct ChannelWriter(mpsc::Sender<Vec<u8>>);
impl Write for ChannelWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(bytes.to_vec())
            .map_err(|_| io::Error::other("Chat file observer left"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) async fn send<T: Serialize + Send + 'static>(
    output: &mut (impl AsyncWrite + Unpin),
    value: T,
    held: impl Send + 'static,
) -> Result<(), String> {
    let (send, mut receive) = mpsc::channel(WINDOW);
    let (done, finished) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _held = held;
        if done.is_closed() {
            return;
        }
        let result = write(&value, ChannelWriter(send));
        let _ = done.send(result);
    });
    while let Some(bytes) = receive.recv().await {
        tokio::time::timeout(IDLE, output.write_all(&bytes))
            .await
            .map_err(|_| "Chat file reply stopped making progress")?
            .map_err(|error| error.to_string())?;
    }
    finished.await.map_err(|error| error.to_string())??;
    tokio::time::timeout(IDLE, output.shutdown())
        .await
        .map_err(|_| "Chat file reply stopped making progress")?
        .map_err(|error| error.to_string())
}
