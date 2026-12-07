//! First relay datagram observed during an explicitly armed request window.
use std::{
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use iroh_base::{EndpointId, RelayUrl};

type Key = (EndpointId, EndpointId, RelayUrl);
const MAX_WATCHES: usize = 8;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static WATCHES: Mutex<Vec<(Key, Weak<SendSample>)>> = Mutex::new(Vec::new());

pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

#[derive(Debug, Default)]
pub(super) struct SendSample {
    offered: OnceLock<Instant>,
    queued: OnceLock<Instant>,
    routed: OnceLock<Instant>,
    batch_started: OnceLock<Instant>,
    flushed: OnceLock<Instant>,
}

impl SendSample {
    pub(super) fn queued(&self) -> bool {
        self.queued.set(Instant::now()).is_ok()
    }

    pub(super) fn routed(&self) {
        let _ = self.routed.set(Instant::now());
    }

    pub(super) fn batch_started(&self) {
        let _ = self.batch_started.set(Instant::now());
    }

    pub(super) fn flushed(&self) {
        let _ = self.flushed.set(Instant::now());
    }
}

/// An opt-in sample for the next datagram sent between two endpoints.
/// It records no bytes and is detached when dropped.
pub struct RelaySendWatch {
    sample: Arc<SendSample>,
}

impl RelaySendWatch {
    pub(crate) fn new(source: EndpointId, peer: EndpointId, relay: RelayUrl) -> Option<Self> {
        let mut watches = WATCHES.lock().unwrap_or_else(|p| p.into_inner());
        let key = (source, peer, relay);
        if watches.len() >= MAX_WATCHES || watches.iter().any(|(active, _)| *active == key) {
            return None;
        }
        let sample = Arc::new(SendSample::default());
        watches.push((key, Arc::downgrade(&sample)));
        ACTIVE.store(true, Ordering::Release);
        Some(Self { sample })
    }

    /// When the QUIC socket first offered a datagram to this relay.
    pub fn offered_at(&self) -> Option<Instant> {
        self.sample.offered.get().copied()
    }

    /// When the first send was admitted to the relay transport queue.
    pub fn queued_at(&self) -> Option<Instant> {
        self.sample.queued.get().copied()
    }

    /// When the relay actor resolved the destination's active relay queue.
    pub fn routed_at(&self) -> Option<Instant> {
        self.sample.routed.get().copied()
    }

    /// When the active relay dequeued the batch for the WebSocket sink.
    pub fn batch_started_at(&self) -> Option<Instant> {
        self.sample.batch_started.get().copied()
    }

    /// When the relay client's WebSocket flushed the sampled datagram.
    pub fn flushed_at(&self) -> Option<Instant> {
        self.sample.flushed.get().copied()
    }
}

impl Drop for RelaySendWatch {
    fn drop(&mut self) {
        let mut watches = WATCHES.lock().unwrap_or_else(|p| p.into_inner());
        let sample = Arc::downgrade(&self.sample);
        watches.retain(|(_, active)| !active.ptr_eq(&sample));
        ACTIVE.store(!watches.is_empty(), Ordering::Release);
    }
}

pub(super) fn offered(
    source: EndpointId,
    peer: EndpointId,
    relay: &RelayUrl,
) -> Option<Arc<SendSample>> {
    if !active() {
        return None;
    }
    let watches = WATCHES.lock().unwrap_or_else(|p| p.into_inner());
    let sample = watches.iter().find_map(|((own, dest, url), sample)| {
        (*own == source && *dest == peer && url == relay)
            .then(|| sample.upgrade())
            .flatten()
    })?;
    let _ = sample.offered.set(Instant::now());
    Some(sample)
}
