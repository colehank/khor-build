//! The wires this machine holds to other machines (docs/NET.md 连接):
//! **one long-lived QUIC connection per far machine and protocol**,
//! opened on first need, kept warm by iroh's keepalive, watched for
//! silence, retired when it stops answering, and opened again with
//! backoff.
//!
//! # Why one long-lived wire
//!
//! iroh keeps the hole it punched only while some connection to that
//! machine is open: when the last one closes it forgets the selected
//! path, and the next connection sprays its first packet at every known
//! address, the relay included, and punches again (`vendor/iroh`,
//! `remote_state.rs`, `handle_connection_close` and
//! `handle_msg_send_datagram`). Before this module the sync pump dialled
//! every machine every five seconds and dropped the connection after
//! the round — measured 13–14 fresh dials a minute per peer — so the
//! punched path was thrown away twelve times a minute and the row's word
//! followed the dial cycle (audit/net.md F1–F3).
//!
//! # Lifecycle
//!
//! - **Owner**: the node's `Wires`, keyed by (device id, protocol). In
//!   the resident it lives as long as the endpoint; a one-shot verb's
//!   node holds its wires for the one breath it lives.
//! - **Opened** by whoever needs it first ([`crate::Node::line_to`]),
//!   **one dial at a time per key**: a second asker waits for the first
//!   dial rather than racing it, and an asker for another machine never
//!   waits at all.
//! - **Kept** with iroh's own keepalive (a PING every 5 s per path), so
//!   the NAT mapping and the selected path stay warm while idle.
//! - **Heard**: every datagram the far side sends on it — answers, and
//!   the acks of those keepalives — moves `heard`. A healthy wire is
//!   therefore heard every few seconds without any traffic of ours.
//! - **Retired** (closed, forgotten) when: nothing has been heard for
//!   its silence limit; a request was sent and nothing at all came back
//!   within its ack limit; QUIC closed it; the network changed and it
//!   stayed quiet past its limit after the change; or the endpoint under
//!   it was replaced. **Every limit scales with that wire's own round
//!   trip** ([`Patience`]): a slow road that answers is never a dead one. **In-flight requests on a retired wire fail
//!   at once** with the connection's close — a reading is asked again
//!   on a fresh wire, anything else reports that the machine was not
//!   reached and lets the person decide.
//! - **Backoff**: a dial that fails makes the pump wait 5 s, then
//!   doubles its wait up to 300 s. Repeated failures add a stable
//!   per-peer offset of up to 25%, under that same cap. A
//!   person's own request is never refused by backoff — only the
//!   background pump honours it.
//!
//! Each side dials its own wire: a connection somebody else opened to
//! this machine is answered, never borrowed for this machine's own
//! questions — the far side may be a one-shot verb with nobody serving
//! its end. Both wires ride the one path state iroh keeps per machine.

use std::collections::{HashMap, HashSet, hash_map::RandomState};
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iroh::endpoint::Connection;
use khor_net::path::PathKind;

/// Why all live connections can, or cannot, release their shared carrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CarrierComparison {
    /// A live consumer still needs it, or its path facts are unknown.
    Needed,
    /// No live connection has a carried path to compare.
    Unused,
    /// Live carried paths were compared against their selected alternatives.
    Outperformed,
}

/// **How long to wait for a wire, measured from its own round trip.**
///
/// ⚠️ 墓碑 (round NET-2): these were constants — 4 s for a request's
/// first ack, 15 s of silence, 3 s after a network change — chosen on
/// loopback. Measured through a relay with 3 s of added round trip and
/// 2 % stalls (`crates/cli/tests/slow_relay.rs`), they retired four live
/// wires a minute and every listing failed; the owner's Mac measured its
/// Hong Kong relay at 2040 ms, which is the same regime.
///
/// Now each limit is a floor (the old constant, still right for a fast
/// path) or a multiple of the wire's smoothed RTT, whichever is longer,
/// under a ceiling. The multiple follows QUIC's own loss detection (RFC
/// 9002 §6.2): a probe timeout is `smoothed_rtt + max(4·rttvar, 1 ms) +
/// max_ack_delay`, about three RTTs when the variance is half the RTT,
/// and QUIC declares persistent congestion only after three of those —
/// so nine RTTs of hearing nothing is the point where QUIC itself would
/// give up on the path, and anything sooner is khor being less patient
/// than its transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Patience {
    /// A request sent and nothing at all heard back.
    pub(crate) ack: Duration,
    /// Nothing heard on a wire, request or not.
    pub(crate) silent: Duration,
    /// After a network change or a wake, how long a wire has to be heard
    /// before it is presumed to have died with the old network (iroh
    /// pings every path on a change).
    pub(crate) after_change: Duration,
    /// Long enough that a wire not heard for this long missed one of
    /// iroh's 5 s keepalives.
    pub(crate) keepalive_missed: Duration,
}

/// RTTs of hearing nothing before a wire is judged dead (three probe
/// timeouts; see [`Patience`]).
const RTTS: u32 = 9;

/// **A wire that carries a hop gives up sooner**: 10 s of silence
/// instead of 15 (the lead, 2026-10-09). A middle that freezes holds the
/// two ends on a road that carries nothing until the wire under it is
/// judged dead, and only then does iroh take the relay back; the
/// three-node hop test (`crates/cli/tests/hop.rs`) measured 20 s from a
/// frozen middle to the relay at 15 s. Every other wire keeps 15: it has
/// a relay of its own under it and nothing else waits on its verdict.
const HOP_SILENT: Duration = Duration::from_secs(10);

impl Patience {
    /// For a wire one or more hops ride ([`Wires::hop_held`]): the
    /// silence floor is [`HOP_SILENT`], the rest as [`Self::for_rtt`].
    pub(crate) fn for_hop_rtt(rtt: Duration) -> Patience {
        let k = rtt.saturating_mul(RTTS);
        Patience {
            silent: (HOP_SILENT + k).min(Duration::from_secs(90)),
            ..Patience::for_rtt(rtt)
        }
    }

    pub(crate) fn for_rtt(rtt: Duration) -> Patience {
        let k = rtt.saturating_mul(RTTS);
        Patience {
            ack: Duration::from_secs(4).max(k).min(Duration::from_secs(60)),
            silent: (Duration::from_secs(15) + k).min(Duration::from_secs(90)),
            after_change: Duration::from_secs(3).max(k).min(Duration::from_secs(30)),
            keepalive_missed: (Duration::from_secs(6) + k).min(Duration::from_secs(60)),
        }
    }

    /// For this connection, now.
    pub(crate) fn of(conn: &Connection) -> Patience {
        Patience::for_rtt(rtt_of(conn))
    }
}

/// The round trip QUIC has smoothed for the path carrying this wire's
/// bytes (`PathStats::rtt` via `Connection::paths`): the selected path's.
/// Zero while none is selected, or when the connection has no path to
/// say — the floors then apply.
///
/// ⚠️ It used to take the longest open path's while none was selected
/// (net-dial B5): a path that stopped answering keeps backing its probe
/// timer off, and its estimate with it, so the moment between two
/// selections wrote a dead path's seconds into the slot, and every next
/// dial to that machine was given twelve of them.
pub(crate) fn rtt_of(conn: &Connection) -> Duration {
    conn.paths()
        .iter()
        .find(|p| p.is_selected())
        .map_or(Duration::ZERO, |p| p.rtt())
}

/// How long a new wire's round trip goes unsaid on the machine's row
/// ([`shown_rtt`]).
const RTT_WARMUP: Duration = Duration::from_secs(5);

/// **The round trip a machine's row shows for a wire adopted `age` ago**:
/// none in its first [`RTT_WARMUP`] (flap, 2026-10-23). A new
/// connection's first sample is its handshake, and the smoothed RTT starts
/// there and moves an eighth of the way per sample after; a phone back in
/// front dials over relays still reconnecting, and its rows read MacLab
/// 3751 ms and hinton 14632 ms where the same roads were 50 ms seconds
/// later. Unsaid rather than a median of the first readings: they are all
/// the one handshake sample, decaying. The dial's own patience keeps the
/// reading (`Slot::rtt`).
fn shown_rtt(rtt: Duration, age: Option<Duration>) -> Option<Duration> {
    (!rtt.is_zero() && age.is_none_or(|age| age >= RTT_WARMUP)).then_some(rtt)
}

/// **Asks every path of `conn` whether it is there** (vendor/iroh patch
/// 21: a PING on each), before a wire is judged dead; answers how long to
/// give the answers: three of the slowest open path's round trips, at
/// least a second.
///
/// A wire is judged on the connection's datagrams, every path's together,
/// but a path that carries nothing is heard only at its keepalive (5 s, a
/// spare 15 s). So when the path in use went black, the others were quiet
/// by design, not dead, and the wire was retired at its ack limit (4 s)
/// while iroh still had a road: 2026-10-16 23:13:42, turing judged its wire
/// to the Mac dead and the Mac's wire to it had been heard 367 ms before.
/// An answer on any path moves the count, and iroh's selector leaves the
/// path that stopped answering (patch 17).
pub(crate) fn ask_every_path(conn: &Connection) -> Duration {
    let mut slowest = Duration::ZERO;
    for p in conn.paths().iter() {
        if p.ping() {
            slowest = slowest.max(p.rtt());
        }
    }
    Duration::from_secs(1)
        .max(slowest.saturating_mul(3))
        .min(Duration::from_secs(30))
}

/// Maximum road allowance added to a request's own work budget.
pub(crate) const RTT_BUDGET_MOST: Duration = Duration::from_secs(120);

/// How long a far session's open is given on top of the request's own
/// budget for the road it travels: the same nine RTTs.
pub(crate) fn budget_for(base: Duration, conn: &Connection) -> Duration {
    base + rtt_of(conn).saturating_mul(RTTS).min(RTT_BUDGET_MOST)
}

/// The longest any wire waits after a change before its verdict.
const CHANGE_JUDGED_WITHIN: Duration = Duration::from_secs(30);

/// How often the resident looks at its wires: liveness and road.
pub(crate) const TICK: Duration = Duration::from_secs(1);

/// Samples a new road must hold before the word changes. A path being
/// re-chosen passes through a moment with none selected or the other one
/// selected; one sample of that is not a change of road.
const SETTLE: u8 = 2;

/// The pump's wait after a failed dial, doubling per failure.
///
/// **Up to five minutes** (round NET-6; it was one). A failed dial
/// through a relay costs about 9 KB (the diagnosis probe `idle_cost.rs`:
/// four of them in a minute were 35 KB towards the relay), so a machine
/// that is off cost 9 KB a minute for as long as it stayed off. One that
/// comes back dials this one on its own first round, a person's own
/// request dials at once whatever the wait, and a change of this
/// machine's network forgives every wait (`Wires::network_changed`) —
/// so the longer wait is only ever the pump's.
const BACKOFF_FIRST: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(300);

/// Which protocol a wire speaks: requests, or borrow pipes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Proto {
    Main,
    Tunnel,
}

impl Proto {
    fn index(self) -> usize {
        match self {
            Proto::Main => 0,
            Proto::Tunnel => 1,
        }
    }

    pub(crate) fn alpn(self) -> &'static [u8] {
        match self {
            Proto::Main => khor_net::endpoint::ALPN,
            Proto::Tunnel => khor_net::endpoint::TUNNEL_ALPN,
        }
    }
}

/// Why a wire was retired — what the counters say and what the far side
/// reads as the close reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retired {
    Silent,
    Unanswered,
    Closed,
    Network,
    NewEars,
    Paused,
    Suspended,
    /// The relay said the far machine left it (`Wires::departed`).
    Departed,
    /// The far machine closed it going to the background or pausing
    /// (`suspended`, `paused`): it is resting, not dead (net-dial B4).
    Asleep,
}

impl Retired {
    /// The journal's key for it (`journal::What::Retired`).
    fn key(self) -> &'static str {
        match self {
            Retired::Silent => "silent",
            Retired::Unanswered => "unanswered",
            Retired::Closed => "closed",
            Retired::Network => "network",
            Retired::NewEars => "replaced",
            Retired::Paused => "paused",
            Retired::Suspended => "suspended",
            Retired::Departed => "departed",
            Retired::Asleep => "asleep",
        }
    }

    fn reason(self) -> &'static [u8] {
        match self {
            Retired::Silent => b"silent",
            Retired::Unanswered => b"unanswered",
            Retired::Closed => b"closed",
            Retired::Network => b"network changed",
            Retired::NewEars => b"new endpoint",
            Retired::Paused => b"paused",
            Retired::Suspended => b"suspended",
            Retired::Departed => b"departed",
            Retired::Asleep => b"closed",
        }
    }
}

/// **Whether a connection's end says the far machine is resting** (net-dial
/// B4): it closed the connection going to the background or pausing (the
/// reasons [`Retired::Suspended`] and [`Retired::Paused`] put on the wire),
/// or it refused a new one (a dropped noq `Incoming` is CONNECTION_REFUSED,
/// what a paused or backgrounded machine does with every dial). Either way
/// it will dial when it is back; dialling it meanwhile only costs the
/// relay.
pub(crate) fn resting_close(e: &iroh::endpoint::ConnectionError) -> bool {
    use iroh::endpoint::ConnectionError;
    match e {
        ConnectionError::ApplicationClosed(c) => {
            c.reason.as_ref() == Retired::Suspended.reason()
                || c.reason.as_ref() == Retired::Paused.reason()
        }
        ConnectionError::ConnectionClosed(c) => {
            c.error_code == iroh::endpoint::TransportErrorCode::CONNECTION_REFUSED
        }
        _ => false,
    }
}

