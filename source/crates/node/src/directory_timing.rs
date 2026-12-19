//! Opt-in, same-process timing for a directory opened from the app.
use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use tokio::sync::watch;

#[derive(Clone, Copy)]
pub enum Stage {
    CommandEntered,
    OpenStarted,
    OpenFinished,
    OpenFailed,
    IpcStarted,
    IpcConnected,
    IpcWriting,
    IpcWritten,
    ResidentQueued,
    ResidentReceived,
    DirectoryStarted,
    DialLockWaiting,
    DialLockAcquired,
    HandshakeStarted,
    ConnectionReady,
    EarlyStreamOpening,
    EarlyStreamOpened,
    EarlyRequestWritten,
    EarlyResponseReceived,
    StreamOpening,
    StreamOpened,
    RequestWritten,
    QuicStreamFrameSeen,
    RelayDatagramOffered,
    RelayDatagramQueued,
    RelayDatagramRouted,
    RelayDatagramBatchStarted,
    RelayDatagramFlushed,
    RelayRepairRequested,
    TransportConfirmed,
    ResponseReceived,
    BackupStarted,
    BackupReplied,
    StreamRetry,
    Replied,
}

const STAGES: [&str; Stage::Replied as usize + 1] = [
    "command_entered",
    "open_started",
    "open_finished",
    "open_failed",
    "ipc_started",
    "ipc_connected",
    "ipc_writing",
    "ipc_written",
    "resident_queued",
    "resident_received",
    "directory_started",
    "dial_lock_waiting",
    "dial_lock_acquired",
    "handshake_started",
    "connection_ready",
    "early_stream_opening",
    "early_stream_opened",
    "early_request_written",
    "early_response_received",
    "stream_opening",
    "stream_opened",
    "request_written",
    "quic_stream_frame_seen",
    "relay_datagram_offered",
    "relay_datagram_queued",
    "relay_datagram_routed",
    "relay_datagram_batch_started",
    "relay_datagram_flushed",
    "relay_repair_requested",
    "transport_confirmed",
    "response_received",
    "backup_started",
    "backup_replied",
    "stream_retry",
    "replied",
];

type Marks = [Option<u64>; STAGES.len()];

pub(crate) struct Trace {
    started: Instant,
    marks: watch::Sender<Marks>,
}

impl Trace {
    fn new() -> (Arc<Self>, watch::Receiver<Marks>) {
        let (marks, updates) = watch::channel([None; STAGES.len()]);
        (
            Arc::new(Self {
                started: Instant::now(),
                marks,
            }),
            updates,
        )
    }

    pub(crate) fn mark(&self, stage: Stage) {
        self.mark_at(stage, Instant::now());
    }

    fn mark_at(&self, stage: Stage, at: Instant) {
        let elapsed = at.saturating_duration_since(self.started).as_micros() as u64;
        self.marks.send_if_modified(|marks| {
            let value = &mut marks[stage as usize];
            if value.is_some() {
                return false;
            }
            *value = Some(elapsed);
            true
        });
    }

    pub(crate) fn scope<F: Future>(self: Arc<Self>, work: F) -> impl Future<Output = F::Output> {
        TIMING.scope(self, work)
    }
}

/// Samples the held connection and one datagram during the request window.
/// The QUIC counter is connection/path-wide, so concurrent streams may
/// contribute to it. The relay queue and flush marks share one sample.
pub(crate) struct RelaySend {
    trace: Arc<Trace>,
    watch: iroh::endpoint::RelaySendWatch,
    path: iroh::endpoint::PathId,
    stream_frames: u64,
}

impl RelaySend {
    pub(crate) fn begin(
        trace: Arc<Trace>,
        endpoint: &iroh::Endpoint,
        conn: &iroh::endpoint::Connection,
    ) -> Option<Self> {
        let paths = conn.paths();
        let path = paths.iter().find(|p| p.is_selected() && p.is_relay())?;
        let iroh::TransportAddr::Relay(url) = path.remote_addr() else {
            return None;
        };
        let watch = endpoint.watch_relay_send(conn.remote_id(), url.clone())?;
        Some(Self {
            trace,
            watch,
            path: path.id(),
            stream_frames: path.stats().frame_tx.stream,
        })
    }

    pub(crate) fn observe(&self, conn: &iroh::endpoint::Connection) {
        for (stage, at) in [
            (Stage::RelayDatagramOffered, self.watch.offered_at()),
            (Stage::RelayDatagramQueued, self.watch.queued_at()),
            (Stage::RelayDatagramRouted, self.watch.routed_at()),
            (
                Stage::RelayDatagramBatchStarted,
                self.watch.batch_started_at(),
            ),
            (Stage::RelayDatagramFlushed, self.watch.flushed_at()),
        ] {
            if let Some(at) = at {
                self.trace.mark_at(stage, at);
            }
        }
        if conn
            .paths()
            .iter()
            .any(|path| path.id() == self.path && path.stats().frame_tx.stream > self.stream_frames)
        {
            self.trace.mark(Stage::QuicStreamFrameSeen);
        }
    }
}

tokio::task_local! {
    static TIMING: Arc<Trace>;
}

type SocketPair = (SocketAddr, SocketAddr);

// The app and its resident share a process on iOS. Match the two ends by
// their loopback socket pair. Older residents get the usual request frame.
static HANDOFFS: LazyLock<Mutex<HashMap<SocketPair, Arc<Trace>>>> = LazyLock::new(Mutex::default);

pub fn mark(stage: Stage) {
    let _ = TIMING.try_with(|trace| trace.mark(stage));
}

pub(crate) fn current() -> Option<Arc<Trace>> {
    TIMING.try_with(Clone::clone).ok()
}

