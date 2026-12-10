//! Resident maintenance stays with its actual physical owner after async cancellation.
use crate::Node;
use std::sync::Arc;

impl Node {
    /// Each existing maintenance loop awaits one physical job at a time. Reuse
    /// its resident blocking pool, without another queue, seat, or deadline.
    /// The real owner outlives an aborted service future and any captured store
    /// fence until I/O completes or a cancelled queued job is discarded.
    pub(crate) async fn resident_work<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(Arc<Node>) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.require_serving()?;
        let owner = crate::face_io::Owner::node(self.clone())?;
        let node = self.clone();
        owner
            .spawn(None, move || work(node))
            .await
            .map_err(|_| "RuntimeShutDown".to_owned())?
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "resident_work_tests.rs"]
mod tests;
