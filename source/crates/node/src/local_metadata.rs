//! Bounded physical reads of the local resident's published metadata.
use tokio::{
    sync::{Semaphore, oneshot},
    time::Instant,
};

static READING: Semaphore = Semaphore::const_new(1);
pub(crate) const PENDING_READS: usize = 8;
static WAITING: Semaphore = Semaphore::const_new(PENDING_READS);

pub(crate) fn timed_out() -> String {
    "local resident metadata read did not finish before its deadline".into()
}

pub(crate) async fn read<T: Send + 'static>(
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    read_until(Some(Instant::now() + crate::ipc::DEADLINE_LOCAL), run).await
}

/// Startup keeps its original uncapped read unless its caller has a deadline.
pub(crate) async fn read_until<T: Send + 'static>(
    by: Option<Instant>,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let by = crate::deadline::earlier(by);
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| "too many pending local resident metadata reads")?;
    let permit = crate::deadline::wait(by, READING.acquire())
        .await
        .map_err(|_| timed_out())?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let (send, receive) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        // Cancellation cannot free a seat while physical I/O still owns it.
        let _permit = permit;
        // A cancelled/expired job queued in the blocking pool never starts I/O.
        if send.is_closed() || crate::deadline::expired(by) {
            return;
        }
        let result = run();
        drop(_permit);
        let _ = send.send(result);
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| timed_out())?
        .map_err(|error| error.to_string())?
}

/// A running older node has already settled this channel. Reading it cannot
/// create an identity or repair a missing/corrupt file. Keep the original wire
/// selector when there is no verifiable canonical publication to use.
pub(crate) async fn existing_channel_until(
    root: &std::path::Path,
    by: Option<Instant>,
) -> Result<Option<String>, String> {
    let path = root.join(".khor/channel");
    read_until(by, move || {
        use std::io::Read;

        let Ok(file) = std::fs::File::open(path) else {
            return Ok(None);
        };
        // valid_channel's existing canonical format is at most 128 bytes.
        // Read one extra byte to detect an enlarged publication.
        let mut bytes = Vec::with_capacity(129);
        if file.take(129).read_to_end(&mut bytes).is_err() || bytes.len() > 128 {
            return Ok(None);
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(None);
        };
        let kept = text.trim();
        Ok(khor_sync::chat::channel_of_machine(kept).filter(|name| name == kept))
    })
    .await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "local_metadata_tests.rs"]
mod tests;
