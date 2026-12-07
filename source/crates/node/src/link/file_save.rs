//! Size-bounded saves from authenticated local IPC and the embedded Web face.

use std::path::Path;

use khor_catalog::msg;
use tokio::{
    io::{AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::{Semaphore, SemaphorePermit},
    time::Instant,
};

use crate::{
    Node, deadline,
    files::{self, MAX_SAVE_BYTES, SaveError, SaveRequest},
    ipc,
    proto::MAX_FRAME,
};

const BODY_GRANULE: usize = 256 * 1024;
static FILE_BODIES: Semaphore = Semaphore::const_new(MAX_SAVE_BYTES / BODY_GRANULE);

#[cfg(all(test, target_os = "linux"))]
#[path = "file_save_owner_tests.rs"]
mod owner_tests;

impl Node {
    pub(super) async fn receive_file_save(
        &self,
        ep: &iroh::Endpoint,
        mut stream: TcpStream,
        save: SaveRequest,
        authenticated: bool,
        by: Instant,
    ) -> Result<(), String> {
        deadline::wait(Some(by), async {
            let admission = if authenticated {
                self.admit_file_save(&save.machine, &save.path, save.bytes as usize)
            } else {
                Err(msg::handoff_wrong_cookie().into())
            };
            let (home, permit) = match admission {
                Ok(admission) => admission,
                Err(why) => {
                    stream
                        .write_u8(ipc::SAVE_BODY_REFUSED)
                        .await
                        .map_err(msg::cant_reply)?;
                    return finish(&mut stream, ipc::Reply::Refused { why }).await;
                }
            };
            stream
                .write_u8(ipc::SAVE_BODY_READY)
                .await
                .map_err(msg::cant_reply)?;
            let length = save.bytes as usize;
            let mut bytes = Vec::with_capacity(length);
            let mut limited = (&mut stream).take(save.bytes.into());
            while bytes.len() < length {
                if limited
                    .read_buf(&mut bytes)
                    .await
                    .map_err(msg::handoff_failed)?
                    == 0
                {
                    return Err(msg::handoff_failed(std::io::Error::from(
                        std::io::ErrorKind::UnexpectedEof,
                    )));
                }
            }
            let (mut reader, mut writer) = stream.into_split();
            ipc::lease::within(&mut reader, Some(by), async {
                let result = self
                    .commit_file_save(ep, home, save.path, save.was, bytes, permit)
                    .await;
                let reply = match result {
                    Ok((at_ms, digest)) => ipc::Reply::Wrote { at_ms, digest },
                    Err(SaveError::Refused(why)) => ipc::Reply::Refused { why },
                    Err(SaveError::Unconfirmed(why)) => ipc::Reply::FileSaveUnconfirmed { why },
                };
                finish(&mut writer, reply).await
            })
            .await
        })
        .await
        .map_err(|_| msg::serve_op_timed_out("SaveFile", ipc::DEADLINE_FAR.as_secs()))?
    }

    /// Commit a decoded body from an authenticated in-process caller.
    pub async fn save_resident(
        &self,
        machine: &str,
        path: &str,
        was: &str,
        bytes: Vec<u8>,
    ) -> Result<(u64, String), SaveError> {
        let ep = self.resident_endpoint()?;
        files::check_save_size(bytes.len())?;
        let node = self
            .me()
            .ok_or_else(|| SaveError::Refused(msg::app_node_stopped().into()))?;
        let owner = crate::face_io::Owner::node(node.clone()).map_err(SaveError::Refused)?;
        let path = path.to_owned();
        let was = was.to_owned();
        let target = path.clone();
        let machine = machine.to_owned();
        let length = bytes.len();
        // Resolve metadata on the actual Node's existing bounded read lane.
        // No new preflight ceiling: inherit only an earlier caller deadline.
        let (home, permit) = crate::face_reads::node_query(node.clone(), None, move |node| {
            node.admit_file_save(&machine, &target, length)
        })
        .await
        .map_err(SaveError::Refused)?;
        owner
            .run(
                "SaveFile",
                ipc::DEADLINE_FAR,
                Box::pin(async move {
                    node.commit_file_save(&ep, home, path, was, bytes, permit)
                        .await
                }),
            )
            .await
            .map_err(SaveError::Unconfirmed)?
    }

    async fn commit_file_save(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        path: String,
        was: String,
        bytes: Vec<u8>,
        permit: SemaphorePermit<'static>,
    ) -> Result<(u64, String), SaveError> {
        if home == self.device() {
            self.storage_io
                .file(&path)
                .write_with_result(
                    move || {
                        // A started write keeps the body and its reservation
                        // alive even if the caller stops waiting.
                        let _permit = permit;
                        #[cfg(all(test, target_os = "linux"))]
                        owner_tests::record_runtime(&path);
                        files::write_whole(&path, &bytes, &was).map_err(SaveError::Refused)
                    },
                    || SaveError::Unconfirmed(msg::storage_io_write_pending().to_owned()),
                )
                .await
        } else {
            let _permit = permit;
            self.write_path_to_peer(ep, home, &path, &was, &bytes).await
        }
    }

    fn admit_file_save(
        &self,
        machine: &str,
        path: &str,
        len: usize,
    ) -> Result<(khor_core::DeviceId, SemaphorePermit<'static>), String> {
        files::check_save_size(len)?;
        let home = if machine.is_empty() || machine == self.name() {
            self.device()
        } else {
            self.resolve(machine)?.1
        };
        if home == self.device() {
            if !Path::new(path).is_absolute() {
                return Err(msg::path_not_absolute(path));
            }
        } else if len > MAX_FRAME {
            return Err(msg::file_save_peer_cap(MAX_FRAME as u64));
        }
        let slots = len.div_ceil(BODY_GRANULE).max(1) as u32;
        let permit = FILE_BODIES
            .try_acquire_many(slots)
            .map_err(|_| msg::file_save_body_busy().to_owned())?;
        Ok((home, permit))
    }
}

async fn finish(stream: &mut (impl AsyncWrite + Unpin), reply: ipc::Reply) -> Result<(), String> {
    let frame = ipc::encode_reply(&reply)?;
    ipc::validate_reply(&reply, frame.len())?;
    stream.write_all(&frame).await.map_err(msg::cant_reply)?;
    stream.shutdown().await.map_err(msg::cant_close_stream)
}
