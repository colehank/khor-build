//! Borrowing a machine's network (docs/NET.md 借网): a paired peer opens
//! a byte pipe through this machine to some `host:port` this machine can
//! reach. One exit is one layer, and a layer does not know its consumers
//! — the same tunnel carries a browser window's bytes and a session's
//! bytes alike (docs/NET.md 出口是一层).
//!
//! **Why a second ALPN and not another `Request` variant.** The main
//! `khor/0` protocol is strict request-reply: the server reads a whole
//! frame to FIN, answers, closes the stream. A tunnel is the opposite —
//! a long-lived duplex stream that never sees FIN until the far side
//! hangs up — so it cannot live inside a `read_to_end` handler. It gets
//! its own ALPN ([`endpoint::TUNNEL_ALPN`]); the old road is untouched.
//!
//! **The per-stream handshake.** A dialer opens a bi stream and writes a
//! length-prefixed target, and the exit answers with one status byte
//! before any payload flows. The byte is not decoration: without it a
//! refusal is a bare connection reset, which reads exactly like a dead
//! endpoint — and the ledger's control-group rule needs the refusal to
//! be legible as *the gate*, distinct from "the machine is gone". So a
//! not-paired dial gets [`REFUSED`] and an unreachable target gets
//! [`NO_ROUTE`], each a fact the caller can name.

use std::sync::Arc;

use khor_catalog::msg;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::{Duration, Instant};

use iroh::Endpoint;
use iroh::endpoint::{Connection, PathId, RecvStream, SendStream};

pub(crate) const RELAY_DEMAND_AFTER: Duration = Duration::from_millis(500);

/// A dialer that asks for more than this in one target header is
/// malformed, not ambitious — a real `host:port` is well under it, and
/// the cap keeps a hostile peer from making us buffer.
const TARGET_MAX: usize = 256;

/// The exit's one-byte answer, sent before any payload.
pub const OK: u8 = 0;
/// The dialer is not in this machine's device table (docs/NET.md 入网).
pub const REFUSED: u8 = 1;
/// The target is well-formed but the exit could not reach it.
pub const NO_ROUTE: u8 = 2;

/// How long the exit waits on the TCP connect to the target before
/// calling it unreachable. Long enough for a real far host, short
/// enough that a black hole does not pin the stream.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Writes the target header a dialer sends first: a `u16` length then the
/// `host:port` bytes.
async fn write_target(send: &mut SendStream, target: &str) -> Result<(), String> {
    let bytes = target.as_bytes();
    if bytes.len() > TARGET_MAX {
        return Err(msg::tunnel_target_too_long().into());
    }
    send.write_all(&(bytes.len() as u16).to_be_bytes())
        .await
        .map_err(msg::tunnel_bad_handshake)?;
    send.write_all(bytes)
        .await
        .map_err(msg::tunnel_bad_handshake)?;
    Ok(())
}

/// Reads the target header on the exit side. An oversized length is
/// refused before the bytes are read, so a lie about the length cannot
/// make us buffer past the cap.
pub(crate) async fn read_target(recv: &mut RecvStream) -> Result<String, String> {
    let mut len = [0u8; 2];
    recv.read_exact(&mut len)
        .await
        .map_err(msg::tunnel_bad_handshake)?;
    let len = u16::from_be_bytes(len) as usize;
    if len > TARGET_MAX {
        return Err(msg::tunnel_target_too_long().into());
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf)
        .await
        .map_err(msg::tunnel_bad_handshake)?;
    String::from_utf8(buf).map_err(msg::tunnel_bad_handshake)
}

/// Where a lease's pipes go: a wire the resident holds and re-opens as
/// it must (`crate::wires`) — fetched for each new pipe, so a lease
/// outlives the death of any one connection under it.
pub(crate) type WireSource = Arc<
    dyn Fn() -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(Arc<Endpoint>, Connection), String>>
                    + Send,
            >,
        > + Send
        + Sync,
>;

