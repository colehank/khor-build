use std::convert::Infallible;
use std::future::Future;
use std::io::{self, IoSlice, Read};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Buf, Bytes};
use http_body_util::BodyExt;
use hyper::body::{Body, Incoming};
use hyper::rt::{Read as HttpRead, ReadBufCursor, Write as HttpWrite};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use khor_catalog::msg;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::{Instant, Sleep};

use super::{Reply, response_body::ResponseBody};

const CONNECTION_LIMIT: usize = 96;
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const IO_IDLE: Duration = Duration::from_secs(15);
const JSON_TIME: Duration = Duration::from_secs(120);
const UPLOAD_TIME: Duration = Duration::from_secs(600);
const SMALL_BODY: u64 = 64 * 1024;

const TERMINAL_WORKERS: usize = 4;
const INTERACTIVE_WORKERS: usize = 4;
const DOCUMENT_WORKERS: usize = 1;
const UPLOAD_WORKERS: usize = 2;

type Job = Box<dyn FnOnce() + Send>;

struct Lane {
    active: Arc<Semaphore>,
    waiting: Semaphore,
    work: mpsc::SyncSender<Job>,
}

impl Lane {
    fn new(name: &str, active: usize, waiting: usize) -> io::Result<Self> {
        let (work, receiver) = mpsc::sync_channel::<Job>(active);
        let receiver = Arc::new(Mutex::new(receiver));
        // Keep large replies on this lane's fixed workers. Shared admission
        // alone spread one document seat's retained buffers across otherwise
        // idle allocator arenas. The total remains 4 + 4 + 1 + 2 workers.
        // Disk work can still outlive a client without blocking runtime exit.
        for index in 0..active {
            let receiver = receiver.clone();
            std::thread::Builder::new()
                .name(format!("khor-web-{name}-{index}"))
                .spawn(move || {
                    loop {
                        let job = receiver.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        match job {
                            Ok(job) => job(),
                            Err(_) => break,
                        }
                    }
                })?;
        }
        Ok(Self {
            active: Arc::new(Semaphore::new(active)),
            waiting: Semaphore::new(waiting),
            work,
        })
    }

    async fn admit(&self) -> Option<OwnedSemaphorePermit> {
        if let Ok(slot) = self.active.clone().try_acquire_owned() {
            return Some(slot);
        }
        let _waiting = self.waiting.try_acquire().ok()?;
        tokio::time::timeout(Duration::from_secs(2), self.active.clone().acquire_owned())
            .await
            .ok()?
            .ok()
    }
}

struct Managed {
    client: khor_gui_core::client::Client,
    _startup: khor_gui_core::client::Startup,
}

pub(super) struct Dispatch {
    root: PathBuf,
    resident: Option<Weak<khor_node::Node>>,
    managed: Option<Arc<Managed>>,
    loopback: bool,
    views: Arc<super::view_lifetime::Views>,
    terminal: Lane,
    interactive: Lane,
    documents: Lane,
    uploads: Lane,
}

impl Dispatch {
    pub(super) fn with_resident(
        root: PathBuf,
        node: &Arc<khor_node::Node>,
        loopback: bool,
    ) -> io::Result<Self> {
        let (client, startup) = khor_gui_core::client::Client::starting(root.clone());
        startup.ready(node).map_err(io::Error::other)?;
        let mut dispatch = Self::new(root, Some(Arc::downgrade(node)), loopback)?;
        dispatch.managed = Some(Arc::new(Managed {
            client,
            _startup: startup,
        }));
        Ok(dispatch)
    }

    pub(super) fn new(
        root: PathBuf,
        resident: Option<Weak<khor_node::Node>>,
        loopback: bool,
    ) -> io::Result<Self> {
        let views = Arc::new(super::view_lifetime::Views::new(root.clone()));
        Ok(Self {
            root,
            resident,
            managed: None,
            loopback,
            views,
            terminal: Lane::new("term", TERMINAL_WORKERS, 0)?,
            // A browser can fetch several page assets at once.
            interactive: Lane::new("ui", INTERACTIVE_WORKERS, 8)?,
            documents: Lane::new("doc", DOCUMENT_WORKERS, 0)?,
            uploads: Lane::new("up", UPLOAD_WORKERS, 0)?,
        })
    }

    async fn reap_views(&self) {
        loop {
            self.views.wait_for_view().await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let Some(slot) = self.interactive.admit().await else {
                continue;
            };
            // Checking the key may block on the shared filesystem. The
            // worker keeps the slot until it finishes even during shutdown.
            let views = self.views.clone();
            let (finished, wait) = oneshot::channel();
            if self
                .interactive
                .work
                .try_send(Box::new(move || {
                    views.reap();
                    drop(slot);
                    let _ = finished.send(());
                }))
                .is_ok()
            {
                let _ = wait.await;
            }
        }
    }
}

pub(super) async fn serve(listener: TcpListener, dispatch: Dispatch) {
    let dispatch = Arc::new(dispatch);
    tokio::select! {
        _ = accept_connections(listener, dispatch.clone()) => {}
        _ = dispatch.reap_views() => {}
    }
}

async fn accept_connections(listener: TcpListener, dispatch: Arc<Dispatch>) {
    let connections = Arc::new(Semaphore::new(CONNECTION_LIMIT));
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(connection) => connection,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(connection) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let dispatch = dispatch.clone();
        tokio::spawn(async move {
            let _connection = connection;
            let service = service_fn(|request| dispatch.request(request));
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .max_buf_size(32 * 1024)
                .title_case_headers(true)
                .serve_connection(ConnectionIo::new(stream), service)
                .await;
        });
    }
}