#[derive(Default)]
struct Slot {
    conn: Option<Connection>,
    /// One all-path confirmation for this wire, shared by active requests
    /// and callers that stopped waiting. Dropping the slot cancels it.
    probe: Option<QuietProbe>,
    /// Datagrams received on `conn` as last counted.
    rx: u64,
    /// When the far side was last heard on any wire this slot held.
    /// Outlives the wire, so a retired machine's age keeps growing.
    heard: Option<Instant>,
    /// The settled road, and a different one being considered.
    word: Option<PathKind>,
    /// When `word` became what it is (UX-48: a machine row says how long
    /// its direct or relay road has held).
    word_at: Option<Instant>,
    /// The last road this slot settled on, kept past the wire: an idle
    /// machine's row says which road it last used and how long ago that
    /// road settled (`word_at`). `None` until a wire first settles.
    last_word: Option<PathKind>,
    leaning: Option<(PathKind, u8)>,
    failures: u32,
    retry_at: Option<Instant>,
    /// Since this resident started: dials that failed, and wires retired
    /// unanswered — the per-machine half of [`Counts`].
    failed_total: u64,
    unanswered_total: u64,
    /// The last round trip measured on this key's wire, kept after the
    /// wire goes: the next dial to that machine is given time for it.
    rtt: Duration,
    /// Whether `rtt` may still size a dial ([`Wires::last_rtt`]): measured
    /// on a wire that is live, or that was let go rather than found dead.
    /// A wire found dead says nothing about the road the next dial takes
    /// (net-dial B5); the row keeps the number to draw by, at half ink.
    rtt_fresh: bool,
    /// The last thing that went wrong with this key, in words, and when.
    last_failure: Option<(String, Instant)>,
    /// UDP bytes sent and received on the wires this slot held before
    /// the one it holds now (round NET-3: what a sync round costs).
    bytes_past: (u64, u64),
    /// When the wire held now was adopted, for the journal's account of
    /// how long it lived.
    since: Option<Instant>,
}

/// The slot owns the task; the task holds only weak wire/owner handles.
/// No caller deadline can skip its probe grace or leave an unowned task.
struct QuietProbe {
    count: u64,
    by: tokio::time::Instant,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for QuietProbe {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// UDP bytes a wire has sent and received, as QUIC counts them —
/// handshake, acks and keepalives included, so what the road carried.
fn bytes_of(conn: &Connection) -> (u64, u64) {
    let s = conn.stats();
    (s.udp_tx.bytes, s.udp_rx.bytes)
}

#[derive(Default)]
struct HopGeneration {
    token: Arc<()>,
    changed_at: Option<Instant>,
}

/// Independent request admission for the same peer's shared Main wire.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RequestClass {
    Interactive,
    Ordinary,
    Content,
}

/// Every wire this node holds, and the counters behind `khor doctor`'s
/// account of them.
#[derive(Default)]
pub(crate) struct Wires {
    pub(crate) pulls: crate::link::pull_pool::Pools,
    /// Node-specific retry offsets, stable between journaling and scheduling.
    retry_jitter: RandomState,
    slots: Mutex<HashMap<(String, Proto), Slot>>,
    dialing: Mutex<HashMap<(String, Proto), DialLock>>,
    pending_dials: Mutex<HashMap<String, std::sync::Weak<PendingDialState>>>,
    request_slots: Mutex<HashMap<(String, RequestClass), std::sync::Weak<tokio::sync::Semaphore>>>,
    /// Coalesces foreground path probes requested by simultaneous streams.
    route_demands: Mutex<HashMap<iroh::EndpointId, Instant>>,
    directory_recoveries: Mutex<HashSet<iroh::EndpointId>>,
    /// Replaced when all old-network dial waits are forgiven.
    hop_generation: Mutex<HopGeneration>,
    /// A network change not yet judged: wires not heard since it are
    /// retired once their [`Patience::after_change`] has passed.
    changed: Mutex<Option<Instant>>,
    /// The connections other machines opened to this one, weakly, and
    /// when each was last heard ([`Self::serving`]).
    served: Mutex<Vec<Served>>,
    /// Positive contact versions and the last word that a machine left
    /// or rested. They share a lock so an old dial cannot undo new contact.
    presence: Mutex<HashMap<String, PeerPresence>>,
    /// **Machines unreachable now, and when the attempt that said so
    /// failed** (round NET-13): set by a dial that failed
    /// ([`Self::failed`]) and by a request unanswered on its wire
    /// ([`Self::retire`] with [`Retired::Unanswered`]) — the attempts the
    /// pump and a person's ask already make, no probe of its own —
    /// and cleared by anything heard from that machine. A wire that
    /// closes for any other reason (silent, closed, a network change, a
    /// relay's word that it left, let go on purpose) sets nothing: no
    /// attempt failed, so the machine is idle, not unreachable.
    down: Mutex<HashMap<String, Instant>>,
    /// Machines whose wire a hop rides, and how many ([`Self::hop_held`]):
    /// those wires are judged on [`Patience::for_hop_rtt`].
    hops: Mutex<HashMap<String, usize>>,
    pub(crate) counts: Counts,
    /// The connection journal, set by the resident only
    /// (`crate::journal`: one writer per home).
    pub(crate) journal: std::sync::OnceLock<Arc<crate::journal::Journal>>,
    #[cfg(test)]
    retirement_test_gate: Mutex<Option<RetirementTestGate>>,
    #[cfg(test)]
    asleep_dial_test_gate: Mutex<Option<AsleepDialTestGate>>,
    #[cfg(test)]
    hop_offer_test_gate: Mutex<Option<HopOfferTestGate>>,
    #[cfg(test)]
    hop_offered_test_gate: Mutex<Option<HopOfferTestGate>>,
    #[cfg(test)]
    hop_selection_test_gate: Mutex<Option<HopOfferTestGate>>,
    #[cfg(test)]
    carried_close_test_gate: Mutex<Option<HopOfferTestGate>>,
    #[cfg(test)]
    pending_carrier_test_gate: Mutex<Option<PendingCarrierTestGate>>,
    #[cfg(test)]
    pending_drop_test_gate: Mutex<Option<PendingDropTestGate>>,
    #[cfg(test)]
    normal_release_test_gate: Mutex<Option<PendingCarrierTestGate>>,
    #[cfg(test)]
    hop_look_observer: Mutex<Option<tokio::sync::mpsc::UnboundedSender<u64>>>,
    #[cfg(test)]
    early_dial_observer: Mutex<Option<tokio::sync::oneshot::Sender<bool>>>,
    #[cfg(test)]
    early_failure_observer: Mutex<Option<tokio::sync::oneshot::Sender<String>>>,
}

pub(crate) struct DirectoryRecovery<'a> {
    wires: &'a Wires,
    peer: iroh::EndpointId,
}

impl Drop for DirectoryRecovery<'_> {
    fn drop(&mut self) {
        self.wires
            .directory_recoveries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.peer);
    }
}

#[cfg(test)]
struct PendingDropTestGate {
    entered: tokio::sync::oneshot::Sender<u64>,
    release: std::sync::mpsc::Receiver<()>,
}

#[cfg(test)]
struct PendingCarrierTestGate {
    entered: tokio::sync::oneshot::Sender<u64>,
    release: tokio::sync::oneshot::Receiver<()>,
    reviewed: tokio::sync::oneshot::Sender<()>,
}

#[cfg(test)]
struct HopOfferTestGate {
    entered: tokio::sync::oneshot::Sender<u64>,
    release: tokio::sync::oneshot::Receiver<()>,
}

#[derive(Default)]
struct PeerPresence {
    contact: u64,
    handshakes: [u64; 2],
    gone: Option<Instant>,
}

#[cfg(test)]
struct AsleepDialTestGate {
    entered: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
}

#[cfg(test)]
struct RetirementTestGate {
    entered: tokio::sync::oneshot::Sender<()>,
    release: std::sync::mpsc::Receiver<()>,
}

/// How long a relay's word that a machine left counts, unheard since.
const GONE_FOR: Duration = Duration::from_secs(120);

/// How long the pump leaves a machine its relay said left, unheard
/// since (round NET-6): it is not dialled at all, because it will dial —
/// a resident rounds with everyone the moment it starts or resumes, and
/// that round is what clears the word. Before, a phone whose app was
/// closed was dialled on every beat its backoff allowed, about 9 KB
/// through the relay each time: the term lane measured 25–34 KB a minute
/// from a desk with nobody attached. Ten minutes caps the trust in one
/// word, for a machine whose own first round never arrived.
const LEFT_ALONE_FOR: Duration = Duration::from_secs(600);

/// The lock that makes one key's dials one at a time, holding how the
/// last dial under it failed, when, and the peer contact version it began
/// with — what an asker who waited for that dial may share.
pub(crate) type DialLock =
    Arc<tokio::sync::Mutex<Option<(Instant, crate::link::DialFailure, DialContact)>>>;

/// Resting is peer-wide; a failed protocol only loses its meaning after
/// a new successful handshake on that protocol, not ordinary traffic.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DialContact {
    pub(crate) presence: u64,
    pub(crate) protocol: u64,
}

impl DialContact {
    pub(crate) fn is_current_for(self, failure: &crate::link::DialFailure, now: Self) -> bool {
        match failure {
            crate::link::DialFailure::Asleep(_) => self.presence == now.presence,
            crate::link::DialFailure::CallerExpired => false,
            _ => self.protocol == now.protocol,
        }
    }
}

/// A connection another machine opened to this one.
struct Served {
    transfer_owned: bool,
    conn: iroh::endpoint::WeakConnectionHandle,
    id: String,
    rx: u64,
    heard: Instant,
    rtt: Duration,
}

/// An observation of the node's registered connection owners, not every
/// connection still handshaking or draining inside the transport endpoint.
#[derive(serde::Serialize)]
pub(crate) struct ConnectionActivity {
    scope: &'static str,
    atomic_registry_snapshot: bool,
    connections: Vec<RegisteredConnection>,
    unavailable_side_registrations: usize,
    pending_dial_peers: Vec<String>,
}

#[derive(serde::Serialize)]
struct RegisteredConnection {
    wire: usize,
    peer: String,
    alpn: Vec<u8>,
    closed: bool,
    connection_tag: Option<String>,
    owners: Vec<ConnectionOwner>,
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ConnectionOwner {
    Cached { peer: String, alpn: Vec<u8> },
    Incoming { peer: String },
    Transfer { peer: String },
}

impl RegisteredConnection {
    fn observe(conn: &Connection) -> Self {
        Self {
            wire: conn.stable_id(),
            peer: conn.remote_id().to_string(),
            alpn: conn.alpn().to_vec(),
            closed: conn.close_reason().is_some(),
            connection_tag: crate::link::connection_trace_tag(conn),
            owners: Vec::new(),
        }
    }
}

/// The owner of a finite dial, through registration of its winning wire.
/// The existing hop watcher can wait for all such owners without keeping
/// them alive or creating a cleanup task or timer.
pub(crate) struct PendingDial {
    _state: Arc<PendingDialState>,
}

struct PendingDialState {
    done: tokio::sync::watch::Sender<()>,
}

/// A hop riding a machine's wire ([`Wires::hop_held`]); dropping it
/// lets the wire go back to the ordinary patience.
pub(crate) struct HopHeld {
    wires: Arc<Wires>,
    id: String,
}

impl Drop for HopHeld {
    fn drop(&mut self) {
        let mut hops = self.wires.hops.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(n) = hops.get_mut(&self.id) {
            *n -= 1;
            if *n == 0 {
                hops.remove(&self.id);
            }
        }
    }
}

/// The counters, as atomics. [`Counts::snapshot`] is what crosses ipc.
#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) dialed: AtomicU64,
    pub(crate) dial_failed: AtomicU64,
    pub(crate) retired_silent: AtomicU64,
    pub(crate) retired_unanswered: AtomicU64,
    pub(crate) retired_closed: AtomicU64,
    pub(crate) retired_network: AtomicU64,
    pub(crate) retired_new_ears: AtomicU64,
    pub(crate) answers_late: AtomicU64,
    pub(crate) reads_retried: AtomicU64,
    pub(crate) read_direct: AtomicU64,
    pub(crate) read_relay: AtomicU64,
    pub(crate) read_idle: AtomicU64,
    pub(crate) read_down: AtomicU64,
    pub(crate) network_changes: AtomicU64,
    pub(crate) ops_late: AtomicU64,
    pub(crate) pump_rounds: AtomicU64,
    pub(crate) punch_rounds: AtomicU64,
}

impl Counts {
    pub(crate) fn snapshot(&self) -> khor_core::WireCounts {
        khor_core::WireCounts {
            dialed: self.dialed.load(Relaxed),
            dial_failed: self.dial_failed.load(Relaxed),
            retired_silent: self.retired_silent.load(Relaxed),
            retired_unanswered: self.retired_unanswered.load(Relaxed),
            retired_closed: self.retired_closed.load(Relaxed),
            retired_network: self.retired_network.load(Relaxed),
            retired_new_ears: self.retired_new_ears.load(Relaxed),
            answers_late: self.answers_late.load(Relaxed),
            reads_retried: self.reads_retried.load(Relaxed),
            read_direct: self.read_direct.load(Relaxed),
            read_relay: self.read_relay.load(Relaxed),
            read_idle: self.read_idle.load(Relaxed),
            network_changes: self.network_changes.load(Relaxed),
            ops_late: self.ops_late.load(Relaxed),
            by_peer: Vec::new(),
            sent_bytes: 0,
            received_bytes: 0,
            rounds: self.pump_rounds.load(Relaxed),
            read_down: self.read_down.load(Relaxed),
            punch_rounds: self.punch_rounds.load(Relaxed),
        }
    }

