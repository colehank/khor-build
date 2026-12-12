//! One published identity for all reads belonging to a completion request.
use super::{EndpointFile, endpoint_file_async};
use crate::{SessionId, completion, ipc, proto};
use khor_catalog::msg;
use std::path::Path;

pub struct CompletionClient<'a> {
    root: &'a Path,
    file: EndpointFile,
}

impl<'a> CompletionClient<'a> {
    pub async fn published(root: &'a Path) -> Result<Option<Self>, String> {
        Ok(endpoint_file_async(root)
            .await?
            .map(|file| Self { root, file }))
    }

    pub fn supports_metadata(&self) -> bool {
        self.file.face_completion
    }

    pub async fn rows(
        &self,
        machines: bool,
        sessions: bool,
        home: Option<SessionId>,
    ) -> Result<completion::Rows, String> {
        if !self.supports_metadata() {
            return Err("The resident does not support completion metadata".into());
        }
        match self
            .send(ipc::Op::FaceCompletion {
                machines,
                sessions,
                home,
            })
            .await?
        {
            ipc::Reply::FaceCompletion { rows } => Ok(rows),
            ipc::Reply::Refused { why } => Err(why),
            ipc::Reply::FaceReadTooLarge => {
                Err("completion metadata exceeds the IPC response limit".into())
            }
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Original directory IPC, including for a node without raw completion metadata.
    pub async fn list(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        match self
            .send(ipc::Op::Ls {
                machine: machine.into(),
                path: path.into(),
            })
            .await?
        {
            ipc::Reply::Dir {
                path,
                entries,
                truncated,
            } => Ok((path, entries, truncated)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn send(&self, op: ipc::Op) -> Result<ipc::Reply, String> {
        if self.file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(self.file.pid));
        }
        let metadata = matches!(&op, ipc::Op::FaceCompletion { .. });
        ipc::call_target_async(self.file.ipc(), op, || async {
            endpoint_file_async(self.root)
                .await
                .ok()
                .flatten()
                .filter(|next| next.id == self.file.id && (!metadata || next.face_completion))
                .map(|next| next.ipc())
        })
        .await
        .map_err(|error| msg::serve_handoff_failed(self.file.pid, error))
    }
}