impl Dispatch {
    fn lane(&self, command: &str, body_size: Option<u64>) -> (&Lane, Duration) {
        if raw_upload(command) {
            return (&self.uploads, UPLOAD_TIME);
        }
        if matches!(command, "term_drop" | "term_drop_items") {
            return (&self.uploads, JSON_TIME);
        }
        if body_size.is_none_or(|size| size > SMALL_BODY)
            || matches!(
                command,
                "read_text" | "write_text" | "merge_text" | "file_resource_open"
            )
        {
            return (&self.documents, JSON_TIME);
        }
        let interactive_terminal = matches!(
            command,
            "term_ready"
                | "term_ended"
                | "term_key"
                | "term_resize"
                | "term_stream"
                | "term_wait"
                | "term_leave"
                | "term_drop_cancel"
                | "term_drop_progress"
                | "file_handoff_cancel"
                | "stop_transfer"
        );
        let lane = if interactive_terminal {
            &self.terminal
        } else {
            &self.interactive
        };
        (lane, JSON_TIME)
    }

    async fn request(
        &self,
        request: Request<Incoming>,
    ) -> Result<Response<ResponseBody>, Infallible> {
        let command = request.uri().path().strip_prefix("/api/").unwrap_or("");
        let (lane, duration) = self.lane(command, request.body().size_hint().upper());
        let Some(slot) = lane.admit().await else {
            let busy = Reply::refused(503, msg::web_request_busy().to_owned());
            return Ok(busy.into_response(None, !request.body().is_end_stream()));
        };
        let root = self.root.clone();
        let resident = self.resident.clone();
        let managed = self.managed.clone();
        let loopback = self.loopback;
        let views = self.views.clone();
        let (head, incoming) = request.into_parts();
        let runtime = Handle::current();
        let end = Instant::now() + duration;
        let (reply_tx, reply_rx) = oneshot::channel();
        let queued = lane.work.try_send(Box::new(move || {
            let mut body = BodyReader::new(&runtime, incoming, end);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                super::answer_managed(
                    &runtime,
                    &root,
                    resident.as_ref(),
                    managed.as_ref().map(|owner| &owner.client),
                    loopback,
                    &views,
                    &head,
                    &mut body,
                )
            }));
            let reply = if body.timed_out {
                Reply::refused(408, msg::web_body_timeout().to_owned())
            } else {
                result.unwrap_or_else(|_| Reply::refused(500, "panic in handler".into()))
            };
            let _ = reply_tx.send(reply.into_response(Some(slot), !body.complete()));
        }));
        let response = match queued {
            Ok(()) => reply_rx.await.ok(),
            Err(_) => None,
        }
        .unwrap_or_else(|| {
            Reply::refused(500, "Web handler stopped".into()).into_response(None, true)
        });
        Ok(response)
    }
}

pub(super) fn raw_upload(command: &str) -> bool {
    matches!(
        command,
        "upload" | "chat_put" | "term_drop_stage" | "term_drop_stage_into"
    )
}

struct BodyReader<'a> {
    runtime: &'a Handle,
    incoming: Incoming,
    chunk: Bytes,
    end: Instant,
    timed_out: bool,
    failed: bool,
}

impl<'a> BodyReader<'a> {
    fn new(runtime: &'a Handle, incoming: Incoming, end: Instant) -> Self {
        Self {
            runtime,
            incoming,
            chunk: Bytes::new(),
            end,
            timed_out: false,
            failed: false,
        }
    }

    fn complete(&self) -> bool {
        !self.failed && self.chunk.is_empty() && self.incoming.is_end_stream()
    }

    fn timeout(&mut self) -> io::Error {
        self.timed_out = true;
        self.failed = true;
        io::Error::new(io::ErrorKind::TimedOut, "Web request body timed out")
    }
}

impl Read for BodyReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.complete() || out.is_empty() {
            return Ok(0);
        }
        if Instant::now() >= self.end {
            return Err(self.timeout());
        }
        while self.chunk.is_empty() {
            let until = self.end.min(Instant::now() + IO_IDLE);
            let frame = self
                .runtime
                .block_on(async { tokio::time::timeout_at(until, self.incoming.frame()).await });
            match frame {
                Ok(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        self.chunk = data;
                    }
                }
                Ok(None) => return Ok(0),
                Ok(Some(Err(error))) => {
                    self.failed = true;
                    return Err(io::Error::other(error));
                }
                Err(_) => return Err(self.timeout()),
            }
        }
        let count = out.len().min(self.chunk.len());
        self.chunk.copy_to_slice(&mut out[..count]);
        Ok(count)
    }
}

struct ConnectionIo {
    stream: TokioIo<TcpStream>,
    write_idle: Option<Pin<Box<Sleep>>>,
}

impl ConnectionIo {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream: TokioIo::new(stream),
            write_idle: None,
        }
    }

    fn written<T>(
        &mut self,
        cx: &mut Context<'_>,
        result: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if result.is_ready() {
            self.write_idle = None;
            return result;
        }
        let timer = self
            .write_idle
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(IO_IDLE)));
        if timer.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Web response write timed out",
            )));
        }
        Poll::Pending
    }
}

impl HttpRead for ConnectionIo {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_read(cx, buf)
    }
}

impl HttpWrite for ConnectionIo {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_write(cx, buf);
        this.written(cx, result)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_write_vectored(cx, bufs);
        this.written(cx, result)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_flush(cx);
        this.written(cx, result)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_shutdown(cx);
        this.written(cx, result)
    }
}