    fn retired(&self, why: Retired) {
        match why {
            Retired::Silent => &self.retired_silent,
            Retired::Unanswered => &self.retired_unanswered,
            // Gone from the relay is the far side gone: closed, from there.
            Retired::Closed | Retired::Departed | Retired::Asleep => &self.retired_closed,
            Retired::Network => &self.retired_network,
            // A pause and a suspension are asked for, not failures; they
            // count with the endpoint's own replacement as 「let go on
            // purpose」.
            Retired::NewEars | Retired::Paused | Retired::Suspended => &self.retired_new_ears,
        }
        .fetch_add(1, Relaxed);
    }
}

/// Datagrams the far side has sent on this connection, ever. Moves with
/// answers and with the acks of iroh's keepalives alike.
pub(crate) fn heard_count(conn: &Connection) -> u64 {
    conn.stats().udp_rx.datagrams
}

/// The road a live connection is on now. `Unknown` while no path is
/// selected — a moment, mid-upgrade or right after the handshake — and
/// the settling below never takes that moment for a road.
fn road_now(conn: &Connection) -> PathKind {
    khor_net::path::classify(conn)
}

fn backoff(failures: u32) -> Duration {
    let doubled = BACKOFF_FIRST.saturating_mul(1u32 << failures.saturating_sub(1).min(8));
    doubled.min(BACKOFF_MAX)
}

/// A transport selection is already a committed fact. Repeating it keeps its age.
fn selected_word(slot: &mut Slot, kind: PathKind) {
    if kind == PathKind::Unknown {
        return;
    }
    if slot.word != Some(kind) {
        slot.word = Some(kind);
        slot.last_word = Some(kind);
        slot.word_at = Some(Instant::now());
    }
    slot.leaning = None;
}

/// One sample of the road: the first one settles at once, a different
/// one only after [`SETTLE`] in a row.
fn settle(slot: &mut Slot, kind: PathKind) {
    if kind == PathKind::Unknown {
        return;
    }
    match slot.word {
        None => {
            selected_word(slot, kind);
        }
        Some(w) if w == kind => slot.leaning = None,
        Some(_) => {
            let n = match slot.leaning {
                Some((k, n)) if k == kind => n + 1,
                _ => 1,
            };
            if n >= SETTLE {
                selected_word(slot, kind);
            } else {
                slot.leaning = Some((kind, n));
            }
        }
    }
}

/// What [`Wires::link`] knows about one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The settled road of a live wire; `None` when none is live.
    pub(crate) road: Option<PathKind>,
    pub(crate) heard: Option<Duration>,
    /// How long since `last_road` settled: the live wire's road, or,
    /// with none live, the road the last wire was on.
    pub(crate) since: Option<Duration>,
    /// The road the last settled wire was on, live or gone; `None` when
    /// no wire to it ever settled since the resident started.
    pub(crate) last_road: Option<PathKind>,
    /// The live wire's smoothed round trip ([`rtt_of`]).
    pub(crate) rtt: Option<Duration>,
    /// The relay the live wire goes through, by name; `None` when direct.
    pub(crate) relay: Option<String>,
    /// Without a live wire: how long since the attempt that found the
    /// machine unreachable ([`Wires::down`]); `None` when none did.
    pub(crate) down: Option<Duration>,
    /// The last round trip measured on any wire to it, live or gone.
    pub(crate) last_rtt: Option<Duration>,
}

impl Wires {
    /// A held peer has actually sent something since the switch. A relay
    /// reporting its own connection up is not evidence about any peer.
    pub(crate) fn heard_peer_since(&self, since: Instant) -> bool {
        self.slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values()
            .any(|slot| {
                slot.heard.is_some_and(|heard| heard >= since)
                    && slot
                        .conn
                        .as_ref()
                        .is_some_and(|conn| conn.close_reason().is_none())
            })
    }

    /// Admission follows this peer between successive held Main wires.
    /// Interactive and ordinary work stay below the peer's normal 32 seats.
    /// Content windows move to the peer's bounded response owners after
    /// admission. Keep their outgoing seats separate too: held responses must
    /// not fill the ordinary lane before a later Begin can be sent.
    pub(crate) fn request_slots(
        &self,
        id: &str,
        class: RequestClass,
    ) -> Arc<tokio::sync::Semaphore> {
        let mut slots = self.request_slots.lock().unwrap_or_else(|p| p.into_inner());
        let key = (id.to_owned(), class);
        if let Some(present) = slots.get(&key).and_then(std::sync::Weak::upgrade) {
            return present;
        }
        slots.retain(|_, gate| gate.strong_count() != 0);
        let limit = match class {
            RequestClass::Interactive => 8,
            RequestClass::Ordinary => 16,
            RequestClass::Content => crate::link::CONTENT_RESPONSES,
        };
        let gate = Arc::new(tokio::sync::Semaphore::new(limit));
        slots.insert(key, Arc::downgrade(&gate));
        gate
    }

    pub(crate) fn begin_route_demand(&self, peer: iroh::EndpointId) -> bool {
        let now = Instant::now();
        let mut demands = self.route_demands.lock().unwrap_or_else(|p| p.into_inner());
        demands.retain(|_, until| *until > now);
        if let std::collections::hash_map::Entry::Vacant(entry) = demands.entry(peer) {
            entry.insert(now + crate::hop::HOP_WITHIN);
            true
        } else {
            false
        }
    }

