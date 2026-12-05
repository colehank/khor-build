//! One physical home for the single admitted document lane's heavy values.
//! The Tokio bridge owns admission and shutdown; this idle thread has no
//! periodic work and never holds a metadata or root lease between jobs.
use crate::doc_transfer_state::{Context, Error};
use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{Mutex, mpsc},
};

type Work = Box<dyn FnOnce() + Send>;
static WORKER: Mutex<Option<mpsc::SyncSender<Work>>> = Mutex::new(None);

fn sender() -> Result<mpsc::SyncSender<Work>, Error> {
    let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(sender) = worker.as_ref() {
        return Ok(sender.clone());
    }
    let (sender, jobs) = mpsc::sync_channel::<Work>(1);
    // Use the platform's original default thread stack. No accepted job is
    // detached from its runtime: run() is called by the unabortable bridge.
    std::thread::Builder::new()
        .name("khor-doc-io".into())
        .spawn(move || {
            while let Ok(job) = jobs.recv() {
                job();
            }
        })
        .map_err(|e| format!("document transfer physical worker: {e}"))?;
    *worker = Some(sender.clone());
    Ok(sender)
}

pub(super) fn run<T: Send + 'static>(
    runtime: tokio::runtime::Handle,
    context: Context,
    job: impl FnOnce(&Context) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let (reply, receive) = mpsc::sync_channel(1);
    let work = Box::new(move || {
        let value = catch_unwind(AssertUnwindSafe(move || {
            // Pair and document helpers retain the original caller's runtime
            // context. Leases, Loaded values and Context are all dropped on
            // this same physical thread before the bridge can release WORK.
            let _entered = runtime.enter();
            let result = job(&context);
            drop(context);
            result
        }));
        let _ = reply.send(value);
    });
    if sender()?.send(work).is_err() {
        // This job was not delivered. Do not replay it; allow a later caller
        // to create a fresh worker after an unexpected channel failure.
        *WORKER.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Err("document transfer physical worker unavailable".into());
    }
    match receive.recv() {
        Ok(Ok(result)) => result,
        // Preserve the original spawn_blocking JoinError path and keep the
        // physical worker healthy for the next admitted job.
        Ok(Err(panic)) => resume_unwind(panic),
        Err(_) => Err("document transfer physical worker lost its result".into()),
    }
}