/// A held tunnel to one exit. Streams are opened through it via [`dial`]
/// and borrow its connection, so a caller keeps the `Borrow` alive for
/// as long as any stream runs. One `Borrow` is one lease — many streams
/// share it (docs/NET.md 出口是一层：一台出口一个 lease，多消费者共享).
///
/// **Two shapes, by who holds the connection.** A one-shot CLI or test
/// dials a fresh endpoint and one connection the `Borrow` keeps alive
/// for its life. The resident holds the exit's tunnel wire in its
/// registry, and the `Borrow` asks for the current one per pipe: a wire
/// retired for silence or replaced with fresh ears is not the lease's
/// end — the next pipe dials a new one, and a page or a terminal pipe
/// opened afterwards just works (round NET-FIX).
pub struct Borrow {
    lease: Lease,
    node: std::sync::Weak<crate::Node>,
}

enum Lease {
    Fixed(Arc<Endpoint>, Connection),
    Held(WireSource),
}

impl Borrow {
    /// A borrow that owns the endpoint it dialed from (CLI/test).
    pub fn new(ep: iroh::Endpoint, conn: Connection) -> Self {
        Self::on_shared(Arc::new(ep), conn)
    }

    /// A borrow on the resident's endpoint.
    pub(crate) fn on_shared(ep: Arc<Endpoint>, conn: Connection) -> Self {
        Borrow {
            lease: Lease::Fixed(ep, conn),
            node: std::sync::Weak::new(),
        }
    }

    /// A borrow whose pipes go over whatever wire `source` holds now.
    pub(crate) fn on_wire(source: WireSource, node: std::sync::Weak<crate::Node>) -> Self {
        Borrow {
            lease: Lease::Held(source),
            node,
        }
    }

    /// Opens one pipe through this lease to `target`.
    pub async fn open(&self, target: &str) -> Result<(SendStream, RecvStream), String> {
        let (send, recv, _, _) = self.open_pipe(target).await?;
        Ok((send, recv))
    }

    async fn open_pipe(
        &self,
        target: &str,
    ) -> Result<(SendStream, RecvStream, Arc<Endpoint>, Connection), String> {
        let (ep, conn) = match &self.lease {
            Lease::Fixed(ep, conn) => (ep.clone(), conn.clone()),
            Lease::Held(source) => source().await?,
        };
        let node = self.node.upgrade();
        let road = ActivePath {
            endpoint: &ep,
            connection: &conn,
            node: node.as_deref(),
        };
        let (send, recv) = dial_inner(&conn, target, Some(road)).await?;
        Ok((send, recv, ep, conn))
    }

    async fn splice(
        &self,
        send: SendStream,
        recv: RecvStream,
        tcp: tokio::net::TcpStream,
        endpoint: &Endpoint,
        connection: &Connection,
    ) {
        let node = self.node.upgrade();
        splice(
            send,
            recv,
            tcp,
            Some(ActivePath {
                endpoint,
                connection,
                node: node.as_deref(),
            }),
        )
        .await;
    }
}

/// The dialer half: connect the tunnel ALPN, ask for `target`, and return
/// the stream halves once the exit says [`OK`]. A refusal or an
/// unreachable target comes back as an `Err` naming which — never as a
/// bare stream that then mysteriously carries nothing.
///
/// The caller owns `ep`; the returned streams borrow the connection, so
/// the caller keeps `conn` alive for as long as it splices bytes.
pub async fn dial(conn: &Connection, target: &str) -> Result<(SendStream, RecvStream), String> {
    dial_inner(conn, target, None).await
}

async fn dial_inner(
    conn: &Connection,
    target: &str,
    road: Option<ActivePath<'_>>,
) -> Result<(SendStream, RecvStream), String> {
    let started = std::env::var_os("KHOR_NET_DIAGNOSTICS").map(|_| Instant::now());
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
    let mut status = [0u8; 1];
    let exchange = async {
        write_target(&mut send, target).await?;
        recv.read_exact(&mut status)
            .await
            .map_err(msg::tunnel_bad_handshake)
    };
    if let Some(road) = road {
        // The browser has already asked for a connection. Keep recovery
        // active while the target header is in flight, before splice starts.
        let mut demand = PathDemand {
            pending: pending_demand(road),
            ..PathDemand::default()
        };
        watch_path(exchange, road, &mut demand).await?;
    } else {
        exchange.await?;
    }
    match status[0] {
        OK => {
            khor_net::carry::observe_lifecycle(conn.remote_id(), "tunnel_stream_ready", || {
                serde_json::json!({"wire": conn.stable_id(), "stream": send.id().to_string(),
                    "alpn": String::from_utf8_lossy(conn.alpn()),
                    "connection_tag": crate::link::connection_trace_tag(conn),
                    "elapsed_us": started.map(|at| at.elapsed().as_micros())})
            });
            Ok((send, recv))
        }
        REFUSED => Err(msg::not_paired().into()),
        NO_ROUTE => Err(msg::tunnel_no_route(target)),
        other => Err(msg::tunnel_bad_status(other)),
    }
}