/// Recorded by the WebView and carried with the real directory invocation.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiTiming {
    pub id: u64,
    pub clicked_at: u64,
    pub invoked_at: u64,
}

/// Captured at Tauri's invoke handler, before it schedules the directory command.
pub fn note_native_dispatch(root: &Path, timing: UiTiming, at: i64) {
    let line = format!(
        "directory ui stage {}",
        serde_json::json!({"id": timing.id, "stage": "native_dispatch", "at": at})
    );
    let _ = crate::doctor::note_face(root, &line);
}

pub async fn record<T>(root: &Path, timing: Option<UiTiming>, work: impl Future<Output = T>) -> T {
    let Some(timing) = timing else {
        return work.await;
    };
    let command_at = crate::now_ms();
    let (trace, updates) = Trace::new();
    tokio::spawn(persist(root.to_owned(), timing, command_at, updates));
    trace.mark(Stage::CommandEntered);
    let result = trace.clone().scope(work).await;
    trace.mark(Stage::Replied);
    result
}

// A cumulative snapshot lets the writer coalesce bursts without losing any
// stages. It owns no Trace, so cancellation closes it after the last mark.
async fn persist(
    root: std::path::PathBuf,
    timing: UiTiming,
    command_at: u64,
    mut updates: watch::Receiver<Marks>,
) {
    let mut written = [None; STAGES.len()];
    let mut ui = Some(timing);
    while updates.changed().await.is_ok() {
        let marks = *updates.borrow_and_update();
        let root = root.clone();
        let ui = ui.take();
        let write = tokio::task::spawn_blocking(move || {
            let id = timing.id;
            if let Some(ui) = ui {
                for (stage, at) in [("clicked", ui.clicked_at), ("invoked", ui.invoked_at)] {
                    let line = format!(
                        "directory ui stage {}",
                        serde_json::json!({"id": id, "stage": stage, "at": at})
                    );
                    let _ = crate::doctor::note_face(&root, &line);
                }
            }
            for ((stage, mark), previous) in STAGES.into_iter().zip(marks).zip(written) {
                if let (Some(elapsed_us), None) = (mark, previous) {
                    let line = format!(
                        "directory native stage {}",
                        serde_json::json!({ "id": id, "command_at": command_at, "stage": stage, "elapsed_us": elapsed_us })
                    );
                    let _ = crate::doctor::note_face(&root, &line);
                }
            }
        });
        let _ = write.await;
        written = marks;
    }
}

pub(crate) struct HandoffGuard(SocketPair);

impl Drop for HandoffGuard {
    fn drop(&mut self) {
        HANDOFFS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

pub(crate) fn handoff(stream: &tokio::net::TcpStream) -> Option<HandoffGuard> {
    let timing = current()?;
    let key = (stream.local_addr().ok()?, stream.peer_addr().ok()?);
    HANDOFFS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, timing);
    Some(HandoffGuard(key))
}

pub(crate) fn receive(pair: SocketPair) -> Option<Arc<Trace>> {
    let trace = HANDOFFS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&pair)?;
    trace.mark(Stage::ResidentReceived);
    Some(trace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn one_directory_trace_follows_its_local_request_to_the_resident() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (trace, _updates) = Trace::new();
        let client = TIMING.scope(trace.clone(), async {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            mark(Stage::IpcConnected);
            let _guard = handoff(&stream).unwrap();
            mark(Stage::IpcWriting);
            stream.write_all(&[1]).await.unwrap();
            mark(Stage::IpcWritten);
            assert_eq!(stream.read_u8().await.unwrap(), 2);
        });
        let resident = async {
            let (mut stream, peer) = listener.accept().await.unwrap();
            assert_eq!(stream.read_u8().await.unwrap(), 1);
            let pair = (peer, stream.local_addr().unwrap());
            let received = receive(pair).unwrap();
            assert!(Arc::ptr_eq(&trace, &received));
            received
                .scope(async { mark(Stage::DirectoryStarted) })
                .await;
            stream.write_all(&[2]).await.unwrap();
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(client, resident);
        })
        .await
        .unwrap();

        let marks = trace.marks.borrow();
        let writing = marks[Stage::IpcWriting as usize].unwrap();
        let received = marks[Stage::ResidentReceived as usize].unwrap();
        let started = marks[Stage::DirectoryStarted as usize].unwrap();
        assert!(writing <= received && received <= started);
        assert!(
            !HANDOFFS
                .lock()
                .unwrap()
                .keys()
                .any(|(_, local)| *local == address)
        );
    }

    #[tokio::test]
    async fn blocked_directory_logs_progress_before_cancellation() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".khor")).unwrap();
        let command_root = root.path().to_owned();
        let command = tokio::spawn(async move {
            let timing = UiTiming {
                id: 17,
                clicked_at: 10,
                invoked_at: 12,
            };
            note_native_dispatch(&command_root, timing, 13);
            record(&command_root, Some(timing), async {
                mark(Stage::OpenStarted);
                mark(Stage::DialLockWaiting);
                std::future::pending::<()>().await;
            })
            .await;
        });
        let notes = crate::doctor::face_notes_path(root.path());
        let text = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let text = std::fs::read_to_string(&notes).unwrap_or_default();
                if text.contains("\"stage\":\"dial_lock_waiting\"") {
                    break text;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(text.contains("\"id\":17"));
        assert!(text.contains("\"stage\":\"clicked\""));
        assert!(text.contains("\"stage\":\"invoked\""));
        assert!(text.contains("\"stage\":\"native_dispatch\""));
        assert!(text.contains("\"stage\":\"command_entered\""));
        assert!(text.contains("\"stage\":\"open_started\""));
        assert!(!text.contains("\"stage\":\"replied\""));
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
    }
}
