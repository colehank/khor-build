use super::{Request, unconfirmed};
use crate::{Node, face_chat_files::codec, ipc};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAGIC: &[u8; 9] = b"\xffKHORTKO1";
const REFUSED: u8 = 0;
const READY: u8 = 1;
const WAIT: u8 = 0;
const FINAL: u8 = 1;

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(super) fn on_published(root: &std::path::Path, request: Request) -> Result<(), String> {
    on_resident(root, request, true)?
        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(super) fn on_resident(
    root: &std::path::Path,
    request: Request,
    required: bool,
) -> Result<Option<()>, String> {
    use std::io::{Read, Write};
    static OBSERVERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let _observer = OBSERVERS.try_acquire().map_err(|_| "ResourceLimit")?;
    let Some(target) = crate::link::takeover_target(root, required)? else {
        return Ok(None);
    };
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], target.port));
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_millis(500))
        .map_err(khor_catalog::msg::serve_unreachable)?;
    stream
        .set_read_timeout(Some(ipc::DEADLINE_LOCAL))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(ipc::DEADLINE_LOCAL))
        .map_err(|e| e.to_string())?;
    let handoff = ipc::Handoff {
        cookie: target.cookie,
        op: ipc::Op::FaceTakeover { request },
    };
    let bytes = crate::proto::encode(&handoff)?;
    ipc::validate_handoff(&handoff, bytes.len())?;
    let header = ipc::lease::header(
        bytes.len(),
        tokio::time::Instant::now() + ipc::DEADLINE_LOCAL,
    )?;
    // Once writing starts, every uncertain outcome remains unconfirmed.
    // There is no endpoint refresh or retry of a possibly accepted conversion.
    stream.write_all(&header).map_err(unconfirmed)?;
    stream.write_all(&bytes).map_err(unconfirmed)?;
    let mut magic = [0; 9];
    stream.read_exact(&mut magic).map_err(unconfirmed)?;
    if &magic != MAGIC {
        return Err(unconfirmed("unsupported takeover stream"));
    }
    let mut state = [0];
    stream.read_exact(&mut state).map_err(unconfirmed)?;
    if state[0] == READY {
        loop {
            stream.read_exact(&mut state).map_err(unconfirmed)?;
            match state[0] {
                WAIT => continue,
                FINAL => break,
                _ => return Err(unconfirmed("unexpected takeover progress frame")),
            }
        }
    } else if state[0] != REFUSED {
        return Err(unconfirmed("unexpected takeover admission frame"));
    }
    let reply: ipc::Reply = codec::read(&mut stream).map_err(unconfirmed)?;
    if stream.read(&mut [0]).map_err(unconfirmed)? != 0 {
        return Err(unconfirmed("trailing takeover reply"));
    }
    match reply {
        ipc::Reply::FaceTakeover if state[0] == FINAL => Ok(Some(())),
        ipc::Reply::Refused { why } => Err(why),
        _ => Err(unconfirmed("unexpected takeover result kind")),
    }
}

async fn prefix(writer: &mut tokio::net::tcp::OwnedWriteHalf, state: u8) -> Result<(), String> {
    tokio::time::timeout(ipc::DEADLINE_LOCAL, async {
        writer.write_all(MAGIC).await?;
        writer.write_u8(state).await
    })
    .await
    .map_err(|_| "takeover admission stopped making progress")?
    .map_err(|e| e.to_string())
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    serve_with(node, stream, request, authenticated, by, |node, request| {
        node.submit_takeover(request)?
            .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())
    })
    .await
}

async fn serve_with(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
    begin: impl FnOnce(&Arc<Node>, Request) -> Result<super::Completion, String> + Send,
) -> Result<(), String> {
    static OBSERVERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let (mut reader, mut writer) = stream.into_split();
    let refusal = if !authenticated {
        Some(khor_catalog::msg::handoff_wrong_cookie().to_owned())
    } else if by.is_none() || crate::deadline::expired(by) {
        Some("takeover requires a live IPC lease".to_owned())
    } else {
        node.require_serving().err()
    };
    if let Some(why) = refusal {
        prefix(&mut writer, REFUSED).await?;
        return codec::send(&mut writer, ipc::Reply::Refused { why }, ()).await;
    }
    let observer = match OBSERVERS.try_acquire() {
        Ok(permit) => permit,
        Err(_) => {
            prefix(&mut writer, REFUSED).await?;
            return codec::send(
                &mut writer,
                ipc::Reply::Refused {
                    why: "ResourceLimit".into(),
                },
                (),
            )
            .await;
        }
    };
    let completion = match begin(&node, request) {
        Ok(value) => value,
        Err(why) => {
            prefix(&mut writer, REFUSED).await?;
            return codec::send(&mut writer, ipc::Reply::Refused { why }, observer).await;
        }
    };
    prefix(&mut writer, READY).await?;
    let mut result = Box::pin(completion.finish());
    let mut beat = tokio::time::interval(Duration::from_secs(1));
    let reply = loop {
        tokio::select! {
            biased;
            _ = reader.read_u8() => return Err("takeover observer left".into()),
            finished = &mut result => break match finished {
                Ok(()) => ipc::Reply::FaceTakeover, Err(why) => ipc::Reply::Refused { why },
            },
            _ = beat.tick() => {
                tokio::time::timeout(ipc::DEADLINE_LOCAL, writer.write_u8(WAIT)).await
                    .map_err(|_| "takeover observer stopped reading progress")?.map_err(|e| e.to_string())?;
            }
        }
    };
    tokio::time::timeout(ipc::DEADLINE_LOCAL, writer.write_u8(FINAL))
        .await
        .map_err(|_| "takeover observer stopped reading its result")?
        .map_err(|e| e.to_string())?;
    codec::send(&mut writer, reply, (node, observer)).await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_takeover_transport_tests.rs"]
mod tests;