/// The exit half of one accepted bi stream: read the target, gate on
/// pairing, connect, answer with the status byte, then splice bytes both
/// ways until either side hangs up. `paired` is asked per stream so the
/// verdict rides the stream that carries it.
pub async fn serve_stream(
    send: SendStream,
    mut recv: RecvStream,
    paired: bool,
) -> Result<(), String> {
    let target = read_target(&mut recv).await?;
    serve_target(send, recv, &target, paired, None).await
}

#[derive(Clone, Copy)]
pub(crate) struct ActivePath<'a> {
    pub endpoint: &'a Endpoint,
    pub connection: &'a Connection,
    pub node: Option<&'a crate::Node>,
}

/// [`serve_stream`] once its target is read: the resident reads it first
/// to tell a hop's ask from an exit's target (`crate::hop`).
pub(crate) async fn serve_target(
    mut send: SendStream,
    recv: RecvStream,
    target: &str,
    paired: bool,
    road: Option<ActivePath<'_>>,
) -> Result<(), String> {
    if !paired {
        let _ = send.write_all(&[REFUSED]).await;
        let _ = send.finish();
        return Ok(());
    }
    let tcp =
        match tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(target)).await {
            Ok(Ok(tcp)) => tcp,
            // Both "connect errored" and "connect timed out" are the same
            // fact to the dialer: the exit's network could not reach there.
            _ => {
                let _ = send.write_all(&[NO_ROUTE]).await;
                let _ = send.finish();
                return Ok(());
            }
        };
    send.write_all(&[OK]).await.map_err(|e| e.to_string())?;
    splice(send, recv, tcp, road).await;
    Ok(())
}

/// Copies bytes both ways between the QUIC stream halves and the TCP
/// stream, and propagates each half-close: when the QUIC peer stops
/// sending, the TCP side sees EOF (we `shutdown` its write side); when
/// the TCP side stops, the QUIC send is finished. Neither direction waits
/// on the other — a one-way stream (a long download) must not stall
/// because the request direction went quiet.
///
/// The same code serves both ends: `recv` always drains to `tcp` and
/// `tcp` always feeds `send`, whether `tcp` is the target (exit side) or
/// the browser (proxy side) — the roles are symmetric.
async fn splice(
    mut send: SendStream,
    mut recv: RecvStream,
    tcp: tokio::net::TcpStream,
    road: Option<ActivePath<'_>>,
) {
    // A terminal's keystroke is one small write: never held for an ack.
    let _ = tcp.set_nodelay(true);
    let (mut tr, mut tw) = tcp.into_split();
    let up = async {
        let _ = tokio::io::copy(&mut recv, &mut tw).await;
        let _ = tw.shutdown().await;
    };
    let down = async {
        let progress = match road {
            Some(road) => copy_to_wire(&mut tr, &mut send, road)
                .await
                .ok()
                .map(|demand| (road, demand)),
            None => {
                let _ = tokio::io::copy(&mut tr, &mut send).await;
                None
            }
        };
        if send.finish().is_ok()
            && let Some((road, mut demand)) = progress
            && (demand.pending.is_some() || demand.repair.is_some())
        {
            // The local writer can half-close while its final bytes and FIN
            // still need transport recovery. The response half remains active.
            let grace = crate::link::RELAY_STREAM_STALL_AFTER + RELAY_DEMAND_AFTER * 2;
            let _ =
                tokio::time::timeout(grace, watch_path(send.stopped(), road, &mut demand)).await;
        }
    };
    tokio::join!(up, down);
}

