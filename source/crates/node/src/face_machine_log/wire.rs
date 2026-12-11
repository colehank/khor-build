//! Retain the physical log and its admission until serialization finishes.
use crate::{
    Node,
    ipc::{Reply, reply_stream},
};
use std::sync::Arc;
use tokio::sync::Semaphore;

static DECODING: Semaphore = Semaphore::const_new(1);
static DECODE_WAITING: Semaphore = Semaphore::const_new(8);

pub(super) async fn serve(
    node: Arc<Node>,
    stream: tokio::net::TcpStream,
    id: String,
    authenticated: bool,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    let (mut reader, mut writer) = stream.into_split();
    crate::ipc::lease::within(&mut reader, by, async {
        let refusal = if !authenticated {
            Some(khor_catalog::msg::handoff_wrong_cookie().to_owned())
        } else if by.is_none() {
            Some("conversation log streaming requires an IPC lease".to_owned())
        } else {
            crate::wide::board(&id).err()
        };
        if let Some(why) = refusal {
            return reply_stream::refuse(reply_stream::LOG, &mut writer, why).await;
        }
        let permit = match super::admit(&super::WORK, &super::WAITING, by).await {
            Ok(permit) => Arc::new(permit),
            Err(why) => return reply_stream::refuse(reply_stream::LOG, &mut writer, why).await,
        };
        let context = (|| {
            let owner = crate::face_io::Owner::node(node.clone())?;
            let legacy = if !owner.is_serving() {
                Some(crate::khor_agent::runtime::enter_observer(node.root())?)
            } else {
                None
            };
            Ok::<_, String>((owner, legacy))
        })();
        let call = match context {
            Ok(call) => Arc::new(call),
            Err(why) => {
                drop(permit);
                return reply_stream::refuse(reply_stream::LOG, &mut writer, why).await;
            }
        };
        let _response_permit = permit.clone();
        let _response_call = call.clone();
        reply_stream::send(
            &mut writer,
            reply_stream::LOG,
            by,
            (node, permit, call),
            move |(node, _, _)| match super::original(node, &id) {
                Ok(log) => Reply::FaceMachineLog { log },
                Err(why) => Reply::Refused { why },
            },
        )
        .await
    })
    .await
}

pub(super) async fn receive(stream: &mut tokio::net::TcpStream) -> Result<Reply, String> {
    let permit = super::admit(&DECODING, &DECODE_WAITING, crate::deadline::earlier(None)).await?;
    reply_stream::receive(stream, reply_stream::LOG, "conversation log", permit).await
}
