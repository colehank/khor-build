//! One authenticated published identity; a dispatched submission is never replayed.
use super::{EndpointFile, endpoint_file_async};
use crate::{console_submit, ipc};
use std::path::Path;

pub struct ConsoleClient<'a> {
    root: &'a Path,
    file: EndpointFile,
}
impl<'a> ConsoleClient<'a> {
    pub async fn published(root: &'a Path) -> Result<Option<Self>, String> {
        Ok(endpoint_file_async(root)
            .await?
            .map(|file| Self { root, file }))
    }
    pub fn supports_submission(&self) -> bool {
        self.file.console_submit
    }
    pub async fn submit(&self, request: console_submit::Request) -> Result<String, String> {
        request.validate()?;
        if !self.supports_submission() {
            return Err("The resident does not support command submissions".into());
        }
        if self.file.ipc_port == 0 {
            return Err(khor_catalog::msg::serve_no_handoff_port(self.file.pid));
        }
        let reply = ipc::call_target_async(
            self.file.ipc(),
            ipc::Op::ConsoleSubmit { request },
            || async {
                endpoint_file_async(self.root)
                    .await
                    .ok()
                    .flatten()
                    .filter(|next| next.id == self.file.id && next.console_submit)
                    .map(|next| next.ipc())
            },
        )
        .await
        .map_err(|e| khor_catalog::msg::serve_handoff_failed(self.file.pid, e))?;
        match reply {
            ipc::Reply::ConsoleSubmitted { id } => Ok(id),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(khor_catalog::msg::serve_non_answer(format_args!(
                "{other:?}"
            ))),
        }
    }
}