// The TCP side may be an idle shell, so waiting for inbound application
// output is not a liveness signal. Arm only when we have bytes to send over
// a path. Recovery opens alternatives under the same QUIC stream.
async fn copy_to_wire(
    input: &mut tokio::net::tcp::OwnedReadHalf,
    send: &mut SendStream,
    road: ActivePath<'_>,
) -> std::io::Result<PathDemand> {
    let mut buf = Box::new([0; 8192]);
    let mut demand = PathDemand::default();
    loop {
        let len = watch_path(input.read(buf.as_mut()), road, &mut demand).await?;
        if len == 0 {
            return Ok(demand);
        }
        if demand.pending.is_none() {
            demand.pending = pending_demand(road);
        }
        watch_path(send.write_all(&buf[..len]), road, &mut demand).await?;
    }
}

#[derive(Default)]
struct PathDemand {
    pending: Option<PendingDemand>,
    // Dropping the byte pipe also cancels a comparison that has yet to run.
    repair: Option<Arc<std::sync::atomic::AtomicBool>>,
}

#[derive(Clone, Copy)]
struct PendingDemand {
    path: PathId,
    acks: u64,
    began: Instant,
    due: Instant,
    check_relay_data: bool,
}

fn pending_demand(road: ActivePath<'_>) -> Option<PendingDemand> {
    let paths = road.connection.paths();
    let path = paths
        .iter()
        .find(|path| path.is_selected() && (path.is_relay() || road.node.is_some()))?;
    let began = Instant::now();
    Some(PendingDemand {
        path: path.id(),
        acks: path.stats().frame_rx.acks,
        began,
        due: began + RELAY_DEMAND_AFTER,
        check_relay_data: false,
    })
}

async fn watch_path<F: std::future::Future>(
    io: F,
    road: ActivePath<'_>,
    demand: &mut PathDemand,
) -> F::Output {
    tokio::pin!(io);
    while let Some(pending) = demand.pending {
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until(pending.due) => {
                demand.pending = None;
                let conn = road.connection;
                let paths = conn.paths();
                let Some(path) = paths.iter().find(|path| path.is_selected()) else { break };
                let stats = path.stats();
                let now = Instant::now();
                if path.id() != pending.path {
                    // The already-written bytes may now be on a different path.
                    demand.repair = None;
                    if let Some(since) = stats.unacked_since.map(Instant::from_std) {
                        demand.pending = Some(PendingDemand {
                            path: path.id(), acks: stats.frame_rx.acks, began: since,
                            due: now.max(since + RELAY_DEMAND_AFTER), check_relay_data: false,
                        });
                    }
                    continue;
                }
                let ack_progress = stats.frame_rx.acks != pending.acks;
                if ack_progress {
                    demand.repair = None;
                }
                let relay = match path.remote_addr() {
                    iroh::TransportAddr::Relay(relay) => Some(relay),
                    _ => None,
                };
                if pending.check_relay_data {
                    if let Some(relay) = relay
                        && crate::link::relay_ack_stalled(&stats, now.into_std())
                    {
                        let confirmed = Arc::default();
                        if road.endpoint.check_relay_for_stalled_stream(relay.clone(), conn, &confirmed) {
                            demand.repair = Some(confirmed);
                        }
                    }
                    continue;
                }
                if let Some(relay) = relay {
                    let queued = !ack_progress && road.endpoint.check_relay_for_demand(relay.clone());
                    khor_net::carry::observe_lifecycle(conn.remote_id(), "tunnel_relay_demand", || {
                        serde_json::json!({"wire":conn.stable_id(), "ack_progress":ack_progress, "queued":queued})
                    });
                    if let Some(since) = stats.unacked_since.map(Instant::from_std)
                        && let Some(by_age) = since.checked_add(stats.pto.saturating_mul(3))
                    {
                        let quiet_from = stats.latest_rtt_received.map(Instant::from_std).unwrap_or(pending.began);
                        let due = (pending.began.max(quiet_from) + crate::link::RELAY_STREAM_STALL_AFTER)
                            .max(by_age);
                        demand.pending = Some(PendingDemand {
                            due: now.max(due), check_relay_data: true, ..pending
                        });
                    }
                }
                let recent_slow_ack = stats.latest_rtt >= RELAY_DEMAND_AFTER
                    && stats.latest_rtt_sent.is_some_and(|at| at >= pending.began.into_std());
                let data_waiting = !ack_progress
                    && stats.unacked_since.is_some_and(|at| at < now.into_std());
                if (data_waiting || recent_slow_ack)
                    && let Some(node) = road.node
                {
                    node.recover_active_path(road.endpoint, conn, RELAY_DEMAND_AFTER);
                }
            }
            value = &mut io => return value,
        }
    }
    io.await
}