    pub(crate) fn begin_directory_recovery(
        &self,
        peer: iroh::EndpointId,
    ) -> Option<DirectoryRecovery<'_>> {
        self.directory_recoveries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(peer)
            .then(|| DirectoryRecovery { wires: self, peer })
    }

    pub(crate) fn pending_dial(&self, id: &str) -> PendingDial {
        let mut pending = self.pending_dials.lock().unwrap_or_else(|p| p.into_inner());
        pending.retain(|_, state| state.strong_count() != 0);
        let state = pending
            .get(id)
            .and_then(std::sync::Weak::upgrade)
            .unwrap_or_else(|| {
                let (done, _) = tokio::sync::watch::channel(());
                let state = Arc::new(PendingDialState { done });
                pending.insert(id.to_owned(), Arc::downgrade(&state));
                state
            });
        PendingDial { _state: state }
    }

    pub(crate) fn pending_dial_done(&self, id: &str) -> Option<tokio::sync::watch::Receiver<()>> {
        self.pending_dials
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .and_then(std::sync::Weak::upgrade)
            .map(|state| state.done.subscribe())
    }

    /// Hold pending-dial admission through this exact withdrawal decision.
    /// A successor either already owns a lease and is waited for, or starts
    /// after withdrawal and sees no carrier to borrow. Lock order is pending
    /// admission, then the live-wire registry; the callback must not await.
    pub(crate) fn withdraw_carrier_if_idle(
        &self,
        id: &str,
        withdraw: impl FnOnce(),
    ) -> Result<bool, tokio::sync::watch::Receiver<()>> {
        let pending = self.pending_dials.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(state) = pending.get(id).and_then(std::sync::Weak::upgrade) {
            return Err(state.done.subscribe());
        }
        if self.carrier_in_use(id) {
            return Ok(false);
        }
        withdraw();
        Ok(true)
    }

    /// One line in the connection journal, when this node keeps one.
    pub(crate) fn note(&self, peer: Option<&str>, what: crate::journal::What) {
        if let Some(j) = self.journal.get() {
            j.note(peer, what);
        }
    }

    /// Takes and lets go of every lock these wires keep — the serve
    /// loop's beat (`crate::reactor::beat`) comes after it, so a lock
    /// somebody never let go of stops the beat (net-dial B1).
    pub(crate) fn pulse(&self) {
        drop(self.slots.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.dialing.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.pending_dials.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.changed.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.served.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.presence.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.down.lock().unwrap_or_else(|p| p.into_inner()));
        drop(self.hops.lock().unwrap_or_else(|p| p.into_inner()));
    }

    /// The failure count and the pump's wait that one more failed dial
    /// to this key would leave ([`Self::failed`]) — what the journal
    /// writes beside the dial that is about to be counted.
    pub(crate) fn next_backoff(&self, id: &str, proto: Proto) -> (u32, Duration) {
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let n = slots
            .get(&(id.to_owned(), proto))
            .map_or(0, |s| s.failures)
            .saturating_add(1);
        drop(slots);
        (n, self.wait_after(id, n))
    }

    /// The pump's wait after the `n`th failed dial in a row to `id`:
    /// [`backoff`], **or the longest wait for a machine its relay said
    /// left, or that said it was resting, and that has not been heard
    /// since** (net-dial B4). Its ten minutes alone ([`LEFT_ALONE_FOR`])
    /// already were the wait; starting again from five seconds when they
    /// ran out redialled a sleeping phone six times in its first minute.
    fn wait_after(&self, id: &str, n: u32) -> Duration {
        if self
            .presence
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .is_some_and(|p| p.gone.is_some())
        {
            return BACKOFF_MAX;
        }
        let base = backoff(n);
        if n <= 1 || base == BACKOFF_MAX {
            return base;
        }
        let spread_ms = (base / 4).as_millis() as u64;
        let offset_ms = self.retry_jitter.hash_one((id, n)) % (spread_ms + 1);
        (base + Duration::from_millis(offset_ms)).min(BACKOFF_MAX)
    }

    /// [`drop_wire`], written in the journal: why, how long the wire had
    /// been quiet, how long it lived.
    fn drop_noted(&self, id: &str, proto: Proto, slot: &mut Slot, why: Retired) {
        if let Some(conn) = &slot.conn {
            let now = Instant::now();
            let since = |t: Option<Instant>| {
                t.map_or(0, |t| crate::journal::ms(now.saturating_duration_since(t)))
            };
            self.note(
                Some(id),
                crate::journal::What::Retired {
                    wire: u64::try_from(conn.stable_id()).ok(),
                    why: why.key().to_owned(),
                    tunnel: proto == Proto::Tunnel,
                    quiet_ms: since(slot.heard),
                    age_ms: since(slot.since),
                },
            );
        }
        drop_wire(slot, why);
    }

    /// The live wire for this key, if there is one.
    pub(crate) fn live(&self, id: &str, proto: Proto) -> Option<Connection> {
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        slots
            .get(&(id.to_owned(), proto))
            .and_then(|s| s.conn.clone())
            .filter(|c| c.close_reason().is_none())
    }

    /// Incoming traffic can prove a first leg even without an outgoing
    /// slot. This is reachability evidence, not protocol-stream reuse.
    pub(crate) fn incoming_for_hop(&self, id: &str) -> Vec<Connection> {
        self.incoming_for_hop_at(id, Instant::now())
    }

    fn incoming_for_hop_at(&self, id: &str, now: Instant) -> Vec<Connection> {
        let mut conns: Vec<_> = self
            .served
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|w| w.id == id)
            .filter_map(|w| {
                let conn = w.conn.upgrade()?;
                let patience = Patience::for_rtt(w.rtt).keepalive_missed;
                let recent = conn.paths().iter().any(|path| {
                    path.is_selected()
                        && (path.is_ip() || path.is_relay())
                        && path
                            .stats()
                            .last_received
                            .is_some_and(|at| now.saturating_duration_since(at) < patience)
                });
                (conn.close_reason().is_none() && recent).then_some(conn)
            })
            .collect();
        conns.sort_unstable_by_key(Connection::stable_id);
        conns.dedup_by_key(|conn| conn.stable_id());
        conns.sort_by_cached_key(rtt_of);
        conns
    }

    /// Read registered owners without pruning weak entries, redialling,
    /// changing freshness, or retaining any connection in the result. The
    /// registries are sampled separately; this is not an atomic endpoint census.
    pub(crate) fn runtime_activity(&self) -> ConnectionActivity {
        let mut pending_dial_peers: Vec<_> = self
            .pending_dials
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(_, state)| state.strong_count() != 0)
            .map(|(peer, _)| peer.clone())
            .collect();
        pending_dial_peers.sort();
        let cached: Vec<_> = self
            .slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter_map(|((peer, proto), slot)| {
                slot.conn.as_ref().map(|conn| {
                    (
                        conn.clone(),
                        ConnectionOwner::Cached {
                            peer: peer.clone(),
                            alpn: proto.alpn().to_vec(),
                        },
                    )
                })
            })
            .collect();
        let (side, unavailable_side_registrations) = {
            let served = self.served.lock().unwrap_or_else(|p| p.into_inner());
            let side: Vec<_> = served
                .iter()
                .filter_map(|entry| {
                    entry.conn.upgrade().map(|conn| {
                        let owner = if entry.transfer_owned {
                            ConnectionOwner::Transfer {
                                peer: entry.id.clone(),
                            }
                        } else {
                            ConnectionOwner::Incoming {
                                peer: entry.id.clone(),
                            }
                        };
                        (conn, owner)
                    })
                })
                .collect();
            let unavailable = served.len() - side.len();
            (side, unavailable)
        };
        // No registry lock is held while reading transport facts. A physical
        // connection appears once; all registrations remain visible on it.
        let mut connections = std::collections::BTreeMap::new();
        for (conn, owner) in cached.into_iter().chain(side) {
            connections
                .entry(conn.stable_id())
                .or_insert_with(|| RegisteredConnection::observe(&conn))
                .owners
                .push(owner);
        }
        ConnectionActivity {
            scope: "registered_node_connections_v1",
            atomic_registry_snapshot: false,
            connections: connections.into_values().collect(),
            unavailable_side_registrations,
            pending_dial_peers,
        }
    }

    fn live_connections(&self, id: &str) -> Vec<Connection> {
        let mut conns: Vec<_> = [Proto::Main, Proto::Tunnel]
            .into_iter()
            .filter_map(|proto| self.live(id, proto))
            .collect();
        {
            let served = self.served.lock().unwrap_or_else(|p| p.into_inner());
            conns.extend(
                served
                    .iter()
                    .filter(|w| w.id == id)
                    .filter_map(|w| w.conn.upgrade())
                    .filter(|c| c.close_reason().is_none()),
            );
        }
        conns.sort_unstable_by_key(Connection::stable_id);
        conns.dedup_by_key(|c| c.stable_id());
        conns
    }

    /// A registered live wire rides the carrier or has no other open path.
    /// An incoming carried-only wire can lack a selected marker when the
    /// peer's common selected tuple belongs to another connection.
    pub(crate) fn carrier_in_use(&self, id: &str) -> bool {
        self.live_connections(id).iter().any(|conn| {
            let paths = khor_net::path::path_facts(conn);
            paths.iter().any(|path| path.selected && path.carried)
                || (!paths.is_empty() && paths.iter().all(|path| path.carried))
        })
    }

    /// Whether every live connection to `id` can let the peer's carrier go.
    /// Main, tunnel and incoming wires share the stream, but can have
    /// different open paths. One wire's faster road cannot withdraw a
    /// carried-only road another still uses. Connections without a custom
    /// path need no carrier; unknown snapshots keep it. Where both roads
    /// exist, use the selector's measured gain. No live wires: unused.
    pub(crate) fn compare_carrier(&self, id: &str) -> CarrierComparison {
        let conns = self.live_connections(id);
        let facts: Vec<_> = conns
            .iter()
            .map(|c| (c.stable_id(), khor_net::path::path_facts(c)))
            .collect();
        let losing = facts.iter().all(|(_, paths)| {
            !paths.is_empty()
                && (paths.iter().all(|p| !p.carried)
                    || khor_net::path::selected_beats_carried(paths))
        });
        let comparison = if !losing {
            CarrierComparison::Needed
        } else if facts
            .iter()
            .any(|(_, paths)| paths.iter().any(|p| p.carried))
        {
            CarrierComparison::Outperformed
        } else {
            CarrierComparison::Unused
        };
        khor_net::carry::observe_lifecycle(id, "shared_comparison", || {
            serde_json::json!({
                "scope": "all_live_connections_v1", "release": losing,
                "comparison": format!("{comparison:?}"),
                "connections": facts.iter().map(|(wire, paths)| serde_json::json!({
                    "wire": wire, "measurements": paths,
                })).collect::<Vec<_>>(),
            })
        });
        comparison
    }

    /// The lock that makes a key's dials one at a time.
    pub(crate) fn dial_lock(&self, id: &str, proto: Proto) -> DialLock {
        self.dialing
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry((id.to_owned(), proto))
            .or_default()
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn gate_asleep_dial_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *self
            .asleep_dial_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(AsleepDialTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) async fn hold_asleep_dial_for_test(&self) {
        let gate = self
            .asleep_dial_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(());
            let _ = gate.release.await;
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_hop_offer_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *self
            .hop_offer_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(HopOfferTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) async fn hold_hop_offer_for_test(&self, attachment: u64) {
        let gate = self
            .hop_offer_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(attachment);
            let _ = gate.release.await;
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_hop_offered_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *self
            .hop_offered_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(HopOfferTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) async fn hold_hop_offered_for_test(&self, attachment: u64) {
        let gate = self
            .hop_offered_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(attachment);
            let _ = gate.release.await;
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_hop_selection_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *self
            .hop_selection_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(HopOfferTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) async fn hold_hop_selection_for_test(&self) {
        let gate = self
            .hop_selection_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(0);
            let _ = gate.release.await;
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_carried_close_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *self
            .carried_close_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(HopOfferTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) async fn hold_carried_close_for_test(&self) {
        let gate = self
            .carried_close_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(0);
            let _ = gate.release.await;
        }
    }

    #[cfg(test)]
    pub(crate) fn observe_hop_looks_for_test(&self) -> tokio::sync::mpsc::UnboundedReceiver<u64> {
        let (observed, ready) = tokio::sync::mpsc::unbounded_channel();
        *self
            .hop_look_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(observed);
        ready
    }

    #[cfg(test)]
    pub(crate) fn note_hop_look_for_test(&self, attachment: u64) {
        if let Some(observed) = self
            .hop_look_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
        {
            let _ = observed.send(attachment);
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_normal_release_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        let (reviewed, completed) = tokio::sync::oneshot::channel();
        *self
            .normal_release_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(PendingCarrierTestGate {
            entered,
            release: released,
            reviewed,
        });
        (ready, release, completed)
    }

    #[cfg(test)]
    pub(crate) async fn hold_normal_release_for_test(
        &self,
        attachment: u64,
    ) -> Option<tokio::sync::oneshot::Sender<()>> {
        let gate = self
            .normal_release_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(attachment);
            let _ = gate.release.await;
            Some(gate.reviewed)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_pending_drop_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        *self
            .pending_drop_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(PendingDropTestGate {
            entered,
            release: released,
        });
        (ready, release)
    }

    #[cfg(test)]
    pub(crate) fn hold_pending_drop_for_test(&self, attachment: u64) {
        let gate = self
            .pending_drop_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(attachment);
            // Drop cannot await. The test owns this sender, so an unwind
            // disconnects it and releases this one worker too.
            let _ = gate.release.recv();
        }
    }

    #[cfg(test)]
    pub(crate) fn gate_pending_carrier_for_test(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<u64>,
        tokio::sync::oneshot::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    ) {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        let (reviewed, completed) = tokio::sync::oneshot::channel();
        *self
            .pending_carrier_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(PendingCarrierTestGate {
            entered,
            release: released,
            reviewed,
        });
        (ready, release, completed)
    }

    #[cfg(test)]
    pub(crate) async fn hold_pending_carrier_for_test(
        &self,
        attachment: u64,
    ) -> Option<tokio::sync::oneshot::Sender<()>> {
        let gate = self
            .pending_carrier_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(attachment);
            let _ = gate.release.await;
            Some(gate.reviewed)
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn observe_early_dial_for_test(&self) -> tokio::sync::oneshot::Receiver<bool> {
        let (observed, ready) = tokio::sync::oneshot::channel();
        *self
            .early_dial_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(observed);
        ready
    }

    #[cfg(test)]
    pub(crate) fn note_early_dial_for_test(&self, accepted: bool) {
        let observed = self
            .early_dial_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(observed) = observed {
            let _ = observed.send(accepted);
        }
    }

    #[cfg(test)]
    pub(crate) fn observe_early_failure_for_test(&self) -> tokio::sync::oneshot::Receiver<String> {
        let (observed, ready) = tokio::sync::oneshot::channel();
        *self
            .early_failure_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(observed);
        ready
    }

    #[cfg(test)]
    pub(crate) fn note_early_failure_for_test(&self, why: String) {
        let observed = self
            .early_failure_observer
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(observed) = observed {
            let _ = observed.send(why);
        }
    }

    /// A freshly dialled wire becomes the one this key holds.
    pub(crate) fn adopt(&self, id: &str, proto: Proto, conn: Connection) {
        let now = Instant::now();
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let slot = slots.entry((id.to_owned(), proto)).or_default();
        slot.probe = None;
        if let Some(old) = slot.conn.take()
            && old.stable_id() != conn.stable_id()
        {
            let (tx, rx) = bytes_of(&old);
            slot.bytes_past.0 += tx;
            slot.bytes_past.1 += rx;
            old.close(0u32.into(), Retired::NewEars.reason());
        }
        slot.rx = heard_count(&conn);
        slot.heard = Some(now);
        slot.measured(rtt_of(&conn));
        slot.word = None;
        slot.leaning = None;
        settle(slot, road_now(&conn));
        slot.failures = 0;
        slot.retry_at = None;
        slot.since = Some(now);
        slot.conn = Some(conn);
        self.counts.dialed.fetch_add(1, Relaxed);
        drop(slots);
        self.contacted(id, proto);
    }

    /// A dial for this key failed: the pump waits before the next one.
    #[cfg(test)]
    pub(crate) fn failed(&self, id: &str, proto: Proto, why: String) {
        self.failed_at_contact(id, proto, why, None);
    }

    /// Count the actual failed attempt, but do not publish stale negative
    /// reachability after a newer authenticated handshake on this protocol.
    pub(crate) fn failed_if_unchanged(
        &self,
        id: &str,
        proto: Proto,
        why: String,
        protocol_contact: u64,
    ) {
        self.failed_at_contact(id, proto, why, Some(protocol_contact));
    }

    fn failed_at_contact(&self, id: &str, proto: Proto, why: String, expected: Option<u64>) {
        let (_, wait) = self.next_backoff(id, proto);
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        // Same order as contacted: slots -> presence -> down. Never hold
        // either state lock while pruning/closing incoming connections.
        let presence = expected.map(|_| self.presence.lock().unwrap_or_else(|p| p.into_inner()));
        let slot = slots.entry((id.to_owned(), proto)).or_default();
        slot.last_failure = Some((why, Instant::now()));
        slot.failed_total += 1;
        self.counts.dial_failed.fetch_add(1, Relaxed);
        if let Some(expected) = expected {
            let actual = presence
                .as_ref()
                .unwrap()
                .get(id)
                .map_or(0, |p| p.handshakes[proto.index()]);
            if actual != expected {
                return;
            }
        }
        slot.failures = slot.failures.saturating_add(1);
        slot.retry_at = Some(Instant::now() + wait);
        self.went_down(id);
        drop(presence);
        drop(slots);
        // A connection that machine opened here and that has missed a
        // keepalive may be what steered this dial wrong (`Self::serving`):
        // it goes, and the next dial sprays every road again.
        let now = Instant::now();
        let mut served = self.served.lock().unwrap_or_else(|p| p.into_inner());
        served.retain(|w| {
            if w.id != id
                || now.saturating_duration_since(w.heard)
                    < Patience::for_rtt(w.rtt).keepalive_missed
            {
                return true;
            }
            if let Some(conn) = w.conn.upgrade() {
                conn.close(0u32.into(), Retired::Silent.reason());
            }
            false
        });
    }

    /// How long the pump should still leave this machine alone; `None`
    /// when it may dial now (or holds a live wire already).
    pub(crate) fn backing_off(&self, id: &str) -> Option<Duration> {
        if self.live(id, Proto::Main).is_some() {
            return None;
        }
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let at = slots.get(&(id.to_owned(), Proto::Main))?.retry_at?;
        at.checked_duration_since(Instant::now())
    }

    /// **Whether this machine has its own reason to think `id` is out of
    /// reach now** (net-dial B3, a middle asked for a hop to it): a dial to
    /// it failed and its wait has not run out, on either protocol; its
    /// relay said it left; or an attempt found it unreachable and nothing
    /// has been heard from it since.
    pub(crate) fn out_of_reach(&self, id: &str) -> bool {
        let now = Instant::now();
        let waiting = {
            let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
            [Proto::Main, Proto::Tunnel].iter().any(|p| {
                slots
                    .get(&(id.to_owned(), *p))
                    .and_then(|s| s.retry_at)
                    .is_some_and(|at| at > now)
            })
        };
        waiting
            || self.gone_lately(id)
            || self
                .down
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains_key(id)
    }

    /// The far side was heard just now (an answer came back).
    pub(crate) fn heard(&self, id: &str, proto: Proto, conn: &Connection) {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(slot) = slots.get_mut(&(id.to_owned(), proto))
            && slot
                .conn
                .as_ref()
                .is_some_and(|c| c.stable_id() == conn.stable_id())
        {
            slot.probe = None;
            slot.rx = heard_count(conn);
            slot.heard = Some(Instant::now());
        }
        drop(slots);
        self.back(id);
    }

    /// Start or join one confirmation of a quiet held wire. Only its own
    /// datagrams and this probe's grace decide retirement, never a caller's
    /// deadline. Returns false for a connection this table does not hold.
    pub(crate) fn probe_unheard(
        self: &Arc<Self>,
        id: &str,
        proto: Proto,
        conn: &Connection,
        runtime: &tokio::runtime::Handle,
    ) -> bool {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) else {
            return false;
        };
        if slot
            .conn
            .as_ref()
            .is_none_or(|held| held.stable_id() != conn.stable_id())
            || conn.close_reason().is_some()
        {
            return false;
        }
        let count = heard_count(conn);
        if slot
            .probe
            .as_ref()
            .is_some_and(|probe| probe.count == count && !probe.task.is_finished())
        {
            return true;
        }
        slot.probe = None;
        // The confirmation starts at this receive count. A later tick must
        // not mistake an older, previously unsampled ACK for its answer.
        slot.rx = count;
        let by = tokio::time::Instant::now() + ask_every_path(conn);
        let owner = Arc::downgrade(self);
        let connection = conn.weak_handle();
        let id = id.to_owned();
        let task = runtime.spawn(async move {
            tokio::time::sleep_until(by).await;
            // Let already-ready transport work run before judging its count.
            tokio::task::yield_now().await;
            if let (Some(owner), Some(conn)) = (owner.upgrade(), connection.upgrade()) {
                owner.finish_probe(&id, proto, &conn, count, by);
            }
        });
        slot.probe = Some(QuietProbe { count, by, task });
        true
    }

    fn finish_probe(
        &self,
        id: &str,
        proto: Proto,
        conn: &Connection,
        count: u64,
        by: tokio::time::Instant,
    ) {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) else {
            return;
        };
        if slot
            .conn
            .as_ref()
            .is_none_or(|held| held.stable_id() != conn.stable_id())
            || !slot
                .probe
                .as_ref()
                .is_some_and(|probe| probe.count == count && probe.by == by)
        {
            return;
        }
        if conn.close_reason().is_some() {
            slot.probe = None;
            return;
        }
        let seen = heard_count(conn);
        if seen != count {
            slot.probe = None;
            slot.rx = seen;
            slot.heard = Some(Instant::now());
            drop(slots);
            self.back(id);
            return;
        }
        self.retire_slot(id, proto, slot, Retired::Unanswered);
        drop(slots);
        self.after_retirement(id, Retired::Unanswered);
    }

    fn retire_slot(&self, id: &str, proto: Proto, slot: &mut Slot, why: Retired) {
        self.drop_noted(id, proto, slot, why);
        if why == Retired::Unanswered {
            slot.unanswered_total += 1;
            slot.last_failure = Some((
                khor_catalog::msg::wire_unanswered().to_owned(),
                Instant::now(),
            ));
            // Commit failure before releasing the slot. A replacement
            // adopted next clears it after publishing its own connection.
            self.went_down(id);
        }
        if why == Retired::Asleep {
            // Commit under the old slot's ownership. A later adoption
            // publishes its replacement before clearing this old state.
            self.asleep(id);
        }
        self.counts.retired(why);
    }

    fn after_retirement(&self, id: &str, why: Retired) {
        if matches!(why, Retired::Unanswered | Retired::Silent) {
            self.let_go_served_by(id, why);
        }
    }

    #[cfg(test)]
    fn hold_retirement_for_test(&self) {
        let gate = self
            .retirement_test_gate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(gate) = gate {
            let _ = gate.entered.send(());
            let _ = gate.release.recv();
        }
    }

    /// Retires `conn` if it is still the wire this key holds: closed,
    /// forgotten, counted. Answers whether it was.
    pub(crate) fn retire(&self, id: &str, proto: Proto, conn: &Connection, why: Retired) -> bool {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) else {
            return false;
        };
        if slot
            .conn
            .as_ref()
            .is_none_or(|c| c.stable_id() != conn.stable_id())
        {
            return false;
        }
        self.retire_slot(id, proto, slot, why);
        drop(slots);
        #[cfg(test)]
        self.hold_retirement_for_test();
        self.after_retirement(id, why);
        true
    }

    /// Retires this key's wire if it has missed a keepalive — what a face
    /// asking to attach again (a pipe that ended, a manual reload) does
    /// first, so the new attachment goes out on a fresh wire rather than
    /// waiting out its ack limit on a dead one. A wire heard within the
    /// keepalive interval is kept: it is alive, and redialling it would
    /// only cost a handshake.
    pub(crate) fn retire_if_quiet(&self, id: &str, proto: Proto) -> bool {
        let quiet = {
            let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
            match slots.get(&(id.to_owned(), proto)) {
                Some(slot) if slot.conn.is_some() => slot
                    .heard
                    .is_none_or(|h| h.elapsed() >= Patience::for_rtt(slot.rtt).keepalive_missed)
                    .then(|| slot.conn.clone())
                    .flatten(),
                _ => None,
            }
        };
        match quiet {
            Some(conn) => self.retire(id, proto, &conn, Retired::Silent),
            None => false,
        }
    }

    /// The last round trip measured to this machine on any wire, for the
    /// next dial's budget. Zero when none was ever measured.
    ///
    /// Only a number still worth trusting ([`Slot::rtt_fresh`]): the
    /// slowest road the last wire to it found dead is not the road the
    /// next dial takes.
    pub(crate) fn last_rtt(&self, id: &str) -> Duration {
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        [Proto::Main, Proto::Tunnel]
            .iter()
            .filter_map(|p| slots.get(&(id.to_owned(), *p)))
            .filter(|s| s.rtt_fresh)
            .map(|s| s.rtt)
            .max()
            .unwrap_or_default()
    }

    /// Lets go of every wire to one machine (a pause bites on them).
    pub(crate) fn retire_peer(&self, id: &str, why: Retired) {
        self.pulls.retire_peer(id, why.reason());
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        for proto in [Proto::Main, Proto::Tunnel] {
            if let Some(slot) = slots.get_mut(&(id.to_owned(), proto))
                && slot.conn.is_some()
            {
                self.drop_noted(id, proto, slot, why);
                self.counts.retired(why);
            }
        }
        let mut served = self.served.lock().unwrap_or_else(|p| p.into_inner());
        served.retain(|side| {
            if side.transfer_owned && side.id == id {
                if let Some(conn) = side.conn.upgrade() {
                    conn.close(0u32.into(), why.reason());
                }
                false
            } else {
                true
            }
        });
    }

    /// Lets go of every wire: the endpoint under them is being replaced,
    /// or the app is going to the background.
    /// Retires this machine's wires, both protocols, on request — the
    /// next ask dials afresh. What `ipc::Op::LetGo` does: a diagnostic,
    /// and the measurement of what a redial costs (round NET-3).
    pub(crate) fn let_go(&self, id: &str) {
        self.pulls.retire_peer(id, Retired::NewEars.reason());
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        for proto in [Proto::Main, Proto::Tunnel] {
            if let Some(slot) = slots.get_mut(&(id.to_owned(), proto))
                && slot.conn.is_some()
            {
                self.drop_noted(id, proto, slot, Retired::NewEars);
                self.counts.retired(Retired::NewEars);
            }
        }
    }

    pub(crate) fn clear(&self, why: Retired) {
        self.pulls.clear(why.reason());
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        for ((id, proto), slot) in slots.iter_mut() {
            if slot.conn.is_some() {
                self.drop_noted(id, *proto, slot, why);
                self.counts.retired(why);
            }
        }
    }

    /// A connection another machine opened to this one, being answered.
    ///
    /// **Watched for silence like this machine's own wires**, and for a
    /// reason that is not tidiness: iroh keeps one path state per far
    /// machine, shared by every connection to it, and while any of them
    /// is open a new dial sends its first packet **only** down the path
    /// that one selected (`remote_state.rs`, `handle_msg_send_datagram`).
    /// A far machine that restarted leaves its old connection to this one
    /// open here until QUIC's own idle timeout, and every dial back to it
    /// meanwhile goes to the dead process's port and times out — measured
    /// in this file's own test, a second write after a restart failing
    /// after a full 10 s dial.
    pub(crate) fn serving(&self, conn: &Connection) {
        self.track_side_connection(conn, true);
    }

    /// Track a transfer-owned outgoing Main outside the cached slot. Its
    /// owner closes it; pause/background and shared-carrier cleanup see it.
    pub(crate) fn transferring(&self, conn: &Connection) {
        self.track_side_connection(conn, false);
    }

    fn track_side_connection(&self, conn: &Connection, inbound: bool) {
        let id = conn.remote_id().to_string();
        if let Some(proto) = [Proto::Main, Proto::Tunnel]
            .into_iter()
            .find(|p| p.alpn() == conn.alpn())
        {
            self.contacted(&id, proto);
        } else {
            self.back(&id);
        }
        if inbound {
            self.note(
                Some(&conn.remote_id().to_string()),
                crate::journal::What::Inbound,
            );
        }
        let mut served = self.served.lock().unwrap_or_else(|p| p.into_inner());
        served.retain(|w| w.conn.upgrade().is_some_and(|c| c.close_reason().is_none()));
        served.push(Served {
            transfer_owned: !inbound,
            conn: conn.weak_handle(),
            id: conn.remote_id().to_string(),
            rx: heard_count(conn),
            heard: Instant::now(),
            rtt: rtt_of(conn),
        });
    }

    /// Closes incoming and transfer-owned side connections: what a
    /// phone going to the background owes them, so their wires to it end
    /// now instead of after their silence limit.
    pub(crate) fn let_go_served(&self, why: Retired) {
        self.pulls.clear(why.reason());
        let served = std::mem::take(&mut *self.served.lock().unwrap_or_else(|p| p.into_inner()));
        for conn in served.iter().filter_map(|w| w.conn.upgrade()) {
            conn.close(0u32.into(), why.reason());
        }
    }

    /// Closes the connections one far machine opened to this one: its
    /// wire here was just found dead, so those are too, and left open
    /// they would steer the next dial to it down the dead path.
    /// **A relay said this machine left it** (`Endpoint::relay_departures`,
    /// vendor/iroh/KHOR.md patch 4): its relay connection ended, so a wire
    /// to it through that relay is dead now, not after its silence limit.
    /// A wire on a direct road is left alone — the relay is not that
    /// road. Until it is heard again, a dial to it is given a short time
    /// ([`Wires::gone_lately`]).
    ///
    /// Before (round NET-5's probe, 200 ms relay road): a machine whose
    /// resident stopped kept its word 中继 for 14 s, and the first ask to
    /// it waited out an ack and a full dial to say so.
    ///
    /// **Nor a wire heard within its keepalive** (net-dial B7): heard that
    /// recently, it is on a road that works, whatever the relay says —
    /// 2026-10-20 20:29:08 hinton retired its wire to turing 447 ms after
    /// it last heard it. And while such a wire stands, the machine is not
    /// marked as gone: its relay is not its only road, and the mark would
    /// leave it alone for ten minutes for nothing.
    pub(crate) fn departed(&self, id: &str) {
        self.note(Some(id), crate::journal::What::Departed);
        let now = Instant::now();
        let mut any = false;
        let mut kept = false;
        {
            let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
            for proto in [Proto::Main, Proto::Tunnel] {
                let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) else {
                    continue;
                };
                if slot
                    .conn
                    .as_ref()
                    .is_none_or(|c| c.close_reason().is_some())
                {
                    continue;
                }
                if heard_lately(slot.heard, slot.rtt, now) {
                    kept = true;
                } else if slot.word != Some(PathKind::Direct) {
                    self.drop_noted(id, proto, slot, Retired::Departed);
                    self.counts.retired(Retired::Departed);
                    any = true;
                }
            }
        }
        if !kept {
            self.presence
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .entry(id.to_owned())
                .or_default()
                .gone = Some(now);
        }
        if any {
            self.let_go_served_by(id, Retired::Departed);
        }
    }

    /// Whether a relay said this machine left, and nothing has been heard
    /// from it since.
    ///
    /// The word is kept until the machine is heard ([`Self::back`]), not
    /// forgotten when [`LEFT_ALONE_FOR`] runs out: the pump's next failure
    /// to it waits the longest ([`Self::wait_after`]).
    pub(crate) fn gone_lately(&self, id: &str) -> bool {
        self.presence
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .and_then(|p| p.gone)
            .is_some_and(|at| at.elapsed() < GONE_FOR)
    }

    /// **The far machine said it is resting** (net-dial B4): it refused a
    /// dial, or closed a wire going to the background or pausing
    /// ([`resting_close`]). Left alone as one its relay said left — not
    /// down, no backoff counted: it dials when it is back, and that
    /// connection clears the word ([`Self::serving`]) and is answered with
    /// a round at once.
    pub(crate) fn asleep(&self, id: &str) {
        self.presence
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(id.to_owned())
            .or_default()
            .gone = Some(Instant::now());
    }

    /// The positive contact known when a dial starts. This is not a
    /// network/address epoch and does not change a caller's deadline.
    #[cfg(test)]
    pub(crate) fn contact_version(&self, id: &str) -> u64 {
        self.presence
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .map_or(0, |p| p.contact)
    }

    pub(crate) fn dial_contact(&self, id: &str, proto: Proto) -> DialContact {
        let presence = self.presence.lock().unwrap_or_else(|p| p.into_inner());
        DialContact {
            presence: presence.get(id).map_or(0, |p| p.contact),
            protocol: presence.get(id).map_or(0, |p| p.handshakes[proto.index()]),
        }
    }

    /// A newly authenticated connection replaces only its protocol's old
    /// backoff. Continuous traffic on another protocol does not reset it.
    fn contacted(&self, id: &str, proto: Proto) {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let mut presence = self.presence.lock().unwrap_or_else(|p| p.into_inner());
        let peer = presence.entry(id.to_owned()).or_default();
        peer.gone = None;
        peer.contact = peer.contact.wrapping_add(1);
        peer.handshakes[proto.index()] = peer.handshakes[proto.index()].wrapping_add(1);
        if let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) {
            slot.failures = 0;
            slot.retry_at = None;
        }
        self.down
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
    }

    /// A dial's resting answer applies only if this peer has not been
    /// heard since it began. Check and publish under the same lock as back.
    pub(crate) fn asleep_if_unchanged(&self, id: &str, contact: u64) {
        let mut presence = self.presence.lock().unwrap_or_else(|p| p.into_inner());
        let peer = presence.entry(id.to_owned()).or_default();
        if peer.contact == contact {
            peer.gone = Some(Instant::now());
        }
    }

    /// Whether the pump should leave this machine alone because its relay
    /// said it left and nothing has been heard from it since
    /// ([`LEFT_ALONE_FOR`]).
    pub(crate) fn left_alone(&self, id: &str) -> bool {
        self.presence
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(id)
            .and_then(|p| p.gone)
            .is_some_and(|at| at.elapsed() < LEFT_ALONE_FOR)
    }

    /// Heard from: whatever a relay said about it is old news, and so is
    /// an attempt that failed to reach it.
    fn back(&self, id: &str) {
        {
            let mut presence = self.presence.lock().unwrap_or_else(|p| p.into_inner());
            let peer = presence.entry(id.to_owned()).or_default();
            peer.gone = None;
            peer.contact = peer.contact.wrapping_add(1);
        }
        self.down
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
    }

    /// An attempt to reach this machine failed just now.
    fn went_down(&self, id: &str) {
        self.down
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.to_owned(), Instant::now());
    }

    /// **Except one still talking**: a connection that far machine opened
    /// here and that was heard within its keepalive is alive, whatever this
    /// machine's own wire to it found — the two ride different paths when
    /// the two sides selected differently. 2026-10-16 23:13:42: turing's
    /// wire to the Mac was judged dead and the Mac's wire to turing, heard
    /// 367 ms before, was closed with it.
    fn let_go_served_by(&self, id: &str, why: Retired) {
        let now = Instant::now();
        let mut served = self.served.lock().unwrap_or_else(|p| p.into_inner());
        served.retain(|w| {
            if w.id != id {
                return true;
            }
            if now.saturating_duration_since(w.heard) < Patience::for_rtt(w.rtt).keepalive_missed {
                return true;
            }
            if let Some(conn) = w.conn.upgrade() {
                conn.close(0u32.into(), why.reason());
            }
            false
        });
    }

    /// A new road to this machine came up (round ROAD-2: a carried link):
    /// the pump's wait on it is forgiven, so the next round dials.
    pub(crate) fn forgive(&self, id: &str) {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        for ((who, _), slot) in slots.iter_mut() {
            if who == id {
                slot.failures = 0;
                slot.retry_at = None;
            }
        }
    }

    /// **The home relay is back after being down since `at`** (NET-STABLE
    /// 第二步): the waits of the machines whose dials failed since are
    /// forgiven — they may have failed only because the relay was gone.
    /// A machine whose wait began before is left to it: a relay that
    /// drops for a moment is not a reason to redial every machine that
    /// is off (NET-6's cost). Answers how many it forgave.
    pub(crate) fn forgive_failed_since(&self, at: Instant) -> usize {
        let mut n = 0;
        for slot in self
            .slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values_mut()
        {
            if slot.retry_at.is_some()
                && slot
                    .last_failure
                    .as_ref()
                    .is_some_and(|(_, when)| *when >= at)
            {
                slot.failures = 0;
                slot.retry_at = None;
                n += 1;
            }
        }
        n
    }

    /// A weak token dies when this network's routing waits are forgiven;
    /// it neither holds this Wires alive nor creates a timer or task.
    pub(crate) fn hop_epoch(&self) -> std::sync::Weak<()> {
        Arc::downgrade(
            &self
                .hop_generation
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .token,
        )
    }

    /// A synchronous publication either belongs to this network or does
    /// not happen. Network forgiveness cannot split its check and commit.
    /// The callback must not reenter the network-generation methods.
    pub(crate) fn with_hop_epoch<T>(
        &self,
        epoch: &std::sync::Weak<()>,
        commit: impl FnOnce() -> T,
    ) -> Option<T> {
        let current = self
            .hop_generation
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if !epoch.ptr_eq(&Arc::downgrade(&current.token)) {
            return None;
        }
        Some(commit())
    }

    /// Every wait the pump was keeping is forgiven: the dials that failed
    /// may have failed on the old network.
    pub(crate) fn forgive_all(&self) {
        *self
            .hop_generation
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = HopGeneration {
            token: Arc::new(()),
            changed_at: Some(Instant::now()),
        };
        self.route_demands
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        for slot in self
            .slots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values_mut()
        {
            slot.failures = 0;
            slot.retry_at = None;
        }
    }

    /// The network under this machine changed, or it woke from sleep:
    /// any wire not heard within its [`Patience::after_change`] from now is
    /// presumed to have died with the old network ([`Self::tick`] judges).
    pub(crate) fn network_changed(&self) {
        self.forgive_all();
        *self.changed.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
        self.counts.network_changes.fetch_add(1, Relaxed);
    }

    pub(crate) fn recovering_network(&self) -> bool {
        self.hop_generation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .changed_at
            .is_some_and(|at| at.elapsed() < CHANGE_JUDGED_WITHIN)
    }

    /// Marks `id`'s wire as one a hop rides, until the guard drops: the
    /// side that opened the hop (its wire to the middle), the middle (its
    /// wires to both ends) and the far end (the middle's wire to it).
    pub(crate) fn hop_held(self: &Arc<Self>, id: &str) -> HopHeld {
        *self
            .hops
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(id.to_owned())
            .or_default() += 1;
        HopHeld {
            wires: Arc::clone(self),
            id: id.to_owned(),
        }
    }

    /// One look at every wire: counts what was heard, settles the road,
    /// and retires the silent. Returns how many it retired, which is the
    /// pump's cue to visit early.
    pub(crate) fn tick(&self) -> usize {
        let now = Instant::now();
        // A change is judged per wire, each on its own patience; it stays
        // pending until the slowest could have answered.
        let change = {
            let mut changed = self.changed.lock().unwrap_or_else(|p| p.into_inner());
            match *changed {
                Some(at) if now >= at + CHANGE_JUDGED_WITHIN => changed.take(),
                other => other,
            }
        };
        let gone_with_change = |heard: Option<Instant>, rtt: Duration| {
            change.is_some_and(|at| {
                heard.is_none_or(|h| h < at) && now >= at + Patience::for_rtt(rtt).after_change
            })
        };
        // Taken apart from the other locks, so no order between them.
        let hops: Vec<String> = self
            .hops
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        let silent = |id: &str, rtt: Duration| {
            if hops.iter().any(|h| h == id) {
                Patience::for_hop_rtt(rtt).silent
            } else {
                Patience::for_rtt(rtt).silent
            }
        };
        let mut retired = 0;
        let mut dead: Vec<String> = Vec::new();
        let mut heard: Vec<String> = Vec::new();
        let mut resting: Vec<String> = Vec::new();
        {
            let mut served = self.served.lock().unwrap_or_else(|p| p.into_inner());
            served.retain_mut(|w| {
                let Some(conn) = w.conn.upgrade() else {
                    return false;
                };
                if let Some(why) = conn.close_reason() {
                    if resting_close(&why) {
                        resting.push(w.id.clone());
                    }
                    return false;
                }
                let rx = heard_count(&conn);
                if rx != w.rx {
                    w.rx = rx;
                    w.heard = now;
                    heard.push(w.id.clone());
                }
                let rtt = rtt_of(&conn);
                if !rtt.is_zero() {
                    w.rtt = rtt;
                }
                if now.saturating_duration_since(w.heard) >= silent(&w.id, w.rtt)
                    || gone_with_change(Some(w.heard), w.rtt)
                {
                    conn.close(0u32.into(), Retired::Silent.reason());
                    return false;
                }
                true
            });
        }
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        for ((id, proto), slot) in slots.iter_mut() {
            let Some(conn) = slot.conn.clone() else {
                continue;
            };
            if let Some(end) = conn.close_reason() {
                let why = if resting_close(&end) {
                    resting.push(id.clone());
                    Retired::Asleep
                } else {
                    Retired::Closed
                };
                self.drop_noted(id, *proto, slot, why);
                slot.conn = None;
                slot.word = None;
                slot.leaning = None;
                self.counts.retired_closed.fetch_add(1, Relaxed);
                retired += 1;
                continue;
            }
            let rx = heard_count(&conn);
            if rx != slot.rx {
                slot.probe = None;
                slot.rx = rx;
                slot.heard = Some(now);
                heard.push(id.clone());
            }
            slot.measured(rtt_of(&conn));
            // An in-progress confirmation owns the current quiet epoch.
            // Fresh reception above cancels it; otherwise its own grace,
            // rather than a concurrent silence/change deadline, decides.
            if slot
                .probe
                .as_ref()
                .is_some_and(|probe| !probe.task.is_finished())
            {
                settle(slot, road_now(&conn));
                continue;
            }
            let quiet = slot
                .heard
                .map_or(Duration::MAX, |h| now.saturating_duration_since(h));
            let stale_after_change = gone_with_change(slot.heard, slot.rtt);
            // A hop rides only a tunnel wire; the request wire to the
            // same machine keeps its own patience.
            let limit = if *proto == Proto::Tunnel {
                silent(id, slot.rtt)
            } else {
                Patience::for_rtt(slot.rtt).silent
            };
            if quiet >= limit || stale_after_change {
                let why = if stale_after_change {
                    Retired::Network
                } else {
                    Retired::Silent
                };
                self.drop_noted(id, *proto, slot, why);
                slot.last_failure = Some((
                    if why == Retired::Network {
                        khor_catalog::msg::wire_network_changed()
                    } else {
                        khor_catalog::msg::wire_went_silent()
                    }
                    .to_owned(),
                    now,
                ));
                self.counts.retired(why);
                dead.push(id.clone());
                retired += 1;
                continue;
            }
            settle(slot, road_now(&conn));
        }
        drop(slots);
        for id in resting {
            self.asleep(&id);
        }
        // A live connection's fresh reception outranks a different
        // connection's delayed resting close observed in the same tick.
        for id in heard {
            self.back(&id);
        }
        for id in dead {
            self.let_go_served_by(&id, Retired::Silent);
        }
        retired
    }

    /// Publish the live transport's selected path after its authoritative
    /// event. A retired connection's queued event cannot change its replacement.
    /// This reads the current selection, so a lagged event cannot replay an old road.
    pub(crate) fn selected(&self, id: &str, wire: usize) -> bool {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let mut changed = false;
        for proto in [Proto::Main, Proto::Tunnel] {
            let Some(slot) = slots.get_mut(&(id.to_owned(), proto)) else {
                continue;
            };
            let Some(conn) = slot
                .conn
                .as_ref()
                .filter(|conn| conn.stable_id() == wire && conn.close_reason().is_none())
            else {
                continue;
            };
            let kind = road_now(conn);
            if kind != PathKind::Unknown {
                changed |= slot.word != Some(kind);
                selected_word(slot, kind);
            }
        }
        changed
    }

    /// What this node can say about one machine right now: the settled
    /// road of its live wire (requests first, a borrow wire otherwise)
    /// and how long since it was last heard on either.
    pub(crate) fn link(&self, id: &str) -> Reading {
        let now = Instant::now();
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let mut road = None;
        let mut since = None;
        let mut rtt = None;
        let mut relay = None;
        let mut heard: Option<Instant> = None;
        let mut last_rtt: Option<Duration> = None;
        // With no live wire: the newest road either protocol settled on.
        let mut last: Option<(PathKind, Instant)> = None;
        for proto in [Proto::Main, Proto::Tunnel] {
            let Some(slot) = slots.get(&(id.to_owned(), proto)) else {
                continue;
            };
            if !slot.rtt.is_zero() {
                last_rtt = Some(last_rtt.map_or(slot.rtt, |was| was.max(slot.rtt)));
            }
            if road.is_none()
                && let Some(conn) = slot.conn.as_ref().filter(|c| c.close_reason().is_none())
            {
                road = slot.word;
                since = slot
                    .word
                    .and(slot.word_at)
                    .map(|at| now.saturating_duration_since(at));
                rtt = shown_rtt(
                    rtt_of(conn),
                    slot.since.map(|at| now.saturating_duration_since(at)),
                );
                relay = khor_net::path::relay_name(conn);
            }
            if let Some(h) = slot.heard {
                heard = Some(heard.map_or(h, |was| was.max(h)));
            }
            if let (Some(w), Some(at)) = (slot.last_word, slot.word_at)
                && last.is_none_or(|(_, was)| at > was)
            {
                last = Some((w, at));
            }
        }
        drop(slots);
        let (last_road, since) = match road {
            Some(r) => (Some(r), since),
            None => (
                last.map(|(w, _)| w),
                last.map(|(_, at)| now.saturating_duration_since(at)),
            ),
        };
        // A live wire is the machine reached, whatever an attempt on the
        // other protocol said.
        let down = road
            .is_none()
            .then(|| {
                self.down
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(id)
                    .copied()
            })
            .flatten()
            .map(|at| now.saturating_duration_since(at));
        Reading {
            road,
            since,
            last_road,
            heard: heard.map(|h| now.saturating_duration_since(h)),
            rtt,
            relay,
            down,
            last_rtt: rtt.or(last_rtt),
        }
    }

    /// The counters, with the per-machine failures filled in.
    pub(crate) fn counts_now(&self) -> khor_core::WireCounts {
        let mut c = self.counts.snapshot();
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let mut by: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
        for ((id, _), slot) in slots.iter() {
            let (tx, rx) = slot.conn.as_ref().map(bytes_of).unwrap_or_default();
            c.sent_bytes += slot.bytes_past.0 + tx;
            c.received_bytes += slot.bytes_past.1 + rx;
            if slot.failed_total + slot.unanswered_total > 0 {
                let e = by.entry(id.clone()).or_default();
                e.0 += slot.failed_total;
                e.1 += slot.unanswered_total;
            }
        }
        c.by_peer = by.into_iter().map(|(id, (f, u))| (id, f, u)).collect();
        c
    }

    /// One machine as the connections page shows it: the held wire's
    /// round trip, and the last failure on either protocol with its age.
    pub(crate) fn peer_view(
        &self,
        id: &str,
    ) -> (Option<Duration>, Option<(String, Duration)>, u64, u64) {
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let (mut rtt, mut failure, mut failed, mut unanswered) =
            (None, None::<(String, Instant)>, 0, 0);
        for proto in [Proto::Main, Proto::Tunnel] {
            let Some(slot) = slots.get(&(id.to_owned(), proto)) else {
                continue;
            };
            if slot
                .conn
                .as_ref()
                .is_some_and(|c| c.close_reason().is_none())
                && rtt.is_none()
            {
                rtt = Some(slot.rtt);
            }
            if let Some((why, at)) = &slot.last_failure
                && failure.as_ref().is_none_or(|(_, was)| at > was)
            {
                failure = Some((why.clone(), *at));
            }
            failed += slot.failed_total;
            unanswered += slot.unanswered_total;
        }
        (
            rtt,
            failure.map(|(w, at)| (w, at.elapsed())),
            failed,
            unanswered,
        )
    }

    /// The machines this node holds a live wire to, for tests and for
    /// whatever diagnostic wants it — names are the caller's business.
    pub(crate) fn held(&self) -> Vec<String> {
        let slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        let mut ids: Vec<String> = slots
            .iter()
            .filter(|(_, s)| s.conn.as_ref().is_some_and(|c| c.close_reason().is_none()))
            .map(|((id, _), _)| id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// Whether a wire last heard at `heard` was heard within its keepalive
/// at `now`: alive, whatever anyone says about the road it is not on.
fn heard_lately(heard: Option<Instant>, rtt: Duration, now: Instant) -> bool {
    heard
        .is_some_and(|h| now.saturating_duration_since(h) < Patience::for_rtt(rtt).keepalive_missed)
}

fn drop_wire(slot: &mut Slot, why: Retired) {
    slot.probe = None;
    if let Some(conn) = slot.conn.take() {
        let (tx, rx) = bytes_of(&conn);
        slot.bytes_past.0 += tx;
        slot.bytes_past.1 += rx;
        conn.close(0u32.into(), why.reason());
    }
    slot.word = None;
    slot.leaning = None;
    // Found dead: its round trip sizes no dial (net-dial B5).
    if matches!(
        why,
        Retired::Silent | Retired::Unanswered | Retired::Closed | Retired::Network
    ) {
        slot.rtt_fresh = false;
    }
}

impl Slot {
    /// One sample of the live wire's round trip; zero is no sample.
    fn measured(&mut self, rtt: Duration) {
        if !rtt.is_zero() {
            self.rtt = rtt;
            self.rtt_fresh = true;
        }
    }
}

#[cfg(test)]
#[path = "wires/selection_event_tests.rs"]
mod tests_selection_events;

#[cfg(test)]
#[path = "wires/wake_epoch_tests.rs"]
mod tests_wake_epoch;

#[cfg(test)]
#[path = "wires/retirement_epoch_tests.rs"]
mod tests_retirement_epoch;

#[cfg(test)]
mod tests {
    async fn activity_endpoints() -> (iroh::Endpoint, iroh::Endpoint) {
        async fn endpoint() -> iroh::Endpoint {
            iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
                .relay_mode(iroh::RelayMode::Disabled)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .unwrap()
                .alpns(vec![
                    Proto::Main.alpn().to_vec(),
                    Proto::Tunnel.alpn().to_vec(),
                ])
                .bind()
                .await
                .unwrap()
        }
        (endpoint().await, endpoint().await)
    }

    async fn activity_connection(
        client: &iroh::Endpoint,
        server: &iroh::Endpoint,
        proto: Proto,
    ) -> (Connection, Connection) {
        let (outgoing, incoming) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(client.connect(server.addr(), proto.alpn()), async {
                server.accept().await.unwrap().accept().unwrap().await
            })
        })
        .await
        .unwrap();
        (outgoing.unwrap(), incoming.unwrap())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn connection_activity_reports_real_owner_classes_without_closing_transport() {
        let (a, b) = activity_endpoints().await;
        let (main, main_remote) = activity_connection(&a, &b, Proto::Main).await;
        let (tunnel_remote, tunnel) = activity_connection(&b, &a, Proto::Tunnel).await;
        let (transfer, _transfer_remote) = activity_connection(&a, &b, Proto::Main).await;
        let wires = Wires::default();
        wires.adopt(&b.id().to_string(), Proto::Main, main.clone());
        wires.serving(&tunnel);
        wires.transferring(&transfer);
        let activity = wires.runtime_activity();
        assert_eq!(activity.scope, "registered_node_connections_v1");
        assert!(!activity.atomic_registry_snapshot);
        assert_eq!(activity.connections.len(), 3);
        assert_eq!(activity.unavailable_side_registrations, 0);
        assert!(activity.pending_dial_peers.is_empty());
        assert!(activity.connections.iter().all(|row| !row.closed));
        let cached = activity
            .connections
            .iter()
            .find(|row| row.wire == main.stable_id())
            .unwrap();
        assert_eq!(cached.peer, b.id().to_string());
        assert_eq!(cached.alpn.as_slice(), Proto::Main.alpn());
        assert!(
            matches!(&cached.owners[..], [ConnectionOwner::Cached { peer, alpn }]
            if peer == &b.id().to_string() && alpn.as_slice() == Proto::Main.alpn())
        );
        let inbound = activity
            .connections
            .iter()
            .find(|row| row.wire == tunnel.stable_id())
            .unwrap();
        assert_eq!(inbound.alpn.as_slice(), Proto::Tunnel.alpn());
        assert!(matches!(
            &inbound.owners[..],
            [ConnectionOwner::Incoming { .. }]
        ));
        assert!(inbound.connection_tag.is_some());
        assert_eq!(
            inbound.connection_tag,
            crate::link::connection_trace_tag(&tunnel_remote)
        );
        let transferring = activity
            .connections
            .iter()
            .find(|row| row.wire == transfer.stable_id())
            .unwrap();
        assert!(matches!(
            &transferring.owners[..],
            [ConnectionOwner::Transfer { .. }]
        ));
        // The diagnostic read must leave the real byte stream usable.
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                async {
                    let (mut tx, mut rx) = main.open_bi().await.unwrap();
                    tx.write_all(b"ping").await.unwrap();
                    tx.finish().unwrap();
                    assert_eq!(rx.read_to_end(4).await.unwrap(), b"ping");
                },
                async {
                    let (mut tx, mut rx) = main_remote.accept_bi().await.unwrap();
                    tx.write_all(&rx.read_to_end(4).await.unwrap())
                        .await
                        .unwrap();
                    tx.finish().unwrap();
                },
            )
        })
        .await
        .unwrap();
        a.close().await;
        b.close().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn connection_activity_merges_physical_rows_and_keeps_closed_or_unavailable_registrations()
     {
        let (a, b) = activity_endpoints().await;
        let (outgoing, remote) = activity_connection(&a, &b, Proto::Main).await;
        let (remote_outgoing, incoming) = activity_connection(&b, &a, Proto::Tunnel).await;
        let wires = Wires::default();
        wires.adopt(&b.id().to_string(), Proto::Main, outgoing.clone());
        wires.transferring(&outgoing);
        wires.serving(&incoming);
        wires.serving(&incoming);
        let before = wires.runtime_activity();
        assert_eq!(before.connections.len(), 2);
        assert!(before.connections.iter().all(|row| row.owners.len() == 2));
        assert_eq!(wires.served.lock().unwrap().len(), 3);
        outgoing.close(0u32.into(), b"census test");
        incoming.close(0u32.into(), b"census test");
        let closed = wires.runtime_activity();
        assert!(closed.connections.iter().all(|row| row.closed));
        assert_eq!(wires.slots.lock().unwrap().len(), 1);
        assert_eq!(wires.served.lock().unwrap().len(), 3);
        a.close().await;
        b.close().await;
        drop((outgoing, remote, remote_outgoing, incoming));
        wires.slots.lock().unwrap().clear();
        // Keep both returned observations alive: they must own only facts,
        // not Connection clones that postpone transport or owner retirement.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let retired = wires.runtime_activity();
                if retired.connections.is_empty() && retired.unavailable_side_registrations == 3 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(before.connections.len(), 2);
        assert!(closed.connections.iter().all(|row| row.closed));
        assert_eq!(
            wires.served.lock().unwrap().len(),
            3,
            "reading cannot prune registrations"
        );
    }

    #[test]
    fn connection_activity_observes_pending_dial_peers_without_retaining_or_pruning_them() {
        let wires = Wires::default();
        let first = wires.pending_dial("peer-b");
        let second = wires.pending_dial("peer-b");
        let other = wires.pending_dial("peer-a");
        let before = wires.runtime_activity();
        assert_eq!(before.pending_dial_peers, ["peer-a", "peer-b"]);
        drop(first);
        assert_eq!(
            wires.runtime_activity().pending_dial_peers,
            ["peer-a", "peer-b"]
        );
        drop((second, other));
        assert!(wires.runtime_activity().pending_dial_peers.is_empty());
        assert_eq!(wires.pending_dials.lock().unwrap().len(), 2);
        assert_eq!(before.pending_dial_peers, ["peer-a", "peer-b"]);
    }

    #[test]
    fn connection_activity_is_included_in_the_real_nodes_serialized_runtime_activity() {
        let directory = tempfile::tempdir().unwrap();
        let node =
            crate::Node::open_hosting(directory.path().into(), "connection-census", false).unwrap();
        let activity = serde_json::to_value(node.runtime_activity()).unwrap();
        for key in ["event_registrations", "session_waiters", "directory_leases"] {
            assert_eq!(activity[key], 0);
        }
        assert_eq!(activity["sync"]["reported_peers"], 0);
        assert_eq!(
            activity["connections"]["scope"],
            "registered_node_connections_v1"
        );
        assert_eq!(
            activity["connections"]["connections"],
            serde_json::json!([])
        );
    }

    /// A carrier belongs to the peer, while measurements belong to each
    /// connection. A direct outgoing wire cannot release the stream under
    /// an incoming wire that still uses it. Two endpoints with the same
    /// remote key, one loopback-only and one carried-only, make those two
    /// live routes deterministic without fabricated path measurements.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_shared_carrier_is_kept_for_a_live_incoming_connection() {
        use iroh::endpoint::presets;
        use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey};
        use khor_net::carry::{Carrier, Links, RoadOrder, transport_addr};

        const ALPN: &[u8] = b"khor/shared-carrier-test";
        let (ka, kb) = (SecretKey::generate(), SecretKey::generate());
        let (aid, bid) = (ka.public(), kb.public());
        let (la, lb) = (Links::new(aid), Links::new(bid));
        let a = Endpoint::builder(presets::Minimal)
            .secret_key(ka)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .add_custom_transport(la.transport())
            .path_selector(Arc::new(RoadOrder::default()))
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        let direct = Endpoint::builder(presets::Minimal)
            .secret_key(kb.clone())
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        let (outgoing, direct_incoming) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                async { a.connect(direct.addr(), ALPN).await.unwrap() },
                async { direct.accept().await.unwrap().await.unwrap() },
            )
        })
        .await
        .expect("the first wire is a real loopback connection");

        let carried = Endpoint::builder(presets::Minimal)
            .secret_key(kb)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .add_custom_transport(lb.transport())
            .path_selector(Arc::new(RoadOrder::default()))
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        let (near, far) = tokio::io::duplex(1 << 20);
        let (nr, nw) = tokio::io::split(near);
        let (fr, fw) = tokio::io::split(far);
        let _near = la.attach(bid, Carrier::Ssh, nr, nw);
        let _far = lb.attach(aid, Carrier::Ssh, fr, fw);
        let (carried_outgoing, incoming) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                async {
                    carried
                        .connect(EndpointAddr::from_parts(aid, [transport_addr(&aid)]), ALPN)
                        .await
                        .unwrap()
                },
                async { a.accept().await.unwrap().await.unwrap() },
            )
        })
        .await
        .expect("the second wire really crosses the shared carrier");

        async fn echo(client: &Connection, server: &Connection) {
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(
                    async {
                        let (mut tx, mut rx) = client.open_bi().await.unwrap();
                        tx.write_all(b"ping").await.unwrap();
                        tx.finish().unwrap();
                        assert_eq!(rx.read_to_end(4).await.unwrap(), b"ping");
                    },
                    async {
                        let (mut tx, mut rx) = server.accept_bi().await.unwrap();
                        let bytes = rx.read_to_end(4).await.unwrap();
                        tx.write_all(&bytes).await.unwrap();
                        tx.finish().unwrap();
                    },
                )
            })
            .await
            .expect("both independent connections answer real bytes");
        }
        echo(&outgoing, &direct_incoming).await;
        echo(&carried_outgoing, &incoming).await;
        // The peer has a common selected tuple, but each connection has
        // its own open paths. record_selected leaves no selected marker
        // on an incoming connection that lacks the common tuple. Prove
        // the actual carried-only road at both ends, including the
        // client's selection, rather than requiring that server marker.
        let facts = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let direct = khor_net::path::path_facts(&outgoing);
                let server = khor_net::path::path_facts(&incoming);
                let client = khor_net::path::path_facts(&carried_outgoing);
                if direct.iter().any(|p| p.selected && !p.carried)
                    && !server.is_empty()
                    && server.iter().all(|p| p.carried)
                    && client.iter().any(|p| p.selected && p.carried)
                    && client.iter().all(|p| p.carried)
                {
                    return (direct, server, client);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "real path prerequisites: outgoing={:?}, incoming={:?}, carried client={:?}",
                khor_net::path::path_facts(&outgoing),
                khor_net::path::path_facts(&incoming),
                khor_net::path::path_facts(&carried_outgoing),
            )
        });
        let (direct_facts, carried_facts, client_facts) = facts;
        eprintln!(
            "[shared-carrier-fixture] {}",
            serde_json::json!({
                "revision": "real_connections_v2", "wire": outgoing.stable_id(),
                "incoming_wire": incoming.stable_id(), "direct": &direct_facts,
                "incoming": &carried_facts, "carried_client": &client_facts,
            })
        );
        assert!(outgoing.close_reason().is_none() && incoming.close_reason().is_none());
        assert_eq!(outgoing.remote_id(), incoming.remote_id());
        assert_ne!(outgoing.stable_id(), incoming.stable_id());

        let wires = Wires::default();
        let id = bid.to_string();
        wires.adopt(&id, Proto::Main, outgoing.clone());
        assert_eq!(
            wires.compare_carrier(&id),
            CarrierComparison::Unused,
            "the sole direct wire needs no carrier"
        );
        wires.serving(&incoming);
        let release_live = wires.compare_carrier(&id);
        incoming.close(0u32.into(), b"test done");
        assert!(incoming.close_reason().is_some());
        let release_closed = wires.compare_carrier(&id);
        outgoing.close(0u32.into(), b"test done");
        carried_outgoing.close(0u32.into(), b"test done");
        direct_incoming.close(0u32.into(), b"test done");
        a.close().await;
        direct.close().await;
        carried.close().await;

        assert_eq!(
            release_closed,
            CarrierComparison::Unused,
            "a closed incoming wire holds no carrier"
        );
        assert_eq!(
            release_live,
            CarrierComparison::Needed,
            "a live incoming wire still uses the peer's carrier: outgoing={direct_facts:?}, incoming={carried_facts:?}"
        );
    }

    /// flap: a wire's first seconds show no round trip — its handshake's,
    /// over a relay that was reconnecting, read 14632 ms on a 50 ms road.
    #[test]
    fn a_new_wire_shows_no_round_trip_for_its_first_seconds() {
        let ms = Duration::from_millis;
        assert_eq!(super::shown_rtt(ms(14632), Some(ms(1200))), None);
        assert_eq!(
            super::shown_rtt(ms(50), Some(super::RTT_WARMUP)),
            Some(ms(50))
        );
        assert_eq!(
            super::shown_rtt(Duration::ZERO, Some(ms(9000))),
            None,
            "no sample yet"
        );
        assert_eq!(super::shown_rtt(ms(50), None), Some(ms(50)));
    }

    use super::*;

    /// A different road is taken only after it held for two samples;
    /// the moment with no path selected is never a road.
    #[test]
    fn a_road_settles_after_two_samples_and_a_blank_moment_is_not_one() {
        let mut s = Slot::default();
        settle(&mut s, PathKind::Relay);
        assert_eq!(
            s.word,
            Some(PathKind::Relay),
            "the first reading stands at once"
        );
        settle(&mut s, PathKind::Unknown);
        assert_eq!(
            s.word,
            Some(PathKind::Relay),
            "no path selected is not a change"
        );
        settle(&mut s, PathKind::Direct);
        assert_eq!(
            s.word,
            Some(PathKind::Relay),
            "one sample of direct is a flicker"
        );
        settle(&mut s, PathKind::Relay);
        settle(&mut s, PathKind::Direct);
        assert_eq!(
            s.word,
            Some(PathKind::Relay),
            "an interrupted lean starts over"
        );
        settle(&mut s, PathKind::Direct);
        assert_eq!(s.word, Some(PathKind::Direct), "two in a row is a change");
    }

    /// **The road's age restarts when the road changes, and only then**
    /// (UX-48: a machine row's 「直连 · 3 小时」 is how long that word has
    /// held).
    #[test]
    fn the_roads_age_restarts_on_a_change_and_not_on_the_same_word() {
        let mut s = Slot::default();
        settle(&mut s, PathKind::Relay);
        let first = s.word_at.expect("the first road is dated");
        std::thread::sleep(Duration::from_millis(5));
        settle(&mut s, PathKind::Relay);
        settle(&mut s, PathKind::Direct);
        assert_eq!(
            s.word_at,
            Some(first),
            "the same word and a flicker keep its age"
        );
        settle(&mut s, PathKind::Direct);
        assert!(
            s.word_at.is_some_and(|at| at > first),
            "a settled change is a new age"
        );
    }

    /// **An idle machine keeps the road it last used** (UX-48: an idle
    /// row reads direct or relay over how long ago that road settled): the
    /// road and its date outlive the wire; never connected says neither;
    /// the newer of the two protocols' roads is the one said.
    #[test]
    fn an_idle_machine_keeps_the_road_it_last_used_and_when_it_settled() {
        let w = Wires::default();
        let r = w.link("m");
        assert_eq!(
            (r.road, r.last_road, r.since),
            (None, None, None),
            "never connected: nothing to say"
        );
        {
            let mut slots = w.slots.lock().unwrap();
            let s = slots.entry(("m".to_owned(), Proto::Main)).or_default();
            settle(s, PathKind::Relay);
            settle(s, PathKind::Direct);
            settle(s, PathKind::Direct);
            drop_wire(s, Retired::Silent);
        }
        let r = w.link("m");
        assert_eq!(r.road, None, "no live wire");
        assert_eq!(
            r.last_road,
            Some(PathKind::Direct),
            "the road it last settled on"
        );
        let first = r.since.expect("dated by when that road settled");
        std::thread::sleep(Duration::from_millis(5));
        let aged = w.link("m").since.expect("still dated");
        assert!(aged > first, "and it keeps ageing");
        {
            let mut slots = w.slots.lock().unwrap();
            let s = slots.entry(("m".to_owned(), Proto::Tunnel)).or_default();
            settle(s, PathKind::Relay);
            drop_wire(s, Retired::Closed);
        }
        let r = w.link("m");
        assert_eq!(
            r.last_road,
            Some(PathKind::Relay),
            "the newer road of the two protocols"
        );
        assert!(r.since.is_some_and(|s| s < aged), "dated by that road");
        assert_eq!(r.down, None, "idle is not unreachable");
    }

    #[test]
    fn backoff_doubles_from_five_seconds_to_five_minutes() {
        let secs: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(secs, vec![5, 10, 20, 40, 80, 160, 300, 300, 300]);
    }

    #[test]
    fn background_retry_offsets_are_stable_bounded_and_spread_across_peers() {
        let w = Wires::default();
        assert_eq!(w.wait_after("first", 1), BACKOFF_FIRST);
        assert_eq!(w.wait_after("capped", u32::MAX), BACKOFF_MAX);
        w.asleep("sleeping");
        assert_eq!(w.wait_after("sleeping", 2), BACKOFF_MAX);
        for failures in 2..=6 {
            let base = backoff(failures);
            let mut waits = std::collections::BTreeSet::new();
            for index in 0..128 {
                let peer = format!("peer-{index}");
                let wait = w.wait_after(&peer, failures);
                assert!(wait >= base && wait <= (base + base / 4).min(BACKOFF_MAX));
                assert_eq!(wait, w.wait_after(&peer, failures), "reads do not resample");
                waits.insert(wait);
            }
            assert!(
                waits.len() > 1,
                "background retries still share one deadline"
            );
        }
    }

    #[test]
    fn a_journaled_retry_wait_is_the_wait_stored_after_the_failure() {
        let w = Wires::default();
        w.failed("peer", Proto::Main, "first".into());
        let (failures, wait) = w.next_backoff("peer", Proto::Main);
        assert_eq!(failures, 2);
        let before = Instant::now();
        w.failed("peer", Proto::Main, "second".into());
        let after = Instant::now();
        let slots = w.slots.lock().unwrap();
        let retry_at = slots
            .get(&("peer".to_owned(), Proto::Main))
            .unwrap()
            .retry_at
            .unwrap();
        assert!(retry_at >= before + wait && retry_at <= after + wait);
    }

    /// **Unreachable is an attempt that failed, until anything is heard**
    /// (round NET-13): a dial's failure says it, letting a machine go
    /// does not, and hearing from it clears it.
    #[test]
    fn a_failed_dial_is_down_until_heard_and_letting_go_is_not() {
        let w = Wires::default();
        assert_eq!(w.link("m").down, None, "never dialled: idle");
        w.retire_peer("m", Retired::Paused);
        w.clear(Retired::Suspended);
        w.departed("m");
        assert_eq!(
            w.link("m").down,
            None,
            "let go of, or gone from its relay: idle"
        );
        w.failed("m", Proto::Tunnel, "no".into());
        assert!(w.link("m").down.is_some(), "a failed dial on either wire");
        w.network_changed();
        assert!(
            w.link("m").down.is_some(),
            "a new network forgives the wait, not the fact"
        );
        w.back("m");
        assert_eq!(w.link("m").down, None, "heard from");
    }

    /// **A machine left alone is not dialled again from five seconds**
    /// (net-dial B4): its relay said it left, or it said it was resting,
    /// and nothing was heard since — the pump's next failed dial to it
    /// waits the longest. Heard from, the backoff starts over.
    #[test]
    fn a_failure_after_being_left_alone_waits_the_longest() {
        let w = Wires::default();
        w.asleep("m");
        assert!(w.left_alone("m"), "resting: left alone");
        assert_eq!(w.link("m").down, None, "and not unreachable");
        w.failed("m", Proto::Main, "no".into());
        let wait = w.backing_off("m").expect("a wait");
        assert!(
            wait > BACKOFF_MAX - Duration::from_secs(5),
            "the longest wait, not five seconds: {wait:?}"
        );
        w.back("m");
        w.forgive("m");
        w.failed("m", Proto::Main, "no".into());
        let wait = w.backing_off("m").expect("a wait");
        assert!(
            wait <= BACKOFF_FIRST,
            "heard from since: from five seconds again: {wait:?}"
        );
    }

    /// **The round trip of a wire found dead sizes no dial** (net-dial
    /// B5): kept for the row to draw by, not trusted by the next dial. A
    /// wire let go on purpose keeps it.
    #[test]
    fn a_dead_wires_round_trip_does_not_size_the_next_dial() {
        let w = Wires::default();
        let measured = |w: &Wires, proto| {
            let mut slots = w.slots.lock().unwrap();
            slots
                .entry(("m".to_owned(), proto))
                .or_default()
                .measured(Duration::from_secs(5));
        };
        measured(&w, Proto::Main);
        assert_eq!(w.last_rtt("m"), Duration::from_secs(5), "measured: trusted");
        drop_wire(
            w.slots
                .lock()
                .unwrap()
                .get_mut(&("m".to_owned(), Proto::Main))
                .unwrap(),
            Retired::Silent,
        );
        assert_eq!(w.last_rtt("m"), Duration::ZERO, "found dead: not trusted");
        assert_eq!(
            w.link("m").last_rtt,
            Some(Duration::from_secs(5)),
            "but still the row's number"
        );
        measured(&w, Proto::Tunnel);
        drop_wire(
            w.slots
                .lock()
                .unwrap()
                .get_mut(&("m".to_owned(), Proto::Tunnel))
                .unwrap(),
            Retired::NewEars,
        );
        assert_eq!(
            w.last_rtt("m"),
            Duration::from_secs(5),
            "let go on purpose: still trusted"
        );
    }

    /// **A relay's word does not retire a wire heard within its
    /// keepalive** (net-dial B7): 447 ms is alive (hinton→turing,
    /// 2026-10-20 20:29:08); a keepalive missed is not.
    #[test]
    fn a_wire_heard_within_its_keepalive_outlives_a_relays_word() {
        let now = Instant::now();
        let ago = |ms| Some(now - Duration::from_millis(ms));
        assert!(heard_lately(ago(447), Duration::from_millis(5), now));
        assert!(
            !heard_lately(ago(6_500), Duration::from_millis(5), now),
            "past the 6 s keepalive floor"
        );
        assert!(
            heard_lately(ago(6_500), Duration::from_millis(200), now),
            "a slower road waits longer"
        );
        assert!(!heard_lately(None, Duration::ZERO, now), "never heard");
        // With no wire at all, the word stands: the machine is left alone.
        let w = Wires::default();
        w.departed("m");
        assert!(w.left_alone("m"));
    }

    /// **A middle's own word on the far machine** (net-dial B3): a wait
    /// on either protocol, a relay's word that it left, or an attempt
    /// that failed — each is out of reach; heard from, none is.
    #[test]
    fn out_of_reach_is_a_wait_a_departure_or_a_failure_until_heard() {
        let w = Wires::default();
        assert!(!w.out_of_reach("y"), "never dialled");
        w.failed("y", Proto::Tunnel, "no".into());
        assert!(
            w.out_of_reach("y"),
            "a tunnel dial failed and its wait runs"
        );
        w.back("y");
        w.forgive("y");
        assert!(!w.out_of_reach("y"), "heard, and the wait forgiven");
        w.departed("y");
        assert!(w.out_of_reach("y"), "its relay said it left");
        w.back("y");
        assert!(!w.out_of_reach("y"), "heard from since");
    }
}

#[cfg(test)]
#[path = "wires/incoming_freshness_tests.rs"]
mod tests_freshness;
