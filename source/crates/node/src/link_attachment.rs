//! Pinned published-owner attachment discovery; original IPC and reply types.
use super::{EndpointFile, Rejoin, endpoint_file_async, ipc, msg};
use crate::{SessionId, face_terminal::Route};
use std::path::{Path, PathBuf};

/// One generation for initial discovery and every subsequent remote reconnect.
pub struct Target {
    root: PathBuf,
    file: EndpointFile,
}
impl Target {
    pub async fn published(root: &Path) -> Result<Self, String> {
        let file = endpoint_file_async(root)
            .await?
            .ok_or_else(msg::app_node_stopped)?;
        if file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(file.pid));
        }
        Ok(Self {
            root: root.to_owned(),
            file,
        })
    }

    fn same(&self, next: &EndpointFile, route: Option<bool>) -> bool {
        next.id == self.file.id
            && next.pid == self.file.pid
            && next.ipc_cookie == self.file.ipc_cookie
            && match route {
                Some(true) => next.face_chat_route,
                Some(false) => next.face_terminal_route,
                None => true,
            }
    }

    async fn send(&self, op: ipc::Op, route: Option<bool>) -> Result<ipc::Reply, Rejoin> {
        let current = endpoint_file_async(&self.root)
            .await
            .map_err(Rejoin::Unreached)?
            .ok_or_else(|| Rejoin::Unreached(msg::app_node_stopped().into()))?;
        if !self.same(&current, route) {
            return Err(Rejoin::Gone(msg::app_node_stopped().into()));
        }
        if current.ipc_port == 0 {
            return Err(Rejoin::Unreached(msg::serve_no_handoff_port(current.pid)));
        }
        // Only a refused, unsent connect may refresh the same generation's port.
        // Once connected the existing IPC never replays a request or lost reply.
        ipc::call_target_async(current.ipc(), op, || async move {
            endpoint_file_async(&self.root)
                .await
                .ok()
                .flatten()
                .filter(|next| self.same(next, route))
                .map(|next| next.ipc())
        })
        .await
        .map_err(|why| Rejoin::Unreached(msg::serve_handoff_failed(self.file.pid, why)))
    }

    pub async fn route(&self, id: &SessionId, chat: bool) -> Result<Route, String> {
        let supported = if chat {
            self.file.face_chat_route
        } else {
            self.file.face_terminal_route
        };
        if !supported {
            return Err(msg::serve_non_answer("attachment route capability"));
        }
        let op = if chat {
            ipc::Op::FaceChatRoute { id: id.clone() }
        } else {
            ipc::Op::FaceTerminalRoute { id: id.clone() }
        };
        let reply = self
            .send(op, Some(chat))
            .await
            .map_err(|error| match error {
                Rejoin::Gone(why) | Rejoin::Unreached(why) => why,
            })?;
        match reply {
            ipc::Reply::FaceChatRoute { route } if chat => Ok(route),
            ipc::Reply::FaceTerminalRoute { route } if !chat => Ok(route),
            ipc::Reply::Refused { why } => Err(why),
            _ => Err(msg::serve_non_answer("attachment route result kind")),
        }
    }

    pub async fn reach(
        &self,
        machine: &str,
        id: &SessionId,
        rejoin: bool,
    ) -> Result<(String, String), Rejoin> {
        crate::session_content::refuse_control(id).map_err(Rejoin::Gone)?;
        let op = if rejoin {
            ipc::Op::Rejoin {
                machine: machine.to_owned(),
                session: id.0.clone(),
            }
        } else {
            ipc::Op::ReachOn {
                machine: machine.to_owned(),
                session: id.0.clone(),
            }
        };
        match self.send(op, None).await? {
            ipc::Reply::Reaching { addr, cookie } => Ok((addr, cookie)),
            ipc::Reply::Unreached { why } if rejoin => Err(Rejoin::Unreached(why)),
            ipc::Reply::Refused { why } => Err(Rejoin::Gone(why)),
            _ => Err(Rejoin::Gone(msg::serve_non_answer(
                "attachment reach result kind",
            ))),
        }
    }
}