/// The largest request head we will buffer before giving up. A real one
/// is a request line plus a few short headers; anything past this is a
/// client that will never send the blank line, not a big ask. It is also
/// about what an ordinary origin server accepts, so a head this proxy
/// refuses is one the server behind it would have refused too.
const HEAD_MAX: usize = 8 * 1024;

/// The local HTTP proxy half of a borrow (docs/NET.md 借网): one lease
/// behind a proxy port. A browser (or an `HTTPS_PROXY`/`HTTP_PROXY`
/// honouring tool) points here; every connection it makes becomes a
/// stream through the exit to the host it named. Runs until the listener
/// is dropped.
///
/// **Two shapes, and they are not equally blind.**
///
/// `CONNECT host:port` is a byte pipe: the client speaks its own protocol
/// through it (in practice TLS) and khor never sees inside. That is what
/// an https page uses and what a walled site needs.
///
/// An absolute-form request (`GET http://host/path HTTP/1.1`) is what a
/// **plain-http** page sends a proxy, and it cannot be blind — the target
/// is inside the request, so the proxy has to read the head to know where
/// to send it, and it rewrites that head into the origin form a server
/// expects. Campus services and the self-hosted things people actually
/// borrow a network to reach (a notebook, a dashboard, a router) are
/// largely plain http, so refusing this shape refused the main case.
///
/// **What that costs is worth saying out loud rather than discovering:**
/// for an `http://` page khor sees the request head in the clear. There
/// is no version of a plain-http proxy that does not — the alternative is
/// not privacy, it is the page not loading. `https` keeps the old
/// property untouched, because it keeps going through CONNECT.
pub async fn serve_proxy(
    borrow: std::sync::Arc<Borrow>,
    listener: tokio::net::TcpListener,
    activity: Activity,
) -> Result<(), String> {
    serve_proxy_until(borrow, listener, activity, std::future::pending()).await
}

/// The resident owns the listener and every accepted pipe through actual shutdown.
pub(crate) async fn serve_proxy_until(
    borrow: std::sync::Arc<Borrow>,
    listener: tokio::net::TcpListener,
    activity: Activity,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), String> {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let unreached = Unreached::default();
    let mut pipes = tokio::task::JoinSet::new();
    tokio::pin!(stop);
    loop {
        let sock = tokio::select! {
            _ = &mut stop => break,
            _ = pipes.join_next(), if !pipes.is_empty() => continue,
            accepted = listener.accept() => match accepted {
                Ok((sock, _)) => sock,
                Err(_) => break,
            },
        };
        let borrow = borrow.clone();
        let count = count.clone();
        let activity = activity.clone();
        let unreached = unreached.clone();
        pipes.spawn(async move {
            let _ = proxy_one(&borrow, sock, count, activity, &unreached).await;
        });
    }
    drop(listener);
    pipes.shutdown().await;
    Ok(())
}

/// **A target the exit just could not reach is answered at once for a
/// moment** (UX-38 §1). WebKit asks a CONNECT that was refused again —
/// eight times, whatever the status (measured: 502, 503, 504, 403 alike)
/// — before it says the load failed, and an address the exit cannot
/// route costs the exit's whole connect timeout each time: the phone sat
/// on a blank page for 80 s before it said a word. The first refusal is
/// asked of the exit; the asks right behind it get the same answer.
const UNREACHED_HOLD: std::time::Duration = std::time::Duration::from_secs(2);

/// The targets the exit refused, and when.
type Unreached =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>>;

