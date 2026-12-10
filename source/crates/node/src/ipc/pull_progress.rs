//! Metadata-only progress frames around the existing whole-file road.
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::Reply;
use crate::{proto, road::Job};

pub(crate) async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    reply: &Reply,
) -> Result<(), String> {
    let bytes = super::encode_reply(reply)?;
    if bytes.is_empty() || bytes.len() > proto::MAX_FRAME {
        return Err("pull reply exceeds its wire budget".into());
    }
    writer
        .write_u32(bytes.len() as u32)
        .await
        .map_err(|error| error.to_string())?;
    writer
        .write_all(&bytes)
        .await
        .map_err(|error| error.to_string())
}

pub(crate) async fn receive(
    stream: &mut tokio::net::TcpStream,
    progress: Option<&Job>,
) -> Result<Reply, String> {
    loop {
        let length = stream.read_u32().await.map_err(|error| error.to_string())? as usize;
        if length == 0 || length > proto::MAX_FRAME {
            return Err("invalid pull progress frame".into());
        }
        let mut bytes = vec![0; length];
        stream
            .read_exact(&mut bytes)
            .await
            .map_err(|error| error.to_string())?;
        let reply: Reply = proto::decode(&bytes)?;
        super::validate_reply(&reply, length)?;
        match reply {
            Reply::PullProgress { moved, total } if moved <= total => {
                if let Some(job) = progress {
                    job.total.store(total, std::sync::atomic::Ordering::Relaxed);
                    job.moved.store(moved, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Reply::Pulled { .. } | Reply::Refused { .. } => {
                match stream.read_u8().await {
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {}
                    Err(error) => return Err(error.to_string()),
                    Ok(_) => return Err("trailing pull progress data".into()),
                }
                if let (Some(job), Reply::Pulled { moved, .. }) = (progress, &reply) {
                    job.moved
                        .store(*moved, std::sync::atomic::Ordering::Relaxed);
                }
                return Ok(reply);
            }
            _ => return Err("unexpected pull progress reply".into()),
        }
    }
}
