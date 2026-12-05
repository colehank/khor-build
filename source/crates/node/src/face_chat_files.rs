//! Physical ownership of an already authenticated legacy Chat file batch.
//! Conversation leases stay with the face; this is only its original transport.
use crate::{Node, face_io::Owner};
use std::sync::mpsc;

#[path = "face_chat_files_stage.rs"]
pub mod stage;

#[path = "face_chat_files_codec.rs"]
pub(crate) mod codec;
#[path = "face_chat_files_transport.rs"]
pub(crate) mod transport;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub machine: Option<String>,
    pub into: String,
    pub stage: Option<stage::Token>,
}

/// Local published owner only, on the GUI's existing blocking upload worker.
/// No cold Node, runtime construction, or replay follows an uncertain exchange.
pub fn on_published(
    root: &std::path::Path,
    request: Request,
    paths: Vec<String>,
) -> Result<Vec<String>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        transport::on_published(root, request, paths)
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, request, paths);
        Err(khor_catalog::msg::app_node_stopped().into())
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_chat_files_tests.rs"]
mod tests;

/// The physical worker answers this channel itself. Dropping an observer, or
/// shutting down its runtime, cannot cancel an accepted batch between files.
#[derive(Debug)]
pub struct Batch {
    receive: mpsc::Receiver<Result<Vec<String>, String>>,
}

impl Batch {
    /// For the face's existing blocking upload worker. There was no whole-batch
    /// timeout: each remote file still has its original transfer deadline.
    pub fn wait(self) -> Result<Vec<String>, String> {
        self.receive
            .recv()
            .unwrap_or_else(|_| Err(khor_catalog::msg::storage_io_write_pending().to_owned()))
    }
}

impl Node {
    /// Submit the complete batch to this Node's existing two file workers.
    /// `None` means an explicitly supplied cold Node, so the legacy synchronous
    /// face keeps its original cold algorithm. A retired resident is an error.
    pub fn submit_chat_files(
        &self,
        machine: Option<String>,
        paths: Vec<String>,
        into: String,
    ) -> Result<Option<Batch>, String> {
        self.submit_chat_files_staged(machine, paths, into, None)
    }

    pub(crate) fn submit_chat_files_staged(
        &self,
        machine: Option<String>,
        paths: Vec<String>,
        into: String,
        stage: Option<stage::Token>,
    ) -> Result<Option<Batch>, String> {
        if self.resident_runtime.get().is_none() {
            return Ok(None);
        }
        self.require_serving()?;
        let node = self.me().ok_or_else(|| "RuntimeShutDown".to_owned())?;
        let owner = Owner::node(node.clone())?;
        let runtime = owner.runtime();
        let physical = node.clone();
        let (send, receive) = mpsc::channel();
        let completed = send.clone();
        // Deliberately detached from the caller. The old spawn_blocking upload
        // also completed the entire batch after the request stopped observing.
        // No caller task-local deadline is reminted as a new batch deadline.
        runtime.spawn(async move {
            let result = node
                .storage_io
                .agent_files
                .write(move || {
                    owner.check()?;
                    let _source = stage
                        .as_ref()
                        .map(|token| stage::pin(physical.root(), token, &paths))
                        .transpose()?;
                    let result = execute(&physical, machine.as_deref(), &paths, &into);
                    let _ = completed.send(result);
                    drop(owner);
                    Ok(())
                })
                .await;
            // Admission refusal or a panicked/discarded job. There is no lane
            // deadline here: a running physical job, including its reply sender,
            // stays alive even if this supervising task is dropped on shutdown.
            if let Err(why) = result {
                let _ = send.send(Err(why));
            }
        });
        Ok(Some(Batch { receive }))
    }
}

fn execute(
    node: &Node,
    machine: Option<&str>,
    paths: &[String],
    into: &str,
) -> Result<Vec<String>, String> {
    #[cfg(all(test, target_os = "linux"))]
    tests::record_runtime(node.root());
    let Some(machine) = machine else {
        // This chooses the receive directory once, keeps receipts/deduplication
        // and retains files already placed before a later file fails.
        return node.land_local_paths(paths, into);
    };
    let into = (!into.is_empty()).then_some(into);
    // StorageIo entered the actual Node handle on this physical worker. This
    // is the original sequential resident transfer, with no synthetic runtime,
    // board lookup, provider interpretation, progress job or cancel token.
    tokio::runtime::Handle::current().block_on(Box::pin(async {
        let mut landed = Vec::with_capacity(paths.len());
        for path in paths {
            landed.push(
                Box::pin(node.drop_file_resident_until("", path, machine, into, |_| {}, || false))
                    .await?,
            );
        }
        Ok(landed)
    }))
}