/// A local port that pipes to **one** fixed target on the far machine.
///
/// The borrow proxy speaks HTTP CONNECT because a browser picks a fresh
/// destination on every request. A terminal has exactly one for the life
/// of the pipe — the session's host socket — so there is nothing to
/// parse and nothing to choose, and putting a CONNECT parser in front of
/// it would mean the attach client had to speak proxy.
///
/// Same tunnel, same exit, same status byte: what changes is only who
/// decides the target, and here it is decided once by the caller.
pub async fn serve_fixed(
    borrow: std::sync::Arc<Borrow>,
    listener: tokio::net::TcpListener,
    target: String,
) -> Result<(), String> {
    loop {
        let Ok((sock, _)) = listener.accept().await else {
            return Ok(());
        };
        let borrow = borrow.clone();
        let target = target.clone();
        tokio::spawn(async move {
            match borrow.open_pipe(&target).await {
                Ok((send, recv, ep, conn)) => borrow.splice(send, recv, sock, &ep, &conn).await,
                // Nothing can be *said* to a plain TCP client — there is
                // no status byte in the terminal protocol — so dropping
                // is all there is. It is logged because the difference
                // between "the exit refused" and "the target is gone"
                // is invisible from the other side, and one of them is
                // a bug.
                Err(why) => eprintln!("{}", msg::tunnel_pipe_failed(&target, why)),
            }
        });
    }
}

/// Session proxies have an attachment lifetime; editor and explicit network
/// proxies keep their existing serve_fixed/serve_proxy lifetime. The published
/// port waits for its first client without a new connection deadline, then ends
/// after its last physical pipe. A half-close still waits for both directions
/// of the original splice, including its transport acknowledgement grace.
pub(crate) struct Session {
    // Resource fields drop before the physical admission, even in a task
    // which was never polled. Drop also prevents disjoint field capture.
    listener: Option<tokio::net::TcpListener>,
    borrow: std::sync::Arc<Borrow>,
    target: String,
    physical: Option<std::sync::Arc<crate::khor_agent::runtime::Call>>,
}
impl Session {
    pub(crate) fn new(
        borrow: std::sync::Arc<Borrow>,
        listener: tokio::net::TcpListener,
        target: String,
        physical: Option<std::sync::Arc<crate::khor_agent::runtime::Call>>,
    ) -> Self {
        Self {
            listener: Some(listener),
            borrow,
            target,
            physical,
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        drop(self.listener.take());
    }
}

struct SessionConnection {
    stream: Option<tokio::net::TcpStream>,
    borrow: std::sync::Arc<Borrow>,
    target: String,
    _physical: Option<std::sync::Arc<crate::khor_agent::runtime::Call>>,
}
impl SessionConnection {
    async fn run(mut self) {
        match self.borrow.open_pipe(&self.target).await {
            Ok((send, recv, ep, conn)) => {
                let stream = self.stream.take().expect("one accepted physical stream");
                self.borrow.splice(send, recv, stream, &ep, &conn).await;
            }
            Err(why) => eprintln!("{}", msg::tunnel_pipe_failed(&self.target, why)),
        }
    }
}
impl Drop for SessionConnection {
    fn drop(&mut self) {
        drop(self.stream.take());
    }
}

pub(crate) async fn serve_session_until(
    mut session: Session,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), String> {
    let mut pipes = tokio::task::JoinSet::new();
    tokio::pin!(stop);
    loop {
        let sock = tokio::select! {
            biased;
            _ = &mut stop => break,
            accepted = session.listener.as_ref().expect("live session listener").accept() => match accepted {
                Ok((sock, _)) => sock,
                Err(_) => break,
            },
            // A connection already waiting in the listen queue takes its
            // seat before the last completed client can retire this port.
            _ = pipes.join_next(), if !pipes.is_empty() => {
                if pipes.is_empty() { break; }
                continue;
            },
        };
        let connection = SessionConnection {
            stream: Some(sock),
            borrow: session.borrow.clone(),
            target: session.target.clone(),
            _physical: session.physical.clone(),
        };
        pipes.spawn(connection.run());
    }
    drop(session.listener.take());
    pipes.shutdown().await;
    Ok(())
}

/// Called as the lease crosses between having pipes and having none, so a
/// borrow row can read 忙碌 while bytes flow and 空闲 while the port waits
/// (docs/SESSION.md 六词). `true` = now busy, `false` = now idle.
pub type Activity = std::sync::Arc<dyn Fn(bool) + Send + Sync>;

/// Increments the live-pipe count on creation and decrements on drop,
/// firing `activity` only at the 0↔1 boundary so a busy lease is not
/// rewritten on every stream. Held across a splice, so the count is
/// exactly the number of pipes actually carrying bytes.
struct PipeGuard {
    count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    activity: Activity,
}

impl PipeGuard {
    fn open(count: std::sync::Arc<std::sync::atomic::AtomicUsize>, activity: Activity) -> Self {
        use std::sync::atomic::Ordering::SeqCst;
        if count.fetch_add(1, SeqCst) == 0 {
            (activity)(true);
        }
        PipeGuard { count, activity }
    }
}

impl Drop for PipeGuard {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        if self.count.fetch_sub(1, SeqCst) == 1 {
            (self.activity)(false);
        }
    }
}

