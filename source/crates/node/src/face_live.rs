//! Live observations and activity use the selected resident's original dispatcher.
use std::sync::Arc;

use crate::{Node, ipc};

// Only this module's typed operations enter here. The task runs on the actual
// Node runtime, retaining its generation through the original handler's work.
// Ending the reader's wait does not abort accepted work or move it to another Node.
async fn dispatch(node: Arc<Node>, op: ipc::Op) -> Result<ipc::Reply, String> {
    node.require_serving()?;
    let owner = crate::face_io::Owner::node(node.clone())?;
    let endpoint = node.resident_endpoint()?;
    let by = owner.deadline(op.deadline());
    let timed_out = khor_catalog::msg::serve_op_timed_out(op.name(), op.deadline().as_secs());
    let task = owner.runtime().spawn(Box::pin(async move {
        let run = async {
            node.require_serving()?;
            Ok::<_, String>(node.handoff_operation(&endpoint, op, None, None).await)
        };
        let result = match by {
            Some(by) => crate::deadline::scope(by, run).await,
            None => run.await,
        };
        drop(owner);
        result
    }));
    crate::deadline::wait(by, task)
        .await
        .map_err(|_| timed_out)?
        .map_err(|error| error.to_string())?
}

fn unexpected(reply: ipc::Reply) -> String {
    match reply {
        ipc::Reply::Refused { why } => why,
        other => khor_catalog::msg::serve_non_answer(format_args!("{other:?}")),
    }
}

pub async fn load(
    node: Arc<Node>,
    machine: String,
    top: u32,
    by: khor_core::TopBy,
    desc: bool,
) -> Result<khor_core::Load, String> {
    match dispatch(
        node,
        ipc::Op::LoadOn {
            machine,
            top,
            by,
            desc,
        },
    )
    .await?
    {
        ipc::Reply::Load { load } => Ok(load),
        other => Err(unexpected(other)),
    }
}

pub async fn roads(node: Arc<Node>) -> Result<Vec<(String, khor_core::RoadTally)>, String> {
    match dispatch(node, ipc::Op::Roads).await? {
        ipc::Reply::Roads { by_device } => Ok(by_device),
        other => Err(unexpected(other)),
    }
}

pub async fn connections(node: Arc<Node>) -> Result<khor_core::ConnectionsView, String> {
    match dispatch(node, ipc::Op::Connections).await? {
        ipc::Reply::Connections { view } => Ok(view),
        other => Err(unexpected(other)),
    }
}

pub async fn reach(
    node: Arc<Node>,
    host: String,
    port: u16,
    names: crate::face_reach::NamesAt,
) -> Result<crate::face_reach::View, String> {
    if host.len() > crate::proto::MAX_FRAME - 512 {
        return Err("reach host exceeds the request size limit".into());
    }
    match dispatch(node, ipc::Op::FaceReachProbe { host, port, names }).await? {
        ipc::Reply::FaceReachProbe { view } => Ok(view),
        other => Err(unexpected(other)),
    }
}

pub async fn face_here(node: Arc<Node>, visible: bool) -> Result<(), String> {
    match dispatch(node, ipc::Op::FaceHere { visible }).await? {
        ipc::Reply::Noted => Ok(()),
        other => Err(unexpected(other)),
    }
}

pub async fn visit(node: Arc<Node>, machine: String) -> Result<(), String> {
    match dispatch(node, ipc::Op::Visit { machine }).await? {
        ipc::Reply::Noted => Ok(()),
        other => Err(unexpected(other)),
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_live_tests.rs"]
mod tests;
