use super::{Request, codec};
use crate::{Node, ipc};
use khor_catalog::msg;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::{
    io::{Read, Write},
    path::Path,
};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAGIC: &[u8; 9] = b"\xffKHORCHF1";
const READY: u8 = 1;
const REFUSED: u8 = 0;
const WAIT: u8 = 0;
const FINAL: u8 = 1;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_chat_files_transport_tests.rs"]
mod tests;

fn uncertain(why: impl std::fmt::Display) -> String {
    format!("{}: {why}", msg::storage_io_write_pending())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(super) fn on_published(
    root: &Path,
    request: Request,
    paths: Vec<String>,
) -> Result<Vec<String>, String> {
    static CLIENTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _client = CLIENTS.try_acquire().map_err(|_| msg::storage_io_busy())?;
    let target =
        crate::link::chat_files_target(root)?.ok_or_else(|| msg::app_node_stopped().to_owned())?;
    let paths = if paths.iter().any(|path| Path::new(path).is_relative()) {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        paths
            .into_iter()
            .map(|path| {
                if Path::new(&path).is_absolute() {
                    path
                } else {
                    cwd.join(path).display().to_string()
                }
            })
            .collect()
    } else {
        paths
    };
    // Refresh/replay is deliberately absent once a selected owner is contacted.
    // The existing connect retry window is also the blocking connect ceiling.
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], target.port));
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_millis(500))
        .map_err(msg::serve_unreachable)?;
    stream
        .set_read_timeout(Some(ipc::DEADLINE_LOCAL))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(ipc::DEADLINE_LOCAL))
        .map_err(|error| error.to_string())?;
    let expected = paths.len();
    let handoff = ipc::Handoff {
        cookie: target.cookie,
        op: ipc::Op::FaceChatFiles { request },
    };
    let bytes = crate::proto::encode(&handoff)?;
    ipc::validate_handoff(&handoff, bytes.len())?;
    let header = ipc::lease::header(
        bytes.len(),
        tokio::time::Instant::now() + ipc::DEADLINE_LOCAL,
    )?;
    stream.write_all(&header).map_err(uncertain)?;
    stream.write_all(&bytes).map_err(uncertain)?;
    let mut magic = [0; 9];
    stream.read_exact(&mut magic).map_err(uncertain)?;
    if &magic != MAGIC {
        return Err(uncertain("unsupported Chat file stream"));
    }
    let mut state = [0];
    stream.read_exact(&mut state).map_err(uncertain)?;
    if state[0] == READY {
        codec::write(&paths, &mut stream).map_err(uncertain)?;
        loop {
            stream.read_exact(&mut state).map_err(uncertain)?;
            match state[0] {
                WAIT => continue,
                FINAL => break,
                _ => return Err(uncertain("unexpected Chat file progress frame")),
            }
        }
    } else if state[0] != REFUSED {
        return Err(uncertain("unexpected Chat file admission frame"));
    }
    let reply: ipc::Reply = codec::read(&mut stream).map_err(uncertain)?;
    // A typed value alone cannot confirm a truncated or extended stream.
    if stream.read(&mut [0]).map_err(uncertain)? != 0 {
        return Err(uncertain("trailing Chat file reply"));
    }
    match reply {
        ipc::Reply::FaceChatFiles { paths }
            if state[0] == FINAL
                && paths.len() == expected
                && paths.iter().all(|path| !path.is_empty()) =>
        {
            Ok(paths)
        }
        ipc::Reply::Refused { why } => Err(why),
        _ => Err(uncertain("unexpected Chat file result kind")),
    }
}

async fn prefix(writer: &mut tokio::net::tcp::OwnedWriteHalf, state: u8) -> Result<(), String> {
    tokio::time::timeout(ipc::DEADLINE_LOCAL, async {
        writer.write_all(MAGIC).await?;
        writer.write_u8(state).await
    })
    .await
    .map_err(|_| "Chat file admission stopped making progress")?
    .map_err(|error| error.to_string())
}

pub(crate) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    request: Request,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    static SEATS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let (mut reader, mut writer) = stream.into_split();
    let refusal = if !authenticated {
        Some(msg::handoff_wrong_cookie().to_owned())
    } else if by.is_none() || crate::deadline::expired(by) {
        Some("Chat files require a live IPC lease".into())
    } else {
        node.require_serving().err()
    };
    if let Some(why) = refusal {
        prefix(&mut writer, REFUSED).await?;
        return codec::send(&mut writer, ipc::Reply::Refused { why }, ()).await;
    }
    let seat = match SEATS.try_acquire() {
        Ok(seat) => Arc::new(seat),
        Err(_) => {
            prefix(&mut writer, REFUSED).await?;
            return codec::send(
                &mut writer,
                ipc::Reply::Refused {
                    why: msg::storage_io_busy().into(),
                },
                (),
            )
            .await;
        }
    };
    let call = Arc::new(crate::khor_agent::runtime::enter_observer_for(
        node.root(),
        &node.agent_generation,
    )?);
    prefix(&mut writer, READY).await?;
    // The header's lease authenticates admission. Metadata I/O has a bounded
    // idle interval; it cannot create a new whole-batch transfer deadline.
    let paths: Vec<String> =
        codec::receive(&mut reader, (node.clone(), seat.clone(), call.clone())).await?;
    let result = node.submit_chat_files_staged(request.machine, paths, request.into, request.stage);
    let mut result = tokio::task::spawn_blocking(move || match result {
        Ok(Some(batch)) => batch.wait(),
        Ok(None) => Err(msg::app_node_stopped().to_owned()),
        Err(why) => Err(why),
    });
    let mut beat = tokio::time::interval(Duration::from_secs(1));
    let reply = loop {
        tokio::select! {
            biased;
            _ = reader.read_u8() => return Err("Chat file observer left".into()),
            finished = &mut result => break match finished.map_err(|error| error.to_string())? {
                Ok(paths) => ipc::Reply::FaceChatFiles { paths },
                Err(why) => ipc::Reply::Refused { why },
            },
            _ = beat.tick() => {
                tokio::time::timeout(ipc::DEADLINE_LOCAL, writer.write_u8(WAIT)).await.map_err(|_| "Chat file observer stopped reading progress")?.map_err(|error| error.to_string())?;
            }
        }
    };
    tokio::time::timeout(ipc::DEADLINE_LOCAL, writer.write_u8(FINAL))
        .await
        .map_err(|_| "Chat file observer stopped reading its result")?
        .map_err(|error| error.to_string())?;
    let result = codec::send(
        &mut writer,
        reply,
        (node.clone(), seat.clone(), call.clone()),
    )
    .await;
    drop(call);
    drop(seat);
    drop(node);
    result
}