/// What one client connection is asking the proxy for.
#[derive(Debug, PartialEq)]
enum ProxyAsk {
    /// `CONNECT host:port`: a byte pipe. The client speaks its own
    /// protocol through it and nothing here reads a byte of it.
    Tunnel { target: String },
    /// An absolute-form request (`GET http://host/path HTTP/1.1`): where
    /// to send it, and the head rewritten into the origin form a server
    /// expects. Plain http only — see [`absolute_http`].
    Relay { target: String, head: Vec<u8> },
}

/// One browser connection: read its request head, open the tunnel, and
/// splice. What goes out first differs by shape — the proxy's own status
/// line for a CONNECT, the rewritten request for a relay.
///
/// **A relay gets no status line from the proxy.** The client asked for a
/// page, and the answer to that is the origin's response; a `200` written
/// here would be this proxy answering a question only the far server can
/// answer, and the real response would arrive behind it as garbage. A
/// CONNECT is the opposite: there `200` means "the pipe is up", which is
/// a fact the proxy is the only one holding.
async fn proxy_one(
    borrow: &Borrow,
    mut sock: tokio::net::TcpStream,
    count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    activity: Activity,
    unreached: &Unreached,
) -> Result<(), String> {
    use tokio::io::AsyncReadExt;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    // Read only the request head (to the blank line); everything after it
    // — tunnelled bytes, or a request body — belongs to `splice`, not to
    // this parse.
    loop {
        let n = sock.read(&mut byte).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
        if head.len() > HEAD_MAX {
            return Ok(());
        }
    }
    let Some(ask) = read_ask(&head) else {
        let _ = sock
            .write_all(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n")
            .await;
        return Ok(());
    };
    let target = match &ask {
        ProxyAsk::Tunnel { target } | ProxyAsk::Relay { target, .. } => target.clone(),
    };
    let fresh = unreached
        .lock()
        .ok()
        .and_then(|u| u.get(&target).copied())
        .is_some_and(|at| at.elapsed() < UNREACHED_HOLD);
    let opened = if fresh {
        Err(String::new())
    } else {
        borrow.open_pipe(&target).await
    };
    if opened.is_err() && !fresh {
        if let Ok(mut u) = unreached.lock() {
            u.retain(|_, at| at.elapsed() < UNREACHED_HOLD);
            u.insert(target.clone(), std::time::Instant::now());
        }
    }
    match opened {
        Ok((mut send, recv, ep, conn)) => {
            match ask {
                ProxyAsk::Tunnel { .. } => {
                    sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                        .await
                        .map_err(|e| e.to_string())?;
                }
                ProxyAsk::Relay { head, .. } => {
                    send.write_all(&head).await.map_err(|e| e.to_string())?;
                }
            }
            let _pipe = PipeGuard::open(count, activity);
            borrow.splice(send, recv, sock, &ep, &conn).await;
            Ok(())
        }
        Err(_) => {
            // **A page that failed says so** (UX-22): a plain `http://`
            // page asked through here — absolute-form on a Mac, a CONNECT
            // from an iPhone's proxy configuration — is answered with this
            // response *as the page*, and an empty 502 was a blank page and
            // no word. Its title is the one the app reads instead of a
            // title ([`PAGE_FAILED_TITLE`]). An `https://` page's CONNECT
            // refused is a failed load to WebKit, which the app hears too.
            let body =
                format!("<!doctype html><meta charset=utf-8><title>{PAGE_FAILED_TITLE}</title>");
            let reply = format!(
                "HTTP/1.1 502 Bad Gateway\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(reply.as_bytes()).await;
            Ok(())
        }
    }
}

/// The title of the page this proxy answers with when the machine lent
/// cannot reach the address asked for. The app's pages report it as a
/// failed load (`page:fail`), never as the tab's title.
pub const PAGE_FAILED_TITLE: &str = "khor-page-failed:route";

/// Reads a request head into what it is asking for, or `None` for
/// anything this proxy will not route — which it answers with `405`
/// rather than guessing.
///
/// **An origin-form request (`GET / HTTP/1.1`) is one of those**, and
/// deliberately: it names a path and no host, so there is nothing to
/// route it to. Somebody has pointed a plain client at this port as if it
/// were the web server itself.
fn read_ask(head: &[u8]) -> Option<ProxyAsk> {
    let text = std::str::from_utf8(head).ok()?;
    let (first, rest) = text.split_once("\r\n")?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?;
    let asked = parts.next()?;
    let version = parts.next().unwrap_or("HTTP/1.1");
    if method.eq_ignore_ascii_case("CONNECT") {
        // A CONNECT authority is always host:port; a bare host would leave
        // the exit's TCP connect without a port and is not a thing
        // browsers send.
        return asked.contains(':').then(|| ProxyAsk::Tunnel {
            target: asked.to_owned(),
        });
    }
    let (target, host, path) = absolute_http(asked)?;
    Some(ProxyAsk::Relay {
        head: origin_form(method, &path, version, &host, rest),
        target,
    })
}

/// Splits an absolute `http` URI into the target to dial (`host:port`,
/// port defaulted to 80), the authority as written (what a missing `Host`
/// header should say), and the path to ask the origin for.
///
/// **`http` only.** A client sending `https://…` in absolute form is
/// asking the proxy to do TLS on its behalf, which this one does not do;
/// answering would send the request in the clear at a port expecting a
/// handshake. The way to an https page through here is CONNECT, which is
/// what every browser already does.
///
/// **Userinfo is refused rather than forwarded.** `http://user:pw@host/`
/// carries a credential, and passing it on would make this proxy a thing
/// that copies credentials into somebody else's connection.
fn absolute_http(uri: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = uri.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    // An IPv6 literal is full of colons that are not the port separator,
    // so the port is only the one after the closing bracket.
    let has_port = match authority.rfind(']') {
        Some(close) => authority[close + 1..].starts_with(':'),
        None => authority.contains(':'),
    };
    let target = if has_port {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    };
    Some((target, authority.to_owned(), path.to_owned()))
}

/// Rewrites an absolute-form head into origin form: the request line
/// carries the path alone, and the headers meant for this proxy are
/// dropped rather than passed along.
///
/// **The dropped ones are hop-by-hop**: they are addressed to whoever
/// handles this connection, and forwarding them puts this proxy's own
/// connection handling into somebody else's. `Proxy-Authorization` is
/// dropped for the reason userinfo is refused — it is a credential for
/// the hop, not for the server.
///
/// **`Connection: close`, and that is a real limit, not a formality.**
/// Keep-alive would let the client send a second request for a *different*
/// host down a socket already committed to one tunnel stream, and this
/// proxy would send it to the first host. Closing after one response makes
/// the client open another connection instead — which costs one more
/// stream on a QUIC connection that is already up, and is the honest
/// version of the limit rather than a wrong answer.
fn origin_form(method: &str, path: &str, version: &str, host: &str, rest: &str) -> Vec<u8> {
    let mut out = format!("{method} {path} {version}\r\n");
    let mut had_host = false;
    for line in rest.split("\r\n") {
        if line.is_empty() {
            continue;
        }
        let name = line.split(':').next().unwrap_or("");
        if name.eq_ignore_ascii_case("proxy-connection")
            || name.eq_ignore_ascii_case("proxy-authorization")
            || name.eq_ignore_ascii_case("connection")
            || name.eq_ignore_ascii_case("keep-alive")
        {
            continue;
        }
        if name.eq_ignore_ascii_case("host") {
            had_host = true;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    if !had_host {
        // HTTP/1.0 clients need not send one and every modern server wants
        // it; the authority in the absolute URI is exactly the answer.
        out.push_str("Host: ");
        out.push_str(host);
        out.push_str("\r\n");
    }
    out.push_str("Connection: close\r\n\r\n");
    out.into_bytes()
}
