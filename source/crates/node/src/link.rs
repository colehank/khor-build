//! The live link: serve loop, pairing, and sync rounds over iroh.
//!
//! Trust model (docs/NET.md): joining is the only gate. `Pair` is
//! answered for whoever holds an unburned token; everything else is
//! answered only for devices already in the table.

use std::collections::BTreeSet;
use std::fs;
use std::time::Duration;

use khor_catalog::msg;
use khor_net::endpoint::{self, ALPN, Ticket};
use khor_sync::chat;
use khor_sync::devices::DeviceInfo;
use khor_sync::store::Doc;

use crate::directory_timing::{self, Stage as DirectoryStage};
use crate::proto::{self, DocumentInventory, MAX_FRAME, Request, Response};

mod code_client;
pub use code_client::CodeClient;
mod completion_client;
pub use completion_client::CompletionClient;
mod console_client;
pub use console_client::ConsoleClient;
mod web_borrow_client;
pub use web_borrow_client::WebBorrowClient;
mod git_client;
pub use git_client::GitClient;
mod file_pull;
mod file_pull_progress;
mod file_save;
use crate::{Node, ipc, wires};
use file_pull::FilePullInfo;
pub(crate) use file_pull::FilePullTarget;
pub(crate) use file_pull::pull_on_resident;
#[path = "link_pull_pool.rs"]
pub(crate) mod pull_pool;
#[path = "link_pull_window.rs"]
mod pull_window;
#[path = "link_tree.rs"]
mod tree;

#[path = "link_doc_transfer.rs"]
pub(crate) mod documents;
#[path = "link_execution.rs"]
mod execution;
#[path = "link_inventory.rs"]
mod inventory;
#[cfg(test)]
#[path = "link_legacy_shell_tests.rs"]
mod legacy_shell_tests;
#[path = "link_pairing.rs"]
pub(crate) mod pairing;

struct RoundOpening {
    request: Request,
    kinds: Vec<String>,
    names: Vec<String>,
    failures: Vec<(String, String)>,
}

#[derive(Default)]
struct SyncProgress {
    moved: usize,
    apart: Vec<String>,
    pending: Vec<String>,
    first_failure: Option<String>,
}

struct SyncSummary {
    moved: usize,
    apart: Vec<String>,
    pending: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct RoundOutcome {
    description: String,
    pending: usize,
    apart: usize,
}

#[derive(Default, serde::Serialize)]
struct SyncActivity {
    running_peers: usize,
    reported_peers: usize,
    failed_peers: usize,
    pending_documents: usize,
    apart_documents: usize,
}

#[derive(serde::Serialize)]
pub struct RuntimeActivity {
    event_registrations: usize,
    session_waiters: usize,
    directory_leases: usize,
    sync: SyncActivity,
    connections: crate::wires::ConnectionActivity,
}

impl SyncSummary {
    fn description(self) -> String {
        if !self.pending.is_empty() && !self.apart.is_empty() {
            msg::sync_partly_pending_and_apart(
                self.moved,
                self.pending.join(", "),
                self.apart.join(", "),
            )
        } else if !self.pending.is_empty() {
            msg::sync_partly_pending(self.moved, self.pending.join(", "))
        } else if !self.apart.is_empty() {
            msg::sync_partly_apart(self.moved, self.apart.join(", "))
        } else if self.moved == 0 {
            msg::nothing_to_move().into()
        } else {
            msg::moved_bytes(self.moved)
        }
    }
}

impl SyncProgress {
    fn fail(&mut self, why: String) {
        self.first_failure.get_or_insert(why);
    }

    fn finish(self) -> Result<SyncSummary, String> {
        match self.first_failure {
            Some(why) => Err(why),
            None => Ok(SyncSummary {
                moved: self.moved,
                apart: self.apart,
                pending: self.pending,
            }),
        }
    }
}

/// A document's version, as a [`Request::Versions`] digest: blake3 of
/// its canonical spelling, 16 bytes.
fn document_version<D: Doc>(
    loaded: &khor_sync::store::Loaded<D>,
) -> Result<serde_bytes::ByteBuf, String> {
    khor_sync::doc_transfer::DocumentVersion {
        epoch: loaded.store.epoch(),
        version: loaded.doc.version(),
    }
    .encode()
    .map(serde_bytes::ByteBuf::from)
    .map_err(|e| e.to_string())
}
fn version_digest<D: Doc>(loaded: &khor_sync::store::Loaded<D>) -> Result<Vec<u8>, String> {
    Ok(blake3::hash(&document_version(loaded)?).as_bytes()[..16].to_vec())
}

/// A reading's answer frame, as a [`Request::Versions`] digest.
fn reading_digest(frame: &[u8]) -> Vec<u8> {
    blake3::hash(frame).as_bytes()[..16].to_vec()
}

/// The reading an asker names in [`Request::Versions`] to say it takes the
/// sessions reading as a change (`Response::SessionRowsSince`). Asks for
/// nothing: [`reading_request`] has no request for it.
const ROWS_BY_CHANGE: &str = "sessions+";

/// What changed between the rows last sent and these: the ids in order
/// **when the order changed** — empty when it is the one the asker holds
/// — and the rows that differ. `None` when an id repeats (no rebuild could
/// tell them apart), or when every row went (an empty order would read
/// as "the same").
///
/// ⚠️ **The order is not sent when it has not changed** (the term lane's
/// measurement, audit/term-idle-cost.md): every id on a desk of 109 rows
/// is 2.6 KB, and a busy session's change carried them on every round —
/// 33 KB a minute for one row's few hundred bytes.
fn rows_since(
    was: &[khor_core::Session],
    now: &[khor_core::Session],
) -> Option<(Vec<String>, Vec<khor_core::Session>)> {
    let mut seen = std::collections::HashSet::new();
    if !now.iter().all(|r| seen.insert(r.id.0.as_str())) || (now.is_empty() && !was.is_empty()) {
        return None;
    }
    let same_order = was.len() == now.len() && was.iter().zip(now).all(|(a, b)| a.id == b.id);
    let was: std::collections::HashMap<&str, Vec<u8>> = was
        .iter()
        .filter_map(|r| Some((r.id.0.as_str(), proto::encode(r).ok()?)))
        .collect();
    let changed = now
        .iter()
        .filter(|r| {
            was.get(r.id.0.as_str())
                .is_none_or(|b| proto::encode(*r).ok().as_ref() != Some(b))
        })
        .cloned()
        .collect();
    let order = if same_order {
        Vec::new()
    } else {
        now.iter().map(|r| r.id.0.clone()).collect()
    };
    Some((order, changed))
}

/// The rows rebuilt from the copy held and a [`rows_since`] change — in
/// the held order when `order` is empty; `None` when an id is in neither.
fn rows_rebuilt(
    held: &[khor_core::Session],
    order: &[String],
    changed: Vec<khor_core::Session>,
) -> Option<Vec<khor_core::Session>> {
    let held_order: Vec<String>;
    let order = if order.is_empty() {
        held_order = held.iter().map(|r| r.id.0.clone()).collect();
        &held_order
    } else {
        order
    };
    let mut by_id: std::collections::HashMap<String, khor_core::Session> =
        held.iter().map(|r| (r.id.0.clone(), r.clone())).collect();
    for r in changed {
        by_id.insert(r.id.0.clone(), r);
    }
    order.iter().map(|id| by_id.remove(id)).collect()
}

/// How long [`Request::Versions`] waits on one reading before leaving it
/// out of the answer (`Node::answer_versions`). The quick ones are
/// milliseconds; what is slower than this is waiting on something else.
const READING_BY: Duration = Duration::from_secs(1);

/// The request a reading's kind stands for in [`Request::Versions`].
fn reading_request(kind: &str) -> Option<Request> {
    Some(match kind {
        "sessions" => Request::Sessions,
        "vitals" => Request::Vitals,
        "watched" => Request::Watched,
        "days" => Request::Days,
        _ if kind.starts_with("days@") => Request::Days,
        "quotas" => Request::Quotas,
        "usage" => Request::Usage,
        "workspace_facts" => Request::WorkspaceFacts,
        _ => Request::SatVitals {
            sat: kind.strip_prefix("sat/")?.to_owned(),
        },
    })
}

/// **What a pull's part file holds bytes of** (round NET-4): the
/// machine and path it is pulled from, and the (size, mtime) every slice
/// was checked against. Beside the part file, so a pull of the same file
/// into the same place carries on from it (`Node::pull_path_with`).
#[derive(serde::Serialize, serde::Deserialize)]
struct PullNote {
    machine: String,
    sat: Option<String>,
    path: String,
    total: u64,
    at_ms: u64,
}

impl PullNote {
    fn path_of(part: &std::path::Path) -> std::path::PathBuf {
        let mut name = part.file_name().unwrap_or_default().to_os_string();
        name.push(".json");
        part.with_file_name(name)
    }

    fn read(path: &std::path::Path) -> Option<PullNote> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    fn write(&self, path: &std::path::Path) -> Result<(), String> {
        fs::write(path, serde_json::to_vec(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    }
}

/// A drop's progress as [`Response::DropFile`] carries it.
fn drop_answer(s: crate::drops::DropState) -> Response {
    Response::DropFile {
        moved: s.moved,
        total: s.total,
        dest: s.dest,
        done: s.done,
    }
}

/// What a [`Response::Versions`] carries: the documents whose versions
/// differ, with the far version, and the readings that changed.
type VersionsAnswer = (
    Vec<(String, DocumentInventory)>,
    Vec<(String, serde_bytes::ByteBuf)>,
);

fn versions_answer(answer: Response) -> Result<VersionsAnswer, String> {
    match answer {
        Response::Versions { docs, readings } => Ok((docs, readings)),
        Response::Refused { why } | Response::InventoryNotAdmitted { why } => Err(why),
        other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
    }
}

/// A reading last got from a machine: its frame's digest, and the answer
/// itself, written into the cache again on a round that says it has not
/// changed — so its age is the last round's, as before.
#[derive(Clone)]
pub(crate) struct HeldReading {
    digest: Vec<u8>,
    answer: Response,
}

/// How often the serve loop syncs with everyone — and, on the same beat,
/// reaps borrows whose rows are gone.
///
/// **Public so a test can wait exactly one of these** rather than hold a
/// number of its own. A test that slept "about long enough" would be
/// carrying a constant only its author could check, and it would quietly
/// stop covering the tick the day this changes.
pub const SYNC_EVERY: Duration = Duration::from_secs(5);

/// How often a machine that keeps refusing rounds is vouched to
/// (`Node::vouch_to`, round NET-10).
const VOUCH_EVERY: Duration = Duration::from_secs(5 * 60);

/// **The pump's beat while no face is on screen** (round NET-6, the
/// owner's ruling through the lead): a round every 30 s instead of every
/// [`SYNC_EVERY`]. Rounds are what keep other machines' rows fresh for a
/// person looking, and while nobody looks a quiet round still cost about
/// 1 KB per machine every 5 s (audit/net-5.md). A face coming on screen
/// gets a round at once (`ipc::Op::FaceHere`), and a pull to refresh is a
/// round at once already (`sync_now`), so a returning face never reads
/// rows thirty seconds old.
pub const QUIET_PACE: Duration = Duration::from_secs(30);

/// How long a far open waits for its row on the asker's list
/// (`Node::list_what_opened`): no longer than the beat it stands in for.
const LISTED_WITHIN: Duration = SYNC_EVERY;

/// How long every road-having device must have kept failing before the
/// serve concludes its own ears are broken. Wall clock, not rounds: a
/// round is not a fixed [`SYNC_EVERY`] — when everyone is unreachable
/// each visit waits out its dial budget, and the old "24 rounds ≈ two
/// minutes" arithmetic measured eight real minutes (2026-08-20). Two
/// minutes is long enough that a peer rebooting or a relay blipping
/// never trips it, short beside the 50 minutes a deaf endpoint
/// actually cost (2026-08-20: a healthy-looking serve went both-ways
/// unreachable while a fresh endpoint on the same box echoed through
/// the same relay in seconds; the cure was always a restart, so the
/// serve prescribes it to itself — the keeper stands it back up with
/// fresh ears).
/// How often a running serve re-reads 暂停 (docs/MORE.md). Half a
/// second: somebody pressing 暂停接入 and watching the rail cannot feel
/// it, and it is far under anything the network does. **A beat rather
/// than a notification**, because the file is the truth and a serve
/// started while paused has to obey it too — one path, whether the
/// state was set a second ago or last week.
const PAUSE_POLL: Duration = Duration::from_millis(500);

const DEAF_AFTER: Duration = Duration::from_secs(120);

/// How far the wall clock may run ahead of the monotonic one between two
/// looks at the wires before it is read as a sleep. Both clocks advance
/// together while the process is merely stopped or busy; only a
/// suspended machine stops the monotonic clock (`CLOCK_UPTIME_RAW` on
/// macOS, `CLOCK_MONOTONIC` on Linux) and not the wall. Five seconds is
/// above any adjustment NTP slews in and below any sleep worth noticing.
const SLEPT_AFTER: Duration = Duration::from_secs(5);

/// The exit code of a serve that concluded it had gone deaf. Non-zero
/// on purpose: a clean exit would tell the keeper to stay down.
pub const DEAF_EXIT: i32 = 86;

/// The deafness ledger: remembers when the silence began — the first
/// of an unbroken run of sync rounds in which every device that HAS
/// roads failed. Devices without roads never count — they cannot be
/// dialed on the best of days — so a mesh of one, or a table of
/// one-shot pairings, never trips this.
struct DeafWatch {
    deaf_since: Option<std::time::Instant>,
}

impl DeafWatch {
    fn new() -> Self {
        Self { deaf_since: None }
    }

    /// Feeds one pump's outcomes; true means "conclude deafness".
    fn observe(&mut self, outcomes: &[(String, Result<String, String>)]) -> bool {
        self.observe_at(outcomes, std::time::Instant::now())
    }

    /// The clock comes in as an argument so the tests need not sleep.
    fn observe_at(
        &mut self,
        outcomes: &[(String, Result<String, String>)],
        now: std::time::Instant,
    ) -> bool {
        let mut candidates = 0u32;
        let mut failures = 0u32;
        for (_, verdict) in outcomes {
            match verdict {
                // A peer off the roster is skipped the same way: nothing
                // was dialed, so nothing was heard or not heard.
                Err(why) if why == msg::no_roads_reported() || why == msg::peer_not_in_roster() => {
                    continue;
                }
                Err(_) => {
                    candidates += 1;
                    failures += 1;
                }
                Ok(_) => candidates += 1,
            }
        }
        if candidates == 0 || failures < candidates {
            self.deaf_since = None;
            return false;
        }
        let since = *self.deaf_since.get_or_insert(now);
        now.duration_since(since) >= DEAF_AFTER
    }
}
/// What the hearing test found (round NET-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hearing {
    /// A throwaway endpoint reached these ears through their own home
    /// relay: they work, and the silence is the peers' (all off, or
    /// refusing).
    Echoed,
    /// No echo, and a relay answers from this machine: the road out is
    /// up and these ears are not on it. The one case new ears cure.
    Unheard,
    /// No relay answers from here at all: this machine's own network is
    /// down, and new ears would be bound on the same nothing.
    NoRelay,
}

/// How long the echo may take: a relay round trip from either side and
/// a handshake, on the slowest road a relay path has been measured on.
const ECHO_WITHIN: Duration = Duration::from_secs(10);

/// Wait out the address/route notification burst, then give the rebound
/// endpoint a short chance to hear a peer before testing it independently.
const MOBILE_PATH_SETTLE: Duration = Duration::from_millis(250);
const MOBILE_PATH_GRACE: Duration = Duration::from_secs(3);
const MOBILE_ECHO_WITHIN: Duration = Duration::from_secs(3);

/// **Whether these ears can be heard at all** (round NET-11), asked only
/// once everyone with a road has been silent for [`DEAF_AFTER`].
///
/// Silence from every peer used to be the whole verdict, and it is also
/// what a machine whose peers are simply off sees: lecun, 2026-10-05,
/// with hinton refusing, the phone away and turing's two serves knocking
/// each other off the relay, exited as deaf every two to three minutes,
/// and each restart wrote its row again with a new port. The owner's Mac
/// app, every peer off overnight, took new ears every two minutes.
///
/// The test is the cure's own observation turned round (批23: 「a fresh
/// endpoint on the same box echoed through the same relay in seconds」):
/// a throwaway key dials this endpoint's id through its own home relay,
/// with no direct address, so only the relay path can carry it. An echo
/// means the ears work; no echo with a relay answering means they do
/// not; no relay answering means the network is down and new ears would
/// not help either.
///
/// `homed_before` is whether these ears ever had a home relay. Ears that
/// never reached one (lecun: no road to the internet from its campus
/// network, its peers all on the LAN) are never deaf: the relay path was
/// never working, so it cannot have stopped, and new ears would only find
/// the same nothing — every 2.5 minutes, all day, on lecun.
pub async fn ears_heard(
    ep: &iroh::Endpoint,
    relay_map: &[khor_net::endpoint::Relay],
    n0: bool,
    relays: &[String],
    homed_before: bool,
) -> Hearing {
    ears_heard_within(ep, relay_map, n0, relays, homed_before, ECHO_WITHIN, None).await
}

async fn ears_heard_within(
    ep: &iroh::Endpoint,
    relay_map: &[khor_net::endpoint::Relay],
    n0: bool,
    relays: &[String],
    homed_before: bool,
    within: Duration,
    node: Option<&Node>,
) -> Hearing {
    let home: Vec<iroh::RelayUrl> = ep
        .addr()
        .addrs
        .iter()
        .filter_map(|t| match t {
            iroh::TransportAddr::Relay(u) => Some(u.clone()),
            _ => None,
        })
        .collect();
    if !home.is_empty()
        && let Ok(probe) = match node {
            Some(node) => node.bind_client(iroh::SecretKey::generate()).await,
            None => endpoint::bind_with(iroh::SecretKey::generate(), relay_map, n0)
                .await
                .map_err(|e| e.to_string()),
        }
    {
        let addr = home
            .into_iter()
            .fold(iroh::EndpointAddr::new(ep.id()), |a, u| a.with_relay_url(u));
        let echoed = match tokio::time::timeout(within, probe.connect(addr, ALPN)).await {
            Ok(Ok(conn)) => {
                conn.close(0u32.into(), b"echo");
                true
            }
            _ => false,
        };
        probe.close().await;
        if echoed {
            return Hearing::Echoed;
        }
    } else if !homed_before {
        return Hearing::NoRelay;
    }
    if crate::doctor::any_relay_answers(relays.to_vec()).await {
        Hearing::Unheard
    } else {
        Hearing::NoRelay
    }
}

fn has_home_relay(ep: &iroh::Endpoint) -> bool {
    ep.addr()
        .addrs
        .iter()
        .any(|t| matches!(t, iroh::TransportAddr::Relay(_)))
}

/// **A dial's budget on a machine with no relay** (C7, `egress`): the
/// roads it has are direct or through a middle, and each answers in
/// round trips; lecun's failed dials waited the full ten seconds on
/// relays it never reached.
const NO_RELAY_DIAL: Duration = Duration::from_secs(4);

/// The shortest and the longest wait between two tries at new ears
/// (round NET-11): 4, 8, 16 … 30 minutes after the first.
const DEAF_WAIT_FIRST: Duration = Duration::from_secs(4 * 60);
const DEAF_WAIT_MOST: Duration = Duration::from_secs(30 * 60);

/// The wait after the `step`-th try in a row.
fn deaf_wait(step: u32) -> Duration {
    DEAF_WAIT_FIRST
        .saturating_mul(1u32 << step.saturating_sub(1).min(8))
        .min(DEAF_WAIT_MOST)
}

impl Node {
    /// Where the tries at new ears are counted: `<tries in a row>
    /// <when the last was, ms>`. A file, because a kept serve's try is
    /// its own exit and the count has to outlive it.
    fn deaf_file(&self) -> std::path::PathBuf {
        self.root().join(".khor").join("deaf-tries")
    }

    fn deaf_record(&self) -> Option<(u32, u64)> {
        let text = std::fs::read_to_string(self.deaf_file()).ok()?;
        let mut it = text.split_whitespace();
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    }

    /// Minutes since the last try and minutes left, while a try would
    /// come too soon after it.
    fn deaf_waits(&self, now: u64) -> Option<(u64, u64)> {
        let (step, at) = self.deaf_record()?;
        let until = at.saturating_add(deaf_wait(step).as_millis() as u64);
        (now < until).then(|| {
            (
                now.saturating_sub(at) / 60_000,
                (until - now).div_ceil(60_000),
            )
        })
    }

    fn deaf_tried(&self, now: u64) {
        let step = self.deaf_record().map_or(0, |(s, _)| s).saturating_add(1);
        let _ = std::fs::write(self.deaf_file(), format!("{step} {now}\n"));
    }

    /// A round went through or the ears echoed: the next silence starts
    /// from the beginning, and says why again.
    fn deaf_cleared(&self) {
        if self.deaf_file().exists() {
            let _ = std::fs::remove_file(self.deaf_file());
        }
        *self.deaf_said.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// One line per reason, not one per beat: lecun's log was the same
    /// two lines every 2.5 minutes, all day.
    fn say_once(&self, why: &'static str, line: String) {
        let mut said = self.deaf_said.lock().unwrap_or_else(|p| p.into_inner());
        if *said != Some(why) {
            *said = Some(why);
            eprintln!("{line}");
        }
    }

    /// Whether any machine reached this one with a request within `span`.
    fn reached_within(&self, span: Duration) -> bool {
        let at = self.reached_at.load(std::sync::atomic::Ordering::Relaxed);
        at != 0 && crate::now_ms().saturating_sub(at) < span.as_millis() as u64
    }
}

// ── fresh ears (docs/IOS.md 第三步) ─────────────────────────────────

/// What a resumable serve is asked from outside its loop.
enum Wake {
    ResetIdentity(crate::identity_lifecycle::Control),
    /// Final process-local stop, acknowledged only after agent owners retire.
    Shutdown {
        done: tokio::sync::oneshot::Sender<Result<crate::khor_agent::RuntimeClose, String>>,
    },
    /// New ears, then a round at once. `ears` answers when the new
    /// endpoint is the one answering, `synced` with the round's outcomes;
    /// either may have nobody listening (the deaf watch asks for none).
    Resume {
        ears: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
        synced: Option<tokio::sync::oneshot::Sender<Vec<(String, Result<String, String>)>>>,
        /// Each machine's outcome as it lands, before the round is whole.
        each: Option<Answers>,
        mobile: Option<MobileRepair>,
    },
    /// A directory read from the app sharing this resident's process.
    AppDirectory {
        op: Box<ipc::Op>,
        by: tokio::time::Instant,
        timing: Option<std::sync::Arc<directory_timing::Trace>>,
        reply: tokio::sync::oneshot::Sender<ipc::Reply>,
    },
    /// Close the endpoint under the serve and leave it closed ([`deafen`]).
    Deafen {
        done: tokio::sync::oneshot::Sender<()>,
    },
    /// The network under this machine changed, or it woke from sleep
    /// ([`network_changed`]): tell iroh, judge every wire by whether it
    /// is heard right after, and visit everyone once that is known.
    /// Carries who said so, for the journal.
    Network(crate::journal::Change),
    /// iOS's path monitor saw a usable path appear or go away.
    MobilePath {
        usable: bool,
    },
    /// The app is going to the background ([`suspending`]): let every
    /// wire go now, closed, so the far machines read 未连接 at once
    /// instead of after their silence limit.
    Suspend {
        done: tokio::sync::oneshot::Sender<()>,
    },
    /// Whether the resident is resting ([`resting`]): answered by the
    /// loop, so a `Suspend` or `Resume` sent before it is already taken.
    Resting {
        answer: tokio::sync::oneshot::Sender<bool>,
    },
    /// The home relay moved ([`Node::set_ears`]): the row and
    /// `endpoint.json` are written again with it first (net-f).
    Home,
    /// The phone's grace is over with pushes still running
    /// ([`cut_pushes`]): each target is told, then `done`.
    Cut {
        done: tokio::sync::oneshot::Sender<()>,
    },
}

struct MobileRepair {
    /// Owned by the resident until this path changes or the app suspends.
    path: std::sync::Weak<()>,
    began: std::time::Instant,
}

/// **One round for a network change at a time** (NET-STABLE 第二步).
/// Changes come in bursts — a Wi-Fi switch is addresses going, the
/// relay dropping, addresses coming, the relay back — and each used to
/// start a round of its own. Now a change asked for while a round is
/// under way is owed one more round after it, and every change asked
/// for meanwhile is that same one: at most one in flight and one owed.
#[derive(Clone, Default)]
struct NetRound(std::sync::Arc<std::sync::Mutex<NetRoundState>>);

#[derive(Default)]
struct NetRoundState {
    running: bool,
    /// The round owed after this one: whether it is forced, and how long
    /// it waits first.
    owed: Option<(bool, Duration)>,
}

impl NetRound {
    /// A round after `settle`, past every machine's backoff when `force`.
    fn ask(
        &self,
        node: &std::sync::Arc<Node>,
        deaf: &std::sync::Arc<std::sync::Mutex<DeafWatch>>,
        force: bool,
        settle: Duration,
    ) {
        {
            let mut s = self.0.lock().unwrap_or_else(|p| p.into_inner());
            if s.running {
                let (f, w) = s.owed.unwrap_or((false, Duration::ZERO));
                s.owed = Some((f || force, w.max(settle)));
                return;
            }
            s.running = true;
        }
        let (me, n, deaf) = (self.clone(), node.clone(), deaf.clone());
        tokio::spawn(async move {
            let (mut force, mut settle) = (force, settle);
            loop {
                tokio::time::sleep(settle).await;
                // An owed round can outlive the endpoint that requested
                // it. Pick the currently published endpoint after settling.
                let out = match n.current_ears().filter(|e| !e.is_closed()) {
                    Some(e) => n.sync_peers(&e, force).await,
                    None => Vec::new(),
                };
                let heard = if n.serve_admitted(false).await {
                    out.as_slice()
                } else {
                    &[]
                };
                // Never a panic here: it would leave `running` set, and
                // no change would get a round again.
                let _ = deaf
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .observe(heard);
                let mut s = me.0.lock().unwrap_or_else(|p| p.into_inner());
                match s.owed.take() {
                    Some((f, w)) => (force, settle) = (f, w),
                    None => {
                        s.running = false;
                        return;
                    }
                }
            }
        });
    }
}

type Doors = std::sync::Mutex<
    std::collections::HashMap<std::path::PathBuf, tokio::sync::mpsc::UnboundedSender<Wake>>,
>;

/// Every serve's final-stop door, including non-resumable foreground serves.
///
/// **Process-global and keyed by home**, because what calls [`resume`]
/// is not the code that started the serve: on a phone it is the app's
/// lifecycle handler on the main thread, and the serve is a `Node` that
/// was moved into its own runtime on another thread long before. The
/// home is the one name both sides already have (`Node::root_from_env`).
fn shutdown_doors() -> &'static Doors {
    static DOORS: std::sync::OnceLock<Doors> = std::sync::OnceLock::new();
    DOORS.get_or_init(Default::default)
}

pub(crate) fn request_identity_reset(
    control: crate::identity_lifecycle::Control,
) -> Result<(), String> {
    let sender = shutdown_doors()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(control.node.root())
        .cloned()
        .ok_or_else(|| msg::app_node_stopped().to_owned())?;
    sender
        .send(Wake::ResetIdentity(control))
        .map_err(|_| msg::app_node_stopped().to_owned())
}

#[cfg(test)]
pub(crate) fn serving_for_test(root: &std::path::Path) -> bool {
    shutdown_doors()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains_key(root)
}

/// Stop this resident's agent generation. A new Node may start a new resident
/// once the previous serve and its admitted agent owners have fully retired.
pub async fn stop_serving(
    root: &std::path::Path,
) -> Result<crate::khor_agent::RuntimeClose, String> {
    stop_resident(root, false).await
}

/// Final process exit: stop the resident and seal all later agent generations.
/// A suspended resident should use `suspending` instead.
pub async fn shutdown(root: &std::path::Path) -> Result<crate::khor_agent::RuntimeClose, String> {
    stop_resident(root, true).await
}

async fn stop_resident(
    root: &std::path::Path,
    terminal: bool,
) -> Result<crate::khor_agent::RuntimeClose, String> {
    crate::khor_agent::runtime::request_stop(root, terminal)?;
    let sender = shutdown_doors()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(root)
        .cloned();
    if let Some(sender) = sender {
        let (done, retired) = tokio::sync::oneshot::channel();
        if sender.send(Wake::Shutdown { done }).is_ok() {
            return match tokio::time::timeout(Duration::from_secs(15), retired).await {
                Ok(Ok(result)) => result,
                // A canceled serve drops its receiver. The generation is
                // still sealed, so a fallback owner can finish its drain.
                Ok(Err(_)) => Node::retire_agent_runtime(root, terminal).await,
                // The terminal/generation seal survives the waiter and the
                // owner retains the Root. No timeout is reported as a join.
                _ => Ok(crate::khor_agent::RuntimeClose::Busy),
            };
        }
    }
    Node::retire_agent_runtime(root, terminal).await
}

/// Resumable serves only: background/resume never stops a resident.
fn doors() -> &'static Doors {
    static DOORS: std::sync::OnceLock<Doors> = std::sync::OnceLock::new();
    DOORS.get_or_init(Default::default)
}

/// A serve's place in [`doors`], given up when the serve ends — and
/// only its own: a later serve on the same home may have taken it.
struct Listed {
    root: std::path::PathBuf,
    door: tokio::sync::mpsc::UnboundedSender<Wake>,
}

impl Listed {
    fn new(
        root: &std::path::Path,
        door: tokio::sync::mpsc::UnboundedSender<Wake>,
        resumable: bool,
    ) -> Self {
        shutdown_doors()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(root.to_path_buf(), door.clone());
        if resumable {
            doors()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(root.to_path_buf(), door.clone());
        }
        Self {
            root: root.to_path_buf(),
            door,
        }
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        let mut stops = shutdown_doors().lock().unwrap_or_else(|p| p.into_inner());
        if stops
            .get(&self.root)
            .is_some_and(|d| d.same_channel(&self.door))
        {
            stops.remove(&self.root);
        }
        let mut doors = doors()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if doors
            .get(&self.root)
            .is_some_and(|d| d.same_channel(&self.door))
        {
            doors.remove(&self.root);
        }
    }
}

fn door(root: &std::path::Path) -> Option<tokio::sync::mpsc::UnboundedSender<Wake>> {
    doors()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(root)
        .cloned()
}

/// Why a [`Node::rejoin`] did not reach the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejoin {
    /// The far machine was not reached — a dial that failed, a request
    /// that never came back, the resident's own ears down. Worth asking
    /// again.
    Unreached(String),
    /// The far machine answered, and there is no session to attach to
    /// (it ended, or it left the table). The face's 「结束了」 is true.
    Gone(String),
}

/// Where a round tells each machine's outcome as it lands ([`Resuming::answered`]).
type Answers = tokio::sync::mpsc::UnboundedSender<(String, Result<String, String>)>;

/// A [`resume`] under way: first the new ears, then the round.
pub struct Resuming {
    ears: Option<tokio::sync::oneshot::Receiver<Result<(), String>>>,
    synced: tokio::sync::oneshot::Receiver<Vec<(String, Result<String, String>)>>,
    each: tokio::sync::mpsc::UnboundedReceiver<(String, Result<String, String>)>,
}

impl Resuming {
    /// When the new endpoint is the one answering — the moment a face
    /// attached through the old one can reach again ([`Node::rejoin`]).
    /// Answers once; a second call answers `Ok` at once.
    pub async fn ears(&mut self) -> Result<(), String> {
        match self.ears.take() {
            Some(rx) => rx
                .await
                .unwrap_or_else(|_| Err(msg::serve_gone_midway().into())),
            None => Ok(()),
        }
    }

    /// **The round's machines one at a time, as each answers** (net-r):
    /// `None` once every one has. A machine that is not there costs its
    /// whole dial budget (10 s, lecun's often), and nothing a person sees
    /// should wait on it — the face re-reads its lists at each answer,
    /// not only when the slowest is done. Call after [`Self::ears`].
    pub async fn answered(&mut self) -> Option<(String, Result<String, String>)> {
        self.each.recv().await
    }

    /// The round that followed, per machine — the same outcomes a
    /// `khor sync` prints.
    pub async fn synced(mut self) -> Result<Vec<(String, Result<String, String>)>, String> {
        self.ears().await?;
        self.synced
            .await
            .map_err(|_| msg::serve_gone_midway().to_string())
    }
}

/// **The resident on `root` back in front**, in this process, without
/// a restart (docs/IOS.md 第三步): its endpoint mended in place — sockets
/// rebound on their ports, relay checked, paths pinged (net-r) — or, on
/// an endpoint that closed, a new one on the same key with the old one
/// and what rode it let go; then a sync round at once. `None` when no
/// resumable serve holds that home here.
///
/// The phone's app calls this on its way back to the foreground
/// (`applicationWillEnterForeground`); a laptop waking from sleep could
/// call it the same way, and nothing here is a phone's.
pub fn resume(root: &std::path::Path) -> Option<Resuming> {
    let (ears, ears_rx) = tokio::sync::oneshot::channel();
    let (synced, synced_rx) = tokio::sync::oneshot::channel();
    let (each, each_rx) = tokio::sync::mpsc::unbounded_channel();
    door(root)?
        .send(Wake::Resume {
            ears: Some(ears),
            synced: Some(synced),
            each: Some(each),
            mobile: None,
        })
        .ok()?;
    Some(Resuming {
        ears: Some(ears_rx),
        synced: synced_rx,
        each: each_rx,
    })
}

/// **The network under this machine changed, or it woke from sleep**:
/// the resident on `root` tells iroh (`Endpoint::network_change`), keeps
/// every wire that is heard within [`wires::AFTER_CHANGE`] and retires
/// the rest, then visits every machine. Answers whether a resident here
/// took it. The Mac app calls this on `NSWorkspaceDidWakeNotification`,
/// the phone on a path change; the resident also notices a sleep on its
/// own, by its wall clock jumping past its monotonic one.
pub fn network_changed(root: &std::path::Path) -> bool {
    // Who calls this: the phone's path monitor, the Mac app's wake.
    let change = if cfg!(target_os = "ios") {
        crate::journal::Change::Path
    } else {
        crate::journal::Change::Wake
    };
    door(root).is_some_and(|d| d.send(Wake::Network(change)).is_ok())
}

/// The iOS monitor has already identified a different default path.
/// An unusable report also cancels recovery for the path that just went away.
pub fn mobile_network_changed(root: &std::path::Path, usable: bool) -> bool {
    door(root).is_some_and(|d| d.send(Wake::MobilePath { usable }).is_ok())
}

/// **The app is going to the background**: the resident on `root` lets
/// every wire go, closed — the far machines learn at once rather than
/// after [`wires::SILENT_AFTER`], and nothing is left half-open for the
/// system to reclaim under it. The endpoint stays; [`resume`] gives it
/// new ears on the way back. Answers once the wires are let go.
pub async fn suspending(root: &std::path::Path) -> bool {
    let (done, done_rx) = tokio::sync::oneshot::channel();
    let Some(door) = door(root) else { return false };
    if door.send(Wake::Suspend { done }).is_err() {
        return false;
    }
    done_rx.await.is_ok()
}

/// **The phone's background grace ran out with pushes still running**
/// (`crate::post`): the resident on `root` tells each target its push was
/// cut, so the target writes 「发送中断：手机已挂起」 as its fate rather
/// than a dial failure. Called before [`suspending`], while the wires
/// still stand; answers once every target was told or three seconds
/// passed for it. `false` when no resumable serve holds that home here.
pub async fn cut_pushes(root: &std::path::Path) -> bool {
    let (done, done_rx) = tokio::sync::oneshot::channel();
    let Some(door) = door(root) else { return false };
    if door.send(Wake::Cut { done }).is_err() {
        return false;
    }
    done_rx.await.is_ok()
}

/// **Whether the resident on `root` is resting** — let its wires go on
/// [`suspending`] and not yet given ears again by [`resume`]. Asked
/// through the same door as both, so it answers after whatever was sent
/// before it: a resume sent a moment ago reads as awake. `None` when no
/// resumable serve holds that home here. The phone asks it each time it
/// is back in front, so a node left resting there is woken
/// (`lib.rs`'s `lifecycle_act`).
pub async fn resting(root: &std::path::Path) -> Option<bool> {
    let (answer, answer_rx) = tokio::sync::oneshot::channel();
    door(root)?.send(Wake::Resting { answer }).ok()?;
    answer_rx.await.ok()
}

/// Closes the endpoint under the resumable serve on `root` and leaves
/// it closed — **what a suspension does to a phone's ears**, done on
/// purpose so a test can prove [`resume`] cures it (`tests/resume.rs`).
/// Answers whether there was such a serve. Not for anything else: a
/// serve deafened this way hears nobody until it is resumed or its deaf
/// watch runs out.
#[doc(hidden)]
pub async fn deafen(root: &std::path::Path) -> bool {
    let (done, done_rx) = tokio::sync::oneshot::channel();
    let Some(door) = door(root) else { return false };
    if door.send(Wake::Deafen { done }).is_err() {
        return false;
    }
    done_rx.await.is_ok()
}

/// Per-device budget for one sync visit; the far side may simply be off.
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// **The longest any dial is given: under QUIC's own idle timeout (30 s)**
/// (net-dial B5). It was 60 s, so a machine once measured slow (12 × its
/// round trip) was dialled until QUIC gave up first, and the dial ended
/// on QUIC's 「timed out」 at 30 s rather than on khor's own words —
/// every dial to turing while it was stuck, from every machine.
const DIAL_MOST: Duration = Duration::from_secs(25);

type HopPreparation<'a> = std::pin::Pin<&'a mut (dyn std::future::Future<Output = ()> + Send + 'a)>;

/// A prepared carrier is a distinct handshake candidate, not an update to
/// the shared initial path selected by another connection to this peer.
async fn connect_prepared_carrier(
    ep: &iroh::Endpoint,
    addr: iroh::EndpointAddr,
    alpn: &[u8],
) -> Result<iroh::endpoint::Connection, iroh::endpoint::ConnectError> {
    let mut options = iroh::endpoint::ConnectOptions::default();
    if let Some(iroh::TransportAddr::Custom(custom)) = addr
        .addrs
        .iter()
        .find(|addr| matches!(addr, iroh::TransportAddr::Custom(_)))
    {
        options = options.with_initial_custom_addr(custom.clone());
    }
    let connecting = ep.connect_with_opts(addr, alpn, options).await?;
    Ok(connecting.await?)
}

struct DialWindow {
    within: Duration,
    by: Option<tokio::time::Instant>,
}

/// How long a dial to a machine is given: [`DIAL_TIMEOUT`], or twelve of
/// the last round trip measured to it when that is longer, never past
/// [`DIAL_MOST`]; short for one its relay just said left; and never past
/// the caller's own deadline `by`.
fn dial_within(
    last_rtt: Duration,
    gone_lately: bool,
    by: Option<tokio::time::Instant>,
) -> Duration {
    let mut within = DIAL_TIMEOUT.max(last_rtt.saturating_mul(12)).min(DIAL_MOST);
    if gone_lately {
        within = within.min(Duration::from_secs(3).max(last_rtt.saturating_mul(6)));
    }
    if let Some(by) = by {
        within = within.min(by.saturating_duration_since(tokio::time::Instant::now()));
    }
    within
}

/// The same budget in whole seconds, for the one place a person is told
/// what a wait could cost before it starts (`khor accept` announcing the
/// round it is about to drive — `Node::accept`).
///
/// Here rather than at the CLI for the reason [`invite_window_minutes`]
/// is: a screen that names a number the code does not enforce is worse
/// than a screen that names none, and a copy of the figure at the far
/// end of the crate is exactly how the two drift apart.
pub fn dial_budget_seconds() -> u64 {
    DIAL_TIMEOUT.as_secs()
}

/// **Slices asked at once** when a file is pulled whole — a transfer, a
/// preview (round NET-2, piece 6). One at a time, a pull moved one
/// `SLICE` per round trip: 256 KiB per 300 ms is 0.85 MB/s however wide
/// the road. Eight is 2 MiB in flight, about one round trip's worth of a
/// 50 Mbit/s road at 300 ms, and well inside the 32 streams a far
/// machine answers at once (`STREAMS_AT_ONCE`).
const PULL_AHEAD: u64 = 8;

/// Share the ordered, size-bounded slice loop between a standalone
/// node and the client of a resident.
pub(crate) async fn read_capped_file<F, Read>(
    path: &str,
    cap: u64,
    complete: bool,
    read_at: F,
) -> Result<(u64, u64, Vec<u8>, bool), String>
where
    F: Fn(u64) -> Read,
    Read: std::future::Future<Output = Result<(u64, u64, Vec<u8>), String>>,
{
    let (total, at_ms, first) = read_at(0).await?;
    if complete && total > cap {
        return Ok((total, at_ms, Vec::new(), true));
    }
    let want = total.min(cap);
    let mut bytes = first;
    if bytes.len() as u64 >= want {
        bytes.truncate(want as usize);
        return Ok((total, at_ms, bytes, total > cap));
    }
    // Up to `PULL_AHEAD` slices asked at once, appended in order.
    while (bytes.len() as u64) < want {
        let from = bytes.len() as u64;
        let offsets: Vec<u64> = (0..PULL_AHEAD)
            .map(|k| from + k * proto::SLICE)
            .take_while(|o| *o < want)
            .collect();
        let asks = offsets.iter().copied().map(&read_at).collect();
        for (at, answer) in offsets.iter().zip(join_all(asks).await) {
            // A short slice: what was asked beyond it is asked again.
            if *at != bytes.len() as u64 {
                break;
            }
            let (now_total, now_ms, more) = answer?;
            if now_total != total || now_ms != at_ms {
                return Err(msg::file_moved_while_reading(path));
            }
            if more.is_empty() {
                // The far side answered nothing while claiming there
                // is more. Refused rather than looped: a loop that
                // cannot make progress is the one failure a reader
                // must not turn into a hang.
                return Err(msg::file_moved_while_reading(path));
            }
            bytes.extend_from_slice(&more);
        }
    }
    bytes.truncate(want as usize);
    Ok((total, at_ms, bytes, total > cap))
}

/// Experimental continued-file response class. The first slice keeps ordinary
/// priority. A foreground file may need all slices: acceptance still requires
/// first-usable-content, throughput and starvation checks.
const CONTINUED_FILE_RESPONSE_PRIORITY: i32 = 0;

/// How often a drop's asker asks how far it got (`Node::drop_file`):
/// often enough for a progress line to move, and each ask is one small
/// frame.
pub const DROP_ASK_EVERY: Duration = Duration::from_millis(250);

/// How often a routed add's asker reads the run again
/// ([`Node::add_on`]): a step is seconds long, a mark is a line.
pub const ADD_ASK_EVERY: Duration = Duration::from_millis(500);

/// How often a drop's asker looks whether it was cancelled between its
/// asks (`Node::drop_file_until`, item 71): the order to stop goes out
/// within this of the ×, not a whole ask later.
const DROP_STOP_LOOK: Duration = Duration::from_millis(50);

struct DropTarget<'a> {
    from: &'a str,
    path: &'a str,
    to: &'a str,
    into: Option<&'a str>,
}

enum DropRoute {
    Resident,
    Handoff,
    Standalone(iroh::Endpoint),
}

/// How long the direct roads get to themselves before the relay road is
/// opened alongside them (`Node::dial_with`).
///
/// **Long enough that a working direct path never involves the relay**,
/// which is the whole point of having one: a machine on the same LAN
/// answers in milliseconds, so the second road is never opened for it
/// and the relay carries nothing it does not have to.
///
/// Two earlier shapes were wrong in opposite directions, and both are
/// worth keeping written down:
///
/// - *Splitting `DIAL_TIMEOUT` into 4s + 6s* cut off a direct path that
///   was merely **slow** — a loaded box, a busy LAN — and pushed it onto
///   a relay it did not need.
/// - *Trying the roads one after the other, each with its own budget*
///   fixed that and put the cost on **every unreachable machine
///   instead**: a `sync` round pays it once per peer that is off, so a
///   mesh with two dark machines got a third slower at everything.
///
/// Running them side by side costs neither: a machine that is genuinely
/// off still fails in exactly `DIAL_TIMEOUT`, the same as before any of
/// this.
const RELAY_HEAD_START: Duration = Duration::from_millis(1500);

/// How many requests from one connection are answered at once. Enough
/// that a slow one (a search, a big listing, a satellite's ssh) never
/// holds a quick one behind it; a bound so one machine asking without
/// pause cannot take every thread this one has. QUIC's own stream limit
/// (100 open bidirectional streams) is what holds the asker beyond it.
const STREAMS_AT_ONCE: usize = 32;
pub(crate) const CONTENT_RESPONSES: usize = 32;

/// How long a pairing ticket can be used after it is minted.
///
/// A ticket used to be one-time only in the sense that it burned on use;
/// **nothing stopped one found later from being used at all**, and a
/// pairing ticket is a key to the whole mesh. So there are two bounds
/// and the number sits between them:
///
/// - **Long enough to carry a ticket from one machine to another**,
///   including being interrupted on the way: mint it at the desk, pick
///   up the phone, get distracted, finish. Anything under a couple of
///   minutes would make ordinary setup fail and teach people to re-mint
///   in a hurry rather than read what they are pasting.
/// - **Short enough that a ticket found later is already dead** — in a
///   chat log, a screenshot, a shell history, a note from this morning.
///   The ledger's bar was "not still alive half a day later"; a quarter
///   of an hour is well inside it.
///
/// Fifteen minutes. Re-minting costs one command on a machine the person
/// is already sitting at, which is why the cost of being too short is
/// small and the cost of being too long is a key nobody revoked.
///
/// **Enforced on the issuer's side only** (`Node::invite_is_fresh`), so
/// this is one clock's arithmetic and not two — the accepting machine's
/// clock never enters into it.
pub const INVITE_WINDOW_MS: i64 = 15 * 60 * 1000;

/// The same window in whole minutes — **the unit every word for it uses**
/// (`invite-window`, `invite-expired`), so the conversion belongs here
/// rather than at each place that says it.
///
/// It exists because three callers were each dividing by 60,000: the CLI
/// after minting, the refusal an expired ticket gets, and the app's
/// ticket dialog. Three divisions of one constant is three chances for a
/// screen to name a window the code does not enforce — and the app's is
/// the one that cannot be checked by reading the same file.
pub fn invite_window_minutes() -> u32 {
    // The constant is a positive literal one screen up; a future value
    // that broke that would be caught here rather than in a rendered
    // sentence.
    (INVITE_WINDOW_MS / 60_000) as u32
}

/// Only a proved dead local listener warrants replacing it. A timeout or
/// other transient error must not discard queued operations on a live port.
async fn handoff_replacement(
    probe: std::io::Result<()>,
) -> std::io::Result<Option<tokio::net::TcpListener>> {
    match probe {
        Ok(()) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::NotConnected
                    | std::io::ErrorKind::AddrNotAvailable
                    | std::io::ErrorKind::InvalidInput
            ) =>
        {
            tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .map(Some)
        }
        Err(error) => Err(error),
    }
}

/// What one-shot CLI verbs need to know about the live endpoint. The
/// cookie makes it a key to the hand-off port — owner-only on disk.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct EndpointFile {
    id: String,
    addrs: Vec<String>,
    pid: u32,
    #[serde(default)]
    relays: Vec<String>,
    #[serde(default)]
    ipc_port: u16,
    #[serde(default)]
    ipc_cookie: String,
    /// Maximum backwards-compatible request framing version; absence is legacy.
    #[serde(default)]
    ipc_max_version: u8,
    #[serde(default)]
    face_read_version: u8,
    #[serde(default)]
    face_session_edits: bool,
    #[serde(default)]
    face_device_edits: bool,
    #[serde(default)]
    face_place_edits: bool,
    #[serde(default)]
    face_imports: bool,
    #[serde(default)]
    face_account_edits: bool,
    #[serde(default)]
    face_cli_accounts: bool,
    #[serde(default)]
    face_machine_log_stream: bool,
    #[serde(default)]
    face_agent_view: bool,
    /// Canonical channel of a resident that accepts local machine-card terminals.
    #[serde(default)]
    local_terminal_channel: Option<String>,
    #[serde(default)]
    face_quota: bool,
    #[serde(default)]
    face_doctor: bool,
    #[serde(default)]
    doctor_hosts: bool,
    #[serde(default)]
    face_network: bool,
    #[serde(default)]
    face_trust: bool,
    #[serde(default)]
    face_journal_report: bool,
    #[serde(default)]
    face_session_drafts: bool,
    #[serde(default)]
    face_published_version: u8,
    #[serde(default)]
    face_terminal_route: bool,
    #[serde(default)]
    face_terminal_actions: bool,
    #[serde(default)]
    face_completion: bool,
    #[serde(default)]
    console_submit: bool,
    #[serde(default)]
    face_join: bool,
    #[serde(default)]
    face_place_pins_migrate: bool,
    #[serde(default)]
    face_chat_route: bool,
    #[serde(default)]
    face_content_reads: bool,
    #[serde(default)]
    face_session_control: bool,
    #[serde(default)]
    face_agent_open: bool,
    #[serde(default)]
    face_agent_registry: bool,
    #[serde(default)]
    face_places_stream: bool,
    #[serde(default)]
    face_chat_files: bool,
    #[serde(default)]
    face_takeover: bool,
    #[serde(default)]
    face_identity_reset: bool,
    #[serde(default)]
    face_acp_context_open: bool,
    #[serde(default)]
    file_save_stream: bool,
    #[serde(default)]
    file_pull: Option<FilePullInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    web: Option<crate::face::WebStatus>,
    #[serde(default)]
    network_revision: Option<String>,
    /// The resident is an app (a resumable serve — the desktop app or the
    /// phone), not a kept `khor serve`. `khor quit` stops a kept serve; it
    /// never signals an app, whose window a person closes themselves.
    #[serde(default)]
    app: bool,
}

impl EndpointFile {
    fn ipc(&self) -> ipc::Target {
        ipc::Target {
            port: self.ipc_port,
            cookie: self.ipc_cookie.clone(),
            max_version: self.ipc_max_version,
        }
    }
}

/// How a [`Node::leave`] ended, per machine that was in the table.
///
/// **Two lists rather than a count**, because the two endings leave
/// different things to do and the names are what a person acts on: a
/// machine in `untold` is one somebody has to walk over to (or reach
/// another way) and run `khor forget` on, and saying 「3 of 5」 would
/// name none of them.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Left {
    /// Machines that took the news before this one emptied its table.
    pub told: Vec<String>,
    /// Machines that could not be reached. They go on holding a row for
    /// this machine and painting it offline until somebody over there
    /// shows it the door.
    pub untold: Vec<String>,
}

impl Node {
    /// Runs this device's listening half: answers connections, executes
    /// handed-off one-shot verbs, syncs with every known device every few
    /// seconds. Writes `endpoint.json` so one-shot verbs can find both
    /// the live endpoint and the hand-off port.
    pub async fn serve(self) -> Result<(), String> {
        self.serve_as(
            false,
            None::<fn(&std::sync::Arc<Self>) -> crate::face::WebStatus>,
            None::<fn(&std::sync::Arc<Self>)>,
        )
        .await
    }

    /// Start an ancillary listener only after this process owns the node
    /// and has brought up its identity and local command endpoint.
    pub async fn serve_with(
        self,
        start_web: impl FnOnce(&std::sync::Arc<Self>) -> crate::face::WebStatus,
    ) -> Result<(), String> {
        self.serve_as(false, Some(start_web), None::<fn(&std::sync::Arc<Self>)>)
            .await
    }

    /// [`Self::serve`], for a resident that is **resumed rather than
    /// restarted** — a phone's (docs/IOS.md 第三步).
    ///
    /// iOS suspends an app seconds after it leaves the screen, and what
    /// it holds goes deaf: the relay's connection, the peers' QUIC
    /// connections, on a real device the sockets themselves. A desktop
    /// serve that went deaf exits ([`DEAF_EXIT`]) and its keeper stands
    /// up a new one; **nothing restarts a phone app**, and the system
    /// reads an exit as a crash. So this serve gets new ears in place,
    /// from [`resume`] (the app calls it on its way back to the
    /// foreground) or from its own deaf watch, and differs from `serve`
    /// in exactly these four ways, none of which a desktop sees:
    ///
    /// 1. it answers [`resume`]: a fresh endpoint on the same key, the
    ///    old one closed and everything held on it forgotten, the new
    ///    roads published, and a sync round **at once** rather than at
    ///    the next tick ([`Self::fresh_ears`]);
    /// 2. two minutes of deafness ask for the same, instead of
    ///    [`DEAF_EXIT`];
    /// 3. an endpoint that closes underneath it leaves it deaf, waiting
    ///    for one of those two, instead of ending it;
    /// 4. a hand-off listener that stops accepting (iOS reclaims a
    ///    listening socket of a suspended app) is bound again, instead of
    ///    being asked again in a loop that never yields.
    pub async fn serve_resumable(self) -> Result<(), String> {
        self.serve_as(
            true,
            None::<fn(&std::sync::Arc<Self>) -> crate::face::WebStatus>,
            None::<fn(&std::sync::Arc<Self>)>,
        )
        .await
    }

    /// Resumable in-process desktop development resident with Web.
    pub async fn serve_resumable_with(
        self,
        start_web: impl FnOnce(&std::sync::Arc<Self>) -> crate::face::WebStatus,
    ) -> Result<(), String> {
        self.serve_as(true, Some(start_web), None::<fn(&std::sync::Arc<Self>)>)
            .await
    }

    /// Expose the same foreground Arc after all initial endpoint/keeper
    /// readiness work. A phone with no Web listener still publishes no Web.
    pub async fn serve_resumable_with_ready(
        self,
        start_web: Option<impl FnOnce(&std::sync::Arc<Self>) -> crate::face::WebStatus>,
        on_ready: impl FnOnce(&std::sync::Arc<Self>),
    ) -> Result<(), String> {
        self.serve_as(true, start_web, Some(on_ready)).await
    }

    /// The one bind that serves this machine: this key, these relays.
    /// Also what [`Self::fresh_ears`] binds again.
    async fn bind_ears(&self) -> Result<std::sync::Arc<iroh::Endpoint>, String> {
        let bind = |ports| self.bind_network(self.secret_key().clone(), ports, self.carrying());
        // **The ports these ears had last time** (round NET-11), so a
        // restart leaves this machine's row as it was. Taken — by the old
        // ears still closing, or by somebody else — any port, as before.
        let kept = self.kept_ports();
        let ep = match kept {
            Some(ports) => match bind(ports).await {
                Ok(ep) => ep,
                Err(_) => bind((0, 0)).await.map_err(|e| e.to_string())?,
            },
            None => bind((0, 0)).await.map_err(|e| e.to_string())?,
        };
        self.keep_ports(&ep);
        Ok(std::sync::Arc::new(ep))
    }

    /// `.khor/ports`: `<v4> <v6>`, the UDP ports the last ears bound.
    fn ports_file(&self) -> std::path::PathBuf {
        self.root().join(".khor").join("ports")
    }

    fn kept_ports(&self) -> Option<(u16, u16)> {
        let text = fs::read_to_string(self.ports_file()).ok()?;
        let mut it = text.split_whitespace();
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    }

    fn keep_ports(&self, ep: &iroh::Endpoint) {
        let (mut v4, mut v6) = (0, 0);
        for s in ep.bound_sockets() {
            match s {
                std::net::SocketAddr::V4(a) => v4 = a.port(),
                std::net::SocketAddr::V6(a) => v6 = a.port(),
            }
        }
        if v4 != 0 && self.kept_ports() != Some((v4, v6)) {
            let _ = fs::write(self.ports_file(), format!("{v4} {v6}\n"));
        }
    }

    /// The endpoint the resident answers on from now (`Node::ears`).
    fn set_ears(
        &self,
        ep: &std::sync::Arc<iroh::Endpoint>,
        wake: &tokio::sync::mpsc::UnboundedSender<Wake>,
    ) {
        {
            let mut ears = self.ears.lock().unwrap_or_else(|p| p.into_inner());
            if ears
                .as_ref()
                .is_none_or(|old| !std::sync::Arc::ptr_eq(old, ep))
            {
                self.wires.pulls.clear(b"endpoint replaced");
            }
            *ears = Some(ep.clone());
        }
        // New ears have homed nowhere yet (round NET-11, `ears_heard`).
        self.ears_homed
            .store(false, std::sync::atomic::Ordering::Relaxed);
        // Nor gone without a relay: a new network may have one (C7).
        *self.egress.lock().unwrap_or_else(|p| p.into_inner()) = crate::egress::Egress::default();
        // **What the relays say about who left** (round NET-5,
        // `wires::Wires::departed`), for as long as these ears live: the
        // subscription ends when the endpoint does.
        // Publish direct addresses too: bind can return before iroh has
        // discovered them. A relay-free resident must not keep the empty
        // device row it published at bind. This watch does not need a journal.
        // **The home relay, published as it moves** (net-f, 2026-10-09).
        {
            use iroh::Watcher;
            let mut addrs = ep.watch_addr();
            let mut home = ep.home_relay_status();
            let closed = ep.closed();
            let wake = wake.clone();
            tokio::spawn(async move {
                tokio::pin!(closed);
                let url = |h: &[iroh::endpoint::RelayStatus]| h.first().map(|r| r.url().clone());
                let mut was = url(&home.get());
                // Reconcile changes between the initial publication and
                // subscribing; an already populated watch need not emit one.
                if wake.send(Wake::Home).is_err() {
                    return;
                }
                loop {
                    tokio::select! {
                        () = &mut closed => return,
                        got = addrs.updated() => {
                            if got.is_err() || wake.send(Wake::Home).is_err() {
                                return;
                            }
                        }
                        got = home.updated() => {
                            let Ok(h) = got else { return };
                            let now = url(&h);
                            if now != was {
                                was = now;
                                if wake.send(Wake::Home).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
            });
        }
        let mut left = ep.relay_departures();
        let wires = self.wires.clone();
        tokio::spawn(async move {
            loop {
                match left.recv().await {
                    Ok(id) => wires.departed(&id.to_string()),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        if self.wires.journal.get().is_some() {
            let wake = wake.clone();
            crate::journal::watch_ears(ep, self.wires.clone(), move |change| {
                let _ = wake.send(Wake::Network(change));
            });
        }
    }

    /// The endpoint the resident answers on now, for a task that outlives
    /// the call that started it. `None` on a node that is not serving.
    pub(crate) fn current_ears(&self) -> Option<std::sync::Arc<iroh::Endpoint>> {
        self.ears.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The resident's own handle, when this node is the one serving.
    pub(crate) fn me(&self) -> Option<std::sync::Arc<Node>> {
        self.me.get().and_then(std::sync::Weak::upgrade)
    }

    async fn serve_admitted(self: &std::sync::Arc<Self>, refresh: bool) -> bool {
        let node = self.clone();
        self.storage_io
            .observations
            .read(move || {
                if refresh {
                    let _ = node.trust_tick();
                }
                Ok(node.self_admitted())
            })
            .await
            .unwrap_or(false)
    }

    /// Own dialing hints go into the table so the snapshot handed to a
    /// pairing device already says how to reach us — relay roads
    /// included, or a peer behind a hostile network has no way in.
    /// Written again after fresh ears: a new endpoint has new ports.
    ///
    /// **The live home relay is one of them, first** (net-f, 2026-10-09):
    /// written again whenever direct addresses or the home change ([`Wake::Home`]).
    fn publish_roads(&self, ep: &iroh::Endpoint) -> Result<(), String> {
        // What every peer reads: no loopback of our making, nothing unroutable.
        let mut roads = endpoint::table_addrs(ep);
        roads.extend(self.published_relays(ep));
        let loaded = self.devices_loaded()?;
        loaded.doc.upsert(self.device_str(), self.name(), &roads)?;
        let mut store = loaded.store;
        store.flush(&loaded.doc)?;
        Ok(())
    }

    /// The relays this machine tells others to reach it by: the home it
    /// is on now, then its own list ([`endpoint::home_first`]). A home
    /// from n0's tier is in no list this machine keeps.
    ///
    /// **No home yet keeps the one the row last named.** A resident
    /// publishes the moment it binds, before its first net report has
    /// chosen a home; publishing the bare list then took the home out of
    /// the row, and a peer that synced in that moment kept dialling relays
    /// this machine was not on (the scratch test, `home_relay.rs`). A home
    /// that was is at worst one relay probed for nothing.
    pub(crate) fn published_relays(&self, ep: &iroh::Endpoint) -> Vec<String> {
        use iroh::Watcher;
        let home = ep
            .home_relay_status()
            .get()
            .first()
            .map(|r| r.url().clone())
            .or_else(|| {
                let me = self
                    .devices()
                    .ok()?
                    .into_iter()
                    .find(|d| d.id == self.device_str())?;
                me.addrs
                    .iter()
                    .filter(|a| a.starts_with("http://") || a.starts_with("https://"))
                    .find(|a| !self.relays().contains(a))
                    .and_then(|a| a.parse().ok())
            });
        endpoint::home_first(home.as_ref(), self.relays())
    }

    /// `endpoint.json`: where one-shot verbs find the live endpoint and
    /// the hand-off port. Written again whenever either changes.
    fn write_endpoint_file(
        &self,
        ep: &iroh::Endpoint,
        handoffs: &tokio::net::TcpListener,
        cookie: &str,
        web: Option<&crate::face::WebStatus>,
    ) -> Result<(), String> {
        let file = EndpointFile {
            id: self.device_str().to_owned(),
            addrs: endpoint::local_addrs(ep),
            pid: std::process::id(),
            // What an invite hands out: the live home among them.
            relays: self.published_relays(ep),
            ipc_port: handoffs.local_addr().map_err(|e| e.to_string())?.port(),
            ipc_cookie: cookie.to_owned(),
            ipc_max_version: ipc::lease::VERSION,
            face_read_version: ipc::FACE_READ_RECOVERY_HINT,
            face_session_edits: true,
            face_device_edits: true,
            face_place_edits: true,
            face_imports: true,
            face_account_edits: true,
            face_cli_accounts: true,
            face_machine_log_stream: true,
            face_agent_view: true,
            local_terminal_channel: Some(self.name().to_owned()),
            face_quota: true,
            face_doctor: true,
            doctor_hosts: self.hosts(),
            face_network: true,
            face_trust: true,
            face_journal_report: true,
            face_session_drafts: true,
            face_published_version: 1,
            face_terminal_route: true,
            face_terminal_actions: true,
            face_completion: true,
            console_submit: self.console_executor.get().is_some(),
            face_join: true,
            face_place_pins_migrate: true,
            face_chat_route: true,
            face_content_reads: true,
            face_session_control: true,
            face_agent_open: true,
            face_agent_registry: true,
            face_places_stream: true,
            face_chat_files: true,
            face_takeover: true,
            face_identity_reset: true,
            face_acp_context_open: true,
            file_save_stream: true,
            file_pull: Some(FilePullInfo {
                name: self.name().to_owned(),
                hosts: self.hosts(),
                progress: true,
            }),
            web: web.cloned(),
            network_revision: self.network_revision().map(str::to_owned),
            app: self.app_resident.load(std::sync::atomic::Ordering::Relaxed),
        };
        // An absent record authorizes a standalone client. Readers must see
        // either complete owner record while addresses or readiness change;
        // removing the old file first can send pairing through a one-shot
        // endpoint and publish its empty address list over the live owner.
        use std::io::Write;
        let path = self.root().join(".khor").join("endpoint.json");
        let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
        let mut temporary = tempfile::NamedTempFile::new_in(self.root().join(".khor"))
            .map_err(|e| msg::cant_write(path.display(), e))?;
        temporary
            .write_all(&bytes)
            .map_err(msg::cant_finish_write)?;
        temporary
            .persist(&path)
            .map_err(|e| msg::cant_write(path.display(), e))?;
        Ok(())
    }

    /// A foreground return mends the local TCP door as well as QUIC.
    /// An in-process wake is not proof that a suspended listener still
    /// accepts connects. Publish the replacement before dropping the old
    /// listener; callers can then safely reread it after a refused connect.
    async fn mend_handoffs(
        &self,
        ep: &iroh::Endpoint,
        handoffs: &mut tokio::net::TcpListener,
        cookie: &str,
        web: Option<&crate::face::WebStatus>,
    ) -> Result<(), String> {
        let probe = match handoffs.local_addr() {
            Ok(addr) => match tokio::time::timeout(
                Duration::from_millis(250),
                tokio::net::TcpStream::connect(addr),
            )
            .await
            {
                Ok(result) => result.map(drop),
                Err(_) => Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "local handoff listener probe timed out",
                )),
            },
            Err(error) => Err(error),
        };
        if let Some(fresh) = handoff_replacement(probe)
            .await
            .map_err(msg::cant_open_handoff_port)?
        {
            self.write_endpoint_file(ep, &fresh, cookie, web)?;
            *handoffs = fresh;
        }
        Ok(())
    }

    /// **Fresh ears**: a new endpoint on the same key, and everything
    /// this node held on the old one let go (docs/IOS.md 第三步).
    ///
    /// Rebinding rather than asking iroh to notice: `network_change` only
    /// acts when the interfaces differ, and a phone back from its pocket
    /// is usually on the very network it left — with a relay connection
    /// and peers' QUIC connections that died while it was frozen, and on
    /// a real device sockets the system took back. A new endpoint is the
    /// cure the desktop's [`DEAF_EXIT`] buys with a restart, without one.
    ///
    /// What is let go, because it rode the old endpoint: the held
    /// connections (`wires`) and the pipes in front of far sessions and
    /// far editors (`reaches`, `codes`). A face attached through one of
    /// those pipes sees its socket end and attaches again through
    /// [`Self::rejoin`] — the same reach, on the new endpoint, and the
    /// far host pours its ring to a fresh client as it always does.
    /// Hosted borrows are left alone: a phone has none (docs/IOS.md 第二步).
    async fn fresh_ears(&self) -> Result<std::sync::Arc<iroh::Endpoint>, String> {
        let ep = tokio::time::timeout(DIAL_TIMEOUT, self.bind_ears())
            .await
            .map_err(|_| msg::dial_timed_out().to_string())??;
        self.wires.clear(wires::Retired::NewEars);
        self.reaches.close_all().await;
        for (_, (_, _, handle)) in self.codes.lock().await.drain() {
            handle.abort();
        }
        Ok(ep)
    }

    async fn serve_as(
        self,
        resumable: bool,
        start_web: Option<impl FnOnce(&std::sync::Arc<Self>) -> crate::face::WebStatus>,
        on_ready: Option<impl FnOnce(&std::sync::Arc<Self>)>,
    ) -> Result<(), String> {
        let mut lifecycle = crate::identity_lifecycle::Controller::new();
        let mut next = self;
        let mut admission = None;
        let mut start_web = start_web;
        let mut on_ready = on_ready;
        loop {
            let outcome = Box::pin(next.serve_generation(
                resumable,
                start_web.take(),
                on_ready.take(),
                &mut lifecycle,
                admission.take(),
            ))
            .await;
            let transition = match outcome {
                Ok(Some(transition)) => transition,
                Ok(None) => return Ok(()),
                Err(why) => {
                    lifecycle.failed(&why);
                    return Err(why);
                }
            };
            match crate::identity_lifecycle::construct(transition).await {
                Ok(successor) => {
                    next = successor.node;
                    admission = Some(successor.admission);
                    lifecycle.successor(successor.control);
                }
                Err(why) => {
                    lifecycle.failed(&why);
                    return Err(why);
                }
            }
        }
    }

    pub(crate) async fn poll_pause_flags(&self) -> Result<bool, String> {
        let root = self.root().clone();
        self.storage_io
            .pause_flags
            .read(move || Ok(crate::pause::poll(&root)))
            .await
    }

    async fn serve_generation(
        self,
        resumable: bool,
        start_web: Option<impl FnOnce(&std::sync::Arc<Self>) -> crate::face::WebStatus>,
        on_ready: Option<impl FnOnce(&std::sync::Arc<Self>)>,
        lifecycle: &mut crate::identity_lifecycle::Controller,
        admission: Option<crate::khor_agent::runtime::Serve>,
    ) -> Result<Option<crate::identity_lifecycle::Transition>, String> {
        let _ = self.resident_runtime.set(tokio::runtime::Handle::current());
        let mut owner = if let Some(owner) = admission {
            owner
        } else {
            let owner = crate::identity_lifecycle::initial_admission(
                self.root().to_owned(),
                self.device_str().to_owned(),
                self.agent_generation.clone(),
            )
            .await?;
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            {
                // Older builds did not hold this lease. Preserve a resident
                // that answers with the local endpoint's cookie and identity.
                let path = self.root().to_owned();
                // Keep the original handling of file/parse errors, but an
                // admission/deadline failure cannot authorize another owner.
                let prior =
                    crate::local_metadata::read_until(None, move || Ok(endpoint_file_at(&path)))
                        .await?;
                if let Ok(Some(prior)) = prior
                    && prior.pid != std::process::id()
                    && prior.id == self.device_str()
                    && prior.ipc_port != 0
                    && matches!(
                        tokio::time::timeout(
                            ipc::DEADLINE_LOCAL,
                            ipc::call_target(prior.ipc(), ipc::Op::Hops, || None),
                        )
                        .await,
                        Ok(Ok(ipc::Reply::Hops { .. }))
                    )
                {
                    return Err(msg::resident_already_claimed().into());
                }
            }
            owner
        };
        Self::acquire_agent_runtime(self.root())?;
        self.app_resident
            .store(resumable, std::sync::atomic::Ordering::Relaxed);
        let mut ep = self.bind_ears().await?;
        self.publish_roads(&ep)?;
        let mut handoffs = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(msg::cant_open_handoff_port)?;
        let cookie = fresh_hex()?;
        let starting = (start_web.is_some() || lifecycle.web.is_some())
            .then_some(crate::face::WebStatus::Starting);
        self.write_endpoint_file(&ep, &handoffs, &cookie, starting.as_ref())?;

        owner.listening()?;

        // Borrow rows left by a previous serve point at ports this
        // process does not hold; clear them before answering anyone.
        self.sweep_stale_borrows();
        // Recover display receipts only; a restart never replays agent work.
        let _ = self.reconcile_agent();
        // Held broadcast files deleted while it was off (`transfer::hold`).
        crate::transfer::forget_gone_held(self.root(), None);

        // The trust beat, once before answering anyone: a holder whose
        // roster aged while it was off signs it again now, and a network
        // from before roots takes one up if it has arrived. Best effort
        // (`Node::trust_tick`).
        let _ = self.trust_tick();

        // Watch this runtime for a handler that blocks it (#87 / #73:
        // `crate::reactor` has why a wall clock could not tell that
        // from an ordinary wait). Started here rather than at open:
        // there is no reactor to stall until there is a serve.
        crate::reactor::watch();
        // **And a kept serve whose loop stops is let go** (net-dial B1):
        // the loop below beats, a thread outside this runtime watches the
        // beats, and a loop silent for `reactor::STUCK_AFTER` exits for its
        // keeper to start again. Kept serves only — an app or a phone has
        // nobody to start it again, and a foreground serve has a person.
        if !resumable && crate::keeper::is_inner() {
            crate::reactor::beat();
            crate::reactor::guard_serve();
        }

        // This machine's readings, taken in the background from here on
        // (docs/SHELL.md 第十六轮): a peer's ask, the app's device table
        // and the CPU day all read what it last wrote down.
        crate::vitals::local::start(self.root());

        let mut services = tokio::task::JoinSet::new();
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        services.spawn(crate::updates::maintain());

        // One task per connection: a client that vanishes without
        // closing must not block the accept loop until QUIC times out.
        self.identity_owner
            .set(lifecycle.owner())
            .map_err(|_| "AgentResidentStaleOwner".to_owned())?;
        let node = std::sync::Arc::new(self);
        let _session_pipes = node.reaches.serving();
        // The resident's handle on itself and on its current ears, for
        // the tasks it spawns that outlive one call (`Node::me`).
        let _ = node.me.set(std::sync::Arc::downgrade(&node));
        // The connection journal (`crate::journal`): the resident is its
        // one writer.
        if node
            .wires
            .journal
            .set(crate::journal::Journal::open(node.root()))
            .is_ok()
        {
            node.wires.note(None, crate::journal::What::Started);
        }
        // [`resume`]'s door into this loop, and the deaf watch's own. Only
        // a resumable serve is listed where [`resume`] looks; the sender
        // kept here is also how the watch asks this loop for new ears,
        // and how the wire watch and the ears' watch below report a wake.
        let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel::<Wake>();
        node.set_ears(&ep, &wake);
        // Conversation files that arrived while no resident ran start now.
        node.take_arrived();
        // The satellite sampler (附属机器批): its own task on its own
        // minute beat — a sample is an ssh dial, and the 5s pump must
        // not inherit that weight.
        {
            let n = node.clone();
            services.spawn(async move { n.satellite_sampler().await });
        }
        // The carrier (round ROAD-2, khor inside ssh): an ssh session up to
        // every member this machine carries.
        if node.carry_on() && node.carrying().is_some() {
            let n = node.clone();
            services.spawn(async move { n.carrier().await });
        }
        // The day strip's sampler (`crates/node/src/day.rs`), on the same
        // footing and for the same reason: one sample is a whole
        // `sessions()`, and it is synchronous — the two things the 5s
        // pump must not take on. **The record only exists while a
        // resident does**, which is not a gap in the design: every skin
        // embeds one (this file's own head, and `gui-core`'s), and the
        // minutes with nobody looking are the ones the strip paints as
        // 不知道 rather than inventing a word for.
        {
            let n = node.clone();
            services.spawn(async move { n.day_sampler().await });
        }
        // The CPU day's recorder (`crates/node/src/history.rs`): the
        // same footing again — one reading a minute into a file, so the
        // band under the CPU ring has a day behind it that survives
        // this process (its own test restarts to prove it).
        {
            let n = node.clone();
            services.spawn(async move { n.cpu_recorder().await });
        }
        // 暂停 (docs/MORE.md), read **off this loop**. The file stays the
        // one truth — `khor pause` can write it from another process,
        // while a resident shares the polled reading — but the accept
        // arm may not touch a disk: a `read_to_string` per connection put the
        // reactor over its second under load (2026-09-20,
        // `crates/node/tests/load.rs`, which is the gate that said so,
        // and this file's own rule about the loop). So a task of its
        // own does the reading, on a beat a person cannot feel, and the
        // two arms below consult a bit.
        // Initialize the shared reading before accepting connections. Local
        // pause/resume updates it synchronously, without accept-loop disk I/O.
        let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            node.poll_pause_flags().await?,
        ));
        {
            let flag = paused.clone();
            #[cfg(test)]
            let root = node.root().clone();
            let n = node.clone();
            services.spawn(async move {
                let mut beat = tokio::time::interval(PAUSE_POLL);
                // A process that was stopped (a phone in the background:
                // `tokio`'s clock keeps running while nothing here does)
                // owes one read on its way back, not one per half second
                // it was away — the default would fire them all at once.
                beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    beat.tick().await;
                    // A dedicated physical seat keeps this fixed beat out
                    // of Tokio's shared blocking pool. Cancellation cannot
                    // release the seat or Root generation before the read.
                    if let Ok(now) = n.poll_pause_flags().await {
                        // **Paused is 「不收不发」 for what is already open
                        // too** (docs/MORE.md 暂停; net-dial B2): it used
                        // to stop only new connections and the pump, and a
                        // wire held either way kept answering and syncing.
                        if now && !flag.swap(now, std::sync::atomic::Ordering::Relaxed) {
                            n.wires.clear(wires::Retired::Paused);
                            n.wires.let_go_served(wires::Retired::Paused);
                        }
                        flag.store(now, std::sync::atomic::Ordering::Relaxed);
                        #[cfg(test)]
                        if now {
                            crate::session_content::wire_tests::pause_poll(&root).await;
                        }
                    }
                }
            });
        }
        let deaf = std::sync::Arc::new(std::sync::Mutex::new(DeafWatch::new()));
        let net_round = NetRound::default();
        let mut mobile_path: Option<(std::sync::Arc<()>, tokio::task::AbortHandle)> = None;
        let _listed = Listed::new(node.root(), wake.clone(), resumable);
        // Exit may have sealed the Root while startup was binding its ears.
        // Enqueue the stop once its door exists, before another loop turn.
        if crate::khor_agent::runtime::enter(node.root(), &node.agent_generation).is_err() {
            let (done, _retired) = tokio::sync::oneshot::channel();
            let _ = wake.send(Wake::Shutdown { done });
        }
        // **The wire watch** (`crate::wires`): once a second, what each
        // wire has heard, which road it is on, and the silent ones
        // retired. The same beat notices a sleep: the monotonic clock
        // stops while a Mac or a Linux box is suspended and the wall clock
        // does not, so a wall clock that ran ahead of it is a wake —
        // treated like a network change, because after a sleep it often
        // is one, and every wire has to prove it is still alive either way.
        {
            let n = node.clone();
            let wake = wake.clone();
            services.spawn(async move {
                let mut beat = tokio::time::interval(wires::TICK);
                beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut mono = std::time::Instant::now();
                let mut wall = std::time::SystemTime::now();
                loop {
                    beat.tick().await;
                    n.wires.tick();
                    let ran = mono.elapsed();
                    let walked = wall.elapsed().unwrap_or_default();
                    if walked > ran + SLEPT_AFTER {
                        let _ = wake.send(Wake::Network(crate::journal::Change::Clock));
                    }
                    mono = std::time::Instant::now();
                    wall = std::time::SystemTime::now();
                }
            });
        }
        // Pending recovery may touch a slow shared filesystem. Its wait
        // cannot hold the wire watch or delay network/sleep detection.
        {
            let n = node.clone();
            let paused = paused.clone();
            services.spawn(async move {
                let mut beat = tokio::time::interval(wires::TICK);
                beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    beat.tick().await;
                    let allowed = !paused.load(std::sync::atomic::Ordering::Relaxed)
                        && !n.resting.load(std::sync::atomic::Ordering::Relaxed);
                    crate::remote_cancel::pump_resident(&n, allowed).await;
                }
            });
        }
        let mut ticker = tokio::time::interval(SYNC_EVERY);
        // When the pump last ran a round, for the quiet pace.
        let mut last_round: Option<std::time::Instant> = None;
        // This machine's workspace facts, kept from here on (round NET-8).
        // A phone hosts no workspace.
        if node.hosts() {
            *node.wsfacts.lock().unwrap_or_else(|p| p.into_inner()) = Some(
                crate::wsfacts::WsFacts::start(node.root(), node.device_str()),
            );
        }
        // One pump on the way back from a stop, not one per five seconds
        // away (the pause beat above has the reason).
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Whether the endpoint is still one to accept on: an endpoint
        // that closed answers `None` at once and forever, so a resumable
        // serve stops asking it until it has a new one.
        let mut hearing = true;
        // **Gone to the background** (`suspending`) until `resume`: no
        // pump and no visits. iOS gives an app some seconds before it
        // freezes it, and a pump left running in them redialled every
        // machine the suspension had just let go (round NET-5: 2 dials
        // and 42 KB in 20 s), on wires the freeze then left half-open.
        let resting = node.resting.clone();
        // A resume in flight, and everyone waiting on it; the bind's
        // result comes back to this loop on `bound`.
        type Waiting = (
            Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
            Option<tokio::sync::oneshot::Sender<Vec<(String, Result<String, String>)>>>,
            Option<Answers>,
        );
        let mut resuming: Option<Vec<Waiting>> = None;
        let (bound_tx, mut bound_rx) = tokio::sync::mpsc::unbounded_channel::<(
            Result<std::sync::Arc<iroh::Endpoint>, String>,
            std::time::Instant,
        )>();
        let mut shutdown_reply = None;
        let mut identity_reset = None;
        if let Some(start) = start_web {
            // The original ancillary callback can synchronously borrow this
            // listening Node. Successor acknowledgments occur below, after
            // its final publication; this FnOnce is only the initial face.
            lifecycle.ready(&node);
            lifecycle.web = Some(start(&node));
        }
        let web = lifecycle.web.clone();
        if web.is_some() {
            node.write_endpoint_file(&ep, &handoffs, &cookie, web.as_ref())?;
        }
        crate::keeper::ready()?;
        let ready_admission =
            crate::khor_agent::runtime::enter(node.root(), &node.agent_generation)?;
        node.require_serving()?;
        lifecycle.ready(&node);
        if let Some(on_ready) = on_ready {
            on_ready(&node);
        }
        drop(ready_admission);
        loop {
            while services.try_join_next().is_some() {}
            tokio::select! {
                incoming = ep.accept(), if hearing => {
                    let Some(incoming) = incoming else {
                        // The endpoint closed under this serve. A serve
                        // somebody restarts ends here, as it always has;
                        // a resumable one stays deaf until `resume` or its
                        // own watch gives it new ears.
                        if !resumable { break }
                        hearing = false;
                        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                        eprintln!("{}", msg::serve_ears_closed(&stamp));
                        continue;
                    };
                    // Paused, or resting in the background: the incoming
                    // is dropped, and a dropped noq `Incoming` is a
                    // **refusal** (CONNECTION_REFUSED) — the far side
                    // learns at once that this machine is not taking
                    // connections, rather than waiting out its dial.
                    // Not silence: that would be `Incoming::ignore`.
                    if node.paused() { continue }
                    if resting.load(std::sync::atomic::Ordering::Relaxed) { continue }
                    let n = node.clone();
                    let e = ep.clone();
                    let resting = resting.clone();
                    services.spawn(async move {
                        let Ok(accepting) = incoming.accept() else { return };
                        // **Early data is taken** (round NET-3): a machine
                        // redialling with a ticket from an earlier wire
                        // sends its first request inside the handshake,
                        // and a reading is answered at once — one round
                        // trip instead of two. What may not ride early is
                        // held until the handshake completes
                        // (`Request::rides_early`, in `handle`).
                        let early = accepting.into_0rtt();
                        let (done_tx, done) = tokio::sync::watch::channel(None::<bool>);
                        // **Completed means open.** iroh's
                        // `handshake_completed` on an incoming early
                        // connection also resolves `Ok` when the connection
                        // is lost before the handshake ever finished (it
                        // drops noq's accepted flag) — measured: a client
                        // that never finished resolved it the moment the
                        // connection closed. So a connection already closed
                        // when it resolves did not complete, and what waits
                        // for the handshake is dropped.
                        let completed = {
                            let early = early.clone();
                            async move {
                                early
                                    .handshake_completed()
                                    .await
                                    .ok()
                                    .filter(|conn| conn.close_reason().is_none())
                            }
                        };
                        let once_done = move |n: std::sync::Arc<Node>, e: std::sync::Arc<iroh::Endpoint>, conn: &iroh::endpoint::Connection| {
                            // **Gone to the background while the handshake
                            // ran** (net-dial B6): the suspension already let
                            // every connection go, and this one would be left
                            // half-open under the freeze. Closed as the
                            // others were, before it is counted as served.
                            if resting.load(std::sync::atomic::Ordering::Relaxed) {
                                conn.close(0u32.into(), b"suspended");
                                return;
                            }
                            n.wires.serving(conn);
                            crate::roads::follow_inbound(
                                &conn.remote_id().to_string(),
                                conn,
                                n.wires.journal.get().cloned(),
                                &n.carry,
                                &n.wires,
                            );
                            // **A machine that dials in is back**: one this
                            // node holds no wire to — a phone returning to
                            // the front, a laptop waking — is visited now,
                            // not at the next beat or after its backoff.
                            let remote = conn.remote_id().to_string();
                            if conn.alpn() == endpoint::ALPN
                                && n.wires.live(&remote, wires::Proto::Main).is_none()
                            {
                                tokio::spawn(async move { n.visit_now(&e, &remote).await });
                            }
                        };
                        let early_from = early
                            .remote_id()
                            .ok()
                            .filter(|_| early.alpn().as_deref() == Some(endpoint::ALPN));
                        let Some(remote) = early_from else {
                            // A tunnel, or a machine not known until the
                            // handshake says who it is: after it, as before.
                            let Some(conn) = completed.await else { return };
                            once_done(n.clone(), e.clone(), &conn);
                            let remote = conn.remote_id().to_string();
                            let _ = done_tx.send(Some(true));
                            if conn.alpn() == endpoint::UPDATE_ALPN {
                                let _ = n.serve_updates(conn).await;
                            } else if conn.alpn() == endpoint::TUNNEL_ALPN {
                                let _ = n.serve_tunnel(conn, e).await;
                            } else {
                                let observed_alpn = std::env::var_os("KHOR_NET_DIAGNOSTICS")
                                    .map(|_| conn.alpn().to_vec());
                                let _ = n.handle(conn, remote, e, done, observed_alpn).await;
                            }
                            return;
                        };
                        {
                            let (n, e) = (n.clone(), e.clone());
                            tokio::spawn(async move {
                                let conn = completed.await;
                                let _ = done_tx.send(Some(conn.is_some()));
                                if let Some(conn) = conn {
                                    once_done(n, e, &conn);
                                }
                            });
                        }
                        let observed_alpn = std::env::var_os("KHOR_NET_DIAGNOSTICS")
                            .and_then(|_| early.alpn());
                        let _ = n.handle(early, remote.to_string(), e, done, observed_alpn).await;
                    });
                }
                accepted = handoffs.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            let n = node.clone();
                            let e = ep.clone();
                            let c = cookie.clone();
                            services.spawn(async move {
                                let _ = n.handle_handoff(stream, &e, &c).await;
                            });
                        }
                        // **A listener iOS took back.** A suspended app's
                        // listening socket can come back defunct, and then
                        // every accept fails at once: asked again in this
                        // loop, it is a core spinning on an error. Bound
                        // again on a fresh port, written where the verbs
                        // look, and given a beat so a failing bind cannot
                        // spin either.
                        Err(_) if resumable => {
                            if let Ok(fresh) = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await {
                                handoffs = fresh;
                                let _ = node.write_endpoint_file(&ep, &handoffs, &cookie, web.as_ref());
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                        Err(_) => {}
                    }
                }
                Some(asked) = woken.recv() => match asked {
                    Wake::ResetIdentity(control) => {
                        if !std::sync::Arc::ptr_eq(&control.node, &node) {
                            control.finish(Err("AgentResidentStaleOwner".into()));
                        } else if let Err(why) = node.require_serving() {
                            control.finish(Err(why));
                        } else {
                            lifecycle.changing();
                            identity_reset = Some(control);
                            break;
                        }
                    },
                    Wake::Shutdown { done } => { shutdown_reply = Some(done); break; },
                    Wake::AppDirectory { op, by, timing, mut reply } => {
                        let (n, e) = (node.clone(), ep.clone());
                        services.spawn(async move {
                            if let Some(trace) = &timing {
                                trace.mark(DirectoryStage::ResidentReceived);
                            }
                            let operation = crate::deadline::scope(
                                by,
                                Box::pin(n.run_handoff_within(&e, *op, None, timing)),
                            );
                            tokio::select! {
                                biased;
                                _ = reply.closed() => {},
                                answer = operation => { let _ = reply.send(answer); }
                            }
                        });
                    }
                    // The test's stand-in for what a suspension does to a
                    // phone's endpoint: closed under the serve, nothing
                    // heard, nothing sent (`deafen`).
                    Wake::Deafen { done } => {
                        ep.close().await;
                        hearing = false;
                        let _ = done.send(());
                    }
                    Wake::Suspend { done } => {
                        resting.store(true, std::sync::atomic::Ordering::Relaxed);
                        if let Some((_, task)) = mobile_path.take() {
                            task.abort();
                        }
                        node.wires.note(None, crate::journal::What::Rest);
                        node.wires.clear(wires::Retired::Suspended);
                        node.wires.let_go_served(wires::Retired::Suspended);
                        let _ = done.send(());
                    }
                    Wake::Resting { answer } => {
                        let _ = answer.send(resting.load(std::sync::atomic::Ordering::Relaxed));
                    }
                    Wake::Cut { done } => {
                        let (n, e) = (node.clone(), ep.clone());
                        services.spawn(async move {
                            n.cut_pushes_on(&e).await;
                            let _ = done.send(());
                        });
                    }
                    Wake::Home => match node.publish_roads(&ep) {
                        Ok(()) => {
                            let _ = node.write_endpoint_file(&ep, &handoffs, &cookie, web.as_ref());
                        }
                        Err(e) => eprintln!("{e}"),
                    },
                    Wake::MobilePath { usable } => {
                        if let Some((_, task)) = mobile_path.take() {
                            task.abort();
                        }
                        if !usable || resting.load(std::sync::atomic::Ordering::Relaxed)
                            || paused.load(std::sync::atomic::Ordering::Relaxed)
                        {
                            continue;
                        }
                        let change = crate::journal::Change::Path;
                        node.wires.note(None, crate::journal::What::Network { source: change.key().to_owned() });
                        let path = std::sync::Arc::new(());
                        let generation = std::sync::Arc::downgrade(&path);
                        let (n, e, wake, net_round, deaf) = (node.clone(), ep.clone(), wake.clone(), net_round.clone(), deaf.clone());
                        let task = services.spawn(async move {
                            tokio::time::sleep(MOBILE_PATH_SETTLE).await;
                            let repair = MobileRepair { path: generation, began: std::time::Instant::now() };
                            n.wires.network_changed();
                            // Network.framework already confirmed the change.
                            // Rebind even if the routes enumerated by iroh still
                            // include both Wi-Fi and cellular.
                            e.network_change_major().await;
                            net_round.ask(&n, &deaf, true, MOBILE_PATH_GRACE);
                            tokio::time::sleep(MOBILE_PATH_GRACE).await;
                            if n.wires.heard_peer_since(repair.began)
                                || !n.serve_admitted(false).await
                            {
                                return;
                            }
                            let homed = n.ears_homed.load(std::sync::atomic::Ordering::Relaxed);
                            if ears_heard_within(&e, n.relay_map(), n.relays_n0(), n.relays(), homed, MOBILE_ECHO_WITHIN, Some(&n)).await == Hearing::Unheard {
                                let _ = wake.send(Wake::Resume { ears: None, synced: None, each: None, mobile: Some(repair) });
                            }
                        });
                        mobile_path = Some((path, task));
                    }
                    // A network change while backgrounded is the resume's
                    // to deal with: it gives new ears and a round.
                    Wake::Network(_) if resting.load(std::sync::atomic::Ordering::Relaxed) => {}
                    // **The home relay is back** (NET-STABLE 第二步): the
                    // machines whose dials failed while it was gone are
                    // dialled now rather than after their wait — measured,
                    // 70 s of it after a 240 s outage. Nothing else: the
                    // relay coming back says nothing about the wires on
                    // other roads, and iroh has not pinged them, so they
                    // are not judged; nothing forgiven, nothing to do.
                    Wake::Network(change @ crate::journal::Change::Relay { down_at }) => {
                        if node.wires.forgive_failed_since(down_at) > 0 {
                            node.wires.note(None, crate::journal::What::Network { source: change.key().to_owned() });
                            net_round.ask(&node, &deaf, false, Duration::ZERO);
                        }
                    }
                    // **The interface addresses moved** (NET-STABLE 第二步),
                    // as iroh's own network monitor saw it — a Wi-Fi switch
                    // or a TUN on a Mac that did not sleep, anything on
                    // Linux. iroh has already rebound and moved its paths;
                    // what it cannot do is end khor's waits. So every wait
                    // is forgiven and every machine visited now, which is
                    // also how a dead wire is found: the round's request on
                    // it goes unanswered. Not judged by the clock as a wake
                    // is — iroh pinged the paths before this was told, so a
                    // healthy idle wire (a terminal among them) would have
                    // to be heard again within three seconds or be retired.
                    Wake::Network(change @ crate::journal::Change::Addrs) => {
                        node.wires.note(None, crate::journal::What::Network { source: change.key().to_owned() });
                        node.wires.forgive_all();
                        net_round.ask(&node, &deaf, true, Duration::ZERO);
                    }
                    Wake::Network(change) => {
                        node.wires.note(None, crate::journal::What::Network { source: change.key().to_owned() });
                        node.wires.network_changed();
                        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                        eprintln!("{}", msg::serve_network_changed(&stamp));
                        let e = ep.clone();
                        services.spawn(async move { e.network_change().await });
                        // Once the wires that are going to answer have
                        // answered, and the rest are retired: a visit to
                        // everyone, the backed-off included — the network
                        // they failed on is not this one. The judging is
                        // per wire on its own patience; the floor is when
                        // the fast ones are known.
                        net_round.ask(
                            &node,
                            &deaf,
                            true,
                            wires::Patience::for_rtt(Duration::ZERO).after_change + wires::TICK,
                        );
                    }
                    Wake::Resume { ears, synced, each, mobile } => {
                        if let Some(repair) = mobile {
                            if mobile_path.as_ref().is_none_or(|(path, _)| !repair.path.ptr_eq(&std::sync::Arc::downgrade(path)))
                                || resting.load(std::sync::atomic::Ordering::Relaxed)
                                || paused.load(std::sync::atomic::Ordering::Relaxed)
                                || resuming.is_some()
                                || node.wires.heard_peer_since(repair.began)
                            {
                                continue;
                            }
                        }
                        if let Some((_, task)) = mobile_path.take() {
                            task.abort();
                        }
                        if ears.is_some() {
                            if let Err(why) = node.mend_handoffs(&ep, &mut handoffs, &cookie, web.as_ref()).await {
                                if let Some(ears) = ears { let _ = ears.send(Err(why)); }
                                // No sync round ran. `ears` is the error channel;
                                // dropping these closes the round, never fabricating
                                // an empty successful set of peer answers.
                                drop(synced);
                                drop(each);
                                continue;
                            }
                        }
                        resting.store(false, std::sync::atomic::Ordering::Relaxed);
                        // **Off this loop**: binding waits on the network,
                        // and the arms above — the app's own status
                        // questions among them — must not wait behind it.
                        // The old ears keep answering meanwhile. A second
                        // resume while one is binding joins it: two binds
                        // on one key knock each other off the relay.
                        if let Some(waiting) = resuming.as_mut() {
                            waiting.push((ears, synced, each));
                            continue;
                        }
                        // **The same ears, mended in place** (net-r) — the
                        // app's resume, on an endpoint still open. iroh's
                        // own cure for a phone back from the background
                        // (vendor/iroh patch 16): the sockets rebound on
                        // their ports (netwatch also does this by itself
                        // when iOS took one back), the relay connection
                        // checked, a net report, every path pinged. New
                        // ears instead cost every far machine its road to
                        // this one: the old endpoint refused their dials
                        // while it closed, and the new one sat on new
                        // ports their tables did not have yet. New ears
                        // stay for a closed endpoint and the deaf watch.
                        if hearing && ears.is_some() {
                            let begun = std::time::Instant::now();
                            node.wires.network_changed();
                            let (n, e, deaf) = (node.clone(), ep.clone(), deaf.clone());
                            services.spawn(async move {
                                e.network_change_major().await;
                                if let Some(ears) = ears {
                                    let _ = ears.send(Ok(()));
                                }
                                let out = n.sync_peers_telling(&e, true, each.as_slice()).await;
                                n.wires.note(
                                    None,
                                    crate::journal::What::Front { ms: crate::journal::ms(begun.elapsed()) },
                                );
                                let heard = if n.serve_admitted(false).await { out.as_slice() } else { &[] };
                                let _ = deaf.lock().unwrap_or_else(|p| p.into_inner()).observe(heard);
                                if let Some(synced) = synced {
                                    let _ = synced.send(out);
                                }
                            });
                            continue;
                        }
                        resuming = Some(vec![(ears, synced, each)]);
                        let n = node.clone();
                        let back = bound_tx.clone();
                        services.spawn(async move {
                            let begun = std::time::Instant::now();
                            let fresh = n.fresh_ears().await;
                            let _ = back.send((fresh, begun));
                        });
                    }
                },
                Some((fresh, begun)) = bound_rx.recv() => {
                    if let Some((_, task)) = mobile_path.take() {
                        task.abort();
                    }
                    let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                    let waiting = resuming.take().unwrap_or_default();
                    let mut synced_to = Vec::new();
                    let mut told_to = Vec::new();
                    match fresh {
                        Ok(fresh) => {
                            let old = std::mem::replace(&mut ep, fresh);
                            node.set_ears(&ep, &wake);
                            hearing = true;
                            // Closed off the loop: a graceful close waits
                            // on its connections, and the new ears are
                            // already the ones answering.
                            services.spawn(async move { old.close().await });
                            match node.publish_roads(&ep) {
                                Ok(()) => {
                                    let _ = node.write_endpoint_file(&ep, &handoffs, &cookie, web.as_ref());
                                }
                                Err(e) => eprintln!("{e}"),
                            }
                            // The round below is this interval's.
                            ticker.reset();
                            eprintln!(
                                "{}",
                                msg::serve_fresh_ears(&stamp, begun.elapsed().as_millis())
                            );
                            node.wires.note(
                                None,
                                crate::journal::What::Ears { ms: crate::journal::ms(begun.elapsed()), error: None },
                            );
                            for (ears, synced, each) in waiting {
                                if let Some(ears) = ears {
                                    let _ = ears.send(Ok(()));
                                }
                                synced_to.extend(synced);
                                told_to.extend(each);
                            }
                        }
                        Err(why) => {
                            eprintln!("{}", msg::serve_fresh_ears_failed(&stamp, &why));
                            node.wires.note(
                                None,
                                crate::journal::What::Ears {
                                    ms: crate::journal::ms(begun.elapsed()),
                                    error: Some(crate::journal::scrub(&why)),
                                },
                            );
                            for (ears, synced, each) in waiting {
                                if let Some(ears) = ears {
                                    let _ = ears.send(Err(why.clone()));
                                }
                                synced_to.extend(synced);
                                told_to.extend(each);
                            }
                        }
                    }
                    // **A round at once**, not at the next tick: what the
                    // others wrote while this one was away is the first
                    // thing a person coming back looks at. Every machine,
                    // the backed-off included: the network they failed on
                    // may not be this one.
                    let n = node.clone();
                    let e = ep.clone();
                    let deaf = deaf.clone();
                    services.spawn(async move {
                        let out = n.sync_peers_telling(&e, true, &told_to).await;
                        let heard = if n.serve_admitted(true).await { out.as_slice() } else { &[] };
                        let _ = deaf.lock().expect("deaf watch poisoned").observe(heard);
                        for synced in synced_to {
                            let _ = synced.send(out.clone());
                        }
                    });
                }
                _ = ticker.tick() => {
                    // The beat the guard watches (`crate::reactor::guard`),
                    // taken after every lock the wires keep: a lock that
                    // was never let go of stops it, as a runtime with
                    // every worker held does.
                    node.wires.pulse();
                    crate::reactor::beat();
                    // A kept serve whose keeper is gone must leave: an
                    // orphan holds the endpoint key, so the guardian's
                    // next serve would knock it off (one live endpoint
                    // per key) and the pid file already points at a
                    // corpse. Whatever killed the keeper — 2026-08-20
                    // it died silently on an NFS binary swap (#76) —
                    // every path converges on "the shop stands empty
                    // for the next keeper". Kept serves only: a GUI or
                    // foreground serve is init's child by design.
                    // ⚠️ **Never in an app** (round NET-FIX): an app run
                    // from a shell inside a khor terminal inherits the
                    // kept serve's marker, and once that shell went away
                    // its parent was launchd — so the window exited on
                    // its own, with the sentence on a terminal nobody
                    // had any more.
                    if !resumable && crate::keeper::parent_gone() {
                        let stamp =
                            jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                        eprintln!("{}", msg::serve_orphaned(&stamp));
                        std::process::exit(1);
                    }
                    // Paused: no pump, and **no hearing test either**.
                    // The deaf watch concludes deafness when everyone
                    // with a road has been silent for DEAF_AFTER, which
                    // is exactly what a pause looks like from in here —
                    // left running, it would replace the ears of a
                    // machine somebody deliberately quieted, over and
                    // over. The local handoff arm stays open: a paused
                    // machine is still a machine its own faces talk to.
                    if paused.load(std::sync::atomic::Ordering::Relaxed) { continue }
                    // **No face on screen: a round every QUIET_PACE**
                    // (round NET-6). The tidying below still runs every
                    // beat; only the visits wait.
                    let round = node.face_here()
                        || last_round.is_none_or(|at| at.elapsed() >= QUIET_PACE - SYNC_EVERY / 2);
                    if round {
                        last_round = Some(std::time::Instant::now());
                        node.wires.counts.pump_rounds.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    let n = node.clone();
                    let e = ep.clone();
                    let deaf = deaf.clone();
                    let wake = wake.clone();
                    services.spawn(async move {
                        // Reap borrows whose rows were closed since the
                        // last tick, freeing their ports, before syncing.
                        n.reap_borrows().await;
                        // And bridge hosts whose tmux session now lists
                        // through its own agent row (the fold in
                        // `LiveKind::rows` hides them; this stops them).
                        let maintenance = n.clone();
                        let _ = n.storage_io.observations.read(move || {
                            maintenance.live.reap_folded_bridges();
                            // The workspaces this machine keeps facts for:
                            // the table's, as of this beat (round NET-8).
                            maintenance.reconcile_workspace_facts();
                            Ok(())
                        }).await;
                        // **Tidy up before the visits start**, at the one
                        // moment of a beat when no round is likely to be
                        // running: compaction rewrites a document, so it
                        // waits for the store to be free of rounds and
                        // never makes one wait (`try_write`). An ordinary
                        // tick does nothing here at all — the scan is a
                        // handful of `read_dir`s, and only a document past
                        // `store::PILE` is rewritten.
                        //
                        // ⚠️ **The resident serve is the only process
                        // that may do this** (`Node::compact_piles`).
                        if let Ok(store) = n.store_gate.clone().try_write_owned() {
                            let done = n.resident_work(move |node| {
                                // Cancellation of the maintenance future must
                                // not release the compactor's exclusive store
                                // fence before its physical rewrite finishes.
                                let _store = store;
                                Ok(node.compact_piles())
                            }).await.unwrap_or_default();
                            for (dir, c) in done {
                                let stamp =
                                    jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                                eprintln!(
                                    "{stamp} compacted {} — {} blocks into {}",
                                    dir.display(),
                                    c.before,
                                    c.after
                                );
                            }
                        }
                        // What this machine's roads are, written into the
                        // table only when one changed and held (round
                        // NET-12, `roadbook`). Not while backgrounded: a
                        // phone that let its wires go has not lost its roads.
                        if !n.resting.load(std::sync::atomic::Ordering::Relaxed) {
                            let _ = n.resident_work(|node| {
                                node.note_roads();
                                Ok(())
                            }).await;
                            // Each relay wire held against the hops by their
                            // measured legs (NET-DIRECT step 4); every 30 s,
                            // not every beat.
                            n.compare_roads(&e).await;
                        }
                        if !round { return }
                        // Every machine at once, each on its own wire and
                        // budget; one still in a round from an earlier
                        // beat is joined rather than visited twice, and
                        // one backing off after failed dials is left alone
                        // until its wait is over (`Node::sync_peers`).
                        let out = n.sync_peers(&e, false).await;
                        // …and the trust beat on the same visit: the
                        // roster that just arrived may name this machine,
                        // and the holder's may be due for a new date.
                        let admitted = n.serve_admitted(true).await;
                        // The serve's own hearing test: a long-lived
                        // endpoint can go silently, bidirectionally
                        // unreachable while the process looks healthy
                        // (批23). Every observed cure was new ears, so
                        // when everyone with a road has been dead for
                        // DEAF_AFTER straight, prescribe them.
                        // A machine waiting for approval (or revoked) is
                        // refused by everyone on purpose; that silence is
                        // an answer, not deafness, and replacing ears over
                        // it every two minutes would fix nothing.
                        let heard = if admitted { out.as_slice() } else { &[] };
                        // A round that went through clears the backoff and
                        // the once-said reason: the next silence is new.
                        if heard.iter().any(|(_, r)| r.is_ok()) {
                            n.deaf_cleared();
                        }
                        if has_home_relay(&e) {
                            n.ears_homed.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        // Whether any relay is there to go out by (C7).
                        n.look_for_relays(&e);
                        if deaf.lock().expect("deaf watch poisoned").observe(heard) {
                            // Claimed before the test, so the beats behind
                            // this one do not ask again; the next look is
                            // another DEAF_AFTER of silence away.
                            *deaf.lock().expect("deaf watch poisoned") = DeafWatch::new();
                            let stamp =
                                jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
                            // **Silence is not deafness** (round NET-11).
                            // Not while any machine has reached this one
                            // lately; not while these ears echo through
                            // their relay; not on a machine whose relay
                            // path never worked, or none answers now.
                            if n.reached_within(DEAF_AFTER) {
                                n.say_once("reached", msg::serve_silent_reached(&stamp, DEAF_AFTER.as_secs()));
                                return;
                            }
                            let homed = n.ears_homed.load(std::sync::atomic::Ordering::Relaxed);
                            match ears_heard_within(&e, n.relay_map(), n.relays_n0(), n.relays(), homed, ECHO_WITHIN, Some(&n)).await {
                                Hearing::Echoed => {
                                    n.deaf_cleared();
                                    n.say_once("echoed", msg::serve_silent_echoed(&stamp));
                                    return;
                                }
                                Hearing::NoRelay => {
                                    n.say_once("no-relay", msg::serve_silent_no_relay(&stamp));
                                    return;
                                }
                                Hearing::Unheard => {}
                            }
                            // **And then not every two minutes**: 4, 8, 16,
                            // 30 minutes between tries, kept on disk so a
                            // kept serve's restart does not reset it.
                            let now = crate::now_ms();
                            if let Some((ago, left)) = n.deaf_waits(now) {
                                n.say_once("waits", msg::serve_deaf_waits(&stamp, ago, left));
                                return;
                            }
                            n.deaf_tried(now);
                            // **New ears in place**, for every resumable
                            // serve — the phone, and the app on a desktop
                            // too (round NET-FIX: the Mac app used to exit
                            // here, taking its window with it). Only a
                            // serve with a keeper behind it still exits,
                            // and the keeper stands up a fresh process.
                            if resumable {
                                eprintln!("{}", msg::serve_deaf_fresh_ears(&stamp, DEAF_AFTER.as_secs()));
                                *deaf.lock().expect("deaf watch poisoned") = DeafWatch::new();
                                let _ = wake.send(Wake::Resume { ears: None, synced: None, each: None, mobile: None });
                            } else {
                                eprintln!("{}", msg::serve_gone_deaf(&stamp, DEAF_AFTER.as_secs()));
                                std::process::exit(DEAF_EXIT);
                            }
                        }
                    });
                }
            }
        }
        // Fence delayed handlers before dropping either listener. The seal
        // also survives cancellation of this waiter; all agent API routes
        // share it, including a GUI request falling back to this process.
        crate::khor_agent::runtime::seal(node.root(), false)?;
        drop(handoffs);
        node.watches.shutdown().await;
        ep.close().await;
        services.abort_all();
        // Aborted handlers release their API admissions. Their separately
        // owned native producers are joined by retire_agent_runtime below.
        let services_retired = tokio::time::timeout(Duration::from_secs(2), async {
            node.reaches.close_all().await;
            node.close_borrows().await;
            while services.join_next().await.is_some() {}
        })
        .await
        .is_ok();
        if !services_retired {
            crate::khor_agent::runtime::unconfirmed(node.root());
        }
        let control_work = identity_reset.as_ref().map(|control| control.work());
        let retired = match control_work {
            Some(control) => Self::retire_identity_runtime(node.root(), control).await,
            None => Self::retire_agent_runtime(node.root(), false).await,
        };
        let retired = if services_retired {
            retired
        } else {
            Ok(crate::khor_agent::RuntimeClose::Busy)
        };
        if let Some(done) = shutdown_reply {
            let _ = done.send(retired.clone());
        }
        let retired = match retired {
            Ok(retired) => retired,
            Err(why) => {
                if let Some(control) = identity_reset {
                    control.finish(Err(why.clone()));
                }
                return Err(why);
            }
        };
        match retired {
            crate::khor_agent::RuntimeClose::Closed => {
                let Some(control) = identity_reset else {
                    return Ok(None);
                };
                let ticket = match owner.begin_restart_for(control.work()) {
                    Ok(ticket) => ticket,
                    Err(why) => {
                        control.finish(Err(why.clone()));
                        return Err(why);
                    }
                };
                // The old generation's final producer stop precedes all new
                // identity I/O and successor startup.
                drop(owner);
                Ok(Some(crate::identity_lifecycle::Transition {
                    ticket,
                    control,
                }))
            }
            crate::khor_agent::RuntimeClose::Busy => {
                if let Some(control) = identity_reset {
                    control.finish(Err("Agent runtime shutdown is busy; Root retained".into()));
                }
                Err("Agent runtime shutdown is busy; Root retained".into())
            }
        }
    }

    async fn handle_handoff(
        self: &std::sync::Arc<Self>,
        mut stream: tokio::net::TcpStream,
        ep: &iroh::Endpoint,
        cookie: &str,
    ) -> Result<(), String> {
        use tokio::io::AsyncWriteExt;
        let request = ipc::lease::read(&mut stream).await?;
        let timing = if request.handoff.cookie == cookie
            && matches!(request.handoff.op, ipc::Op::Ls { .. })
        {
            stream
                .peer_addr()
                .ok()
                .zip(stream.local_addr().ok())
                .and_then(crate::directory_timing::receive)
        } else {
            None
        };
        let by = request.by;
        if let ipc::Op::FacePublished { kind, bytes } = request.handoff.op {
            return Box::pin(crate::face_published::serve(
                self.clone(),
                ep,
                stream,
                kind,
                bytes,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::ConsoleSubmit {
            request: submission,
        } = request.handoff.op
        {
            let permit = if request.handoff.cookie != cookie {
                Err(msg::handoff_wrong_cookie().into())
            } else {
                submission
                    .validate()
                    .and_then(|_| crate::console_submit::reply_permit())
            };
            match permit {
                Ok(permit) => {
                    let node = self.clone();
                    tokio::spawn(async move {
                        let _ = crate::console_submit::serve_reply(
                            node, stream, submission, by, permit,
                        )
                        .await;
                    });
                    return Ok(());
                }
                Err(why) => return crate::console_submit::refuse(stream, by, why).await,
            }
        }
        if let ipc::Op::FaceIdentityReset { name } = request.handoff.op {
            let pending = if request.handoff.cookie != cookie {
                Err(msg::handoff_wrong_cookie().into())
            } else {
                self.request_identity_reset(&name)
            };
            match pending {
                Ok(pending) => {
                    // This bounded reply must outlive the old JoinSet: the
                    // lifecycle drains that set before its successor is ready.
                    tokio::spawn(async move {
                        let _ = crate::identity_lifecycle::reply(stream, Ok(pending), by).await;
                    });
                    return Ok(());
                }
                Err(why) => return crate::identity_lifecycle::reply(stream, Err(why), by).await,
            }
        }
        if let ipc::Op::FaceTakeover {
            request: conversion,
        } = request.handoff.op
        {
            return Box::pin(crate::face_takeover::transport::serve(
                self.clone(),
                stream,
                conversion,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::FaceChatFiles { request: files } = request.handoff.op {
            return Box::pin(crate::face_chat_files::transport::serve(
                self.clone(),
                stream,
                files,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::FacePlacesRead { request: places } = request.handoff.op {
            return Box::pin(crate::face_places::serve(
                self.clone(),
                stream,
                places,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::FaceAgentRegistry { request: registry } = request.handoff.op {
            return Box::pin(crate::face_agent_registry::serve(
                self.clone(),
                stream,
                registry,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::FaceAgent { request: agent } = request.handoff.op {
            return Box::pin(crate::face_agent::serve(
                self.clone(),
                stream,
                agent,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::FaceMachineLog { id } = request.handoff.op {
            return crate::face_machine_log::serve(
                self.clone(),
                stream,
                id,
                request.handoff.cookie == cookie,
                by,
            )
            .await;
        }
        if let ipc::Op::PullProgress { machine, path, dir } = request.handoff.op {
            return Box::pin(self.receive_file_pull_progress(
                stream,
                machine,
                path,
                dir,
                request.handoff.cookie == cookie,
                by,
            ))
            .await;
        }
        if let ipc::Op::SaveFile { save } = request.handoff.op {
            let by = by.ok_or_else(|| msg::file_edit_unexpected_reply().to_owned())?;
            return self
                .receive_file_save(ep, stream, save, request.handoff.cookie == cookie, by)
                .await;
        }
        let (mut reader, mut writer) = stream.into_split();
        ipc::lease::within(&mut reader, by, async {
            let handoff: Result<_, String> = if request.handoff.cookie != cookie {
                Err(msg::handoff_wrong_cookie().into())
            } else {
                Ok(request.handoff)
            };
            // Declared before payloads so the owner outlives their buffers on drop.
            let content_response = match &handoff {
                Ok(handoff)
                    if matches!(
                        &handoff.op,
                        ipc::Op::ContentRead {
                            action: crate::session_content::remote::Action::Window { .. }
                                | crate::session_content::remote::Action::Record { .. }
                        }
                    ) =>
                {
                    self.content_response_permit().map(Some)
                }
                _ => Ok(None),
            };
            let reply = match (handoff, &content_response) {
                (Ok(handoff), Ok(permit)) => {
                    // Keep the large operation-dispatch future out of the lease
                    // combinators' inline state and the worker's polling stack.
                    Box::pin(self.run_handoff_within(ep, handoff.op, permit.clone(), timing)).await
                }
                (Err(why), _) => ipc::Reply::Refused { why },
                (_, Err(why)) => ipc::Reply::Refused { why: why.clone() },
            };
            let frame = ipc::encode_reply(&reply)?;
            ipc::validate_reply(&reply, frame.len())?;
            #[cfg(test)]
            if matches!(&content_response, Ok(Some(_))) {
                crate::session_content::wire_tests::pause_response(self.root()).await;
            }
            writer.write_all(&frame).await.map_err(msg::cant_reply)?;
            writer.shutdown().await.map_err(msg::cant_close_stream)?;
            Ok(())
        })
        .await
    }

    /// [`Self::run_handoff`] under the op's deadline (SHELL.md 第五轮 第 2
    /// 条). **Half a second short of the asker's**, so the refusal still
    /// reaches a caller that is about to stop waiting, and **named in the
    /// log** — a stuck op is a fault in something this serve talks to,
    /// and the log is where somebody goes looking for which.
    pub(crate) async fn run_handoff_within(
        self: &std::sync::Arc<Self>,
        ep: &iroh::Endpoint,
        op: ipc::Op,
        response: Option<crate::session_content::remote::ResponsePermit>,
        timing: Option<std::sync::Arc<crate::directory_timing::Trace>>,
    ) -> ipc::Reply {
        let (name, deadline) = (op.name(), op.deadline());
        let session_edit = matches!(
            &op,
            ipc::Op::FaceSessionEdit { .. }
                | ipc::Op::FaceSessionClose { .. }
                | ipc::Op::FaceSessionDraftEdit { .. }
        );
        let device_edit = matches!(&op, ipc::Op::FaceDeviceEdit { .. });
        let place_edit = matches!(&op, ipc::Op::FacePlaceEdit { .. });
        let import_edit = matches!(&op, ipc::Op::FaceImportSessions { .. });
        let account_edit = matches!(
            &op,
            ipc::Op::FaceAccountEdit { .. } | ipc::Op::FaceQuotaBoard | ipc::Op::FaceAccountList
        );
        let network_edit = matches!(&op, ipc::Op::FaceNetwork { action } if !action.is_read());
        let trust_edit = matches!(&op, ipc::Op::FaceTrust { action } if !action.is_read());
        let recognition_edit = matches!(&op, ipc::Op::RecognitionOn { action, .. } if *action != crate::recognition::Action::Read);
        let session_open = matches!(
            &op,
            ipc::Op::OpenTerminalOn { .. }
                | ipc::Op::OpenLocalTerminal { .. }
                | ipc::Op::OpenShellOn { .. }
                | ipc::Op::OpenAgentOn { .. }
                | ipc::Op::FaceAcpContextOpen { .. }
        );
        let directory_edit = matches!(
            &op,
            ipc::Op::RemoveOn { .. }
                | ipc::Op::MkdirOn { .. }
                | ipc::Op::TouchOn { .. }
                | ipc::Op::RenameOn { .. }
        );
        let mine = deadline.saturating_sub(Duration::from_millis(500));
        let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + mine))
            .expect("an operation supplies its deadline");
        let operation =
            crate::deadline::scope(by, self.handoff_operation(ep, op, response, timing));
        match tokio::time::timeout_at(by, operation).await {
            Ok(reply) if !crate::deadline::expired(Some(by)) => reply,
            _ => {
                let why = self.resident_timeout(name, deadline, mine);
                // A blocking write may still finish after its handoff deadline.
                let why = if session_edit {
                    msg::session_edit_unconfirmed(why)
                } else if device_edit {
                    msg::device_edit_unconfirmed(why)
                } else if place_edit {
                    msg::place_edit_unconfirmed(why)
                } else if import_edit {
                    msg::import_edit_unconfirmed(why)
                } else if account_edit {
                    msg::account_edit_unconfirmed(why)
                } else if trust_edit {
                    msg::trust_edit_unconfirmed(why)
                } else if recognition_edit {
                    msg::storage_io_write_pending().to_owned()
                } else if network_edit {
                    msg::network_edit_unconfirmed(why)
                } else if session_open {
                    msg::session_open_unconfirmed(why)
                } else if directory_edit {
                    msg::file_edit_unconfirmed(why)
                } else {
                    why
                };
                ipc::Reply::Refused { why }
            }
        }
    }

    async fn run_resident_within<T>(
        &self,
        name: &str,
        budget: Duration,
        // Keep large network futures off the synchronous Web worker's stack.
        operation: std::pin::Pin<Box<impl std::future::Future<Output = T>>>,
    ) -> Result<T, String> {
        let mine = budget.saturating_sub(Duration::from_millis(500));
        let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + mine))
            .expect("an operation supplies its deadline");
        let operation = crate::deadline::scope(by, operation);
        crate::deadline::wait(Some(by), operation)
            .await
            .map_err(|_| self.resident_timeout(name, budget, mine))
    }

    pub(crate) fn resident_timeout(&self, name: &str, budget: Duration, mine: Duration) -> String {
        let stamp = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
        eprintln!("{}", msg::serve_op_late(&stamp, name, mine.as_secs()));
        self.wires
            .counts
            .ops_late
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        msg::serve_op_timed_out(name, budget.as_secs())
    }

    /// Pick the operation before polling so sync's relay dials do not hold the
    /// general command dispatcher's stack frame or copy its inline future
    /// state through the deadline wrappers.
    pub(crate) fn handoff_operation<'a>(
        self: &'a std::sync::Arc<Self>,
        ep: &'a iroh::Endpoint,
        op: ipc::Op,
        response: Option<crate::session_content::remote::ResponsePermit>,
        timing: Option<std::sync::Arc<crate::directory_timing::Trace>>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ipc::Reply> + Send + 'a>> {
        match op {
            // Join running rounds and visit every other peer in parallel,
            // including peers in backoff when someone explicitly asks.
            ipc::Op::SyncNow => Box::pin(async move {
                ipc::Reply::Synced {
                    outcomes: self.sync_peers(ep, true).await,
                }
            }),
            ipc::Op::FaceTerminalAction { action } => Box::pin(async move {
                match crate::face_terminal::resident_action(self.clone(), action).await {
                    Ok(value) => ipc::Reply::FaceTerminalAction { value },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }),
            op => Box::pin(self.run_handoff(ep, op, response, timing)),
        }
    }

    async fn run_handoff(
        self: &std::sync::Arc<Self>,
        ep: &iroh::Endpoint,
        op: ipc::Op,
        response: Option<crate::session_content::remote::ResponsePermit>,
        timing: Option<std::sync::Arc<crate::directory_timing::Trace>>,
    ) -> ipc::Reply {
        match op {
            ipc::Op::SaveFile { .. }
            | ipc::Op::PullProgress { .. }
            | ipc::Op::FacePublished { .. } => ipc::Reply::Refused {
                why: msg::file_edit_unexpected_reply().to_owned(),
            },
            ipc::Op::SessionImport { home, action } => {
                match self.session_import_with(ep, home, action).await {
                    Ok(value) => ipc::Reply::SessionImport { value },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ContentRead { action } => {
                match self.content_read_with(ep, action, response).await {
                    Ok(reply) => ipc::Reply::ContentRead { reply },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Pair { ticket } => {
                // Routed pairing reports the serve's own addresses: they
                // outlive this exchange, unlike a one-shot endpoint's.
                let mut roads = endpoint::local_addrs(ep);
                roads.extend(self.published_relays(ep));
                match self.pair_with(ep, &ticket, roads).await {
                    Ok(name) => ipc::Reply::Paired { name },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceSessionEdit { id, edit } => {
                match crate::face_edits::resident_session(self.clone(), id, edit).await {
                    Ok(()) => ipc::Reply::FaceSessionEdited,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceDeviceEdit { edit } => {
                match crate::face_edits::resident_device(self.clone(), edit).await {
                    Ok(result) => ipc::Reply::FaceDeviceEdited { result },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FacePlaceEdit { edit } => {
                match crate::face_edits::resident_place(self.clone(), edit).await {
                    Ok(()) => ipc::Reply::FacePlaceEdited,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceAccountEdit { edit } => {
                match crate::face_accounts::resident(self.clone(), edit).await {
                    Ok(result) => ipc::Reply::FaceAccountEdited { result },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceAccountList => {
                match crate::face_accounts::list_resident(self.clone()).await {
                    Ok(rows) => ipc::Reply::FaceAccountList { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            // Normal sockets dispatch this as a leased stream above. Internal
            // dispatch still has the same complete owner operation.
            ipc::Op::FaceAgent { .. } => ipc::Reply::Refused {
                why: "Agent request requires a streamed reply".to_owned(),
            },
            ipc::Op::FaceAgentRegistry { .. } => ipc::Reply::Refused {
                why: "registered Agent request requires a streamed reply".to_owned(),
            },
            ipc::Op::FacePlacesRead { .. } => ipc::Reply::Refused {
                why: "place list request requires a streamed reply".to_owned(),
            },
            ipc::Op::FaceChatFiles { .. } => ipc::Reply::Refused {
                why: "Chat files require the complete streamed batch".to_owned(),
            },
            ipc::Op::FaceTakeover { .. } | ipc::Op::FaceIdentityReset { .. } => {
                ipc::Reply::Refused {
                    why: "takeover requires the complete progress reply".to_owned(),
                }
            }
            ipc::Op::FaceMachineLog { id } => {
                match crate::face_machine_log::resident(self.clone(), id).await {
                    Ok(log) => ipc::Reply::FaceMachineLog { log },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceDoctor => ipc::Reply::FaceDoctor {
                checks: crate::doctor::owned(self.clone(), false).await,
                hosts: self.hosts(),
            },
            ipc::Op::FaceDoctorFix { key } => match crate::doctor::remedy(self.clone(), &key).await
            {
                Ok(said) => ipc::Reply::FaceDoctorFixed { said },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceQuotaBoard => match crate::face_quota::resident(self.clone()).await {
                Ok(rows) => ipc::Reply::FaceQuotaBoard { rows },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceTrust { action } => {
                match crate::face_trust::resident(self.clone(), action).await {
                    Ok(answer) => ipc::Reply::FaceTrust { answer },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceNetwork { action } => {
                match crate::face_network::resident(self.clone(), action).await {
                    Ok(answer) => ipc::Reply::FaceNetwork { answer },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceImportCandidates => {
                match crate::face_import::resident_candidates(self.clone()).await {
                    Ok(rows) => ipc::Reply::FaceImportCandidates { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceImportSessions { ids } => {
                match crate::face_import::resident_import(self.clone(), ids).await {
                    Ok(ids) => ipc::Reply::FaceImported { ids },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceTerminalRoute { id } => {
                match crate::face_terminal::resident_route(self.clone(), id).await {
                    Ok(route) => ipc::Reply::FaceTerminalRoute { route },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceTerminalAction { action } => {
                match crate::face_terminal::resident_action(self.clone(), action).await {
                    Ok(value) => ipc::Reply::FaceTerminalAction { value },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceChatRoute { id } => {
                match crate::face_terminal::resident_chat_route(self.clone(), id).await {
                    Ok(route) => ipc::Reply::FaceChatRoute { route },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceSessionClose { id } => match self.close_from_face(ep, id).await {
                Ok(()) => ipc::Reply::FaceSessionClosed,
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceSessions { mode } => {
                match crate::face_reads::resident_sessions(self.clone(), mode).await {
                    Ok(rows) => ipc::Reply::FaceSessions {
                        rows: std::sync::Arc::unwrap_or_clone(rows),
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceSessionsNext { mode, after } => {
                match crate::face_reads::resident_sessions_next(self.clone(), mode, after).await {
                    Ok(update) => ipc::Reply::FaceSessionsNext { update },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceSessionDrafts => match crate::session_drafts::resident_list(self).await {
                Ok(revisions) => ipc::Reply::FaceSessionDrafts { revisions },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceSessionDraftEdit { revision, parents } => {
                match crate::session_drafts::resident_edit(self, revision, parents).await {
                    Ok(revisions) => ipc::Reply::FaceSessionDrafts { revisions },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ConsoleSubmit { request } => {
                match crate::console_submit::resident(self.clone(), request).await {
                    Ok(id) => ipc::Reply::ConsoleSubmitted { id },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceJoin { request } => {
                match crate::face_join::resident(self.clone(), request).await {
                    Ok(value) => ipc::Reply::FaceJoin { value },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FacePlacePinsMigrate => {
                match crate::face_edits::start_place_pin_migration(self.clone()) {
                    Ok(()) => ipc::Reply::FacePlacePinsMigrationStarted,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceCompletion {
                machines,
                sessions,
                home,
            } => match self.completion_rows(machines, sessions, home).await {
                Ok(rows) => ipc::Reply::FaceCompletion {
                    rows: crate::completion::Rows::from_node_rows(rows),
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceDevices => match crate::face_reads::resident_devices(self.clone()).await {
                Ok(rows) => ipc::Reply::FaceDevices { rows },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceJournalReport { minutes } => {
                match crate::face_journal_report::resident(self.clone(), minutes).await {
                    Ok(path) => ipc::Reply::FaceJournalReport { path },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceJournal { machine, minutes } => {
                match crate::face_reads::resident_journal(self.clone(), machine, minutes).await {
                    Ok(rows) => ipc::Reply::FaceJournal { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceUsage => match crate::face_reads::resident_usage(self.clone()).await {
                Ok(view) => ipc::Reply::FaceUsage { view },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceAgents => match crate::face_reads::resident_agents(self.clone()).await {
                Ok(rows) => ipc::Reply::FaceAgents { rows },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FaceChoices { machine } => {
                match crate::face_reads::resident_face_choices(self.clone(), machine).await {
                    Ok(view) => ipc::Reply::FaceChoices { view },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceWorkspaces => {
                match crate::face_places::resident_workspaces(self.clone()).await {
                    Ok(rows) => ipc::Reply::FaceWorkspaces { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceRecents { kind, limit } => match crate::PlaceKind::parse(&kind) {
                Some(kind) => {
                    match crate::face_places::resident_recents(self.clone(), kind, limit).await {
                        Ok(rows) => ipc::Reply::FaceRecents { rows },
                        Err(why) => ipc::Reply::Refused { why },
                    }
                }
                None => ipc::Reply::Refused {
                    why: format!("no such place kind: {kind}"),
                },
            },
            ipc::Op::Hops => ipc::Reply::Hops {
                by_device: self.links_now(),
            },
            ipc::Op::Roads => ipc::Reply::Roads {
                by_device: crate::roads::tally(&self.roads),
            },
            ipc::Op::Wires => ipc::Reply::Wires {
                counts: self.wires.counts_now(),
            },
            ipc::Op::FaceHere { visible } => {
                let was = self.face_here();
                *self.face_seen.lock().unwrap_or_else(|p| p.into_inner()) =
                    visible.then(std::time::Instant::now);
                // A face arriving gets the round it would otherwise wait up
                // to QUIET_PACE for — **past every backoff** (NET-STABLE
                // 第二步): a person looking is the moment a machine left
                // waiting reads 未连接 to somebody, and the restart they
                // would reach for is exactly this round.
                if visible && !was && self.nudge(ep, true) {
                    self.wires
                        .note(None, crate::journal::What::Person { by: "face".into() });
                }
                ipc::Reply::Noted
            }
            ipc::Op::JournalOn {
                machine,
                peer,
                since,
            } => match self.journal_with(ep, &machine, peer, since).await {
                Ok(lines) => ipc::Reply::Journal { lines },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::Visit { machine } => match self.resolve(&machine) {
                Ok((_, home)) => {
                    let id = home.hex();
                    if self.visit_due(&id) {
                        self.wires.note(
                            Some(&id),
                            crate::journal::What::Person { by: "page".into() },
                        );
                        if let Some(n) = self.me() {
                            let e = ep.clone();
                            tokio::spawn(async move { n.visit_now(&e, &id).await });
                        }
                    }
                    ipc::Reply::Noted
                }
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::LetGo { machine } => match self.resolve(&machine) {
                Ok((_, home)) => {
                    self.wires.let_go(&home.hex());
                    ipc::Reply::Wires {
                        counts: self.wires.counts_now(),
                    }
                }
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::Connections => ipc::Reply::Connections {
                view: self.connections_now(ep).await,
            },
            ipc::Op::SyncNow => unreachable!("sync is dispatched before general handoff"),
            ipc::Op::Post { typed, files } => {
                let files: Vec<std::path::PathBuf> =
                    files.into_iter().map(std::path::PathBuf::from).collect();
                match self.post_with(ep, &typed, &files, false).await {
                    Ok(id) => ipc::Reply::Posted { id },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Note { text, files } => {
                let files: Vec<std::path::PathBuf> =
                    files.into_iter().map(std::path::PathBuf::from).collect();
                match self.note_here(&text, &files) {
                    Ok(id) => {
                        self.nudge(ep, true);
                        ipc::Reply::Posted { id }
                    }
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Take { session, action } => {
                match self
                    .take_with(ep, &crate::SessionId(session), &action)
                    .await
                {
                    Ok((moved, landed)) => ipc::Reply::Accepted { moved, landed },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Ls { machine, path } => {
                let read = self.ls_with(ep, &machine, &path);
                let result = match timing {
                    Some(trace) => Box::pin(trace.scope(read)).await,
                    None => read.await,
                };
                match result {
                    Ok((path, entries, truncated)) => ipc::Reply::Dir {
                        path,
                        entries,
                        truncated,
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Pull { machine, path, dir } => {
                match self
                    .pull_path_with(ep, &machine, &path, std::path::Path::new(&dir))
                    .await
                {
                    Ok((moved, dest)) => ipc::Reply::Pulled {
                        moved,
                        dest: dest.display().to_string(),
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::InspectMachineInstallation { machine } => {
                match self.clone().installation_for_owner(machine).await {
                    Ok(installation) => ipc::Reply::MachineInstallation { installation },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::UpgradeMachine { machine, request } => {
                match self.clone().upgrade_for_owner(machine, request).await {
                    Ok(outcome) => ipc::Reply::MachineUpgraded { outcome },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Borrow { machine } => match self.start_borrow(ep, &machine, true).await {
                Ok((id, addr)) => ipc::Reply::Borrowing {
                    session: id.0,
                    addr: addr.to_string(),
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::BorrowUnlisted { machine } => {
                match self.start_borrow(ep, &machine, false).await {
                    Ok((id, addr)) => ipc::Reply::Borrowing {
                        session: id.0,
                        addr: addr.to_string(),
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::DropBorrow { session } => {
                // The answer does not carry whether there was one to
                // drop: see `Op::DropBorrow`.
                self.drop_hosted_borrow(&crate::SessionId(session)).await;
                ipc::Reply::Accepted {
                    moved: 0,
                    landed: Vec::new(),
                }
            }
            ipc::Op::SessionRecovery {
                home,
                id,
                observation,
            } => match self.session_recovery_with(ep, home, &id, observation).await {
                Ok(value) => ipc::Reply::SessionRecovery { value },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::RecoverSession {
                home,
                id,
                expected_run,
                token,
                observation,
            } => match self
                .recover_session_with(ep, home, &id, expected_run.as_deref(), token, observation)
                .await
            {
                Ok(value) => ipc::Reply::RecoverSession { value },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::NewShellRun {
                home,
                id,
                expected_run,
                token,
                cwd,
            } => match self
                .new_shell_run_with(
                    ep,
                    home,
                    &id,
                    expected_run.as_deref(),
                    token,
                    cwd.as_deref(),
                )
                .await
            {
                Ok(value) => ipc::Reply::NewShellRun { value },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::ExecutionOn { machine, action } => {
                match self.execution_with(ep, &machine, action).await {
                    Ok(value) => ipc::Reply::Execution { value },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::OpenLocalTerminal { terminal } => {
                match terminal.start_on(self.clone()).await {
                    Ok(id) => ipc::Reply::OpenedOn { session: id.0 },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::OpenShellOn { machine, start } => {
                match self.open_legacy_shell_on_with(ep, &machine, start).await {
                    Ok(id) => ipc::Reply::OpenedOn { session: id.0 },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::OpenTerminalOn { machine, start } => {
                match self.open_shell_on_with(ep, &machine, start).await {
                    Ok(id) => ipc::Reply::OpenedOn { session: id.0 },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::OpenOn {
                machine,
                kind,
                title,
                cwd,
                cmd,
                cols,
                rows,
                token,
            } => {
                match self
                    .open_on_with(
                        ep,
                        &machine,
                        &kind,
                        &title,
                        &cwd,
                        &cmd,
                        (cols, rows),
                        token.as_deref(),
                    )
                    .await
                {
                    Ok(id) => ipc::Reply::OpenedOn { session: id.0 },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::CloseOn { machine, session } => {
                match self
                    .close_on_with(ep, &machine, &crate::SessionId(session))
                    .await
                {
                    // A close borrows this reply for its "done" — no
                    // bytes and no paths, which is what both empties say.
                    Ok(()) => ipc::Reply::Accepted {
                        moved: 0,
                        landed: Vec::new(),
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ReachOn { machine, session } => {
                match self
                    .reach_on_with(ep, &machine, &crate::SessionId(session))
                    .await
                {
                    Ok((addr, cookie)) => ipc::Reply::Reaching {
                        addr: addr.to_string(),
                        cookie,
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Rejoin { machine, session } => {
                match self
                    .reach_or_why(ep, &machine, &crate::SessionId(session), true)
                    .await
                {
                    Ok((addr, cookie)) => ipc::Reply::Reaching {
                        addr: addr.to_string(),
                        cookie,
                    },
                    Err(Rejoin::Unreached(why)) => ipc::Reply::Unreached { why },
                    Err(Rejoin::Gone(why)) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::OpenAgentOn {
                machine,
                dir,
                title,
                form,
                agent,
                token,
            } => {
                match self
                    .open_agent_on_with(ep, &machine, &dir, &title, &form, &agent, token.as_deref())
                    .await
                {
                    Ok(id) => ipc::Reply::OpenedOn { session: id.0 },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::PlacesOn { machine } => match self.places_on_with(ep, &machine).await {
                Ok(places) => ipc::Reply::Places { places },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::LoadOn {
                machine,
                top,
                by,
                desc,
            } => match self.load_on_with(ep, &machine, top, by, desc).await {
                Ok(load) => ipc::Reply::Load { load },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::TouchedOn { machine, path } => {
                match self.touched_with(ep, &machine, &path).await {
                    Ok(at_ms) => ipc::Reply::Touched { at_ms },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::CheckoutOn { machine, path } => {
                match self.checkout_with(ep, &machine, &path).await {
                    Ok(yes) => ipc::Reply::Checkout { yes },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::RemoveOn { machine, path } => {
                match self.remove_with(ep, &machine, &path).await {
                    Ok(()) => ipc::Reply::Removed,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::WatchBegin { machine, scopes } => {
                match self.watch_begin_with(ep, &machine, scopes) {
                    Ok(opened) => ipc::Reply::WatchOpened { opened },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::WatchWait {
                machine_id,
                id,
                cursor,
                wait_ms,
            } => {
                let result = async {
                    let machine_id = crate::device_id_from_hex(&machine_id)?.hex();
                    self.watches
                        .wait(
                            &machine_id,
                            &id,
                            cursor.as_deref(),
                            Duration::from_millis(u64::from(wait_ms)).min(ipc::WATCH_WAIT),
                        )
                        .await
                }
                .await;
                match result {
                    Ok(batch) => ipc::Reply::WatchChanged { batch },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::WatchLeave { machine_id, id } => {
                let _runtime = self
                    .resident_runtime
                    .get()
                    .map(tokio::runtime::Handle::enter);
                let result = crate::device_id_from_hex(&machine_id)
                    .and_then(|machine| self.watches.leave(&machine.hex(), &id));
                match result {
                    Ok(()) => ipc::Reply::WatchLeft,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::CarryIn { carrier } => match self.carry_hosted(&carrier).await {
                Ok((addr, cookie)) => ipc::Reply::Piping { addr, cookie },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::CarryFor {
                id,
                host,
                port,
                jump,
                identity,
                password,
                passphrase,
            } => {
                let to = crate::satellite::Dest::new(host, jump.as_deref())
                    .on_port(port)
                    .with_password(password)
                    .with_identity(identity.as_deref())
                    .with_passphrase(passphrase);
                match self.carry_for(&id, to).await {
                    Ok(()) => ipc::Reply::Noted,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::PipeOn { machine, target } => {
                match self.pipe_hosted(ep, &machine, &target).await {
                    Ok((addr, cookie)) => ipc::Reply::Piping { addr, cookie },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ReachProbe { host, port } => {
                match self.reach_probe_with(ep, &host, port).await {
                    Ok(view) => ipc::Reply::ReachProbe { view },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceReachProbe { host, port, names } => {
                match Box::pin(crate::face_reach::with_endpoint(
                    self.clone(),
                    ep,
                    &host,
                    port,
                    names,
                ))
                .await
                {
                    Ok(view) => ipc::Reply::FaceReachProbe { view },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceFind { word } => {
                match crate::face_reads::resident_find(self.clone(), word).await {
                    Ok(rows) => ipc::Reply::FaceFind { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceDayStrips { cells } => {
                match crate::face_reads::resident_day_strips(self.clone(), cells).await {
                    Ok(rows) => ipc::Reply::FaceDayStrips { rows },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::StatOn { machine, path } => match self.stat_with(ep, &machine, &path).await {
                Ok((total, at_ms, digest)) => ipc::Reply::Stat {
                    total,
                    at_ms,
                    digest,
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::ReadHead { machine, path } => {
                match self.read_head_with(ep, &machine, &path).await {
                    Ok((total, at_ms, bytes)) => ipc::Reply::Head {
                        total,
                        at_ms,
                        bytes: serde_bytes::ByteBuf::from(bytes),
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::GitStatusOn { machine, root } => {
                match self.git_status_with(ep, &machine, &root).await {
                    Ok(s) => ipc::Reply::GitStatus {
                        branch: s.branch,
                        rows: s.rows,
                        more: s.more,
                        ahead: s.ahead,
                        behind: s.behind,
                        fetched_ms: s.fetched_ms,
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::GitDiffOn { machine, path } => {
                match self.git_diff_with(ep, &machine, &path).await {
                    Ok(d) => ipc::Reply::GitDiff {
                        hunks: d.hunks,
                        more: d.more,
                    },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::WritePathOn {
                machine,
                path,
                was,
                bytes,
            } => {
                match self
                    .write_path_with(ep, &machine, &path, &was, &bytes)
                    .await
                {
                    Ok((at_ms, digest)) => ipc::Reply::Wrote { at_ms, digest },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::CodeHereOn { machine } => match self.code_here_with(ep, &machine).await {
                Ok(e) => ipc::Reply::CodeHere {
                    version: e.version,
                    ready: e.ready,
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::CodeOpenOn { machine, .. } => match self.code_open_with(ep, &machine).await {
                Ok((addr, token)) => ipc::Reply::CodeAt {
                    addr: addr.to_string(),
                    token,
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::FileResource {
                machine,
                anchor,
                resource,
                offset,
                limit,
            } => {
                match self
                    .file_resource_with(ep, &machine, &anchor, &resource, offset, limit)
                    .await
                {
                    Ok(slice) => ipc::Reply::FileResource { slice },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ReadAt {
                machine,
                path,
                offset,
            } => match self.read_at_with(ep, &machine, &path, offset).await {
                Ok((total, at_ms, bytes)) => ipc::Reply::Head {
                    total,
                    at_ms,
                    bytes: serde_bytes::ByteBuf::from(bytes),
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::CodeStopOn { machine, .. } => match self.code_stop_with(ep, &machine).await {
                Ok(()) => ipc::Reply::Accepted {
                    moved: 0,
                    landed: Vec::new(),
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::MkdirOn { machine, path } => {
                match self.mkdir_with(ep, &machine, &path).await {
                    Ok(()) => ipc::Reply::Made,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::TouchOn { machine, path } => {
                match self.touch_with(ep, &machine, &path).await {
                    Ok(()) => ipc::Reply::Made,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::RenameOn { machine, from, to } => {
                match self.rename_with(ep, &machine, &from, &to).await {
                    Ok(()) => ipc::Reply::Renamed,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::RecognitionOn { machine, action } => {
                match self
                    .recognition_owned_with(Some(ep), &machine, action)
                    .await
                {
                    Ok(report) => ipc::Reply::Recognition { report },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::SubscriptionsOn { machine, action } => {
                match self
                    .subscriptions_owned_with(Some(ep), &machine, action)
                    .await
                {
                    Ok(answer) => ipc::Reply::Subscriptions { answer },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::Delegation { machine, action } => {
                match self.delegation_with(ep, &machine, action).await {
                    Ok(answer) => ipc::Reply::Delegation { answer },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::KhorAgent { machine, action } => {
                match self.handle_agent_action(ep, &machine, action).await {
                    Ok(report) => ipc::Reply::KhorAgent { report },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::FaceAcpContextOpen { machine, request } => {
                match Box::pin(self.open_acp_context_from_face(ep, &machine, request)).await {
                    Ok((report, accounts)) => ipc::Reply::FaceAcpContextOpened { report, accounts },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::LaunchOn { machine, target } => {
                match self.launch_with(ep, &machine, &target).await {
                    Ok(()) => ipc::Reply::Launched,
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::SearchOn {
                machine,
                dir,
                query,
            } => match self.search_with(ep, &machine, &dir, &query).await {
                Ok(found) => ipc::Reply::Found { found },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::GitOn { machine, ask } => match self.git_with(ep, &machine, &ask).await {
                Ok(answer) => ipc::Reply::Git { answer },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::HistoryOn { machine, ask } => {
                match self.history_with(ep, &machine, &ask).await {
                    Ok(hits) => ipc::Reply::History { hits },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
            ipc::Op::ActOn {
                machine,
                session,
                action,
            } => match self.act_on_moved(ep, &machine, &session, &action).await {
                Ok(moved) => ipc::Reply::Accepted {
                    moved,
                    landed: Vec::new(),
                },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::PaneHistoryOn {
                machine,
                session,
                since,
            } => match self.pane_history_with(ep, &machine, &session, since).await {
                Ok(history) => ipc::Reply::PaneHistory { history },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::DropOn {
                token,
                from,
                path,
                to,
            } => match self
                .drop_step_with(ep, &token, &from, &path, &to, None)
                .await
            {
                Ok(state) => ipc::Reply::DropFile { state },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::DropInto {
                token,
                from,
                path,
                to,
                dir,
            } => match self
                .drop_step_with(ep, &token, &from, &path, &to, Some(&dir))
                .await
            {
                Ok(state) => ipc::Reply::DropFile { state },
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::DropStop { token, to } => match self.drop_stop_with(ep, &token, &to).await {
                Ok(()) => ipc::Reply::Noted,
                Err(why) => ipc::Reply::Refused { why },
            },
            ipc::Op::AddOn {
                machine,
                token,
                host,
                port,
                jump,
                identity,
                name,
                satellite_only,
            } => {
                let req = Request::AddOverSsh {
                    token,
                    host,
                    port,
                    jump,
                    identity,
                    name,
                    satellite_only,
                };
                match self.add_ask_with(ep, &machine, &req).await {
                    Ok(run) => ipc::Reply::Adding { run },
                    Err(why) => ipc::Reply::Refused { why },
                }
            }
        }
    }

    /// A session started **here** for another machine's
    /// [`Request::Open`] (or `OpenOnce`, which names the id): registered,
    /// its host spawned, and put on the list for every machine.
    async fn open_here(
        &self,
        id: Option<crate::SessionId>,
        kind: String,
        title: String,
        cwd: String,
        cmd: Vec<String>,
        (cols, rows): (u16, u16),
    ) -> Result<crate::SessionId, String> {
        // A phone hosts nothing (docs/IOS.md); an asker that read its row
        // already refused, this is for one that did not.
        self.refuse_unless_hosting()?;
        // Defaults are resolved **here**, on the machine that will run
        // it: the asker's home and the asker's `$SHELL` are answers to a
        // question about the wrong computer. **`~` too** (2026-09-06, the
        // wizard's shell kind sends the directory a person typed): it
        // names this machine's home, which only this machine knows —
        // `start_session` keeps the same rule for agents.
        let home = std::env::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"));
        let cwd = match cwd.trim() {
            "" | "~" => home,
            d if d.starts_with("~/") => home.join(&d[2..]),
            d => std::path::PathBuf::from(d),
        };
        let cmd = if cmd.is_empty() {
            crate::shell_start::command(&crate::shell_start::default_shell())
        } else {
            cmd
        };
        // Off the reactor for the reason every registry write is (the
        // `Ls` arm's note): these homes can be on a network mount, and
        // this one forks a process too.
        let live = self.live.clone();
        let category = Self::category_of_started(&kind);
        let id = tokio::task::spawn_blocking(move || {
            let id = match id {
                Some(id) => id,
                None => crate::SessionId(format!("{kind}/{}", crate::link::fresh_leaf()?)),
            };
            live.register(&id, &kind, &title, None, category)?;
            live.learn_place(&id, &cwd)?;
            let dir = live
                .dir_of(&id)
                .ok_or_else(|| msg::not_a_session_id(&id.0))?;
            crate::host::spawn_host_at(&cwd, &dir, &id, &cmd, (cols, rows))?;
            Ok::<_, String>(id)
        })
        .await
        .map_err(|e| e.to_string())??;
        // Opened here for another machine, and on the list for all of
        // them (`khor_sync::roster`).
        self.roster_new(&id)?;
        Ok(id)
    }

    /// Asks `channel` to open a session, **at most once when `once`
    /// carries a token** (`crate::once`): then the ask is
    /// [`Request::OpenOnce`]-shaped, and because a second ask cannot
    /// make a second session it counts as a reading
    /// (`Request::is_reading`) — a wire that died under it is asked again
    /// on a fresh one inside the same wait, the case it exists for. A
    /// khor that predates the new words refuses them by name; that one is
    /// asked the old way.
    async fn ask_open(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        plain: Request,
        once: Option<(&str, Request)>,
    ) -> Result<crate::SessionId, String> {
        let asked = std::time::Instant::now();
        let answer = match once {
            Some((variant, req)) => match self.ask(ep, channel, &req).await? {
                Response::Refused { why }
                    if why.starts_with(&msg::cant_decode_frame(format!(
                        "unknown variant `{variant}`, expected"
                    ))) =>
                {
                    self.ask(ep, channel, &plain).await?
                }
                other => other,
            },
            None => self.ask(ep, channel, &plain).await?,
        };
        match answer {
            Response::Opened { session } => {
                // Inside the face's own wait (`ipc::DEADLINE_FAR`, as
                // `ask_on`'s redial): an open that was slow to answer is
                // not turned into one that timed out.
                let left =
                    (ipc::DEADLINE_FAR - Duration::from_secs(3)).saturating_sub(asked.elapsed());
                let id = crate::SessionId(session);
                self.list_what_opened(ep, channel, &id, LISTED_WITHIN.min(left))
                    .await;
                Ok(id)
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// **The row a far open made, on this machine's list before the open
    /// answers** (2026-10-14, the owner's iPhone): the two things this
    /// machine's list needs for it, got here and now, waited for up to
    /// `within` ([`LISTED_WITHIN`] when the open was quick).
    ///
    /// The face that asked draws the new tab from its own list
    /// (`App.tsx` `waitingFor`), and the row is the far machine's. Until
    /// now both halves came over the pump's next round with that machine:
    /// 5 s on a clean loopback (`tests/open_from_phone.rs`, red before
    /// this), and on a phone whose wires come and go every few minutes,
    /// whatever round next got through — 新建 on MacLab spun while MacLab
    /// had opened every shell it was asked for.
    ///
    /// - **The roster entry** (`khor_sync::roster`): a shell is listed only
    ///   once it is on the roster. The owner has written `new`. Write it
    ///   here too when the owner still reports the row. A replayed receipt
    ///   can name a Shell that the user has since closed.
    /// - **Its row**: that machine's report (`Request::Sessions`), asked
    ///   on the wire that just answered and kept as a round keeps it. One
    ///   reading, not a round: a round already running with that machine
    ///   is joined, not hurried, and a document that will not sync this
    ///   time fails a round before the readings matter.
    ///
    /// Neither is the answer: the session exists either way, and the id is
    /// answered whatever happened here; the next round brings both.
    async fn list_what_opened(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        id: &crate::SessionId,
        within: Duration,
    ) {
        let Some(d) = self
            .devices_loaded()
            .ok()
            .and_then(|l| l.doc.by_name(channel))
        else {
            return;
        };
        self.list_what_opened_on(ep, &d, id, within).await;
    }

    /// Populate the row from the exact device that authenticated the open.
    /// Stable home IDs must not be translated back through visible labels.
    async fn list_what_opened_on(
        &self,
        ep: &iroh::Endpoint,
        device: &DeviceInfo,
        id: &crate::SessionId,
        within: Duration,
    ) {
        if let Ok(Ok(Response::SessionRows { rows })) =
            tokio::time::timeout(within, self.ask_on(ep, device, &Request::Sessions)).await
        {
            if rows.iter().any(|row| &row.id == id) {
                let _ = self.roster_new(id);
            }
            let _ = self.cache_peer_rows(&device.id, &device.name, &rows);
        }
    }

    /// Opens a session on another machine (docs/KHOR.md 发起). The row
    /// is **that machine's**: it forks the process, it writes the
    /// registry entry, and the id that comes back is the id every face
    /// in the network will call it by. Asking this machine to open on
    /// itself is not an error — the sessions landing lists every
    /// machine, this one included — and then nothing touches the wire.
    // Eight arguments because eight things describe the session being
    // opened on the far machine. Bundling them into a struct would
    // reshape this call path for a lint's sake.
    #[allow(clippy::too_many_arguments)]
    async fn open_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        kind: &str,
        title: &str,
        cwd: &str,
        cmd: &[String],
        size: (u16, u16),
        once: Option<&str>,
    ) -> Result<crate::SessionId, String> {
        let (channel, home) = self.resolve(machine)?;
        // A satellite's terminal is a host on its **sponsor** running
        // ssh (附属机器批): the host's persistence lives on the sponsor
        // as ever, and the WORK's persistence is borrowed from the
        // satellite's own tmux where it has one (`new-session -A`: the
        // connection can die and the next open walks back into the
        // same session — docs/SESSION.md 例外墓碑). Without tmux the
        // shell is as mortal as its connection, and the row says so by
        // ending when it ends — never dressed as more durable than it
        // is. An explicit command is run bare either way: the person
        // named what to run, and wrapping it would run something else.
        if let Some(sat) = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .filter(|d| d.sponsor.is_some())
        {
            let sponsor_id = sat.sponsor.clone().expect("filtered on sponsor");
            let host =
                crate::satellite::Dest::of(&sat).ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
            let sponsor_name = self
                .devices_loaded()?
                .doc
                .get(&sponsor_id)
                .map(|d| d.name)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            let mut ssh_cmd = crate::satellite::ssh_argv(&host);
            if !cmd.is_empty() {
                ssh_cmd.extend(cmd.iter().cloned());
            } else {
                // The tmux decision is made ON the satellite, at open
                // time, inside the same connection — the adoption probe
                // (`sat_tmux`) is display only (领队裁: cache, never
                // gate). A satellite that grew a tmux since adoption
                // gets its persistence on the next open, no re-adopt;
                // one that lost it falls back to a plain login shell
                // instead of a broken command. One ssh either way.
                ssh_cmd.push(
                    "command -v tmux >/dev/null 2>&1 && exec tmux new-session -A -s khor || exec \"$SHELL\" -l"
                        .to_owned(),
                );
            }
            let title = if title.is_empty() {
                channel.clone()
            } else {
                title.to_owned()
            };
            // The sponsor is an ordinary machine and the command is
            // ordinary ssh: one recursion, zero new protocol.
            return Box::pin(self.open_on_with(
                ep,
                &sponsor_name,
                kind,
                &title,
                "",
                &ssh_cmd,
                size,
                once,
            ))
            .await;
        }
        if home == self.device() {
            let cwd = if cwd.is_empty() {
                std::env::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/"))
            } else {
                std::path::PathBuf::from(cwd)
            };
            let cmd = if cmd.is_empty() {
                crate::shell_start::command(&crate::shell_start::default_shell())
            } else {
                cmd.to_vec()
            };
            return self.open_persistent_at(&cwd, kind, title, &cmd, size);
        }
        let req = Request::Open {
            kind: kind.to_owned(),
            title: title.to_owned(),
            cwd: cwd.to_owned(),
            cmd: cmd.to_vec(),
            cols: size.0,
            rows: size.1,
        };
        let once = once.map(|token| {
            (
                "OpenOnce",
                Request::OpenOnce {
                    token: token.to_owned(),
                    kind: kind.to_owned(),
                    title: title.to_owned(),
                    cwd: cwd.to_owned(),
                    cmd: cmd.to_vec(),
                    cols: size.0,
                    rows: size.1,
                },
            )
        });
        self.ask_open(ep, &channel, req, once).await
    }

    /// A local address that pipes to another machine's session host, and
    /// the cookie that host's handshake wants — so the ordinary attach
    /// client can speak to a terminal on another computer without
    /// knowing there is a network under it.
    ///
    /// Active attachments share one pipe per session. After the last physical
    /// connection ends a new reach binds a fresh port. The far session's own
    /// id remains the key, because that is what both ends call it.
    async fn reach_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(std::net::SocketAddr, String), String> {
        self.reach_or_why(ep, machine, session, false)
            .await
            .map_err(|e| match e {
                Rejoin::Unreached(why) | Rejoin::Gone(why) => why,
            })
    }

    /// Use the resident's current pipe for an initial paired attachment.
    pub async fn reach_resident(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(std::net::SocketAddr, String), Rejoin> {
        self.reach_from_resident(machine, session, false).await
    }

    /// Rejoin a paired session from a face running inside this resident.
    pub async fn rejoin_resident(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(std::net::SocketAddr, String), Rejoin> {
        self.reach_from_resident(machine, session, true).await
    }

    async fn reach_from_resident(
        &self,
        machine: &str,
        session: &crate::SessionId,
        rejoin: bool,
    ) -> Result<(std::net::SocketAddr, String), Rejoin> {
        crate::session_content::refuse_control(session).map_err(Rejoin::Gone)?;
        let ep = self.resident_endpoint().map_err(Rejoin::Unreached)?;
        let budget = ipc::DEADLINE_FAR;
        let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + budget))
            .expect("a rejoin supplies its deadline");
        let op = if rejoin { "Rejoin" } else { "Reach" };
        let node = self
            .me()
            .ok_or_else(|| Rejoin::Gone(msg::reach_needs_serve().into()))?;
        let owner = crate::face_io::Owner::node(node.clone()).map_err(Rejoin::Gone)?;
        let runtime = owner.runtime();
        let (machine, session) = (machine.to_owned(), session.clone());
        let mut request = crate::reached::Request(runtime.spawn(Box::pin(async move {
            owner.check().map_err(Rejoin::Gone)?;
            let _owner = owner;
            // One original absolute budget includes queueing. In particular,
            // bind and proxy creation cannot land on a face's foreign reactor.
            crate::deadline::scope(
                by,
                Box::pin(node.reach_or_why(&ep, &machine, &session, rejoin)),
            )
            .await
        })));
        crate::deadline::wait(Some(by), &mut request.0)
            .await
            .map_err(|_| Rejoin::Unreached(msg::serve_op_timed_out(op, budget.as_secs())))?
            .map_err(|error| Rejoin::Unreached(error.to_string()))?
    }

    pub(crate) fn resident_endpoint(&self) -> Result<std::sync::Arc<iroh::Endpoint>, String> {
        self.current_ears()
            .filter(|endpoint| !endpoint.is_closed())
            .ok_or_else(|| msg::reach_needs_serve().into())
    }

    /// [`Self::reach_on_with`], saying which of two things a failure
    /// was ([`Rejoin`]): **the far machine was not reached**, or **it
    /// was, and the session is not there to attach to**. Only the first
    /// is worth asking again.
    ///
    /// `again`: the face asking is one whose pipe just ended, so the pipe
    /// held for this session is not handed back even when its listener
    /// still runs — the connection under it is what ended. Any other
    /// face on that pipe ended with it and asks again the same way.
    async fn reach_or_why(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &crate::SessionId,
        again: bool,
    ) -> Result<(std::net::SocketAddr, String), Rejoin> {
        let (channel, home) = self.resolve(machine).map_err(Rejoin::Gone)?;
        if home == self.device() {
            // This machine's own row: the same answer a far asker gets
            // (`LiveKind::terminal_address`) — and none on a machine
            // that hosts nothing, which has no host file to read.
            self.refuse_unless_hosting().map_err(Rejoin::Gone)?;
            let (live, bridging) = (self.live.clone(), session.clone());
            let hf = tokio::task::spawn_blocking(move || live.terminal_address(&bridging))
                .await
                .map_err(|e| Rejoin::Gone(e.to_string()))?
                .map_err(Rejoin::Gone)?;
            let addr: std::net::SocketAddr = ([127, 0, 0, 1], hf.port).into();
            return Ok((addr, hf.cookie));
        }
        // `ask`, in its two halves: a dial that fails, or a request that
        // never comes back, is the far machine not reached; an answer
        // that refuses is the far machine speaking.
        let _change = self.reaches.change(session).await;
        let d = self
            .devices_loaded()
            .map_err(Rejoin::Gone)?
            .doc
            .by_name(&channel)
            .ok_or_else(|| Rejoin::Gone(msg::machine_left_table(&channel)))?;
        // **A face asking again starts on fresh wires** where the held ones
        // have gone quiet: its pipe just ended, or a person pressed reload
        // because the screen stopped moving — either way a wire that missed
        // a keepalive is the likely cause, and the new attachment should not
        // spend the ack wait finding that out.
        if again {
            self.wires.retire_if_quiet(&d.id, wires::Proto::Main);
            self.wires.retire_if_quiet(&d.id, wires::Proto::Tunnel);
        }
        let answer = self
            .ask_on(
                ep,
                &d,
                &Request::Reach {
                    session: session.0.clone(),
                },
            )
            .await
            .map_err(Rejoin::Unreached)?;
        let (port, cookie) = match answer {
            Response::Reached { port, cookie } => (port, cookie),
            Response::Refused { why } => return Err(Rejoin::Gone(why)),
            other => {
                return Err(Rejoin::Gone(msg::peer_non_answer(format_args!(
                    "{other:?}"
                ))));
            }
        };
        {
            let mut held = self.reaches.pipes.lock().await;
            match held.get_mut(session) {
                // Same live pipe, same far port: reuse it. One session,
                // one local port, however many faces attach.
                Some(pipe) if !again && pipe.running() && pipe.far == port => {
                    return Ok((pipe.addr, cookie));
                }
                // Either the pipe is gone or it points somewhere that no
                // longer exists. Its listener has to go with it — a
                // stale one would keep answering on a port this call is
                // about to hand out a replacement for.
                Some(pipe) => {
                    pipe.close().await;
                    held.remove(session);
                }
                None => {}
            }
        }
        let borrow = self
            .tunnel_on(ep, machine)
            .await
            .map_err(Rejoin::Unreached)?;
        let physical = if self.resident_runtime.get().is_some() {
            Some(std::sync::Arc::new(
                crate::khor_agent::runtime::enter(self.root(), &self.agent_generation)
                    .map_err(Rejoin::Unreached)?,
            ))
        } else {
            None
        };
        // Subscribe before checking publication admission, so a cancelled serve
        // cannot be missed between the check and the task's first poll.
        let mut ended = self.reaches.stopped();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| Rejoin::Unreached(e.to_string()))?;
        let addr = listener
            .local_addr()
            .map_err(|e| Rejoin::Unreached(e.to_string()))?;
        let target = format!("127.0.0.1:{port}");
        let mut held = self.reaches.pipes.lock().await;
        if ep.is_closed() || (physical.is_some() && !self.reaches.accepting()) {
            return Err(Rejoin::Unreached(msg::reach_needs_serve().into()));
        }
        // No await between spawning and registering the task: cancellation
        // cannot lose a listener before the serve owns its stop and join.
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let session_pipe =
            crate::tunnel::Session::new(std::sync::Arc::new(borrow), listener, target, physical);
        let task = tokio::spawn(async move {
            let _ = crate::tunnel::serve_session_until(session_pipe, async {
                tokio::select! {
                    _ = stopped => {},
                    _ = ended.changed() => {},
                }
            })
            .await;
        });
        held.insert(
            session.clone(),
            crate::reached::Pipe {
                addr,
                far: port,
                stop: Some(stop),
                task: Some(task),
            },
        );
        Ok((addr, cookie))
    }

    /// **The wire to a machine for `proto`**: the one held, or one
    /// dialled now and held from here on (`crate::wires` has the
    /// lifecycle). Dials to one machine are one at a time — a second
    /// asker waits for the first dial instead of racing it — and an asker
    /// for another machine never waits on this one at all.
    ///
    /// 按机器暂停 (SHELL.md 第五轮 第 3 条) reaches a wire that was
    /// already held too: a pause that only stopped *new* dials would keep
    /// talking to the machine on the old one.
    pub(crate) async fn line_to(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        proto: wires::Proto,
    ) -> Result<Line, DialFailure> {
        self.line_to_by(ep, d, proto, None).await
    }

    /// [`Node::line_to`], a dial it has to make finished `by` then — what
    /// a caller with a deadline of its own passes, so the dial's time out
    /// is said in the dial's words before the caller's deadline says
    /// something vaguer (`Node::ask_on`).
    pub(crate) async fn line_to_by(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        proto: wires::Proto,
        by: Option<std::time::Instant>,
    ) -> Result<Line, DialFailure> {
        self.line_to_inner(ep, d, proto, by, true).await
    }

    /// [`Node::line_to_by`]; `may_hop` false for the wires a hop itself
    /// rides (`crate::hop`), so a hop never asks for another.
    pub(crate) async fn line_to_inner(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        proto: wires::Proto,
        by: Option<std::time::Instant>,
        may_hop: bool,
    ) -> Result<Line, DialFailure> {
        let by = crate::deadline::earlier(by.map(tokio::time::Instant::from_std));
        if crate::deadline::expired(by) {
            return Err(DialFailure::CallerExpired);
        }
        if crate::pause::peer_on(self.root(), &d.id) {
            self.wires.retire_peer(&d.id, wires::Retired::Paused);
            return Err(DialFailure::Refused(msg::peer_paused_refusal().to_owned()));
        }
        // **Paused sends nothing either** (「不收不发」, net-dial B2): no
        // dial, and a wire still held is let go — not a failure, so no
        // backoff; `khor resume` and the next round ask again.
        if self.paused() {
            self.wires.retire_peer(&d.id, wires::Retired::Paused);
            return Err(DialFailure::Refused(msg::paused_no_dial().to_owned()));
        }
        // **Resting is quiet both ways** (net-r): a phone in the
        // background refuses the dials to it, so it makes none either. The
        // face's last polls and a far terminal's rejoin used to dial out in
        // the seconds before iOS froze it (MacLab's journal, 2026-10-09
        // 19:43:12): the far machine heard it come in, dialled back, was
        // refused and backed off, and the wire the phone had just made was
        // left to freeze half-open. Not a failure, so no backoff: the
        // resume's round and its kick ask again.
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(DialFailure::Refused(msg::resting_no_dial().to_owned()));
        }
        let line = |conn| Line {
            id: d.id.clone(),
            name: d.name.clone(),
            proto,
            conn,
        };
        if let Some(conn) = self.wires.live(&d.id, proto) {
            return Ok(line(conn));
        }
        let waited = std::time::Instant::now();
        let lock = self.wires.dial_lock(&d.id, proto);
        directory_timing::mark(DirectoryStage::DialLockWaiting);
        let mut one = crate::deadline::wait(by, lock.lock())
            .await
            .map_err(|_| DialFailure::CallerExpired)?;
        directory_timing::mark(DirectoryStage::DialLockAcquired);
        // A ready lock must not win after the caller's clock has run out.
        // Expiring a waiter neither changes the owner's result nor says
        // anything about the peer's reachability.
        if crate::deadline::expired(by) {
            return Err(DialFailure::CallerExpired);
        }
        if let Some(conn) = self.wires.live(&d.id, proto) {
            return Ok(line(conn));
        }
        // **The dial this one waited for failed: that is its answer too**
        // (net-dial). A round and a person's ask meeting on one dead
        // machine used to dial it one after the other — a whole second
        // dial right after the first had just said no.
        if let Some((at, failed, contact)) = one.as_ref()
            && *at >= waited
            && contact.is_current_for(failed, self.wires.dial_contact(&d.id, proto))
        {
            return Err(failed.clone());
        }
        let contact = self.wires.dial_contact(&d.id, proto);
        // Prepare a peer hop beside the ordinary dial. Keep the future
        // and finite usage lease through adoption, so dropping a losing
        // preparation cannot withdraw the winner's carried stream.
        let _using = self.wires.pending_dial(&d.id);
        let mut hop = self.hop_ahead(ep, d);
        let preparation: Option<HopPreparation<'_>> =
            if may_hop { Some(hop.as_mut()) } else { None };
        directory_timing::mark(DirectoryStage::HandshakeStarted);
        let outcome = if may_hop {
            self.dial_preparing(
                ep,
                &d.id,
                &d.addrs,
                proto.alpn(),
                by,
                DIAL_MOST,
                preparation,
            )
            .await
        } else {
            self.dial(ep, &d.id, &d.addrs, proto.alpn(), by, DIAL_MOST)
                .await
        };
        match outcome {
            // Gone to the background while it dialled (net-dial B6): the
            // suspension let every wire go and this one is not taken up.
            Ok(conn) if self.resting.load(std::sync::atomic::Ordering::Relaxed) => {
                conn.close(0u32.into(), b"suspended");
                Err(DialFailure::Refused(msg::resting_no_dial().to_owned()))
            }
            Ok(conn) => {
                self.wires.adopt(&d.id, proto, conn.clone());
                Ok(line(conn))
            }
            Err(e) => {
                #[cfg(test)]
                if matches!(e, DialFailure::Asleep(_)) {
                    self.wires.hold_asleep_dial_for_test().await;
                }
                let failure = match &e {
                    DialFailure::CallerExpired => return Err(e),
                    DialFailure::Asleep(_) => None,
                    DialFailure::TimedOut => Some(msg::machine_unreachable_timeout(&d.name)),
                    DialFailure::Refused(why) | DialFailure::Transport(why) => {
                        Some(msg::cant_reach_named(&d.name, why))
                    }
                };
                *one = Some((std::time::Instant::now(), e.clone(), contact));
                // A middle's dial for another machine is that machine's
                // miss, not this one's (net-dial B3, `journal::By::Onward`).
                // A machine that refused is resting, not down: left alone
                // until it dials back (net-dial B4).
                if let Some(words) = failure {
                    if crate::journal::by_now() != crate::journal::By::Onward {
                        self.wires
                            .failed_if_unchanged(&d.id, proto, words, contact.protocol);
                    }
                } else {
                    self.wires.asleep_if_unchanged(&d.id, contact.presence);
                }
                Err(e)
            }
        }
    }

    /// A look at the wires this node is holding — for tests and for
    /// whatever diagnostic verb wants it later. Taken **before** `serve`
    /// consumes the node: the registry is shared, so a watch made here
    /// still sees what the serve does with it.
    pub fn wire_watch(&self) -> crate::WireWatch {
        let names = self
            .devices()
            .unwrap_or_default()
            .into_iter()
            .map(|d| (d.id, d.name))
            .collect();
        crate::WireWatch::of(&self.wires, names)
    }

    /// One request on a held wire, watched for life (`exchange`): what
    /// it hears keeps the wire's liveness, and a wire that never
    /// answered is retired — **also when the caller stops waiting
    /// first** (an ipc deadline cancelling the op; `RetireUnheard`).
    /// That second half is audit/net.md F7: a cancelled ask used to
    /// skip the retirement, so a dead wire was handed out again for
    /// 100 s of 29.5 s hangs.
    pub(crate) async fn exchange_on(&self, line: &Line, req: &Request) -> Result<Response, Miss> {
        self.exchange_on_inner(line, req, None, crate::deadline::current(), None)
            .await
    }

    async fn exchange_doc_on(
        &self,
        line: &Line,
        req: &Request,
        attempt: &mut DocAttempt,
    ) -> Result<Response, Miss> {
        self.exchange_on_inner(line, req, Some(attempt), crate::deadline::current(), None)
            .await
    }

    async fn exchange_on_inner(
        &self,
        line: &Line,
        req: &Request,
        attempt: Option<&mut DocAttempt>,
        by: Option<tokio::time::Instant>,
        stalled: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> Result<Response, Miss> {
        let budget = wires::budget_for(req.budget(), &line.conn);
        let queued = tokio::time::Instant::now();
        let by = crate::deadline::earlier(by);
        // The held wire is shared by background and interactive work.
        // Dedicated file-transfer wires have their own credit and capacity.
        let shared = self
            .wires
            .live(&line.id, line.proto)
            .is_some_and(|active| active.stable_id() == line.conn.stable_id());
        let _permit = if shared {
            let end = queued + budget;
            let admit_by = by.map_or(end, |by| by.min(end));
            let gate = self.wires.request_slots(&line.id, request_class(req));
            let admit = async {
                tokio::select! {
                    biased;
                    error = line.conn.closed() => Err(Miss::Unreached(msg::cant_reach_named(
                        &line.name, msg::cant_open_stream(error),
                    ))),
                    permit = gate.acquire_owned() => {
                        Ok(permit.expect("the node does not close its request semaphore"))
                    }
                }
            };
            Some(
                crate::deadline::wait(Some(admit_by), admit)
                    .await
                    .map_err(|_| Miss::CallerExpired)??,
            )
        } else {
            None
        };
        let budget = budget.saturating_sub(queued.elapsed());
        if budget.is_zero() {
            return Err(Miss::CallerExpired);
        }
        // Time spent in the local queue says nothing about the peer's wire.
        let mut guard = RetireUnheard::new(&self.wires, line);
        let endpoint = self.ears.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let out = crate::deadline::wait(
            by,
            exchange_inner(
                &line.conn,
                &line.name,
                req,
                budget,
                attempt,
                Some(&guard),
                endpoint.as_deref().map(|ep| (ep, self)),
                stalled,
            ),
        )
        .await
        .map_err(|_| Miss::CallerExpired)?;
        guard.disarm();
        match &out {
            Ok(_) => self.wires.heard(&line.id, line.proto, &line.conn),
            Err(Miss::Unreached(_)) => {
                let why = if let Some(end) = line.conn.close_reason() {
                    if wires::resting_close(&end) {
                        wires::Retired::Asleep
                    } else {
                        wires::Retired::Closed
                    }
                } else {
                    wires::Retired::Unanswered
                };
                self.wires.retire(&line.id, line.proto, &line.conn, why);
            }
            Err(Miss::Late(_)) => {
                self.wires
                    .counts
                    .answers_late
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            Err(Miss::Garbled(_) | Miss::CallerExpired) => {}
        }
        out
    }

    /// **One request to a machine, on the wire held to it.**
    ///
    /// A reading whose wire turns out dead is asked once more on a fresh
    /// one, so a machine that restarted under a held wire costs the
    /// person one [`crate::wires::ACK_WITHIN`], not an error. Anything
    /// else is not asked twice: `Open` on a fresh wire after a death
    /// could be a second session on a machine that may well have started
    /// the first ([`Request::is_reading`]).
    pub(crate) async fn ask_on(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
    ) -> Result<Response, String> {
        // A resident op has already chosen its deadline. Standalone work
        // reserves the existing stage limits around the request's own work,
        // including the maximum road allowance, rather than inventing an IPC op.
        let by = crate::deadline::current().unwrap_or_else(|| {
            let budget = req
                .budget()
                .saturating_add(DIAL_MOST)
                .saturating_add(crate::hop::HOP_WITHIN)
                .saturating_add(wires::RTT_BUDGET_MOST);
            tokio::time::Instant::now() + budget
        });
        crate::deadline::scope(by, self.ask_on_within(ep, d, req, by)).await
    }

    async fn ask_on_within(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        by: tokio::time::Instant,
    ) -> Result<Response, String> {
        match self.ask_early(ep, d, req, Some(by.into_std())).await {
            Early::Answered(resp) => return Ok(resp),
            Early::Failed(e) => return Err(unreached_words(&d.name, e)),
            Early::NotTaken => {}
        }
        let line = self
            .line_to_by(ep, d, wires::Proto::Main, Some(by.into_std()))
            .await
            .map_err(|e| unreached_words(&d.name, e))?;
        self.ask_on_line_within(ep, d, req, &line, by).await
    }

    /// The existing exchange and at-most-one read retry, with its original by.
    /// A transfer-owned Main uses this without replacing the cached Main.
    async fn ask_on_line_within(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        line: &Line,
        by: tokio::time::Instant,
    ) -> Result<Response, String> {
        directory_timing::mark(DirectoryStage::ConnectionReady);
        let watch_stall = matches!(req, Request::Ls { .. } | Request::SatLs { .. })
            && matches!(
                crate::journal::by_now(),
                crate::journal::By::Ask | crate::journal::By::Forced
            )
            && line
                .conn
                .paths()
                .iter()
                .any(|p| p.is_selected() && p.is_relay());
        let outcome = if watch_stall {
            Box::pin(self.exchange_directory_with_backup(ep, d, req, line, by)).await
        } else {
            self.exchange_on_inner(line, req, None, Some(by), None)
                .await
        };
        match outcome {
            Err(Miss::Unreached(_)) if req.is_reading() => {
                if crate::deadline::expired(Some(by)) {
                    return Err(unreached_words(&d.name, DialFailure::CallerExpired));
                }
                directory_timing::mark(DirectoryStage::StreamRetry);
                self.wires
                    .counts
                    .reads_retried
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let line = self
                    .line_to_by(ep, d, wires::Proto::Main, Some(by.into_std()))
                    .await
                    .map_err(|e| unreached_words(&d.name, e))?;
                self.exchange_on_inner(&line, req, None, Some(by), None)
                    .await
                    .map_err(Miss::words)
            }
            other => other.map_err(Miss::words),
        }
    }

    /// Keep both waiting futures out of the normal request's inline state.
    async fn exchange_directory_with_backup(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        line: &Line,
        by: tokio::time::Instant,
    ) -> Result<Response, Miss> {
        let (stalled, notice) = tokio::sync::oneshot::channel();
        let mut original =
            Box::pin(self.exchange_on_inner(line, req, None, Some(by), Some(stalled)));
        tokio::select! {
            biased;
            result = &mut original => result,
            Ok(()) = notice => {
                directory_timing::mark(DirectoryStage::BackupStarted);
                let mut alternate = Box::pin(self.read_directory_on_direct_backup(ep, d, req, by));
                tokio::select! {
                    biased;
                    result = &mut original => match result {
                        Ok(_) => result,
                        Err(_) => alternate.await.map_or(result, Ok),
                    },
                    result = &mut alternate => match result {
                        Some(reply) => Ok(reply),
                        None => original.await,
                    },
                }
            }
        }
    }

    /// A second handshake on a known IP uses the resident endpoint's identity
    /// and sockets, but has its own initial route. Keep the old wire available
    /// to every other request. Only a directory reply wins the race.
    async fn read_directory_on_direct_backup(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        by: tokio::time::Instant,
    ) -> Option<Response> {
        let addr = self.dial_addr(&d.id, &d.addrs, &[]).ok()?;
        let first = *addr.ip_addrs().next()?;
        let second = addr
            .ip_addrs()
            .find(|ip| ip.is_ipv4() != first.is_ipv4())
            .or_else(|| addr.ip_addrs().nth(1))
            .copied();
        let _recovery = self.wires.begin_directory_recovery(addr.id)?;
        self.wires
            .counts
            .reads_retried
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        for ip in std::iter::once(first).chain(second) {
            self.transfer_admission(d).ok()?;
            if crate::deadline::expired(Some(by)) {
                return None;
            }
            let dial_by = by.min(tokio::time::Instant::now() + Duration::from_millis(1_250));
            let options = iroh::endpoint::ConnectOptions::new().with_initial_ip_addr(ip);
            let dial = async {
                ep.connect_with_opts(addr.clone(), ALPN, options)
                    .await
                    .ok()?
                    .await
                    .ok()
            };
            khor_net::carry::observe_lifecycle(
                addr.id,
                "directory_backup_dial",
                || serde_json::json!({"family": if ip.is_ipv4() { "ipv4" } else { "ipv6" }}),
            );
            let Ok(Some(conn)) = crate::deadline::wait(Some(dial_by), dial).await else {
                continue;
            };
            self.wires.transferring(&conn);
            self.transfer_admission(d).ok()?;
            let budget = wires::budget_for(req.budget(), &conn);
            let reply = crate::deadline::wait(
                Some(by),
                exchange_inner(&conn, &d.name, req, budget, None, None, None, None),
            )
            .await
            .ok()?
            .ok()?;
            if matches!(reply, Response::Dir { .. }) {
                directory_timing::mark(DirectoryStage::BackupReplied);
                khor_net::carry::observe_lifecycle(
                    addr.id,
                    "directory_backup_replied",
                    || serde_json::json!({"wire": conn.stable_id()}),
                );
                return Some(reply);
            }
            return None;
        }
        None
    }

    fn pull_peer(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
    ) -> Option<std::sync::Arc<pull_pool::Peer>> {
        let ears = self.ears.lock().unwrap_or_else(|p| p.into_inner());
        let owner = ears.as_ref()?;
        if !std::ptr::eq(owner.as_ref(), ep) || ep.is_closed() {
            return None;
        }
        Some(self.wires.pulls.peer(owner, &d.id))
    }

    async fn pooled_transfer(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        peer: &std::sync::Arc<pull_pool::Peer>,
    ) -> Result<std::sync::Arc<pull_pool::Lease>, PreparationFailure> {
        self.transfer_admission(d)?;
        let lease = peer
            .prepare(|most| self.transfer_line_within(ep, d, most))
            .await?;
        self.transfer_admission(d)?;
        let ears = self.ears.lock().unwrap_or_else(|p| p.into_inner());
        if !ears
            .as_ref()
            .is_some_and(|owner| std::ptr::eq(owner.as_ref(), ep))
        {
            return Err(PreparationFailure::Stop("connection changed".into()));
        }
        Ok(lease)
    }

    fn transfer_admission(&self, d: &DeviceInfo) -> Result<(), PreparationFailure> {
        if self.paused() || crate::pause::peer_on(self.root(), &d.id) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::paused_no_dial().to_owned()),
            )));
        }
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::resting_no_dial().to_owned()),
            )));
        }
        Ok(())
    }

    /// One experimental Main; its owner never replaces the cached Main.
    #[cfg(test)]
    async fn transfer_line_for(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
    ) -> Result<TransferLine, PreparationFailure> {
        self.transfer_line_within(ep, d, DIAL_MOST).await
    }

    async fn transfer_line_within(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        most: Duration,
    ) -> Result<TransferLine, PreparationFailure> {
        if self.paused() || crate::pause::peer_on(self.root(), &d.id) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::paused_no_dial().to_owned()),
            )));
        }
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::resting_no_dial().to_owned()),
            )));
        }
        let conn = self
            .dial(ep, &d.id, &d.addrs, ALPN, crate::deadline::current(), most)
            .await
            .map_err(|e| {
                let unavailable = matches!(e, DialFailure::TimedOut | DialFailure::Transport(_));
                let words = unreached_words(&d.name, e);
                if unavailable {
                    PreparationFailure::RetryCached(words)
                } else {
                    PreparationFailure::Stop(words)
                }
            })?;
        let line = TransferLine(Line {
            id: d.id.clone(),
            name: d.name.clone(),
            proto: wires::Proto::Main,
            conn,
        });
        // Registration precedes the suspension check, closing the adoption race.
        self.wires.transferring(&line.0.conn);
        if self.paused() || crate::pause::peer_on(self.root(), &d.id) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::paused_no_dial().to_owned()),
            )));
        }
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(PreparationFailure::Stop(unreached_words(
                &d.name,
                DialFailure::Refused(msg::resting_no_dial().to_owned()),
            )));
        }
        khor_net::carry::observe_lifecycle(
            &d.id,
            "pull_wire_opened",
            || serde_json::json!({"wire":line.0.conn.stable_id(),"alpn":String::from_utf8_lossy(line.0.conn.alpn())}),
        );
        Ok(line)
    }

    async fn ask_on_transfer(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        line: &Line,
    ) -> Result<Response, String> {
        if self.paused() || crate::pause::peer_on(self.root(), &d.id) {
            return Err(unreached_words(
                &d.name,
                DialFailure::Refused(msg::paused_no_dial().to_owned()),
            ));
        }
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(unreached_words(
                &d.name,
                DialFailure::Refused(msg::resting_no_dial().to_owned()),
            ));
        }
        let by = crate::deadline::current().unwrap_or_else(|| {
            let budget = req
                .budget()
                .saturating_add(DIAL_MOST)
                .saturating_add(crate::hop::HOP_WITHIN)
                .saturating_add(wires::RTT_BUDGET_MOST);
            tokio::time::Instant::now() + budget
        });
        crate::deadline::scope(by, self.ask_on_line_within(ep, d, req, line, by)).await
    }

    /// **A redial that carries its first question** (round NET-3): with
    /// no wire held to `d` and a request that may ride early data
    /// (`Request::rides_early`), the dial resumes the TLS session of an
    /// earlier wire and sends the request inside the handshake — the
    /// answer comes back in one round trip instead of the handshake's
    /// plus the request's. The wire is then held as any other.
    ///
    /// `NotTaken` when there is a wire, the request may not ride early,
    /// or there is no session to resume (a first dial to that machine
    /// since this resident started, or the far side rejected the early
    /// data); the wire this made, if any, is held, and the ask goes on
    /// as usual over it.
    async fn ask_early(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        req: &Request,
        by: Option<std::time::Instant>,
    ) -> Early {
        let by = crate::deadline::earlier(by.map(tokio::time::Instant::from_std));
        if crate::deadline::expired(by) {
            return Early::Failed(DialFailure::CallerExpired);
        }
        // Resting: not taken here, and refused by `line_to_inner` after.
        if !req.rides_early()
            || self.paused()
            || crate::pause::peer_on(self.root(), &d.id)
            || self.resting.load(std::sync::atomic::Ordering::Relaxed)
            || self.wires.live(&d.id, wires::Proto::Main).is_some()
        {
            return Early::NotTaken;
        }
        let waited = std::time::Instant::now();
        let lock = self.wires.dial_lock(&d.id, wires::Proto::Main);
        directory_timing::mark(DirectoryStage::DialLockWaiting);
        let Ok(mut one) = crate::deadline::wait(by, lock.lock()).await else {
            return Early::Failed(DialFailure::CallerExpired);
        };
        directory_timing::mark(DirectoryStage::DialLockAcquired);
        if crate::deadline::expired(by) {
            return Early::Failed(DialFailure::CallerExpired);
        }
        if self.wires.live(&d.id, wires::Proto::Main).is_some() {
            return Early::NotTaken;
        }
        if let Some((at, failed, contact)) = one.as_ref()
            && *at >= waited
            && contact.is_current_for(failed, self.wires.dial_contact(&d.id, wires::Proto::Main))
        {
            return Early::Failed(failed.clone());
        }
        let contact = self.wires.dial_contact(&d.id, wires::Proto::Main);
        let using = self.wires.pending_dial(&d.id);
        let mut hop = self.hop_ahead(ep, d);
        let Ok(mut addr) = self.dial_addr(&d.id, &d.addrs, &self.published_relays(ep)) else {
            return Early::NotTaken;
        };
        // A road this machine carries itself, as `dial_with` adds it.
        let carried_at_start = self.carried_addr(&d.id);
        let had_carried = carried_at_start.is_some();
        addr.addrs.extend(carried_at_start.clone());
        let mut tried = crate::journal::offered(&addr);
        let Ok(frame) = proto::encode(req) else {
            return Early::NotTaken;
        };
        // As `dial`, and inside the caller's deadline like any dial
        // (net-dial B5: an early dial took its own whole budget, past the
        // face's wait).
        let within = dial_within(
            self.wires.last_rtt(&d.id),
            self.wires.gone_lately(&d.id),
            by,
        );
        let started = std::time::Instant::now();
        let dial_by = tokio::time::Instant::now() + within;
        directory_timing::mark(DirectoryStage::HandshakeStarted);
        let mut early_data = false;
        let attempt = async {
            if crate::deadline::expired(by) {
                return Err(DialFailure::CallerExpired);
            }
            let connecting = ep
                .connect_with_opts(addr, ALPN, Default::default())
                .await
                .map_err(|e| DialFailure::Refused(e.to_string()))?;
            let of_connecting = |e: iroh::endpoint::ConnectingError| match &e {
                iroh::endpoint::ConnectingError::ConnectionError { source, .. } => {
                    DialFailure::of_end(Some(source), &e)
                }
                _ => DialFailure::Refused(e.to_string()),
            };
            let early = match connecting.into_0rtt() {
                Ok(early) => early,
                // Nothing to resume: an ordinary handshake, then the ask
                // as usual on the wire it made.
                Err(connecting) => {
                    let conn = connecting.await.map_err(of_connecting)?;
                    #[cfg(test)]
                    self.wires.note_early_dial_for_test(false);
                    return Ok((conn, None));
                }
            };
            // The question goes out with the handshake; its answer is
            // waited for apart, so the wire is handed to every other ask
            // the moment the handshake is done, not when this answer is.
            //
            // **Aborted unless it is handed on** (net-dial B7): a dial that
            // timed out, or a handshake that failed, used to leave this task
            // running with its clone of the connection — an orphan wire that
            // nobody held, answered by the far side until its idle timeout.
            early_data = true;
            let asked = Aborts(Some({
                let (early, frame, budget) = (early.clone(), frame.clone(), req.budget());
                let timing = directory_timing::current();
                tokio::spawn(async move {
                    let mark = |stage| {
                        if let Some(trace) = &timing {
                            trace.mark(stage);
                        }
                    };
                    mark(DirectoryStage::EarlyStreamOpening);
                    let (mut send, mut recv) = early.open_bi().await.ok()?;
                    mark(DirectoryStage::EarlyStreamOpened);
                    send.write_all(&frame).await.ok()?;
                    send.finish().ok()?;
                    mark(DirectoryStage::EarlyRequestWritten);
                    let bytes = tokio::time::timeout(budget, recv.read_to_end(MAX_FRAME))
                        .await
                        .ok()?
                        .ok()?;
                    let response = proto::answer(&bytes).ok()?;
                    mark(DirectoryStage::EarlyResponseReceived);
                    Some((response, send.id()))
                })
            }));
            match early.handshake_completed().await.map_err(of_connecting)? {
                iroh::endpoint::ZeroRttStatus::Accepted(conn) => {
                    #[cfg(test)]
                    self.wires.note_early_dial_for_test(true);
                    Ok((conn, Some(asked)))
                }
                // Rejected: the far side kept nothing of it; asked again
                // on the wire, which is up. (`asked` aborts as it drops.)
                iroh::endpoint::ZeroRttStatus::Rejected(conn) => {
                    #[cfg(test)]
                    self.wires.note_early_dial_for_test(false);
                    Ok((conn, None))
                }
            }
        };
        // Keep the ordinary early attempt fast. An installed or newly
        // prepared carrier gets one ordinary handshake in the SAME window;
        // it sends no early request. Only rides_early readings enter here.
        let mut attempt = Box::pin(tokio::time::timeout_at(dial_by, attempt));
        let mut carried_attempt: Option<
            futures::future::BoxFuture<'_, Result<iroh::endpoint::Connection, DialFailure>>,
        > = None;
        let mut raced_carrier = false;
        if let Some(carried) = carried_at_start
            && let Ok(mut addr) = self.dial_addr(&d.id, &[], &[])
        {
            addr.addrs.insert(carried);
            let ep = ep.clone();
            let until = by.map_or(dial_by, |caller| caller.min(dial_by));
            raced_carrier = true;
            carried_attempt = Some(Box::pin(async move {
                match crate::deadline::wait(Some(until), connect_prepared_carrier(&ep, addr, ALPN))
                    .await
                {
                    Ok(Ok(conn)) => Ok(conn),
                    Ok(Err(error)) => Err(DialFailure::of_connect(&error)),
                    Err(_) => Err(DialFailure::CallerExpired),
                }
            }));
        }
        let mut original_pending = true;
        let mut original_outcome = None;
        let mut preparing = true;
        let mut outcome = loop {
            tokio::select! {
                biased;
                outcome = &mut attempt, if original_pending => {
                    // A failed cached route does not decide an in-flight
                    // carrier. Authenticated resting and success still do.
                    if carried_attempt.is_none()
                        || matches!(&outcome, Ok(Ok(_)) | Ok(Err(DialFailure::Asleep(_))))
                    {
                        break outcome;
                    }
                    original_pending = false;
                    original_outcome = Some(outcome);
                },
                () = &mut hop, if preparing => {
                    preparing = false;
                    if !had_carried
                        && !crate::deadline::expired(by)
                        && let Some(carried) = self.carried_addr(&d.id)
                        && let Ok(mut addr) = self.dial_addr(&d.id, &[], &[])
                    {
                        addr.addrs.insert(carried);
                        tried.2 = true;
                        raced_carrier = true;
                        let ep = ep.clone();
                        let until = by.map_or(dial_by, |caller| caller.min(dial_by));
                        carried_attempt = Some(Box::pin(async move {
                            match crate::deadline::wait(
                                Some(until), connect_prepared_carrier(&ep, addr, ALPN),
                            ).await {
                                Ok(Ok(conn)) => Ok(conn),
                                Ok(Err(error)) => Err(DialFailure::of_connect(&error)),
                                Err(_) => Err(DialFailure::CallerExpired),
                            }
                        }));
                    }
                },
                connected = async {
                    match carried_attempt.as_mut() {
                        Some(attempt) => attempt.as_mut().await,
                        None => std::future::pending().await,
                    }
                }, if carried_attempt.is_some() => {
                    carried_attempt = None;
                    match connected {
                        Ok(conn) => break Ok(Ok((conn, None))),
                        Err(error @ DialFailure::Asleep(_)) => break Ok(Err(error)),
                        // One failed alternative does not decide the original.
                        Err(_) => {
                            if let Some(outcome) = original_outcome.take() {
                                break outcome;
                            }
                        }
                    }
                },
            }
        };
        drop(attempt);
        drop(carried_attempt);
        #[cfg(test)]
        if let Ok(Err(failed)) = &outcome {
            let why = match failed {
                DialFailure::Refused(why) | DialFailure::Transport(why) => {
                    format!("Refused: {why}")
                }
                DialFailure::Asleep(why) => format!("Asleep: {why}"),
                DialFailure::TimedOut => "TimedOut".to_owned(),
                DialFailure::CallerExpired => "CallerExpired".to_owned(),
            };
            self.wires.note_early_failure_for_test(why);
        }
        #[cfg(test)]
        if matches!(
            outcome,
            Ok(Err(DialFailure::Refused(_) | DialFailure::Transport(_)))
        ) {
            eprintln!(
                "[early-fallback-stage] refused early_data={early_data} had_carried={had_carried} preparing={preparing} remaining_ms={}",
                dial_by
                    .saturating_duration_since(tokio::time::Instant::now())
                    .as_millis()
            );
        }
        // No early request could have escaped a cold failed handshake.
        // Give a newly prepared carrier one ordinary handshake, still inside
        // the original absolute window. A prior carrier, resting refusal or
        // failure after starting the early task never enters this fallback.
        if !early_data
            && !had_carried
            && !raced_carrier
            && matches!(
                outcome,
                Ok(Err(DialFailure::Refused(_) | DialFailure::Transport(_)))
            )
            && !crate::deadline::expired(by)
            && tokio::time::Instant::now() < dial_by
        {
            let ready = if preparing {
                tokio::time::timeout_at(dial_by, &mut hop).await
            } else {
                Ok(())
            };
            #[cfg(test)]
            eprintln!(
                "[early-fallback-stage] prepared={} carrier={} caller_expired={} remaining_ms={}",
                ready.is_ok(),
                self.carried_addr(&d.id).is_some(),
                crate::deadline::expired(by),
                dial_by
                    .saturating_duration_since(tokio::time::Instant::now())
                    .as_millis()
            );
            match ready {
                Err(elapsed) => outcome = Err(elapsed),
                Ok(()) => {
                    if !crate::deadline::expired(by)
                        && tokio::time::Instant::now() < dial_by
                        && let Some(carried) = self.carried_addr(&d.id)
                        && let Ok(mut addr) = self.dial_addr(&d.id, &[], &[])
                    {
                        #[cfg(test)]
                        eprintln!("[early-fallback-stage] starting carried handshake");
                        addr.addrs.insert(carried);
                        tried.2 = true;
                        outcome = tokio::time::timeout_at(dial_by, async {
                            connect_prepared_carrier(ep, addr, ALPN)
                                .await
                                .map(|conn| (conn, None))
                                .map_err(|error| DialFailure::of_connect(&error))
                        })
                        .await;
                        #[cfg(test)]
                        {
                            let result = match &outcome {
                                Ok(Ok(_)) => "connected".to_owned(),
                                Ok(Err(
                                    DialFailure::Refused(why) | DialFailure::Transport(why),
                                )) => format!("refused: {why}"),
                                Ok(Err(DialFailure::Asleep(why))) => format!("asleep: {why}"),
                                Ok(Err(DialFailure::TimedOut)) => "timed out".to_owned(),
                                Ok(Err(DialFailure::CallerExpired)) => "caller expired".to_owned(),
                                Err(_) => "dial window expired".to_owned(),
                            };
                            eprintln!("[early-fallback-stage] carried result={result}");
                        }
                    }
                }
            }
        }
        if crate::deadline::expired(by) {
            if let Ok(Ok((conn, _))) = &outcome {
                conn.close(0u32.into(), b"caller deadline");
            }
            return Early::Failed(DialFailure::CallerExpired);
        }
        {
            let (won, error) = match &outcome {
                Ok(Ok(_)) => (Some(crate::journal::Won::Early), None),
                Ok(Err(
                    DialFailure::Refused(why)
                    | DialFailure::Transport(why)
                    | DialFailure::Asleep(why),
                )) => (None, Some(crate::journal::scrub(why))),
                _ => (None, None),
            };
            let asleep = matches!(outcome, Ok(Err(DialFailure::Asleep(_))));
            let (failures, retry_s) = match won {
                None if asleep => (0, None),
                None => {
                    let (n, wait) = self.wires.next_backoff(&d.id, wires::Proto::Main);
                    (n, Some(wait.as_secs()))
                }
                Some(_) => (0, None),
            };
            self.wires.note(
                Some(&d.id),
                crate::journal::What::Dial {
                    by: crate::journal::by_now(),
                    tunnel: false,
                    ms: crate::journal::ms(started.elapsed()),
                    direct: tried.0,
                    relays: tried.1.clone(),
                    carried: tried.2,
                    won,
                    error,
                    failures,
                    retry_s,
                    asleep,
                },
            );
        }
        match outcome {
            Ok(Ok((conn, _asked))) if self.resting.load(std::sync::atomic::Ordering::Relaxed) => {
                conn.close(0u32.into(), b"suspended");
                Early::Failed(DialFailure::Refused(msg::resting_no_dial().to_owned()))
            }
            Ok(Ok((conn, asked))) => {
                directory_timing::mark(DirectoryStage::ConnectionReady);
                crate::roads::replied(&self.roads, &d.id, started.elapsed());
                crate::roads::watch(
                    &self.roads,
                    &d.id,
                    &conn,
                    self.wires.journal.get().cloned(),
                    &self.carry,
                    &self.wires,
                );
                self.wires.adopt(&d.id, wires::Proto::Main, conn.clone());
                drop(hop);
                drop(using);
                drop(one);
                match asked {
                    Some(mut asked) => {
                        // The response task and its stream remain owned after
                        // adoption. A long abandoned wait also joins the wire's
                        // independent confirmation, just like an ordinary ask.
                        let line = Line {
                            id: d.id.clone(),
                            name: d.name.clone(),
                            proto: wires::Proto::Main,
                            conn: conn.clone(),
                        };
                        let mut guard = RetireUnheard::new(&self.wires, &line);
                        let answer = crate::deadline::wait(
                            by,
                            asked.0.as_mut().expect("accepted answer is owned"),
                        )
                        .await;
                        match answer {
                            Ok(Ok(Some((resp, stream)))) => {
                                guard.disarm();
                                self.wires.heard(&d.id, wires::Proto::Main, &conn);
                                observe_workload_reply(&conn, req, &resp, stream, true, || {
                                    started.elapsed()
                                });
                                Early::Answered(resp)
                            }
                            Err(_) => Early::Failed(DialFailure::CallerExpired),
                            // No answer to the early question: asked again on
                            // the wire, which is up — a reading, so twice is
                            // the same as once.
                            Ok(_) => Early::NotTaken,
                        }
                    }
                    None => Early::NotTaken,
                }
            }
            Ok(Err(e)) => {
                #[cfg(test)]
                if matches!(e, DialFailure::Asleep(_)) {
                    self.wires.hold_asleep_dial_for_test().await;
                }
                let failure = match &e {
                    DialFailure::CallerExpired => return Early::Failed(e),
                    DialFailure::Asleep(_) => None,
                    DialFailure::Refused(why) | DialFailure::Transport(why) => {
                        Some(msg::cant_reach_named(&d.name, why))
                    }
                    DialFailure::TimedOut => Some(msg::cant_reach_named(&d.name, "")),
                };
                *one = Some((std::time::Instant::now(), e.clone(), contact));
                if let Some(words) = failure {
                    self.wires.failed_if_unchanged(
                        &d.id,
                        wires::Proto::Main,
                        words,
                        contact.protocol,
                    );
                } else {
                    self.wires.asleep_if_unchanged(&d.id, contact.presence);
                }
                Early::Failed(e)
            }
            Err(_) => {
                *one = Some((std::time::Instant::now(), DialFailure::TimedOut, contact));
                self.wires.failed_if_unchanged(
                    &d.id,
                    wires::Proto::Main,
                    msg::machine_unreachable_timeout(&d.name),
                    contact.protocol,
                );
                Early::Failed(DialFailure::TimedOut)
            }
        }
    }

    /// [`Self::ask_on`] by the name a person typed.
    async fn ask(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        req: &Request,
    ) -> Result<Response, String> {
        let d = self
            .devices_loaded()?
            .doc
            .by_name(channel)
            .ok_or_else(|| msg::machine_left_table(channel))?;
        self.ask_on(ep, &d, req).await
    }

    /// Routes an op to the resident serve when one holds this key.
    /// `None` = no live serve, take the direct path. `Some(Err)` = a
    /// serve is alive but unreachable — never fall back then: the key is
    /// taken and a second endpoint would knock both off.
    pub(crate) async fn via_serve(&self, op: ipc::Op) -> Option<Result<ipc::Reply, String>> {
        via_serve_at(self.root(), op).await
    }

    /// The exit side of a borrow tunnel (docs/NET.md 借网). One
    /// connection carries many streams — a lease is one connection shared
    /// by every consumer of this exit — so each accepted bi stream is one
    /// pipe to a target, spawned so a slow one does not block the next.
    ///
    /// Pairing is checked per stream, freshly: a device removed from the
    /// table mid-session must stop being answered, and reading the doc
    /// each time is what makes the removal bite. The verdict is handed to
    /// `serve_stream`, which puts it on the wire as the status byte.
    async fn serve_tunnel(
        self: std::sync::Arc<Self>,
        conn: iroh::endpoint::Connection,
        ep: std::sync::Arc<iroh::Endpoint>,
    ) -> Result<(), String> {
        let remote = conn.remote_id().to_string();
        while let Ok((send, mut recv)) = conn.accept_bi().await {
            // **Paused takes nothing** (docs/MORE.md 暂停 「不收不发」):
            // the pause beat closed the connection already; a stream that
            // slipped in before it did is not answered either.
            if self.paused() {
                conn.close(0u32.into(), b"paused");
                return Ok(());
            }
            let incoming = conn.weak_handle();
            let reply_wire = conn.stable_id();
            let reply_alpn = std::env::var_os("KHOR_NET_DIAGNOSTICS")
                .map(|_| String::from_utf8_lossy(conn.alpn()).into_owned());
            let (node, ep, remote) = (self.clone(), ep.clone(), remote.clone());
            tokio::spawn(async move {
                let mut send = send;
                let paired = if crate::pause::peer_on(node.root(), &remote) {
                    false
                } else {
                    match node.link_admission(&remote).await {
                        Ok(admission) => admission.is_ok(),
                        Err(_) => {
                            let _ = send.write_all(&[crate::tunnel::NO_ROUTE]).await;
                            let _ = send.finish();
                            return;
                        }
                    }
                };
                let Ok(target) = crate::tunnel::read_target(&mut recv).await else {
                    return;
                };
                // A hop's ask rides the exit's stream (round ROAD-3).
                match crate::hop::Ask::of(&target) {
                    Some(ask) => {
                        node.serve_hop(ep, &remote, incoming, ask, send, recv, paired)
                            .await
                    }
                    None => {
                        khor_net::carry::observe_lifecycle(
                            &remote,
                            "tunnel_target_accepted",
                            || {
                                serde_json::json!({"wire": reply_wire, "stream": send.id().to_string(),
                                    "alpn": reply_alpn, "paired": paired,
                                    "connection_tag": incoming.upgrade().as_ref().and_then(connection_trace_tag)})
                            },
                        );
                        let conn = incoming.upgrade();
                        let road = conn.as_ref().map(|conn| crate::tunnel::ActivePath {
                            endpoint: &ep,
                            connection: conn,
                            node: Some(&node),
                        });
                        let _ =
                            crate::tunnel::serve_target(send, recv, &target, paired, road).await;
                    }
                }
            });
        }
        Ok(())
    }

    /// Answers the requests a far machine sends on one connection —
    /// **each stream in its own task**, at most [`STREAMS_AT_ONCE`] at a
    /// time, and the next one waits for a seat rather than for the one in
    /// front of it.
    ///
    /// ⚠️ 墓碑 (2026-10-03, audit/net.md F5): this answered one stream at
    /// a time, and since every ask from one machine rides one wire, a
    /// five-second search held a `git status` behind it for 4.7 s (alone:
    /// 2–13 ms). Nothing here relies on order: a sync round is sequential
    /// on the asking side, each request carries all it needs, and the
    /// gate (`admit`) and pause are asked per request.
    ///
    /// `done` says whether the handshake has completed (`Some(true)`), or
    /// failed: a request that arrived as early data and may not ride it
    /// (`Request::rides_early`) waits for `Some(true)` and is dropped on
    /// anything else — a replay of captured early data never completes a
    /// handshake, so it never reaches anything that changes something.
    async fn handle<T: iroh::endpoint::ConnectionState + Clone + Send + 'static>(
        self: std::sync::Arc<Self>,
        conn: iroh::endpoint::Connection<T>,
        remote: String,
        ep: std::sync::Arc<iroh::Endpoint>,
        done: tokio::sync::watch::Receiver<Option<bool>>,
        observed_alpn: Option<Vec<u8>>,
    ) -> Result<(), String>
    where
        T::Data: Send + 'static,
    {
        let seats = std::sync::Arc::new(tokio::sync::Semaphore::new(STREAMS_AT_ONCE));
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            // Opt-in facts on this actual stream, with no timer or observer
            // task. These clocks are absent from ordinary resident work.
            let accepted_at =
                std::env::var_os("KHOR_NET_DIAGNOSTICS").map(|_| std::time::Instant::now());
            // 按机器暂停 (SHELL.md 第五轮 第 3 条): a machine this one has
            // paused gets no answer — the connection is closed, the way
            // a machine that is not there closes nothing. Asked per
            // request (a small file, off the accept loop) so a pause
            // bites on a connection that was already open. The same for
            // this whole machine paused (「不收不发」).
            if self.paused() || crate::pause::peer_on(self.root(), &remote) {
                conn.close(0u32.into(), b"paused");
                return Ok(());
            }
            let permit_asked_at = accepted_at.map(|_| std::time::Instant::now());
            let Ok(seat) = seats.clone().acquire_owned().await else {
                return Ok(());
            };
            let seated_at = accepted_at.map(|_| std::time::Instant::now());
            // A machine reached this one: these ears work (round NET-11).
            self.reached_at
                .store(crate::now_ms(), std::sync::atomic::Ordering::Relaxed);
            let (node, ep, remote, mut done) =
                (self.clone(), ep.clone(), remote.clone(), done.clone());
            let reply_wire = conn.stable_id();
            // ALPN is exposed on the concrete established/early states at
            // admission, rather than on Connection<T>'s generic interface.
            let reply_alpn = observed_alpn
                .as_ref()
                .map(|alpn| String::from_utf8_lossy(alpn).into_owned());
            let trace_conn = accepted_at.map(|_| conn.clone());
            tokio::spawn(async move {
                let mut seat = Some(seat);
                let mut content_response = None;
                let early = recv.is_0rtt();
                let Ok(bytes) = recv.read_to_end(MAX_FRAME).await else {
                    return;
                };
                let request_read_at = accepted_at.map(|_| std::time::Instant::now());
                // **A watch keeps its stream** (`crate::watch`): answered
                // as it goes, not once — through the same gate as every
                // other request.
                let question = proto::question(&bytes);
                let operation = question.as_ref().ok().and_then(observed_operation);
                let fetch_offset = match &question {
                    Ok(Request::FetchPath { offset, .. })
                    | Ok(Request::SatFetchPath { offset, .. }) => Some(*offset),
                    _ => None,
                };
                if let Ok(Request::Watch { scope }) = question {
                    if early && *done.borrow() != Some(true) {
                        while done.borrow().is_none() {
                            if done.changed().await.is_err() {
                                return;
                            }
                        }
                        if *done.borrow() != Some(true) {
                            return;
                        }
                    }
                    let admitted = crate::watch::Subscription::local(&node, remote, scope).await;
                    match admitted {
                        Ok(subscription) => {
                            drop(seat.take());
                            subscription.serve(send).await;
                        }
                        Err(why) => {
                            if let Ok(frame) = proto::encode(&Response::Refused { why }) {
                                let mut out = (frame.len() as u32).to_be_bytes().to_vec();
                                out.extend_from_slice(&frame);
                                let _ = send.write_all(&out).await;
                                let _ = send.finish();
                            }
                        }
                    }
                    return;
                }
                #[cfg(test)]
                let wire_tag = documents::flow_tests::FrameTag::new(node.root(), &remote);
                // A request FIN is normal. Only the reader abandoning its reply
                // stops disposable content work; accepted controls and jobs keep
                // their existing execution semantics.
                let interruptible = matches!(
                    &question,
                    Ok(Request::ContentRead {
                        action: crate::session_content::remote::Action::Resolve { .. }
                            | crate::session_content::remote::Action::Window { .. }
                            | crate::session_content::remote::Action::Record { .. }
                    })
                );
                #[cfg(test)]
                if let Ok(Request::ContentRead { action }) = &question {
                    use crate::session_content::remote::Action;
                    let kind = match action {
                        Action::Begin { .. } => "begin",
                        Action::Cancel { .. } => "cancel",
                        Action::Window { .. } => "window",
                        _ => "other",
                    };
                    crate::session_content::wire_tests::note_quic_reply_event(
                        node.root(),
                        reply_wire,
                        send.id().to_string(),
                        kind,
                        None,
                    );
                }
                let prepare = async {
                    let resp = match question {
                        Ok(req) => {
                            if early && !req.rides_early() {
                                while done.borrow().is_none() {
                                    if done.changed().await.is_err() {
                                        return None;
                                    }
                                }
                                if *done.borrow() != Some(true) {
                                    return None;
                                }
                            }
                            let admission = if matches!(
                                &req,
                                Request::ContentRead {
                                    action: crate::session_content::remote::Action::Window { .. }
                                        | crate::session_content::remote::Action::Record { .. }
                                }
                            ) && matches!(
                                node.link_admission(&remote).await,
                                Ok(Ok(()))
                            ) {
                                node.content_response_permit().map(|permit| {
                                    content_response = Some(permit);
                                    drop(seat.take());
                                })
                            } else {
                                Ok(())
                            };
                            match admission {
                                Err(why) => Response::Refused { why },
                                Ok(()) => {
                                    #[cfg(test)]
                                    let response = node
                                        .dispatch_wire(
                                            &remote,
                                            req,
                                            &ep,
                                            &wire_tag,
                                            content_response.clone(),
                                        )
                                        .await;
                                    #[cfg(not(test))]
                                    let response = node
                                        .dispatch(&remote, req, &ep, content_response.clone())
                                        .await;
                                    response
                                }
                            }
                        }
                        Err(e) => Response::Refused { why: e },
                    };
                    let prepared_at = accepted_at.map(|_| std::time::Instant::now());
                    let Ok(frame) = proto::encode_response(&resp) else {
                        return None;
                    };
                    let encoded_at = accepted_at.map(|_| std::time::Instant::now());
                    #[cfg(test)]
                    if content_response.is_some() {
                        crate::session_content::wire_tests::pause_response(node.root()).await;
                    }
                    Some((frame, resp, prepared_at, encoded_at))
                };
                let frame = if interruptible {
                    tokio::select! {
                        biased;
                        _stopped = send.stopped() => {
                            #[cfg(test)]
                            crate::session_content::wire_tests::note_quic_reply_event(
                                node.root(), reply_wire, send.id().to_string(), "stop",
                                Some(matches!(_stopped, Ok(Some(_)))),
                            );
                            return;
                        },
                        frame = Box::pin(prepare) => frame,
                    }
                } else {
                    prepare.await
                };
                let Some((frame, _resp, prepared_at, encoded_at)) = frame else {
                    return;
                };
                let continued_file = fetch_offset.is_some_and(|offset| offset > 0)
                    && matches!(&_resp, Response::PathSlice { .. });
                let priority_applied =
                    !continued_file || send.set_priority(CONTINUED_FILE_RESPONSE_PRIORITY).is_ok();
                // Read before the first write/FIN, and only for the opt-in
                // trace. Both experimental sources have the same readback.
                let observed_priority = accepted_at.and_then(|_| send.priority().ok());
                if send.write_all(&frame).await.is_ok() {
                    let written_at = accepted_at.map(|_| std::time::Instant::now());
                    #[cfg(test)]
                    documents::flow_tests::reply_written(&wire_tag, &_resp);
                    let finished = send.finish();
                    if let Some(operation) = operation.filter(|_| finished.is_ok()) {
                        let event = match (&_resp, operation) {
                            (Response::Dir { .. }, "directory") => "list_response_sent",
                            (Response::PathSlice { .. }, "fetch_path") => {
                                "path_slice_response_sent"
                            }
                            _ => "request_response_sent",
                        };
                        khor_net::carry::observe_lifecycle(&remote, event, || {
                            let after_accept = |at| {
                                accepted_at.zip(at).map(
                                    |(a, b): (std::time::Instant, std::time::Instant)| {
                                        b.duration_since(a).as_micros()
                                    },
                                )
                            };
                            serde_json::json!({
                                "wire": reply_wire, "stream": send.id().to_string(),
                                "connection_tag": trace_conn.as_ref().and_then(connection_trace_tag),
                                "alpn": reply_alpn,
                                "early": early, "operation": operation, "offset": fetch_offset,
                                "outcome": observed_outcome(&_resp),
                                "response_priority": observed_priority, "priority_applied": priority_applied,
                                "frame_bytes": frame.len(), "timing_origin": "stream_accepted",
                                "permit_asked_us": after_accept(permit_asked_at),
                                "seated_us": after_accept(seated_at), "request_read_us": after_accept(request_read_at),
                                "prepared_us": after_accept(prepared_at), "encoded_us": after_accept(encoded_at),
                                "written_us": after_accept(written_at),
                            })
                        });
                    }
                }
            });
        }
        Ok(())
    }

    async fn dispatch(
        &self,
        remote: &str,
        req: Request,
        ep: &iroh::Endpoint,
        response: Option<crate::session_content::remote::ResponsePermit>,
    ) -> Response {
        #[cfg(test)]
        let result = self.dispatch_inner(remote, req, ep, None, response).await;
        #[cfg(not(test))]
        let result = self.dispatch_inner(remote, req, ep, response).await;
        match result {
            Ok(resp) => resp,
            Err(why) => Response::Refused { why },
        }
    }

    #[cfg(test)]
    async fn dispatch_wire(
        &self,
        remote: &str,
        req: Request,
        ep: &iroh::Endpoint,
        tag: &documents::flow_tests::FrameTag,
        response: Option<crate::session_content::remote::ResponsePermit>,
    ) -> Response {
        match self
            .dispatch_inner(remote, req, ep, Some(tag), response)
            .await
        {
            Ok(response) => response,
            Err(why) => Response::Refused { why },
        }
    }

    async fn dispatch_inner(
        &self,
        remote: &str,
        req: Request,
        ep: &iroh::Endpoint,
        #[cfg(test)] wire_tag: Option<&documents::flow_tests::FrameTag>,
        response: Option<crate::session_content::remote::ResponsePermit>,
    ) -> Result<Response, String> {
        // **One gate, before any arm** (docs/CONNECT.md 名单是信任的唯一
        // 出处): in the table, and on the roster. `Pair` is the one
        // request a stranger may make — the token is its admission. It
        // used to be a table check repeated at the head of every arm;
        // an arm added without it would have been a door with no lock.
        if !matches!(req, Request::Pair { .. } | Request::Vouch { .. })
            && let Err(e) = self.link_admission(remote).await?
        {
            // **A stranger knocking is a reason to round now** (round
            // NET-6): most often it is a machine paired a moment ago
            // through another, whose row this one has not been sent yet
            // — and with no face here the next round is QUIET_PACE away.
            self.nudge(ep, false);
            return if matches!(&req, Request::Versions { .. }) {
                Ok(Response::InventoryNotAdmitted { why: e })
            } else {
                Err(e)
            };
        }
        #[cfg(test)]
        if !matches!(&req, Request::Pair { .. } | Request::Vouch { .. }) {
            if let Some(tag) = wire_tag {
                documents::flow_tests::admitted(tag, &req);
            }
        }
        match req {
            Request::ContentRead { action } => {
                let reader = crate::session_content::requests::Reader::Peer(
                    crate::device_id_from_hex(remote)?,
                );
                Ok(Response::ContentRead {
                    reply: self.content_read_here(reader, action, response).await?,
                })
            }
            Request::Pair { action } => {
                let response = self.answer_pair(remote, action).await?;
                self.nudge(ep, false);
                Ok(response)
            }
            Request::Vouch { action } => {
                let response = self.answer_vouch(remote, action).await?;
                self.nudge(ep, false);
                Ok(response)
            }
            Request::DocTransfer { action } => Ok(Response::DocTransfer {
                reply: self.answer_doc_transfer(remote, action).await,
            }),
            Request::Fetch { digest, offset } => self.serve_slice(&remote, &digest, offset),
            Request::Versions { docs, readings } => {
                self.answer_versions(remote, docs, readings, ep).await
            }
            Request::WorkspaceFacts => Ok(Response::WorkspaceFacts {
                facts: self
                    .wsfacts
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_ref()
                    .map(|k| k.facts())
                    .unwrap_or_default(),
            }),
            Request::Sessions => {
                let rows = if let Some(node) = self.me() {
                    self.storage_io
                        .observations
                        .read(move || node.reportable_rows())
                        .await?
                } else {
                    self.reportable_rows()?
                };
                Ok(Response::SessionRows { rows })
            }
            Request::Days => {
                // A file read, off the reactor for the reason every
                // registry read is (the `Ls` arm's note).
                let root = self.root().to_path_buf();
                let day = tokio::task::spawn_blocking(move || crate::day::read(&root).to_wire())
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Response::Days { day })
            }
            Request::OpenAgent {
                dir,
                title,
                form,
                agent,
            } => {
                let id = self
                    .start_agent_here(
                        crate::agent_open::AgentStart {
                            dir,
                            title,
                            form,
                            agent,
                        },
                        None,
                    )
                    .await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::Places => {
                // Reads every vendor's records (the `Ls` arm's note).
                let root = self.root().to_path_buf();
                let places = tokio::task::spawn_blocking(move || {
                    Ok::<_, String>(crate::Node::open(root)?.places_shown())
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(Response::Places { places })
            }
            Request::Remove { path } => {
                // Off the reactor: a directory going whole is a walk,
                // and `write` already holds that line for its own
                // reason. **Never the recycle bin over the wire** — a
                // bin on a machine nobody is sitting at is not a place
                // anything can be got back from (`Request::Remove`).
                self.storage_io
                    .file(&path)
                    .write(move || crate::files::remove(&path, false))
                    .await?;
                Ok(Response::Removed)
            }
            Request::Mkdir { path } => {
                // Off the reactor with `Remove`, for `Remove`'s reason.
                self.storage_io
                    .file(&path)
                    .write(move || crate::files::mkdir(&path))
                    .await?;
                Ok(Response::Made)
            }
            Request::RenamePath { from, to } => {
                self.storage_io
                    .move_file(&from, &to)
                    .write(move || crate::files::rename_path(&from, &to))
                    .await?;
                Ok(Response::Renamed)
            }
            Request::Recognition { action } => Ok(Response::Recognition {
                report: match self.me() {
                    Some(node) => crate::recognition::local(node, action).await?,
                    None => self.recognition_here(action)?,
                },
            }),
            Request::Subscriptions { action } => Ok(Response::Subscriptions {
                answer: self.subscriptions_local(action).await?,
            }),
            Request::Delegation { action } => {
                // `remote` comes from the authenticated iroh connection. A
                // Bound caller is checked against this transport identity.
                let caller = crate::device_id_from_hex(remote)?;
                self.delegation_local(caller, action)
                    .await
                    .map(|answer| Response::Delegation { answer })
            }
            Request::KhorAgent { action } => {
                let report = self.khor_agent_here(action).await?;
                self.nudge(ep, true);
                Ok(Response::KhorAgent { report })
            }
            Request::Launch { target } => {
                // Nothing is opened on a phone (docs/IOS.md): its opener
                // is not a program khor may start.
                if !self.hosts() {
                    return Err(msg::launch_needs_a_computer(self.name()));
                }
                // Off the reactor: starting a process is a fork, and a
                // fork on the reactor is the one thing that stops every
                // other answer this machine owes.
                tokio::task::spawn_blocking(move || crate::files::launch(&target))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Launched)
            }
            Request::Git { ask } => {
                // Off the reactor: a log walks up to `git::WALK` commits
                // and a blame diffs the file's whole history.
                let answer = tokio::task::spawn_blocking(move || crate::git::answer(&ask))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Git { answer })
            }
            // A tmux row's front pane history (item 31): tmux runs here.
            Request::PaneHistory { session, since } => {
                let id = crate::SessionId(session);
                let live = self.live.clone();
                let history =
                    tokio::task::spawn_blocking(move || live.tmux_history(&id, since.as_ref()))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::PaneHistory { history })
            }
            Request::History { ask } => {
                // Off the reactor: up to `HISTORY_MAX` of lines read and
                // matched.
                let file = crate::commands::history_file(self.root());
                let hits = tokio::task::spawn_blocking(move || {
                    crate::commands::search_history(&file, &ask)
                })
                .await
                .map_err(|e| e.to_string())?;
                Ok(Response::History { hits })
            }
            Request::Search { dir, query } => {
                // Off the reactor with `Touched` below, for its reason
                // and more of it: this walks a project's files and
                // reads every text file in it.
                let found = tokio::task::spawn_blocking(move || crate::files::search(&dir, &query))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Found { found })
            }
            Request::Touched { path } => {
                // Off the reactor: a walk of somebody's project tree is
                // thousands of stat() calls, and the cap is 20_000 of
                // them (`crate::workspace::MOST_ENTRIES`).
                let dir = std::path::PathBuf::from(path);
                let at_ms = tokio::task::spawn_blocking(move || crate::workspace::touched(&dir))
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Response::Touched { at_ms })
            }
            Request::Checkout { path } => {
                // Off the reactor anyway: one stat, but on a network
                // disk one stat is the call that hangs.
                let dir = std::path::PathBuf::from(path);
                let yes = tokio::task::spawn_blocking(move || crate::git::is_checkout(&dir))
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Response::Checkout { yes })
            }
            Request::GitStatus { root } => {
                // Blocking on purpose and off the reactor: the walk is
                // three threads of stat() and object reads, measured at
                // 54 ms on this repo's 1525 files. Not long enough to
                // stream, far too long to hold the serve loop.
                let dir = std::path::PathBuf::from(root);
                let s = tokio::task::spawn_blocking(move || crate::git::status(&dir))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::GitStatus {
                    branch: s.branch,
                    rows: s.rows,
                    more: s.more,
                    ahead: s.ahead,
                    behind: s.behind,
                    fetched_ms: s.fetched_ms,
                })
            }
            Request::GitDiff { path } => {
                let file = std::path::PathBuf::from(path);
                let d = tokio::task::spawn_blocking(move || crate::git::diff(&file))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::GitDiff {
                    hunks: d.hunks,
                    more: d.more,
                })
            }
            Request::WritePath { path, was, bytes } => {
                // Blocking: a read of the file, a write of a temporary,
                // an fsync and a rename. The fsync is the one that can
                // take a while, and holding the serve loop through a
                // disk barrier is how one save makes every other
                // machine's next question look slow.
                let (at_ms, digest) = self
                    .storage_io
                    .file(&path)
                    .write(move || crate::files::write_whole(&path, &bytes, &was))
                    .await?;
                Ok(Response::Wrote { at_ms, digest })
            }
            Request::CodeHere => {
                // One spawn of `code --version`, ~70 ms measured. Off
                // the reactor for the same reason every other spawn in
                // this file is.
                let e = tokio::task::spawn_blocking(crate::code::probe)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Response::CodeHere {
                    version: e.version,
                    ready: e.ready,
                })
            }
            Request::CodeServe { .. } => {
                // **This is the one op in this file that can take
                // minutes.** A first run fetches 643 MB from Microsoft
                // before it prints anything, and `code::serve` waits
                // ten minutes for that line. A blocking task is right:
                // the serve loop must not be one of the things waiting.
                let (port, token) = tokio::task::spawn_blocking(crate::code::serve)
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::CodeServing { port, token })
            }
            Request::CodeStop { .. } => {
                tokio::task::spawn_blocking(crate::code::stop)
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Acted {
                    moved: 0,
                    landed: Vec::new(),
                })
            }
            Request::Quotas => {
                // **What this disk holds, now; the read goes on behind
                // it** (fix/front). Answering through the read made
                // every asker's round wait on the slowest provider —
                // 16 s measured on two new-api accounts — and the next
                // round has what it brings. One read at a time however
                // many ask (`accounts::refresh_quotas`). The cache read
                // is off the reactor for the `Days` arm's reason.
                let root = self.root().to_path_buf();
                // Reuse the admitted resident. Opening a second Node here
                // bootstraps under the root mutation fence and can make the
                // same round's Devices apply return Busy.
                let resident = self.me();
                crate::accounts::refresh_quotas(root.clone(), resident.clone());
                let readings = tokio::task::spawn_blocking(move || {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| e.to_string())?;
                    rt.block_on(async {
                        match resident {
                            Some(node) => node.quota_readings_held().await,
                            None => crate::Node::open(root)?.quota_readings_held().await,
                        }
                    })
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(Response::Quotas { readings })
            }
            Request::Load { top, by, desc } => {
                // A process table and a file read, off the reactor for
                // the `Vitals` arm's reason (the first process-table
                // read in a process pays a CPU window).
                let root = self.root().to_path_buf();
                let load =
                    crate::top::on_worker(move || crate::Node::load(&root, top as usize, by, desc))
                        .await?;
                Ok(Response::Load { load })
            }
            // A watch is a stream, answered in `handle` before this; one
            // that arrives here came by a road that answers once.
            Request::Watch { .. } => Err(msg::watch_unavailable().into()),
            Request::Stat { path } => {
                // One `stat` and at most one slice off the disk, off the
                // reactor for the `Ls` arm's reason.
                let (total, at_ms, digest) = self.stat_here(&path).await?;
                Ok(Response::Stat {
                    total,
                    at_ms,
                    digest,
                })
            }
            Request::LoadSince { top, by, desc, day } => {
                let root = self.root().to_path_buf();
                let (top, day, cpu_day) = crate::top::on_worker(move || {
                    crate::Node::load_since(&root, top as usize, by, desc, day)
                })
                .await?;
                Ok(Response::LoadSince { top, day, cpu_day })
            }
            Request::Vitals => {
                // The background sampler's last round, at most one beat
                // old (`vitals::local`, docs/SHELL.md 第十六轮) — no
                // longer taken to answer, because a sleeping disk made
                // the taking ten seconds long.
                //
                // **Off the reactor** all the same: before the first
                // round this waits for it, and a serve that has not got
                // one within a few seconds takes one itself — still
                // bounded, each volume by its own limit. Called inline a
                // sample stalled the QUIC connection this very reply
                // travels on, and the two real-connection avatar tests
                // timed out at twenty seconds (the ledger's "serve 里任何
                // 会等 DIAL_TIMEOUT 的事不能内联在 select 循环").
                let root = self.root().to_path_buf();
                let vitals = tokio::task::spawn_blocking(move || {
                    crate::vitals::local::reading_within(&root, std::time::Duration::from_secs(3))
                        .map(|r| r.vitals)
                        .unwrap_or_else(|| crate::vitals::sample(&root))
                })
                .await
                .map_err(|e| e.to_string())?;
                Ok(Response::Vitals { vitals })
            }
            Request::Watched => {
                // The list is this machine's own row in the table — the
                // asker wrote it there, and it arrived on the sync round
                // before this request. Read from the background
                // sampler, which a new list wakes for a round; off the
                // reactor for the `Vitals` arm's reason.
                let paths = self.watch_of(self.device_str());
                let root = self.root().to_path_buf();
                let rows = tokio::task::spawn_blocking(move || {
                    crate::vitals::local::watched_within(
                        &root,
                        &paths,
                        std::time::Duration::from_secs(3),
                    )
                    .filter(|(rows, _)| rows.len() == paths.len())
                    .map(|(rows, _)| rows)
                    .unwrap_or_else(|| crate::vitals::watched(&paths))
                })
                .await
                .map_err(|e| e.to_string())?;
                Ok(Response::Watched { rows })
            }
            Request::Usage => {
                // **Off the reactor, for the reason vitals is** — the
                // rule this codebase settled on is "how long does it
                // block", not "is it dialling" (docs/handoff 坑节). A
                // first pass over this machine's transcripts is eighteen
                // seconds (`crate::usage::Meters::tally`), which would
                // stall the QUIC connection this very reply travels on.
                //
                // Cheap after that: measured at 0.11 s when something was
                // appended and under 10 ms when nothing was, so a peer
                // asking on every sync round costs this machine a couple
                // of percent of one core rather than a repeat of the
                // eighteen.
                let usage = self.usage_meters();
                let usage = tokio::task::spawn_blocking(move || usage.tally())
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Response::Usage { usage })
            }
            Request::Act { session, action } => {
                match action.as_str() {
                    "take" | "stop" | "cut" => {
                        let (moved, landed) = self
                            .take_local(ep, &crate::SessionId(session), &action)
                            .await?;
                        Ok(Response::Acted { moved, landed })
                    }
                    // Closing is the third leg of 在任意设备开: a
                    // session you can open from anywhere and attach to
                    // from anywhere, but must walk to the machine to
                    // end, is a session the network only half holds.
                    // Run **here**, on the machine that owns the
                    // process — an Act is never re-routed (this enum's
                    // rule), so the asker's own close path stays the
                    // one that refuses rows that are not khor's.
                    "close" => {
                        let id = crate::SessionId(session);
                        let live = self.live.clone();
                        tokio::task::spawn_blocking(move || live.close_session(&id))
                            .await
                            .map_err(|e| e.to_string())??;
                        // Nothing moved and nothing landed: closing
                        // has no files, and an empty list is the frame's
                        // own word for "nobody said a path".
                        Ok(Response::Acted {
                            moved: 0,
                            landed: Vec::new(),
                        })
                    }
                    // A tmux row's prompts, in the pane its client has in
                    // front (item 21): tmux runs on this machine.
                    "prompt-up" | "prompt-down" => {
                        let id = crate::SessionId(session);
                        let up = action == "prompt-up";
                        let live = self.live.clone();
                        tokio::task::spawn_blocking(move || live.jump_prompt(&id, up))
                            .await
                            .map_err(|e| e.to_string())??;
                        Ok(Response::Acted {
                            moved: 0,
                            landed: Vec::new(),
                        })
                    }
                    // The wheel over a shell's own tmux client (item
                    // 58): `moved` 1 when tmux took it.
                    other if other.starts_with("wheel:") => {
                        let rows: i32 = other["wheel:".len()..]
                            .parse()
                            .map_err(|_| msg::unknown_action(other))?;
                        let id = crate::SessionId(session);
                        let live = self.live.clone();
                        let took = tokio::task::spawn_blocking(move || live.tmux_wheel(&id, rows))
                            .await
                            .map_err(|e| e.to_string())??;
                        Ok(Response::Acted {
                            moved: took as u64,
                            landed: Vec::new(),
                        })
                    }
                    other => Err(msg::unknown_action(other)),
                }
            }
            Request::FetchTree { path } => {
                let manifest = self
                    .storage_io
                    .file(&path)
                    .read(move || crate::tree::scan(std::path::Path::new(&path)))
                    .await?;
                Ok(Response::Tree { manifest })
            }
            Request::SatFetchTree { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                let manifest =
                    tokio::task::spawn_blocking(move || crate::satellite::tree(&host, &path))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::Tree { manifest })
            }
            Request::Ls { path } => {
                // Off the reactor for the standing reason ("how long
                // does it block", 坑节): a directory on a network mount
                // can sit for seconds, and this reply's own QUIC
                // connection would sit with it.
                let (path, entries, truncated) = self.list_here(&path).await?;
                Ok(Response::Dir {
                    path: path.display().to_string(),
                    entries,
                    truncated,
                })
            }
            Request::SessionImport { home, action } => {
                if home != self.device() {
                    return Err("Import request reached another source home".into());
                }
                Ok(Response::SessionImport {
                    value: self.session_import_here(action).await?,
                })
            }
            Request::SessionRecovery {
                home,
                id,
                observation,
            } => Ok(Response::SessionRecovery {
                value: self
                    .session_recovery_here_selected(home, &id, observation.as_ref())
                    .await?,
            }),
            Request::RecoverSession {
                home,
                id,
                expected_run,
                token,
                observation,
            } => Ok(Response::RecoverSession {
                value: self
                    .recover_session_here(
                        home,
                        &id,
                        expected_run.as_deref(),
                        token,
                        observation.as_ref(),
                    )
                    .await?,
            }),
            Request::NewShellRun {
                home,
                id,
                expected_run,
                token,
                cwd,
            } => Ok(Response::NewShellRun {
                value: self
                    .new_shell_run_here(home, &id, expected_run.as_deref(), token, cwd.as_deref())
                    .await?,
            }),
            Request::Execution { action } => Ok(Response::Execution {
                value: self.execution_here(action).await?,
            }),
            Request::OpenShellOnce { start } => {
                let id = self.open_legacy_shell_here(start).await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::OpenTerminalOnce { start } => {
                let id = self.open_shell_here(start).await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::Open {
                kind,
                title,
                cwd,
                cmd,
                cols,
                rows,
            } => {
                let id = self
                    .open_here(None, kind, title, cwd, cmd, (cols, rows))
                    .await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::OpenOnce {
                token,
                kind,
                title,
                cwd,
                cmd,
                cols,
                rows,
            } => {
                // **Made at most once per token** (`crate::once`). The id
                // is chosen and written down *before* the session is
                // registered, so whatever moment this machine stopped at,
                // a retry finds the id — and makes the session under it
                // if it was never made.
                if !crate::once::valid(&token) {
                    return Err(msg::create_token_bad().into());
                }
                let _held = crate::once::lock(&token).await;
                let root = self.root().to_path_buf();
                let id = match crate::once::made(&root, &token) {
                    Some(id) => crate::SessionId(id),
                    None => {
                        let id = crate::SessionId(format!("{kind}/{}", crate::link::fresh_leaf()?));
                        crate::once::note(&root, &token, &id.0)?;
                        id
                    }
                };
                if self
                    .live
                    .dir_of(&id)
                    .is_some_and(|d| d.join("meta.json").exists())
                {
                    return Ok(Response::Opened { session: id.0 });
                }
                let id = self
                    .open_here(Some(id), kind, title, cwd, cmd, (cols, rows))
                    .await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::OpenAgentOnce {
                token,
                dir,
                title,
                form,
                agent,
            } => {
                let id = self
                    .start_agent_here(
                        crate::agent_open::AgentStart {
                            dir,
                            title,
                            form,
                            agent,
                        },
                        Some(token),
                    )
                    .await?;
                Ok(Response::Opened { session: id.0 })
            }
            Request::Reach { session } => {
                let id = crate::SessionId(session);
                // The same door a click opens locally: a row with a
                // route but no host gets one stood up **on the machine
                // that owns it**, which is the only machine that can.
                // Without this every discovered tmux session on a Linux
                // box answered 宿主没了 — a sentence about a process
                // nobody had asked to exist yet.
                //
                //
                // **The seat names the file** (`LiveKind::terminal_address`):
                // an agent in the person's tmux is reached through a
                // viewer, whose address is not in `host.json`.
                //
                // A phone hosts nothing, so it has no host file to read
                // and nothing to bridge (docs/IOS.md); an asker that read
                // its row did not ask.
                //
                // Off the reactor for the Open arm's reason and one
                // more: resolving the route re-runs the discovery sweep,
                // which shells out to `ps` and `tmux`.
                self.refuse_unless_hosting()?;
                let (live, bridging) = (self.live.clone(), id.clone());
                let hf = tokio::task::spawn_blocking(move || live.terminal_address(&bridging))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Reached {
                    port: hf.port,
                    cookie: hf.cookie,
                })
            }
            Request::SatVitals { sat } => {
                let doc = self.devices_loaded()?.doc;
                if doc.get(remote).is_none() {
                    return Err(msg::not_paired().into());
                }
                // Only a satellite this machine sponsors — answering
                // for someone else's would put a second, staler voice
                // on a row that already has its one speaker.
                let is_mine = doc
                    .get(&sat)
                    .and_then(|d| d.sponsor)
                    .is_some_and(|sp| sp == self.device_str());
                if !is_mine {
                    return Err(msg::not_my_satellite(&sat));
                }
                match self.vitals_of(&sat) {
                    Some((vitals, age_ms)) => Ok(Response::SatVitals { vitals, age_ms }),
                    // Not sampled yet: an honest gap, never zeros.
                    None => Err(msg::sat_not_sampled_yet().into()),
                }
            }
            Request::SatLs { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                // Off the reactor: an ssh dial plus a per-entry stat.
                let (at, entries, truncated) =
                    tokio::task::spawn_blocking(move || crate::satellite::ls(&host, &path))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::Dir {
                    path: at,
                    entries,
                    truncated,
                })
            }
            Request::SatRemove { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                // Off the reactor with SatLs, for SatLs's reason.
                tokio::task::spawn_blocking(move || crate::satellite::remove(&host, &path))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Removed)
            }
            Request::SatTouch { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                tokio::task::spawn_blocking(move || crate::satellite::touch(&host, &path))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Made)
            }
            Request::SatMkdir { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                // Off the reactor with SatLs, for SatLs's reason.
                tokio::task::spawn_blocking(move || crate::satellite::mkdir(&host, &path))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Made)
            }
            Request::SatRename { sat, from, to } => {
                let host = self.my_satellite_host(&sat)?;
                tokio::task::spawn_blocking(move || {
                    crate::satellite::rename_path(&host, &from, &to)
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(Response::Renamed)
            }
            Request::SatLaunch { sat, target } => {
                let host = self.my_satellite_host(&sat)?;
                tokio::task::spawn_blocking(move || crate::satellite::launch(&host, &target))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Response::Launched)
            }
            Request::SatSearch { sat, dir, query } => {
                let host = self.my_satellite_host(&sat)?;
                // Off the reactor with SatLs, for SatLs's reason: one
                // ssh dial and a walk of that machine's disk.
                let found = tokio::task::spawn_blocking(move || {
                    crate::satellite::search(&host, &dir, &query)
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(Response::Found { found })
            }
            Request::SatTouched { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                // Off the reactor with SatLs, for SatLs's reason: one
                // ssh dial and a walk of that machine's disk.
                let at_ms =
                    tokio::task::spawn_blocking(move || crate::satellite::touched(&host, &path))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::Touched { at_ms })
            }
            Request::SatCheckout { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                let yes = tokio::task::spawn_blocking(move || {
                    crate::satellite::is_checkout(&host, &path)
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(Response::Checkout { yes })
            }
            Request::SatGitStatus { sat, root } => {
                let host = self.my_satellite_host(&sat)?;
                let st =
                    tokio::task::spawn_blocking(move || crate::satellite::git_status(&host, &root))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::GitStatus {
                    branch: st.branch,
                    rows: st.rows,
                    more: st.more,
                    ahead: st.ahead,
                    behind: st.behind,
                    fetched_ms: st.fetched_ms,
                })
            }
            Request::SatGitDiff { sat, path } => {
                let host = self.my_satellite_host(&sat)?;
                let d =
                    tokio::task::spawn_blocking(move || crate::satellite::git_diff(&host, &path))
                        .await
                        .map_err(|e| e.to_string())??;
                Ok(Response::GitDiff {
                    hunks: d.hunks,
                    more: d.more,
                })
            }
            Request::SatFetchPath { sat, path, offset } => {
                let host = self.my_satellite_host(&sat)?;
                let (total, at_ms, bytes) = self.sat_slice(&sat, &host, &path, offset).await?;
                Ok(Response::PathSlice {
                    total,
                    at_ms,
                    bytes: serde_bytes::ByteBuf::from(bytes),
                })
            }
            Request::SatWrite {
                sat,
                path,
                was,
                bytes,
            } => {
                let host = self.my_satellite_host(&sat)?;
                let (at_ms, digest) = self.sat_write(&sat, &host, &path, &was, &bytes).await?;
                Ok(Response::Wrote { at_ms, digest })
            }
            Request::DropFile { token, from, path } => {
                // The machine that has the file, by the id the asker
                // named; this one when it is this one — then nothing
                // moves, as on the asker's side.
                if from == self.device_str() {
                    return Ok(drop_answer(crate::drops::DropState::there(&path)));
                }
                let channel = self
                    .devices_loaded()?
                    .doc
                    .get(&from)
                    .map(|d| d.name)
                    .ok_or_else(|| msg::machine_left_table(&from))?;
                self.drop_here(ep, &token, &channel, &path, None)
                    .await
                    .map(drop_answer)
            }
            Request::DropFileInto {
                token,
                from,
                path,
                dir,
            } => {
                // Into the asker's directory: a file already here is
                // copied there (item 60 part 5).
                if from == self.device_str() {
                    return self.copy_here(&token, &path, &dir).await.map(drop_answer);
                }
                let channel = self
                    .devices_loaded()?
                    .doc
                    .get(&from)
                    .map(|d| d.name)
                    .ok_or_else(|| msg::machine_left_table(&from))?;
                self.drop_here(ep, &token, &channel, &path, Some(&dir))
                    .await
                    .map(drop_answer)
            }
            Request::DropStop { token } => {
                // The asker's cancel (item 71): the job by its token, here.
                if !crate::once::valid(&token) {
                    return Err(msg::create_token_bad().into());
                }
                crate::drops::stop(&token);
                Ok(Response::DropStopped)
            }
            Request::Probe { host, port } => Ok(Response::Probed {
                seen: crate::reach::probe_here(&host, port).await,
            }),
            Request::AddOverSsh {
                token,
                host,
                port,
                jump,
                identity,
                name,
                satellite_only,
            } => {
                // An add another machine asked this one to run as the
                // sponsor (通过 khor 主机), on a thread of its own so it
                // outlives this ask; every ask answers its marks so far.
                if !crate::once::valid(&token) {
                    return Err(msg::create_token_bad().into());
                }
                let (run, fresh) = crate::join::run_for(&token);
                if fresh {
                    let node = self
                        .me()
                        .ok_or_else(|| msg::add_on_needs_serve(self.name()))?;
                    let to = crate::satellite::Dest::new(host, jump.as_deref())
                        .on_port(port)
                        .with_identity(identity.as_deref());
                    crate::join::start(node, run.clone(), to, name, satellite_only);
                }
                let run = run.lock().unwrap_or_else(|p| p.into_inner()).clone();
                Ok(Response::Adding { run })
            }
            Request::FileResource {
                sat,
                anchor,
                resource,
                offset,
                limit,
            } => {
                let slice = if let Some(sat) = sat {
                    let target = self
                        .devices_loaded()?
                        .doc
                        .get(&sat)
                        .ok_or_else(|| msg::machine_left_table(&sat))?;
                    if target.sponsor.as_deref() != Some(self.device_str()) {
                        return Err("not this satellite's sponsor".into());
                    }
                    let host = crate::satellite::Dest::of(&target)
                        .ok_or_else(|| msg::sat_no_ssh_host(&sat))?;
                    tokio::task::spawn_blocking(move || {
                        crate::satellite::file_resource(&host, &anchor, &resource, offset, limit)
                    })
                    .await
                    .map_err(|e| e.to_string())??
                } else {
                    let workspaces = self
                        .workspaces()?
                        .into_iter()
                        .filter(|w| w.device == self.device_str())
                        .map(|w| w.path)
                        .collect::<Vec<_>>();
                    tokio::task::spawn_blocking(move || {
                        crate::file_resource::read(&anchor, &resource, offset, limit, &workspaces)
                    })
                    .await
                    .map_err(|e| e.to_string())??
                };
                Ok(Response::FileResource { slice })
            }
            Request::FetchPath { path, offset } => {
                // Off the reactor with Ls, for Ls's reason.
                let (total, at_ms, bytes) = self.read_here(&path, offset).await?;
                Ok(Response::PathSlice {
                    total,
                    at_ms,
                    bytes: serde_bytes::ByteBuf::from(bytes),
                })
            }
            Request::Offer { path } => match self.me() {
                // A digest reads the whole file: off the serve's threads.
                Some(n) => tokio::task::spawn_blocking(move || n.offer_here(&path))
                    .await
                    .map_err(|e| e.to_string())?,
                None => self.offer_here(&path),
            },
            Request::Journal { peer, since } => {
                let root = self.root().to_path_buf();
                let lines = tokio::task::spawn_blocking(move || {
                    crate::journal::lines_since(&root, peer.as_deref(), since)
                })
                .await
                .map_err(|e| e.to_string())?;
                Ok(Response::Journal { lines })
            }
        }
    }

    /// The ssh destination for a satellite **this machine sponsors** —
    /// the one gate every satellite op passes: not in the table, not
    /// mine, or mine without a road each refuse by name. One row, one
    /// speaker (附属机器批).
    fn my_satellite_host(&self, sat: &str) -> Result<crate::satellite::Dest, String> {
        let d = self
            .devices_loaded()?
            .doc
            .get(sat)
            .ok_or_else(|| msg::not_my_satellite(sat))?;
        if d.sponsor.as_deref() != Some(self.device_str()) {
            return Err(msg::not_my_satellite(sat));
        }
        // A satellite the roster revoked is not driven, by its sponsor or
        // on anybody's behalf (docs/CONNECT.md 卫星也进名单). One still
        // waiting for approval is: its sponsor already holds the ssh road,
        // so driving it grants nothing new.
        if self.standing_of(sat) == crate::Standing::Revoked {
            return Err(msg::sat_revoked(d.shown()));
        }
        crate::satellite::Dest::of(&d).ok_or_else(|| msg::sat_no_ssh_host(sat))
    }

    /// Where a satellite pull stages on the sponsor: one spot per
    /// (satellite, path), content-addressed so a re-pull lands on the
    /// same file and the previous copy is simply replaced.
    /// One slice of a satellite's file, off a copy staged on this
    /// machine.
    ///
    /// Staged once per pull, on the first slice: one scp per file, then
    /// the ordinary local slice loop — a per-slice ssh would make a
    /// 100MB pull four hundred dials. The staging name is
    /// content-addressed by `(sat, path)`, so a second pull of the same
    /// file re-stages over the same spot and `PathSlice`'s own change
    /// contract (total/at_ms moving = start over) covers the swap.
    ///
    /// **Two callers, and that is the point** (卫星工作区批): the
    /// sponsor answering [`Request::SatFetchPath`] for somebody else,
    /// and the sponsor reading its own satellite's file for its own
    /// screen. They were one arm and a copy of it until the second
    /// caller existed; a staging rule written twice is two rules for
    /// where a file lands.
    async fn sat_slice(
        &self,
        sat: &str,
        host: &crate::satellite::Dest,
        path: &str,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        let staged = self.sat_staging_path(sat, path)?;
        if offset == 0 || !staged.exists() {
            let (h, p, s) = (host.clone(), path.to_owned(), staged.clone());
            tokio::task::spawn_blocking(move || crate::satellite::pull_file(&h, &p, &s))
                .await
                .map_err(|e| e.to_string())??;
        }
        let staged_str = staged.display().to_string();
        tokio::task::spawn_blocking(move || crate::files::read_slice(&staged_str, offset))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Saves a whole file onto a satellite, keeping the same promise
    /// every other save keeps (工作区批7).
    ///
    /// **The staged copy is what makes the two digests meet.** khor
    /// hands out blake3 and a satellite can only compute sha256, so
    /// the check would be impossible if it had to happen in one place.
    /// It does not: the sponsor already holds the copy this file was
    /// read off (`sat_slice` stages one per `(sat, path)`), and one
    /// pile of bytes has both digests. If the staged copy hashes to
    /// `was`, its sha256 is what the far machine must still see; the
    /// script over there compares and writes, or compares and does
    /// not.
    ///
    /// A staged copy that is missing or no longer hashes to `was` is
    /// not a refusal yet — it is re-pulled once, because another
    /// reader re-staging the same file is ordinary and has nothing to
    /// do with this save. Only a fresh copy that still does not hash
    /// to `was` means the file really moved.
    async fn sat_write(
        &self,
        sat: &str,
        host: &crate::satellite::Dest,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<(u64, String), String> {
        // The wire's own ceiling, worn here too: a save is one frame
        // everywhere else in khor and a satellite is not the place to
        // invent a second rule.
        if bytes.len() as u64 > crate::proto::SLICE {
            return Err(msg::too_big_to_write(
                bytes.len() as u64,
                crate::proto::SLICE,
            ));
        }
        let staged = self.sat_staging_path(sat, path)?;
        let want = {
            let (h, p, sp, was) = (
                host.clone(),
                path.to_owned(),
                staged.clone(),
                was.to_owned(),
            );
            tokio::task::spawn_blocking(move || -> Result<String, String> {
                let mut now = fs::read(&sp).unwrap_or_default();
                if now.is_empty() || crate::files::digest(&now) != was {
                    crate::satellite::pull_file(&h, &p, &sp)?;
                    now = fs::read(&sp).map_err(|e| msg::cant_read(sp.display(), e))?;
                }
                if crate::files::digest(&now) != was {
                    return Err(msg::file_changed_under_you(&p));
                }
                Ok(crate::satellite::sha256_hex(&now))
            })
            .await
            .map_err(|e| e.to_string())??
        };
        let (h, p, mine) = (host.clone(), path.to_owned(), bytes.to_vec());
        let at_ms =
            tokio::task::spawn_blocking(move || crate::satellite::write_file(&h, &p, &want, &mine))
                .await
                .map_err(|e| e.to_string())??;
        // The staged copy is now a copy of something nobody holds any
        // more. Written through so the next read off this sponsor
        // shows what was just saved rather than what it replaced.
        let _ = fs::write(&staged, bytes);
        Ok((at_ms, crate::files::digest(bytes)))
    }

    /// Whether `channel` names a satellite, and if so its id together
    /// with **the sponsor to ask** — `None` for the sponsor meaning
    /// this machine is it and there is no wire to use.
    ///
    /// **One reading of「is this a satellite and whose」**, because the
    /// three roads that take it (workspaces, the file slice, git) were
    /// three copies of the same six lines and the fourth would have
    /// been a fourth.
    fn sat_and_sponsor(&self, channel: &str) -> Result<Option<(String, Option<String>)>, String> {
        let doc = self.devices_loaded()?.doc;
        let Some(target) = doc.by_name(channel) else {
            return Err(msg::machine_left_table(channel));
        };
        let Some(sp) = target.sponsor.clone() else {
            return Ok(None);
        };
        if sp == self.device_str() {
            return Ok(Some((target.id.clone(), None)));
        }
        let sponsor = doc
            .get(&sp)
            .ok_or_else(|| msg::machine_left_table(channel))?;
        Ok(Some((target.id.clone(), Some(sponsor.name.clone()))))
    }

    fn sat_staging_path(&self, sat: &str, path: &str) -> Result<std::path::PathBuf, String> {
        let dir = self.root().join(".khor").join("satpull");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let digest = blake3::hash(format!("{sat}\n{path}").as_bytes()).to_hex();
        Ok(dir.join(format!(
            "{}-{}",
            &sat[..8.min(sat.len())],
            &digest.as_str()[..16]
        )))
    }

    /// One slice of an offered payload. The offer's recorded size is the
    /// contract: a file that changed size since the offer is refused, not
    /// silently served (the digest would fail far away, much later).
    ///
    /// `remote` is the device fetching: what it fetched is kept as its
    /// own (`transfer::Offer::to`), never as the offer's.
    fn serve_slice(&self, remote: &str, digest: &str, offset: u64) -> Result<Response, String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut offer =
            crate::transfer::load_offer(self.root(), digest)?.ok_or(msg::offer_lost())?;
        let meta = fs::metadata(&offer.path).map_err(|e| {
            // A landed copy deleted since: this machine holds nothing
            // under the digest any more (`transfer::forget_gone_held`).
            crate::transfer::forget_gone_held(self.root(), Some(digest));
            msg::offered_file_unreadable(offer.path.display(), e)
        })?;
        if meta.len() != offer.size {
            return Err(msg::offered_file_changed().into());
        }
        if offset > offer.size {
            return Err(msg::offset_out_of_range(offset, offer.size));
        }
        let mut f = fs::File::open(&offer.path).map_err(msg::offered_file_wont_open)?;
        f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let want = (offer.size - offset).min(proto::SLICE) as usize;
        let mut buf = vec![0u8; want];
        f.read_exact(&mut buf).map_err(msg::cant_read_slice)?;
        // Written only when it changes: slices are asked several at once
        // (`PULL_AHEAD`), and a middle slice rewriting what it loaded
        // could undo the last slice's `done`.
        let last = offset + want as u64 >= offer.size;
        if offer.note_fetch(remote, last) {
            // Read again under one lock: two receivers fetching at once
            // each write the record, and one must not write back what it
            // loaded before the other's mark.
            static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _held = WRITE.lock().unwrap_or_else(|p| p.into_inner());
            let mut now =
                crate::transfer::load_offer(self.root(), digest)?.unwrap_or_else(|| offer.clone());
            if now.note_fetch(remote, last) {
                crate::transfer::save_offer(self.root(), digest, &now)?;
            }
        }
        Ok(Response::Slice {
            total: offer.size,
            bytes: serde_bytes::ByteBuf::from(buf),
        })
    }

    /// Where a transfer's payloads land, one path per offered file.
    /// For saying: accept's answer must name the landing, or the next
    /// person greps the disk for it — the 2026-08-19 install incident
    /// started exactly there.
    pub fn transfer_landing(
        &self,
        id: &crate::SessionId,
    ) -> Result<Vec<std::path::PathBuf>, String> {
        let Some(msg_id) = id.0.strip_prefix("transfer/") else {
            return Err(msg::no_such_transfer(&id.0));
        };
        let (channel, m) = self.find_transfer(msg_id)?;
        let crate::MsgBody::Files(files) = &m.body else {
            return Err(msg::no_such_transfer(&id.0));
        };
        let dir = chat::board_dir(self.root(), &channel)
            .ok_or_else(|| msg::bad_channel_name(format_args!("{channel:?}")))?;
        // Found by digest (`road::landed`); a file not landed yet answers
        // the conversation folder an older khor used, which is not there.
        Ok(files
            .iter()
            .map(|f| {
                crate::road::landed(self.root(), &dir, f)
                    .unwrap_or_else(|| crate::transfer::payload_path(&dir, f))
            })
            .collect())
    }

    /// **A conversation file landed now** (STORE-BRIEF phase 2): its
    /// receiver pulls it at once into the directory the message names
    /// (its receive location when none) — the same move the receiver
    /// starts by itself when the message arrives. Asked here, it is a
    /// retry: a move that failed or was cancelled starts again (from the
    /// bytes a failure kept), one running is waited for, one landed is
    /// answered. Asked from any machine; routed to the receiver, through
    /// the resident serve when one holds the key.
    ///
    /// Returns bytes actually moved this run, and where the files are
    /// **on the machine that received them** — which is this one only
    /// when the transfer was addressed here. See
    /// [`crate::proto::Response::Acted`] for why the paths travel
    /// instead of being worked out at this end.
    pub async fn take(&self, id: &crate::SessionId) -> Result<(u64, Vec<String>), String> {
        self.take_act(id, "take").await
    }

    /// Cancels a conversation file's move on its receiver: the pull ends
    /// before its next slice and nothing partial stays. Asked from any
    /// machine.
    pub async fn stop_take(&self, id: &crate::SessionId) -> Result<(), String> {
        self.take_act(id, "stop").await.map(|_| ())
    }

    async fn take_act(
        &self,
        id: &crate::SessionId,
        action: &str,
    ) -> Result<(u64, Vec<String>), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::Take {
                session: id.0.clone(),
                action: action.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Accepted { moved, landed } => Ok((moved, landed)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.take_with(&ep, id, action).await;
        ep.close().await;
        outcome
    }

    /// Opens a borrow lease to a machine's network (docs/NET.md 借网):
    /// a live tunnel connection whose streams each reach some `host:port`
    /// the exit can reach. The returned [`Borrow`] owns the endpoint it
    /// dialed from, so it must be kept alive while any stream runs.
    ///
    /// Binds its own endpoint — right for a one-shot caller (the CLI verb,
    /// a test). The resident proxy reuses the serve's endpoint instead;
    /// binding a second one under this key would knock the serve off
    /// (endpoint.rs: one live endpoint per key).
    ///
    /// [`Borrow`]: crate::tunnel::Borrow
    pub async fn tunnel_to(&self, machine: &str) -> Result<crate::tunnel::Borrow, String> {
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let conn = self.dial_tunnel(&ep, machine).await?;
        Ok(crate::tunnel::Borrow::new(ep, conn))
    }

    /// Dials a borrow lease on an endpoint the caller keeps alive — the
    /// resident serve's own. Same dial as [`tunnel_to`], but the `Borrow`
    /// does not own the endpoint, because the serve outlives it.
    ///
    /// **In the resident, the lease is the exit's held tunnel wire**,
    /// fetched again for every pipe (`tunnel::Borrow::on_wire`): the wire
    /// is dialled once here, so an exit that cannot be reached is said
    /// now, and after that a wire retired under the lease is re-opened by
    /// the next pipe rather than ending it.
    async fn tunnel_on(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<crate::tunnel::Borrow, String> {
        let conn = self.dial_tunnel(ep, machine).await?;
        let Some(me) = self.me() else {
            return Ok(crate::tunnel::Borrow::on_shared(
                std::sync::Arc::new(ep.clone()),
                conn,
            ));
        };
        let me = std::sync::Arc::downgrade(&me);
        let machine = machine.to_owned();
        Ok(crate::tunnel::Borrow::on_wire(
            std::sync::Arc::new(move || {
                let (me, machine) = (me.clone(), machine.clone());
                Box::pin(async move {
                    let me = me
                        .upgrade()
                        .ok_or_else(|| msg::serve_gone_midway().to_owned())?;
                    let ep = me
                        .current_ears()
                        .ok_or_else(|| msg::serve_gone_midway().to_string())?;
                    let conn = me.dial_tunnel(&ep, &machine).await?;
                    Ok((ep, conn))
                })
            }),
            self.weak(),
        ))
    }

    /// Resolves a machine and opens the tunnel connection to it on `ep`.
    /// The one recipe both borrow dialers share.
    pub(crate) async fn dial_tunnel(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<iroh::endpoint::Connection, String> {
        let (channel, home) = self.resolve(machine)?;
        // Borrowing your own network is nothing to borrow — this machine
        // *is* that network. Dialling your own key would knock the serve
        // off its endpoint and then time out; refuse it in words instead.
        // (Direct browsing from this machine, with no exit, is its own
        // thing and on the ledger.)
        if home == self.device() {
            return Err(msg::borrow_self().into());
        }
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        self.line_to(ep, &target, wires::Proto::Tunnel)
            .await
            .map(|line| line.conn)
            .map_err(|e| unreached_words(&channel, e))
    }

    /// Starts a borrow the serve hosts: dials the lease on `ep`, binds a
    /// local proxy port, and spawns the proxy task tracked so a later
    /// close can reap it. Returns the borrow's id and the proxy's address
    /// — the caller points a browser at the latter. Runs only inside the
    /// serve (it is the key's one endpoint).
    ///
    /// **`listed` decides whether it wears a session row**, and the rule
    /// is docs/NET.md 可达性 (2026-08-17 定形, 一层不占会话列表): the one
    /// borrow that is a session of its own is the one a person holds by
    /// hand (`khor borrow`), because it has no other row to show itself
    /// on and nowhere else to hang its lifetime. A browsing tab's borrow
    /// has both — the tab is its face and its lifetime — so it is
    /// unlisted, and the session list stays a list of sessions.
    ///
    /// The two are **not shared even on one machine**: a hand-held proxy
    /// and a browsing tab pointed at the same exit are two leases, so
    /// closing the row a person is looking at cannot pull the network out
    /// from under a page, and closing the last tab cannot take away a
    /// proxy somebody is holding by hand.
    pub async fn start_borrow(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        listed: bool,
    ) -> Result<(crate::SessionId, std::net::SocketAddr), String> {
        if let Some(node) = self.me() {
            node.require_serving()?;
            let owner = crate::face_io::Owner::node(node.clone())?;
            let endpoint = ep.clone();
            let machine = machine.to_owned();
            let by = crate::deadline::current();
            let task = owner.runtime().spawn(Box::pin(async move {
                let run = node.start_borrow_here(&endpoint, &machine, listed);
                let result = match by {
                    Some(by) => crate::deadline::scope(by, crate::deadline::wait(Some(by), run))
                        .await
                        .map_err(|_| {
                            msg::serve_op_timed_out(
                                if listed { "Borrow" } else { "BorrowUnlisted" },
                                ipc::DEADLINE_SLOW.as_secs(),
                            )
                        })?,
                    None => run.await,
                };
                drop(owner);
                result
            }));
            return task.await.map_err(|error| error.to_string())?;
        }
        // Explicit non-serving callers retain their original endpoint/runtime.
        self.start_borrow_here(ep, machine, listed).await
    }

    async fn start_borrow_here(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        listed: bool,
    ) -> Result<(crate::SessionId, std::net::SocketAddr), String> {
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
        }
        // **One borrow per exit machine, however many pages point at it.**
        // Before this, every open dialled a fresh lease, bound a fresh
        // port and wrote a fresh session row, so three pages at one
        // machine spent three of each and the list filled with borrows
        // nobody could tell apart. `reaches` has kept this shape for
        // attach pipes all along — same file, same reasoning, and its
        // field sits beside this one in `Node`.
        {
            let mut held = self.borrows.lock().await;
            let mine = held.iter().find_map(|(id, b)| {
                (b.machine == machine && b.listed == listed)
                    .then(|| (id.clone(), b.addr, b.is_finished() || b.is_stopping()))
            });
            if let Some((id, addr, finished)) = mine {
                // Alive, and — if it is the kind that has a row — still
                // claimed. An unlisted borrow has no row, so asking
                // `claims` about it would answer "gone" about something
                // that was never there.
                if !finished && (!listed || self.live.claims(&id)) {
                    return Ok((id, addr));
                }
                // The task died, or a close from any process took the row
                // out from under it. Either way the port it holds is not
                // one to hand out again — drop it here rather than wait
                // for the serve's next tick to reap it.
                if let Some(gone) = held.get_mut(&id) {
                    gone.close().await;
                }
                held.remove(&id);
            }
        }
        let borrow = self.tunnel_on(ep, machine).await?;
        let id = if listed {
            let id =
                self.open_ephemeral(khor_core::kind::BORROW, &msg::borrowing_title(machine))?;
            // The lease starts with no pipes, so the row opens 空闲 rather
            // than the 忙碌 a fresh registration writes.
            self.report_state(&id, khor_core::State::Idle)?;
            id
        } else {
            // **Minted, not registered.** An unlisted borrow needs a
            // handle to be closed by and nothing else; the same shape as
            // `open_ephemeral`'s id so nothing downstream has to tell
            // them apart.
            crate::SessionId(format!("{}/{}", khor_core::kind::BORROW, fresh_leaf()?))
        };
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let mut held = self.borrows.lock().await;
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
        }
        // The activity callback rewrites the row as the lease crosses
        // between busy and idle. It owns a bare registry handle (no
        // discovery — it only writes this one row's state), so the proxy
        // task can reach the registry without borrowing the node.
        //
        // **An unlisted borrow gets a callback that does nothing**, and
        // that is not a stub: 忙碌 and 空闲 are words a *row* wears, and
        // this borrow does not have one. Writing them anyway would report
        // a state for a session that is not in the list.
        let activity: crate::tunnel::Activity = if listed {
            let by = crate::live::LiveKind::new(self.root().clone(), self.device());
            let sid = id.clone();
            std::sync::Arc::new(move |busy| {
                let word = if busy {
                    khor_core::State::Busy
                } else {
                    khor_core::State::Idle
                };
                let _ = by.report(&sid, word, crate::live::Source::Reported);
            })
        } else {
            std::sync::Arc::new(|_busy| {})
        };
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = crate::tunnel::serve_proxy_until(
                std::sync::Arc::new(borrow),
                listener,
                activity,
                async {
                    let _ = stopped.await;
                },
            )
            .await;
        });
        let hosted = crate::HostedBorrow {
            machine: machine.to_owned(),
            addr,
            listed,
            stop: Some(stop),
            task: Some(task),
        };
        held.insert(id.clone(), hosted);
        Ok((id, addr))
    }

    /// Ends an unlisted borrow by the handle it was answered with: aborts
    /// the proxy task, which frees the port. Answers whether there was
    /// one — **and a caller may ignore that**: dropping a borrow already
    /// gone is the outcome the caller wanted, not a failure.
    ///
    /// The listed kind is not ended here. It is ended by closing the row
    /// a person is looking at, and `reap_borrows` picks that up on the
    /// tick — which is the whole reason that kind has a row.
    pub(crate) async fn drop_hosted_borrow(&self, id: &crate::SessionId) -> bool {
        let mut held = self.borrows.lock().await;
        let Some(gone) = held.get_mut(id) else {
            return false;
        };
        gone.close().await;
        held.remove(id);
        true
    }

    /// Aborts any hosted borrow whose session row is gone (a close from
    /// any process removed it) and drops finished ones, freeing the proxy
    /// port. Called on the serve's tick, so a close from another process
    /// is reaped within one sync period.
    ///
    /// **An unlisted borrow is only reaped when its task ends.** It has
    /// no row to lose, so `claims` says nothing about it — the thing that
    /// ends it is `drop_hosted_borrow`, asked for by the face that opened
    /// it. Testing it against `claims` would reap every one of them on
    /// the first tick.
    pub(crate) async fn reap_borrows(&self) {
        self.reaches.reap().await;
        let mut held = self.borrows.lock().await;
        held.retain(|id, borrow| {
            if borrow.is_finished() {
                return false;
            }
            if borrow.listed && !self.live.claims(id) {
                borrow.signal_stop();
            }
            true
        });
    }

    async fn close_borrows(&self) {
        let mut held = self.borrows.lock().await;
        // Signal every listener first. Keep each join in the registry if the
        // original bounded shutdown waiter expires before all pipes retire.
        for borrow in held.values_mut() {
            borrow.signal_stop();
        }
        for borrow in held.values_mut() {
            borrow.close().await;
        }
        held.clear();
    }

    /// Removes borrow rows left by a previous serve: their proxies died
    /// with that process, so the rows point at ports nobody holds. Run
    /// once at startup, before answering anyone (docs/handoff: 改了结构,
    /// 为旧结构服务的东西不会自己消失).
    pub(crate) fn sweep_stale_borrows(&self) {
        // Watermark is irrelevant here — we look only at kind and id.
        for row in self.live.rows(|_| 0) {
            if row.kind.0 == khor_core::kind::BORROW {
                let _ = self.live.close_session(&row.id);
            }
        }
    }

    /// Borrows a machine's network through the resident serve, **as a
    /// session of its own**: the serve hosts the proxy and the lease, and
    /// this returns the borrow session's id and the local proxy address.
    /// Requires a serve — the proxy is long-lived and must live in the
    /// process that holds the key, so unlike ls/pull there is no
    /// bind-your-own fallback.
    ///
    /// This is the hand-held one (`khor borrow`): a person is given a
    /// local port to point something at, and the row is how they find it
    /// again and how they end it. A face opening a page wants
    /// [`Node::borrow_unlisted`] instead — see docs/NET.md 可达性.
    pub async fn borrow(&self, machine: &str) -> Result<(String, String), String> {
        match self
            .via_serve(ipc::Op::Borrow {
                machine: machine.to_owned(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::Borrowing { session, addr } => Ok((session, addr)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Err(msg::borrow_needs_serve().into()),
        }
    }

    /// Borrows a machine's network **without taking a row in the session
    /// list** (docs/NET.md 可达性, 一层不占会话列表). What a browsing tab
    /// asks for: the tab is already the face of it and already owns its
    /// lifetime, so a row would be a session in the list that nothing
    /// treats as a session.
    ///
    /// Answers the same pair as [`Node::borrow`], and the id in it is a
    /// handle rather than a row — [`Node::drop_borrow`] is what ends it,
    /// because there is no row to close.
    pub async fn borrow_unlisted(&self, machine: &str) -> Result<(String, String), String> {
        match self
            .via_serve(ipc::Op::BorrowUnlisted {
                machine: machine.to_owned(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::Borrowing { session, addr } => Ok((session, addr)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Err(msg::borrow_needs_serve().into()),
        }
    }

    /// Ends an unlisted borrow by its handle. **Ending one that is
    /// already gone is not an error** — the caller wanted it not to
    /// exist, and that is the state either way.
    ///
    /// Answers `Ok(())` when there is no resident serve too, for the same
    /// reason: no serve means no hosted borrow, so there is nothing left
    /// holding a port. `borrow_unlisted` refuses in that case because
    /// there it is a real failure — it could not do the thing.
    pub async fn drop_borrow(&self, session: &str) -> Result<(), String> {
        match self
            .via_serve(ipc::Op::DropBorrow {
                session: session.to_owned(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::Accepted { .. } => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Ok(()),
        }
    }

    /// Opens a session on `machine` (docs/KHOR.md 发起). Routed like
    /// every one-shot verb: through the resident serve when one holds
    /// this key, on a bound-and-closed endpoint otherwise — the process
    /// that opens it is not the one that runs it, so nothing here needs
    /// to outlive the call.
    // The create's answers plus its token (`crate::once`); the same
    // reason as `open_on_with` for not bundling them.
    #[allow(clippy::too_many_arguments)]
    pub async fn open_on(
        &self,
        machine: &str,
        kind: &str,
        title: &str,
        cwd: &str,
        cmd: &[String],
        size: (u16, u16),
        once: Option<&str>,
    ) -> Result<crate::SessionId, String> {
        self.refuse_unless_it_hosts(machine)?;
        let op = ipc::Op::OpenOn {
            machine: machine.to_owned(),
            kind: kind.to_owned(),
            title: title.to_owned(),
            cwd: cwd.to_owned(),
            cmd: cmd.to_vec(),
            cols: size.0,
            rows: size.1,
            token: once.map(str::to_owned),
        };
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::OpenedOn { session } => Ok(crate::SessionId(session)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self
            .open_on_with(&ep, machine, kind, title, cwd, cmd, size, once)
            .await;
        ep.close().await;
        outcome
    }

    pub(crate) fn recovery_home(home_hex: &str) -> Result<khor_core::DeviceId, String> {
        let home = crate::device_id_from_hex(home_hex)?;
        if home.hex() != home_hex {
            return Err("execution home must be its exact lowercase device ID".into());
        }
        Ok(home)
    }
    pub(crate) fn recovery_offer_reply(
        home: khor_core::DeviceId,
        id: &crate::SessionId,
        value: khor_core::recovery::SessionRecovery,
    ) -> Result<khor_core::recovery::SessionRecovery, String> {
        if value.home != home || &value.id != id {
            return Err("recovery offer answered for another execution home or SID".into());
        }
        Ok(value)
    }
    pub(crate) fn recovered_reply(
        id: &crate::SessionId,
        value: khor_core::recovery::RecoveryResult,
    ) -> Result<khor_core::recovery::RecoveryResult, String> {
        use khor_core::recovery::RecoveryResult;
        match &value {
            RecoveryResult::Opened { id: actual, .. }
            | RecoveryResult::Join { id: actual, .. }
            | RecoveryResult::Pending { id: actual, .. }
            | RecoveryResult::Unknown { id: actual, .. }
                if actual != id =>
            {
                return Err("recovery result answered for another SID".into());
            }
            _ => {}
        }
        Ok(value)
    }
    pub(crate) fn shell_run_reply(
        id: &crate::SessionId,
        value: khor_core::recovery::ShellRunResult,
    ) -> Result<khor_core::recovery::ShellRunResult, String> {
        use khor_core::recovery::ShellRunResult;
        match &value {
            ShellRunResult::Opened { id: next, previous } if previous != id || next == id => {
                return Err("new Shell result has another previous SID".into());
            }
            ShellRunResult::DirectoryRequired { id: actual }
            | ShellRunResult::Pending { id: actual, .. }
            | ShellRunResult::Unknown { id: actual, .. }
                if actual != id =>
            {
                return Err("new Shell result answered for another SID".into());
            }
            _ => {}
        }
        Ok(value)
    }
    fn recovery_peer(&self, home: khor_core::DeviceId) -> Result<DeviceInfo, String> {
        let devices = self
            .device_reader
            .read(&khor_sync::devices::devices_dir(self.root()), self.peer)?;
        devices
            .all()
            .into_iter()
            .find(|device| device.id == home.hex())
            .ok_or("execution home is not in this device table".into())
    }

    /// Imported observation metadata may live only on this reader. Forward its
    /// original reference as data; the execution home re-qualifies the source.
    fn recovery_reference(
        &self,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
    ) -> Result<Option<khor_core::ObservationRef>, String> {
        Self::recovery_reference_at(self.root(), self.peer, home, id)
    }

    pub(crate) fn recovery_reference_at(
        root: &std::path::Path,
        peer: u64,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
    ) -> Result<Option<khor_core::ObservationRef>, String> {
        if !id.0.starts_with("observe/") {
            return Ok(None);
        }
        let record = crate::session_content::Observation::read(root, id)?;
        let reference = record.map(|record| record.reference).or_else(|| {
            Self::cached_peer_rows_readonly_at(root, peer)
                .into_iter()
                .find_map(|(_, _, row)| {
                    (row.id == *id && row.home == home)
                        .then_some(row.observation)
                        .flatten()
                })
        });
        if let Some(reference) = reference.as_ref() {
            crate::session_content::Observation::validate_reference(id, home, reference)?;
        }
        Ok(reference)
    }

    async fn recovery_reference_selected(
        &self,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
    ) -> Result<Option<khor_core::ObservationRef>, String> {
        if !id.0.starts_with("observe/") {
            return Ok(None);
        }
        if let Some(node) = self.me() {
            let id = id.clone();
            return crate::face_reads::node_query(node, None, move |node| {
                node.recovery_reference(home, &id)
            })
            .await;
        }
        self.recovery_reference(home, id)
    }

    async fn recovery_peer_selected(
        &self,
        home: khor_core::DeviceId,
    ) -> Result<DeviceInfo, String> {
        if let Some(node) = self.me() {
            return crate::face_reads::node_query(node, None, move |node| node.recovery_peer(home))
                .await;
        }
        self.recovery_peer(home)
    }

    /// One authenticated route for discovery and import; incoming requests are
    /// executed here and never bounced to a second machine.
    pub async fn session_import_on(
        &self,
        home_hex: &str,
        action: khor_core::session_import::SessionImportAction,
    ) -> Result<khor_core::session_import::SessionImportReply, String> {
        let home = Self::import_home(home_hex, &action)?;
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
            let node = self
                .me()
                .ok_or_else(|| msg::app_node_stopped().to_owned())?;
            return crate::session_import::resident_on(node, home, action).await;
        }
        if let Some(ep) = self.current_ears() {
            return self
                .run_resident_within(
                    "SessionImport",
                    ipc::DEADLINE_SLOW,
                    Box::pin(self.session_import_with(&ep, home, action)),
                )
                .await?;
        }
        if let Some(value) = crate::NodeClient::new(self.root())
            .session_import_on_resident(home_hex, action.clone())
            .await?
        {
            return Ok(value);
        }
        if home == self.device() {
            return self.session_import_here(action).await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|error| error.to_string())?;
        let result = self.session_import_with(&ep, home, action).await;
        ep.close().await;
        result
    }
    pub(crate) fn import_home(
        home_hex: &str,
        action: &khor_core::session_import::SessionImportAction,
    ) -> Result<khor_core::DeviceId, String> {
        let home = Self::recovery_home(home_hex)?;
        if serde_json::to_vec(action)
            .map_err(|error| error.to_string())?
            .len()
            > 16 * 1024
        {
            return Err("Import request exceeds its metadata budget".into());
        }
        Ok(home)
    }
    pub(crate) fn import_reply(
        home: khor_core::DeviceId,
        value: khor_core::session_import::SessionImportReply,
    ) -> Result<khor_core::session_import::SessionImportReply, String> {
        let actual = match &value {
            khor_core::session_import::SessionImportReply::Catalog { value } => &value.home,
            khor_core::session_import::SessionImportReply::Imported { home, .. } => home,
        };
        if *actual != home.hex() {
            return Err("Import reply names another source home".into());
        }
        Ok(value)
    }
    async fn session_import_with(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        action: khor_core::session_import::SessionImportAction,
    ) -> Result<khor_core::session_import::SessionImportReply, String> {
        if home == self.device() {
            return self.session_import_here(action).await;
        }
        let device = self.recovery_peer(home)?;
        match self
            .ask_on(ep, &device, &Request::SessionImport { home, action })
            .await?
        {
            Response::SessionImport { value } => Self::import_reply(home, value),
            Response::Refused { why } => Err(why),
            _ => Err("Unexpected session import response".into()),
        }
    }

    pub async fn session_recovery_on(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
    ) -> Result<khor_core::recovery::SessionRecovery, String> {
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
        }
        let home = Self::recovery_home(home_hex)?;
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
            let node = self
                .me()
                .ok_or_else(|| msg::app_node_stopped().to_owned())?;
            return match crate::face_recovery::submit(
                node,
                ipc::Op::SessionRecovery {
                    home,
                    id: id.clone(),
                    observation: None,
                },
                "SessionRecovery",
            )
            .await?
            {
                ipc::Reply::SessionRecovery { value } => {
                    Self::recovery_offer_reply(home, id, value)
                }
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let observation = self.recovery_reference(home, id)?;
        if let Some(reply) = self
            .via_serve(ipc::Op::SessionRecovery {
                home,
                id: id.clone(),
                observation: observation.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::SessionRecovery { value } => {
                    Self::recovery_offer_reply(home, id, value)
                }
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        if home == self.device() {
            return self
                .session_recovery_here_selected(home, id, observation.as_ref())
                .await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|error| error.to_string())?;
        let result = self.session_recovery_with(&ep, home, id, observation).await;
        ep.close().await;
        result
    }
    async fn session_recovery_with(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
        observation: Option<khor_core::ObservationRef>,
    ) -> Result<khor_core::recovery::SessionRecovery, String> {
        let observation = if observation.is_none() {
            self.recovery_reference_selected(home, id).await?
        } else {
            observation
        };
        if home == self.device() {
            return self
                .session_recovery_here_selected(home, id, observation.as_ref())
                .await;
        }
        let device = self.recovery_peer_selected(home).await?;
        match self
            .ask_on(
                ep,
                &device,
                &Request::SessionRecovery {
                    home,
                    id: id.clone(),
                    observation,
                },
            )
            .await
        {
            Ok(Response::SessionRecovery { value }) => Self::recovery_offer_reply(home, id, value),
            Ok(Response::Refused { why }) => Err(why),
            Ok(other) => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            Err(error) => Ok(khor_core::recovery::SessionRecovery {
                id: id.clone(),
                home,
                current_run: None,
                next_attempt_epoch: None,
                execution: khor_core::recovery::RecoveryExecution::Offline,
                action: khor_core::recovery::RecoveryAction::None,
                native: None,
                previous: None,
                reason: Some(error),
            }),
        }
    }

    pub async fn recover_session_on(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
    ) -> Result<khor_core::recovery::RecoveryResult, String> {
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
        }
        let home = match Self::recovery_home(home_hex) {
            Ok(home) => home,
            Err(reason) => return Ok(khor_core::recovery::RecoveryResult::Refused { reason }),
        };
        if let Err(reason) = Self::check_recovery_token(&token) {
            return Ok(khor_core::recovery::RecoveryResult::Refused { reason });
        }
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
            let node = self
                .me()
                .ok_or_else(|| msg::app_node_stopped().to_owned())?;
            return match crate::face_recovery::submit(
                node,
                ipc::Op::RecoverSession {
                    home,
                    id: id.clone(),
                    expected_run: expected_run.map(str::to_owned),
                    token: token.clone(),
                    observation: None,
                },
                "RecoverSession",
            )
            .await
            {
                Ok(ipc::Reply::RecoverSession { value }) => Self::recovered_reply(id, value),
                Ok(ipc::Reply::Refused { why }) => Err(why),
                Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                Err(error) => Ok(khor_core::recovery::RecoveryResult::Unknown {
                    id: id.clone(),
                    attempt_epoch: token.epoch.clone(),
                    reason: format!("resident-outcome-unknown: {error}"),
                }),
            };
        }
        let observation = self.recovery_reference(home, id)?;
        if let Some(reply) = self
            .via_serve(ipc::Op::RecoverSession {
                home,
                id: id.clone(),
                expected_run: expected_run.map(str::to_owned),
                token: token.clone(),
                observation: observation.clone(),
            })
            .await
        {
            return match reply {
                Ok(ipc::Reply::RecoverSession { value }) => Self::recovered_reply(id, value),
                Ok(ipc::Reply::Refused { why }) => Err(why),
                Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                Err(error) => Ok(khor_core::recovery::RecoveryResult::Unknown {
                    id: id.clone(),
                    attempt_epoch: token.epoch.clone(),
                    reason: format!("resident-outcome-unknown: {error}"),
                }),
            };
        }
        if home == self.device() {
            return self
                .recover_session_here(home, id, expected_run, token, observation.as_ref())
                .await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|error| error.to_string())?;
        let result = self
            .recover_session_with(&ep, home, id, expected_run, token, observation)
            .await;
        ep.close().await;
        result
    }
    async fn recover_session_with(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
        observation: Option<khor_core::ObservationRef>,
    ) -> Result<khor_core::recovery::RecoveryResult, String> {
        let observation = if observation.is_none() {
            self.recovery_reference_selected(home, id).await?
        } else {
            observation
        };
        if home == self.device() {
            return self
                .recover_session_here(home, id, expected_run, token, observation.as_ref())
                .await;
        }
        let device = self.recovery_peer_selected(home).await?;
        let epoch = token.epoch.clone();
        match self
            .ask_on(
                ep,
                &device,
                &Request::RecoverSession {
                    home,
                    id: id.clone(),
                    expected_run: expected_run.map(str::to_owned),
                    token,
                    observation,
                },
            )
            .await
        {
            Ok(Response::RecoverSession { value }) => Self::recovered_reply(id, value),
            Ok(Response::Refused { why }) => Err(why),
            Ok(other) => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            Err(error) => Ok(khor_core::recovery::RecoveryResult::Unknown {
                id: id.clone(),
                attempt_epoch: epoch,
                reason: format!("transport-outcome-unknown: {error}"),
            }),
        }
    }

    pub async fn new_shell_run_on(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
        cwd: Option<&str>,
    ) -> Result<khor_core::recovery::ShellRunResult, String> {
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
        }
        let home = match Self::recovery_home(home_hex) {
            Ok(home) => home,
            Err(reason) => return Ok(khor_core::recovery::ShellRunResult::Refused { reason }),
        };
        if let Err(reason) = Self::check_recovery_token(&token) {
            return Ok(khor_core::recovery::ShellRunResult::Refused { reason });
        }
        if self.resident_runtime.get().is_some() {
            self.require_serving()?;
            let node = self
                .me()
                .ok_or_else(|| msg::app_node_stopped().to_owned())?;
            return match crate::face_recovery::submit(
                node,
                ipc::Op::NewShellRun {
                    home,
                    id: id.clone(),
                    expected_run: expected_run.map(str::to_owned),
                    token: token.clone(),
                    cwd: cwd.map(str::to_owned),
                },
                "NewShellRun",
            )
            .await
            {
                Ok(ipc::Reply::NewShellRun { value }) => Self::shell_run_reply(id, value),
                Ok(ipc::Reply::Refused { why }) => Err(why),
                Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                Err(error) => Ok(khor_core::recovery::ShellRunResult::Unknown {
                    id: id.clone(),
                    attempt_epoch: token.epoch.clone(),
                    reason: format!("resident-outcome-unknown: {error}"),
                }),
            };
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::NewShellRun {
                home,
                id: id.clone(),
                expected_run: expected_run.map(str::to_owned),
                token: token.clone(),
                cwd: cwd.map(str::to_owned),
            })
            .await
        {
            return match reply {
                Ok(ipc::Reply::NewShellRun { value }) => Self::shell_run_reply(id, value),
                Ok(ipc::Reply::Refused { why }) => Err(why),
                Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                Err(error) => Ok(khor_core::recovery::ShellRunResult::Unknown {
                    id: id.clone(),
                    attempt_epoch: token.epoch.clone(),
                    reason: format!("resident-outcome-unknown: {error}"),
                }),
            };
        }
        if home == self.device() {
            return self
                .new_shell_run_here(home, id, expected_run, token, cwd)
                .await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|error| error.to_string())?;
        let result = self
            .new_shell_run_with(&ep, home, id, expected_run, token, cwd)
            .await;
        ep.close().await;
        result
    }
    async fn new_shell_run_with(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
        cwd: Option<&str>,
    ) -> Result<khor_core::recovery::ShellRunResult, String> {
        if home == self.device() {
            return self
                .new_shell_run_here(home, id, expected_run, token, cwd)
                .await;
        }
        let device = self.recovery_peer_selected(home).await?;
        let epoch = token.epoch.clone();
        match self
            .ask_on(
                ep,
                &device,
                &Request::NewShellRun {
                    home,
                    id: id.clone(),
                    expected_run: expected_run.map(str::to_owned),
                    token,
                    cwd: cwd.map(str::to_owned),
                },
            )
            .await
        {
            Ok(Response::NewShellRun { value }) => Self::shell_run_reply(id, value),
            Ok(Response::Refused { why }) => Err(why),
            Ok(other) => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            Err(error) => Ok(khor_core::recovery::ShellRunResult::Unknown {
                id: id.clone(),
                attempt_epoch: epoch,
                reason: format!("transport-outcome-unknown: {error}"),
            }),
        }
    }

    /// Runs the startup exactly once on the target's own shell and home.
    pub async fn open_shell_on(
        &self,
        machine: &str,
        start: crate::shell_start::ShellStart,
    ) -> Result<crate::SessionId, String> {
        start.validate()?;
        self.refuse_unless_it_hosts(machine)?;
        if let Some(reply) = self
            .via_serve(ipc::Op::OpenTerminalOn {
                machine: machine.into(),
                start: start.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::OpenedOn { session } => Ok(crate::SessionId(session)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.open_shell_on_with(&ep, machine, start).await;
        ep.close().await;
        out
    }

    pub async fn open_shell_resident(
        &self,
        machine: &str,
        start: crate::shell_start::ShellStart,
    ) -> Result<crate::SessionId, String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "OpenTerminalOn",
            ipc::DEADLINE_FAR,
            Box::pin(self.open_shell_on_with(&ep, machine, start)),
        )
        .await
        .map_err(msg::session_open_unconfirmed)?
    }

    async fn open_shell_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        start: crate::shell_start::ShellStart,
    ) -> Result<crate::SessionId, String> {
        start.validate()?;
        self.refuse_unless_it_hosts(machine)?;
        self.open_shell_on_with_contract(ep, machine, start, None)
            .await
    }

    async fn open_legacy_shell_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        legacy: crate::proto::LegacyShellStart,
    ) -> Result<crate::SessionId, String> {
        self.open_shell_on_with_contract(ep, machine, legacy.clone().into(), Some(legacy))
            .await
    }

    async fn open_shell_on_with_contract(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        start: crate::shell_start::ShellStart,
        legacy: Option<crate::proto::LegacyShellStart>,
    ) -> Result<crate::SessionId, String> {
        let (channel, home) = self.execution_target(machine)?;
        if home == self.device() {
            return match legacy {
                Some(legacy) => self.open_legacy_shell_here(legacy).await,
                None => self.open_shell_here(start).await,
            };
        }
        let device = self.recovery_peer(home)?;
        if device.sponsor.is_some() {
            if !start.command.trim().is_empty()
                || start.argv.as_ref().is_some_and(|args| !args.is_empty())
                || start.shell.is_some()
            {
                return Err(msg::terminal_ssh_startup().into());
            }
            return self
                .open_on_with(
                    ep,
                    &channel,
                    crate::kind::SHELL,
                    &start.title,
                    &start.cwd,
                    &[],
                    (start.cols, start.rows),
                    Some(&start.token),
                )
                .await;
        }

        let asked = std::time::Instant::now();
        // Preserve the published operation for an older caller and peer. New
        // argv/readiness semantics must travel only under their new word.
        let request = match legacy {
            Some(start) => Request::OpenShellOnce { start },
            None => Request::OpenTerminalOnce { start },
        };
        match self.ask_on(ep, &device, &request).await? {
            Response::Opened { session } => {
                let left =
                    (ipc::DEADLINE_FAR - Duration::from_secs(3)).saturating_sub(asked.elapsed());
                let id = crate::SessionId(session);
                self.list_what_opened_on(ep, &device, &id, LISTED_WITHIN.min(left))
                    .await;
                Ok(id)
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    fn legacy_shell_receipt(
        root: &std::path::Path,
        live: &crate::live::LiveKind,
        token: &str,
    ) -> Result<Option<crate::SessionId>, String> {
        let receipt = root.join(".khor/opened").join(token);
        if !receipt.try_exists().map_err(|error| error.to_string())? {
            return Ok(None);
        }
        let id = crate::once::made(root, token)
            .filter(|id| id.starts_with("shell/") && id.len() > "shell/".len() && id.len() <= 512)
            .map(crate::SessionId)
            .ok_or("Legacy shell creation receipt is invalid; refusing to repeat startup")?;
        let directory = live.dir_of(&id).ok_or(
            "Legacy shell creation receipt names an invalid session; refusing to repeat startup",
        )?;
        let meta = std::fs::read(directory.join("meta.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<crate::live::Meta>(&bytes).ok())
            .ok_or("Legacy shell creation receipt has no registered session; refusing to repeat startup")?;
        if meta.kind != crate::kind::SHELL || meta.id != id.0 || meta.gui_run.is_some() {
            return Err("Legacy shell creation receipt does not name its registered shell; refusing to repeat startup".into());
        }
        Ok(Some(id))
    }

    async fn open_legacy_shell_here(
        &self,
        legacy: crate::proto::LegacyShellStart,
    ) -> Result<crate::SessionId, String> {
        self.refuse_unless_hosting()?;
        let start: crate::shell_start::ShellStart = legacy.into();
        start.validate()?;
        let token = start.token.clone();
        let id = self.open_shell_here(start).await?;
        // Retain the published ledger too, so an older resident still answers
        // this legacy caller's retry after a rollback without another startup.
        crate::once::note(self.root(), &token, &id.0)?;
        Ok(id)
    }

    async fn open_shell_here(
        &self,
        start: crate::shell_start::ShellStart,
    ) -> Result<crate::SessionId, String> {
        self.open_shell_here_from(start, None, None).await
    }
    pub(crate) async fn open_shell_here_from(
        &self,
        start: crate::shell_start::ShellStart,
        ancestry: Option<crate::live::ShellRun>,
        selected_shell: Option<String>,
    ) -> Result<crate::SessionId, String> {
        use crate::once::{self, ShellPhase};

        static STARTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
        self.refuse_unless_hosting()?;
        start.validate()?;
        let held = once::lock(&start.token).await;
        let permit = STARTS.acquire().await.map_err(|error| error.to_string())?;
        let intent = (
            &start.title,
            &start.cwd,
            &start.command,
            &start.argv,
            start.headless,
            &selected_shell,
        );
        let intent = match start.shell {
            Some(shell) => serde_json::to_vec(&(intent, shell)),
            None => serde_json::to_vec(&intent),
        }
        .map_err(|error| error.to_string())?;
        let fingerprint = blake3::hash(&intent).to_hex().to_string();
        let live = self.live.clone();
        let root = self.root().to_path_buf();
        let (peer, revision) = (self.peer, self.session_revision.clone());
        tokio::task::spawn_blocking(move || {
            // The caller can stop waiting while this worker is still starting the host.
            let _admission = (held, permit);
            if let Some(id) = Self::legacy_shell_receipt(&root, &live, &start.token)? {
                let equivalent = !start.headless
                    && start.argv.is_none()
                    && start.shell.is_none()
                    && selected_shell.is_none()
                    && ancestry.is_none();
                let binding = if equivalent {
                    fingerprint.as_str()
                } else {
                    "legacy-startup-reserved"
                };
                let claim = once::claim_shell(&root, &start.token, binding, Some(&id.0))?;
                if !equivalent {
                    return Err("Legacy shell creation token already ran; new startup options require a new token".into());
                }
                return Ok(claim.id());
            }

            let mut claim = once::claim_shell(&root, &start.token, &fingerprint, None)?;
            let id = claim.id();
            match claim.phase() {
                ShellPhase::Ready => return Ok(id),
                ShellPhase::Failed(why) => return Err(why.clone()),
                _ => {}
            }
            let dir = live.dir_of(&id).ok_or_else(|| msg::not_a_session_id(&id.0))?;
            let legacy = matches!(claim.phase(), ShellPhase::Legacy);
            if !matches!(claim.phase(), ShellPhase::Reserved) || dir.join("meta.json").exists() {
                if crate::host::read_host_file(&dir).is_err() {
                    let why = "the original Shell has not confirmed its startup";
                    return Err(Self::shell_start_failure(&dir, &mut claim, why));
                }
            } else {
                Self::launch_claimed_shell(
                    &root, &live, &dir, &id, &start, ancestry, selected_shell, &mut claim,
                )?;
            }
            if !legacy {
                Self::publish_new_session(&root, peer, &revision, &id)
                    .map_err(msg::session_open_unconfirmed)?;
            }
            claim.record(ShellPhase::Ready).map_err(msg::session_open_unconfirmed)?;
            Ok(id)
        })
        .await
        .map_err(msg::session_open_unconfirmed)?
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_claimed_shell(
        root: &std::path::Path,
        live: &crate::live::LiveKind,
        dir: &std::path::Path,
        id: &crate::SessionId,
        start: &crate::shell_start::ShellStart,
        ancestry: Option<crate::live::ShellRun>,
        selected_shell: Option<String>,
        claim: &mut crate::once::ShellClaim,
    ) -> Result<(), String> {
        let cwd = crate::shell_start::directory(&start.cwd)?;
        let shell_scripts = crate::integration::dir(&root.join(".khor"));
        let shell = match (selected_shell, start.shell) {
            (Some(resolved), _) => resolved,
            (None, Some(choice)) => choice.resolve()?,
            (None, None) => crate::shell_start::default_shell(),
        };
        let startup =
            crate::shell_start::startup_command(&shell, &start.command, start.argv.as_deref())?;
        let argv = crate::shell_start::command(&shell);
        if crate::find_program(&shell, Node::user_path()).is_none() {
            return Err(msg::command_not_found(&shell, Node::user_path()));
        }
        if !startup.trim().is_empty()
            && crate::integration::plan(&shell_scripts, &argv, |key| std::env::var(key).ok())
                .is_none()
        {
            return Err("Automatic terminal startup requires a supported shell integration".into());
        }
        let title = if start.title.trim().is_empty() {
            std::path::Path::new(&shell)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            start.title.trim().to_owned()
        };
        claim.record(crate::once::ShellPhase::Starting)?;
        let prepare = || {
            live.register(
                id,
                crate::kind::SHELL,
                &title,
                None,
                Self::category_of_started(crate::kind::SHELL),
            )?;
            live.learn_place(id, &cwd)?;
            if ancestry.is_some() || start.shell.is_some() {
                live.record_shell_start(id, ancestry, start.shell)?;
            }
            #[cfg(test)]
            legacy_shell_tests::pause_start(root)?;
            Ok::<_, String>(())
        };
        if let Err(why) = prepare() {
            claim.record(crate::once::ShellPhase::Failed(why.clone()))?;
            return Err(why);
        }
        crate::host::spawn_shell_with_readiness_at(
            &cwd,
            dir,
            id,
            &argv,
            (start.cols.clamp(20, 500), start.rows.clamp(5, 200)),
            &startup,
            start.headless,
        )
        .map_err(|why| Self::shell_start_failure(dir, claim, &why))
    }

    fn shell_start_failure(
        dir: &std::path::Path,
        claim: &mut crate::once::ShellClaim,
        why: &str,
    ) -> String {
        if let Ok(recorded) = fs::read_to_string(crate::host::host_error_path(dir))
            && !recorded.trim().is_empty()
        {
            let recorded = recorded.trim().to_owned();
            return claim
                .record(crate::once::ShellPhase::Failed(recorded.clone()))
                .map_or_else(msg::session_open_unconfirmed, |()| recorded);
        }
        msg::session_open_unconfirmed(why)
    }

    /// An agent session by name, on any machine — the wizard's four
    /// answers carried to where the session is born ([`Request::OpenAgent`]).
    /// Through the resident when there is one, like [`Node::open_on`].
    pub async fn open_agent_on(
        &self,
        machine: &str,
        dir: &str,
        title: &str,
        form: &str,
        agent: &str,
        once: Option<&str>,
    ) -> Result<crate::SessionId, String> {
        self.refuse_unless_it_hosts(machine)?;
        let op = ipc::Op::OpenAgentOn {
            machine: machine.to_owned(),
            dir: dir.to_owned(),
            title: title.to_owned(),
            form: form.to_owned(),
            agent: agent.to_owned(),
            token: once.map(str::to_owned),
        };
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::OpenedOn { session } => Ok(crate::SessionId(session)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self
            .open_agent_on_with(&ep, machine, dir, title, form, agent, once)
            .await;
        ep.close().await;
        outcome
    }

    pub async fn open_agent_resident(
        &self,
        machine: &str,
        start: crate::agent_open::AgentStart,
        token: Option<&str>,
    ) -> Result<crate::SessionId, String> {
        self.require_serving()?;
        let node = self.me().ok_or("RuntimeShutDown")?;
        let endpoint = self.resident_endpoint()?;
        let owner = crate::face_io::Owner::node(node.clone())?;
        let (machine, token) = (machine.to_owned(), token.map(str::to_owned));
        owner
            .run(
                "OpenAgentOn",
                ipc::DEADLINE_FAR,
                Box::pin(async move {
                    node.open_agent_on_with(
                        &endpoint,
                        &machine,
                        &start.dir,
                        &start.title,
                        &start.form,
                        &start.agent,
                        token.as_deref(),
                    )
                    .await
                }),
            )
            .await
            .map_err(msg::session_open_unconfirmed)?
    }

    // The create's answers plus its token (`crate::once`); the same
    // reason as `open_on_with` for not bundling them.
    #[allow(clippy::too_many_arguments)]
    async fn open_agent_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        dir: &str,
        title: &str,
        form: &str,
        agent: &str,
        once: Option<&str>,
    ) -> Result<crate::SessionId, String> {
        self.refuse_unless_it_hosts(machine)?;
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            return self
                .start_agent_here(
                    crate::agent_open::AgentStart {
                        dir: dir.to_owned(),
                        title: title.to_owned(),
                        form: form.to_owned(),
                        agent: agent.to_owned(),
                    },
                    once.map(str::to_owned),
                )
                .await;
        }
        // A satellite has no khor of its own to host a conversation:
        // what `open_on` reaches over ssh is a shell, and an agent
        // process khor speaks a protocol to has to run beside a khor.
        if self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .is_some_and(|d| d.sponsor.is_some())
        {
            return Err(msg::agent_not_on_a_satellite(&channel));
        }
        let req = Request::OpenAgent {
            dir: dir.to_owned(),
            title: title.to_owned(),
            form: form.to_owned(),
            agent: agent.to_owned(),
        };
        let once = once.map(|token| {
            (
                "OpenAgentOnce",
                Request::OpenAgentOnce {
                    token: token.to_owned(),
                    dir: dir.to_owned(),
                    title: title.to_owned(),
                    form: form.to_owned(),
                    agent: agent.to_owned(),
                },
            )
        });
        self.ask_open(ep, &channel, req, once).await
    }

    async fn start_agent_here(
        &self,
        start: crate::agent_open::AgentStart,
        token: Option<String>,
    ) -> Result<crate::SessionId, String> {
        crate::agent_open::start_here(self.root().to_path_buf(), self.me(), start, token).await
    }

    /// 常去的地方 on any machine (`(path, shown, sessions, last_ms)`,
    /// newest first). This machine's answers without a resident; another
    /// machine's goes through one when there is one. An older khor over
    /// there answers with no list at all, which the caller treats as
    /// silence and not as an error — the wizard's box still takes a path.
    pub async fn places_on(
        &self,
        machine: &str,
    ) -> Result<Vec<(String, String, u32, i64)>, String> {
        if machine.is_empty() || machine == self.name() {
            return Ok(self.places_shown());
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::PlacesOn {
                machine: machine.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Places { places } => Ok(places),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.places_on_with(&ep, machine).await;
        ep.close().await;
        outcome
    }

    /// What a machine is busy with (`khor_core::Load`), `top` rows deep.
    /// Sample this machine locally. A resident asks a remote machine on
    /// its live endpoint, and a standalone caller hands off when it can.
    /// A refusal from an older remote node is surfaced to the caller.
    pub async fn load_on(
        &self,
        machine: &str,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    ) -> Result<khor_core::Load, String> {
        if machine.is_empty() || machine == self.name() {
            return self.load_here(top, by, desc).await;
        }
        let op = ipc::Op::LoadOn {
            machine: machine.to_owned(),
            top,
            by,
            desc,
        };
        if let Some(ep) = self.current_ears() {
            let budget = op.deadline();
            let by_at = crate::deadline::earlier(Some(tokio::time::Instant::now() + budget))
                .expect("load supplies its deadline");
            let load =
                crate::deadline::scope(by_at, self.load_on_with(&ep, machine, top, by, desc));
            return crate::deadline::wait(Some(by_at), load)
                .await
                .map_err(|_| msg::serve_op_timed_out("LoadOn", budget.as_secs()))?;
        }
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::Load { load } => Ok(load),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.load_on_with(&ep, machine, top, by, desc).await;
        ep.close().await;
        outcome
    }

    async fn load_here(
        &self,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    ) -> Result<khor_core::Load, String> {
        let root = self.root.clone();
        crate::top::on_worker(move || Self::load(&root, top as usize, by, desc)).await
    }

    async fn load_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    ) -> Result<khor_core::Load, String> {
        if machine.is_empty() || machine == self.name() {
            return self.load_here(top, by, desc).await;
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return self.load_here(top, by, desc).await;
        }
        // **The day only when it moved** (round NET-4): asked with the
        // stamp of the day held from the last answer; an unchanged day
        // is filled in from that. A refusal — an older khor that does
        // not know the question, or a column it cannot rank by — falls
        // through to the plain ask below, whose answer says which.
        let held = {
            let days = self.days_held.lock().unwrap_or_else(|p| p.into_inner());
            days.get(&home.hex()).cloned()
        };
        let since = Request::LoadSince {
            top,
            by,
            desc,
            day: held.as_ref().map(|(stamp, _)| *stamp).unwrap_or(0),
        };
        if let Ok(Response::LoadSince { top, day, cpu_day }) = self.ask(ep, &channel, &since).await
        {
            let cpu_day = match (cpu_day, held) {
                (Some(fresh), _) => Some(fresh),
                (None, Some((stamp, kept))) if stamp == day => Some(kept),
                _ => None,
            };
            if let Some(cpu_day) = cpu_day {
                self.days_held
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(home.hex(), (day, cpu_day.clone()));
                return Ok(khor_core::Load { top, cpu_day });
            }
        }
        let req = Request::Load { top, by, desc };
        // **Asked twice, because this one is a reading.** The first ask
        // may land on a pipe whose far end went away without closing
        // it (`ask` says why that is not the same as a closed one) —
        // and by the time it fails, `ask` has retired that entry, so
        // the second ask dials. Safe to repeat precisely because it
        // reads and changes nothing; `Open` next door may not.
        let answer = match self.ask(ep, &channel, &req).await {
            Ok(a) => a,
            Err(_) => self.ask(ep, &channel, &req).await?,
        };
        match answer {
            Response::Load { load } => Ok(load),
            // **The far side gets to say why.** This used to read
            // `Refused { .. }` and answer `LOAD_PREDATES` for every
            // refusal, arguing that a machine this side just resolved
            // from its own table can only be refusing because its khor
            // predates the op. **The inference was right about the
            // cause and wrong about everything it went on to say.** On
            // 2026-09-04 ordering by PID on a remote printed 「那边的
            // khor 版本旧,还报不了进程和 CPU 走势」: the first half was
            // true (that khor's `TopBy` has no `Pid`), and the second
            // half was false in the same second — every other column on
            // that same machine answered, top and day chart included.
            // One word it could not read became a sentence about the
            // whole op, and the reader is sent to fix the wrong thing.
            //
            // A `why` that travelled all this way is the answer to the
            // question the sentence was guessing at, so it is what goes
            // on screen. The guess is kept only for a refusal that
            // arrived empty-handed, which is the one case where there
            // is nothing to say but what we can infer.
            Response::Refused { why } if why.trim().is_empty() => Err(msg::load_predates().into()),
            Response::Refused { why } => Err(msg::load_refused(why)),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Declares a directory on some machine a workspace, for everyone.
    /// `machine` empty is this one.
    ///
    /// **Adding is the one workspace verb that goes out on the wire**,
    /// and only to ask one question: is that a directory? The list
    /// itself is local ([`Node::workspaces`]) because it is a set of
    /// decisions, but a decision about a path nobody can stand in is a
    /// row that will never open, made at the one moment somebody is
    /// there to be told. A machine that cannot be reached refuses the
    /// add rather than taking it on faith — the alternative is a list
    /// that fills up with typos.
    ///
    /// This machine answers from its own filesystem; another machine
    /// answers through `Ls`, which is also the road a satellite's
    /// listing already takes through its sponsor ([`Node::ls_of`]), so
    /// all three kinds of machine are checked by one call.
    ///
    /// **Adding something already on the list changes nothing** — in
    /// particular it does not unpin it. `add` means 「be on the list」,
    /// and it is the same word whether or not it already was.
    pub async fn ws_add(&self, machine: &str, path: &str) -> Result<(), String> {
        if !std::path::Path::new(path).is_absolute() {
            return Err(msg::path_not_absolute(path));
        }
        let (_, home) = self.resolve_or_here(machine)?;
        // **Stored as the holding machine spells it, links resolved**
        // — `files::list_dir` says why. The key must match what a
        // session in that directory will record, or the row never
        // shows its own sessions.
        let real = if home == self.device() {
            if !std::path::Path::new(path).is_dir() {
                return Err(msg::ws_not_a_dir(path));
            }
            std::fs::canonicalize(path)
                .map_err(|e| msg::cant_list_dir(path, e))?
                .display()
                .to_string()
        } else {
            // That machine's own sentence about why it could not list
            // the path is the one to show — it already says whether the
            // path is a file, is missing, or the machine is unreachable
            // (the `load-*` pair's lesson, zh.toml).
            self.ls_of(machine, path).await?.0
        };
        let loaded = self.workspaces_loaded()?;
        let key = khor_sync::workspaces::key(&home.hex(), &real);
        if loaded.doc.state(&key) == khor_sync::workspaces::State::No {
            loaded.doc.set(&key, khor_sync::workspaces::State::Yes)?;
            let mut store = loaded.store;
            store.flush(&loaded.doc)?;
        }
        Ok(())
    }

    /// Takes a path off whichever machine holds it.
    ///
    /// **The recycle bin is only this machine's.** `trash` is asked for
    /// exactly where somebody could go and look in it — the machine
    /// khor's face is running on — and nowhere else: a file put in a
    /// far machine's bin is neither gone nor findable, which is the
    /// worst of both (`crate::proto::Request::Remove`). So this is the
    /// one verb whose meaning differs by machine, and the face says
    /// which one it is about to do before anybody presses.
    pub async fn remove_path(&self, machine: &str, path: &str) -> Result<(), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::RemoveOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Removed => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.remove_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    /// Apply a file-manager edit using the endpoint already serving this face.
    pub async fn edit_directory_resident(
        &self,
        machine: &str,
        edit: crate::DirectoryEdit<'_>,
    ) -> Result<(), String> {
        use crate::DirectoryEdit;

        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "DirectoryEdit",
            ipc::DEADLINE_FAR,
            Box::pin(async {
                match edit {
                    DirectoryEdit::Remove(path) => self.remove_with(&ep, machine, path).await,
                    DirectoryEdit::Mkdir(path) => self.mkdir_with(&ep, machine, path).await,
                    DirectoryEdit::Touch(path) => self.touch_with(&ep, machine, path).await,
                    DirectoryEdit::Rename { from, to } => {
                        self.rename_with(&ep, machine, from, to).await
                    }
                }
            }),
        )
        .await
        .map_err(msg::file_edit_unconfirmed)?
    }

    async fn remove_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(), String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let p = path.to_owned();
            // The one caller that asks for the bin.
            return self
                .storage_io
                .file(&p)
                .write(move || crate::files::remove(&p, true))
                .await;
        }
        // Resolve proved the name microseconds ago, but two reads of
        // one table can straddle a removal.
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        // **A satellite routes to its sponsor**, the road `Ls` and
        // `FetchPath` already take: nothing can dial a satellite, so
        // asking it directly is a frame that goes nowhere.
        if let Some(sp) = target.sponsor.clone() {
            let sat = target.id.clone();
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                let path = path.to_owned();
                return tokio::task::spawn_blocking(move || crate::satellite::remove(&host, &path))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let sponsor = self
                .devices_loaded()?
                .doc
                .get(&sp)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            let req = Request::SatRemove {
                sat,
                path: path.to_owned(),
            };
            return match self
                .ask(ep, &sponsor.name, &req)
                .await
                .map_err(msg::file_edit_unconfirmed)?
            {
                Response::Removed => Ok(()),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Remove {
                    path: path.to_owned(),
                },
            )
            .await
            .map_err(msg::file_edit_unconfirmed)?
        {
            Response::Removed => Ok(()),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// The ssh road to a satellite this machine sponsors, by the name
    /// the tables call it. **Asked again rather than carried down from
    /// [`Self::sat_and_sponsor`]**: that one answers whose satellite it
    /// is, this one answers how to reach it, and a row can lose its
    /// address without leaving the table.
    fn sponsored_host(&self, channel: &str) -> Result<crate::satellite::Dest, String> {
        self.devices_loaded()?
            .doc
            .by_name(channel)
            .and_then(|d| crate::satellite::Dest::of(&d))
            .ok_or_else(|| msg::sat_no_ssh_host(channel))
    }

    /// Makes one directory on whichever machine holds the parent
    /// (工作区第五轮). One directory, never a chain; a name already
    /// taken is refused (`crate::files::mkdir`).
    pub async fn mkdir(&self, machine: &str, path: &str) -> Result<(), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::MkdirOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Made => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.mkdir_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    async fn mkdir_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(), String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let p = path.to_owned();
            return self
                .storage_io
                .file(&p)
                .write(move || crate::files::mkdir(&p))
                .await;
        }
        // A satellite routes to its sponsor, `remove_with`'s road.
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.sponsored_host(&channel)?;
                let p = path.to_owned();
                return tokio::task::spawn_blocking(move || crate::satellite::mkdir(&host, &p))
                    .await
                    .map_err(|e| e.to_string())?;
            };
            let req = Request::SatMkdir {
                sat,
                path: path.to_owned(),
            };
            return match self
                .ask(ep, &sponsor, &req)
                .await
                .map_err(msg::file_edit_unconfirmed)?
            {
                Response::Made => Ok(()),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Mkdir {
                    path: path.to_owned(),
                },
            )
            .await
            .map_err(msg::file_edit_unconfirmed)?
        {
            Response::Made => Ok(()),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Makes an empty file on whichever machine holds the directory.
    ///
    /// **A write of no bytes claiming there is nothing there** — that is
    /// the whole of it on every road but one, and it is why a khor built
    /// before this verb existed already answers it correctly: an empty
    /// `was` is [`crate::files::write_whole`]'s 「there should be
    /// nothing here」, and a name already taken fails that claim. So
    /// there is no `Request::Touch` on the wire at all.
    ///
    /// The one road that is not a write is a satellite's
    /// ([`crate::proto::Request::SatTouch`] says why).
    pub async fn touch(&self, machine: &str, path: &str) -> Result<(), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::TouchOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Made => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.touch_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    async fn touch_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(), String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let p = path.to_owned();
            return self
                .storage_io
                .file(&p)
                .write(move || crate::files::touch(&p))
                .await;
        }
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.sponsored_host(&channel)?;
                let p = path.to_owned();
                return tokio::task::spawn_blocking(move || crate::satellite::touch(&host, &p))
                    .await
                    .map_err(|e| e.to_string())?;
            };
            let req = Request::SatTouch {
                sat,
                path: path.to_owned(),
            };
            return match self
                .ask(ep, &sponsor, &req)
                .await
                .map_err(msg::file_edit_unconfirmed)?
            {
                Response::Made => Ok(()),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        // Every ordinary machine: the write it has always answered.
        self.write_path_with(ep, &channel, path, "", b"")
            .await
            .map(|_| ())
    }

    /// Moves a name on whichever machine holds it — inside a directory
    /// or across two of them, which is one verb and is why it is spelled
    /// `mv`. The target is never overwritten
    /// (`crate::files::rename_path`).
    pub async fn rename_path(&self, machine: &str, from: &str, to: &str) -> Result<(), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::RenameOn {
                machine: machine.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Renamed => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.rename_with(&ep, machine, from, to).await;
        ep.close().await;
        out
    }

    async fn rename_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        from: &str,
        to: &str,
    ) -> Result<(), String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let (a, b) = (from.to_owned(), to.to_owned());
            return tokio::task::spawn_blocking(move || crate::files::rename_path(&a, &b))
                .await
                .map_err(|e| e.to_string())?;
        }
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.sponsored_host(&channel)?;
                let (a, b) = (from.to_owned(), to.to_owned());
                return tokio::task::spawn_blocking(move || {
                    crate::satellite::rename_path(&host, &a, &b)
                })
                .await
                .map_err(|e| e.to_string())?;
            };
            let req = Request::SatRename {
                sat,
                from: from.to_owned(),
                to: to.to_owned(),
            };
            return match self
                .ask(ep, &sponsor, &req)
                .await
                .map_err(msg::file_edit_unconfirmed)?
            {
                Response::Renamed => Ok(()),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        let req = Request::RenamePath {
            from: from.to_owned(),
            to: to.to_owned(),
        };
        match self
            .ask(ep, &channel, &req)
            .await
            .map_err(msg::file_edit_unconfirmed)?
        {
            Response::Renamed => Ok(()),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn subscriptions_local(
        &self,
        action: crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        if let Some(node) = self.me() {
            return crate::subscriptions::local(node, action).await;
        }
        // The credential store may invoke the platform keychain. Keep it off
        // the resident's reactor, as the quota reader does for provider HTTP.
        let root = self.root().to_path_buf();
        tokio::task::spawn_blocking(move || Node::open(root)?.subscriptions_here(action))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Existing foreground/resident callers keep this exact Node and endpoint.
    /// Standalone callers keep the original cold wait without a new ceiling.
    pub async fn subscriptions_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        action: crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        if machine.trim().is_empty() {
            return Err(msg::subscription_computer().into());
        }
        if self.resident_runtime.get().is_some() {
            let endpoint = self.resident_endpoint()?;
            let node = self.clone();
            let owner = crate::face_io::Owner::node(node.clone())?;
            let machine = machine.to_owned();
            let failure = action.clone();
            return owner
                .run(
                    "SubscriptionsOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async move {
                        node.subscriptions_owned_with(Some(&endpoint), &machine, action)
                            .await
                    }),
                )
                .await
                .map_err(|why| crate::subscriptions::unfinished(&failure, why))?;
        }
        let endpoint = self.current_ears();
        let failure = action.clone();
        let operation = self.subscriptions_owned_with(endpoint.as_deref(), machine, action);
        if endpoint.is_some() {
            self.run_resident_within("SubscriptionsOn", ipc::DEADLINE_FAR, Box::pin(operation))
                .await
                .map_err(|why| crate::subscriptions::unfinished(&failure, why))?
        } else {
            operation.await
        }
    }

    async fn subscriptions_owned_with(
        self: &std::sync::Arc<Self>,
        ep: Option<&iroh::Endpoint>,
        machine: &str,
        action: crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        if machine.trim().is_empty() {
            return Err(msg::subscription_computer().into());
        }
        let selected = machine.to_owned();
        let local_action = action.clone();
        let route = crate::subscriptions::physical(
            self.clone(),
            matches!(action, crate::subscriptions::Action::Import { .. }),
            move |node| {
                let (channel, home) = node.recognition_target(&selected)?;
                if home == node.device() {
                    return node
                        .subscriptions_here(local_action)
                        .map(crate::subscriptions::Route::Here);
                }
                if node.sat_and_sponsor(&channel)?.is_some() {
                    return Err(msg::subscription_computer().into());
                }
                Ok(crate::subscriptions::Route::Far { channel, home })
            },
        )
        .await?;
        let (channel, home) = match route {
            crate::subscriptions::Route::Here(answer) => return Ok(answer),
            crate::subscriptions::Route::Far { channel, home } => (channel, home),
        };
        // Release the local physical seat before a peer uses its own. Once the
        // remote operation starts, its reply and local registration have an
        // owner even if the requesting face disconnects.
        let by = crate::deadline::current();
        let endpoint = ep.cloned();
        let node = self.clone();
        let failure = action.clone();
        let owner = crate::face_io::Owner::node(node.clone())?;
        let runtime = owner.runtime();
        let (send, receive) = tokio::sync::oneshot::channel();
        runtime.spawn(Box::pin(async move {
            if send.is_closed() || crate::deadline::expired(by) {
                return;
            }
            let operation = async {
                owner.check()?;
                let temporary = endpoint.is_none();
                let endpoint = match endpoint {
                    Some(ep) => ep,
                    None => node
                        .bind_client(node.secret_key().clone())
                        .await
                        .map_err(|e| e.to_string())?,
                };
                let result = async {
                    let answer = node.subscriptions_ask(&endpoint, &channel, &action).await?;
                    if let crate::subscriptions::Answer::Imported { account } = &answer {
                        let account = account.clone();
                        crate::subscriptions::physical(node.clone(), true, move |node| {
                            node.keep_imported_subscription(&account, &home.hex())
                        })
                        .await?;
                    }
                    Ok(answer)
                }
                .await;
                if temporary {
                    endpoint.close().await;
                }
                result
            };
            let result = match by {
                Some(by) => crate::deadline::scope(by, operation).await,
                None => operation.await,
            };
            drop(owner);
            let _ = send.send(result);
        }));
        crate::deadline::wait(by, receive)
            .await
            .map_err(|_| {
                crate::subscriptions::unfinished(
                    &failure,
                    msg::serve_op_timed_out("SubscriptionsOn", ipc::DEADLINE_FAR.as_secs()),
                )
            })?
            .map_err(|e| crate::subscriptions::unfinished(&failure, e))?
    }

    /// Discovery is explicit and stays on the selected machine. A failed dial
    /// must never fall back to inspecting this machine's login.
    pub async fn subscriptions_on(
        &self,
        machine: &str,
        action: crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        if machine.trim().is_empty() {
            return Err(msg::subscription_computer().into());
        }
        if let Some(node) = self.me() {
            return node.subscriptions_resident(machine, action).await;
        }
        let (_, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.subscriptions_local(action).await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::SubscriptionsOn {
                machine: machine.into(),
                action: action.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Subscriptions { answer } => Ok(answer),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.subscriptions_on_with(&ep, machine, action).await;
        ep.close().await;
        out
    }

    async fn subscriptions_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        action: crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        if machine.trim().is_empty() {
            return Err(msg::subscription_computer().into());
        }
        let (channel, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.subscriptions_local(action).await;
        }
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Err(msg::subscription_computer().into());
        }
        let answer = self.subscriptions_ask(ep, &channel, &action).await?;
        if let crate::subscriptions::Answer::Imported { account } = &answer {
            self.keep_imported_subscription(account, &home.hex())?;
        }
        Ok(answer)
    }

    async fn subscriptions_ask(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        action: &crate::subscriptions::Action,
    ) -> Result<crate::subscriptions::Answer, String> {
        let answer = match self
            .ask(
                ep,
                channel,
                &Request::Subscriptions {
                    action: action.clone(),
                },
            )
            .await?
        {
            Response::Subscriptions { answer } => answer,
            Response::Refused { why }
                if why.trim().is_empty()
                    || (why.contains("unknown variant") && why.contains("Subscriptions")) =>
            {
                return Err(msg::subscription_predates().into());
            }
            Response::Refused { why } => return Err(why),
            other => return Err(msg::peer_non_answer(format_args!("{other:?}"))),
        };
        crate::subscriptions::validate(action, answer)
    }

    fn recognition_target(&self, machine: &str) -> Result<(String, khor_core::DeviceId), String> {
        if let Some(d) = self.devices()?.into_iter().find(|d| d.id == machine) {
            return Ok((d.name, crate::device_id_from_hex(&d.id)?));
        }
        self.resolve_or_here(machine)
    }

    async fn delegation_local(
        &self,
        caller: khor_core::DeviceId,
        action: crate::delegation::Action,
    ) -> Result<crate::delegation::Answer, String> {
        let root = self.root().to_path_buf();
        tokio::task::spawn_blocking(move || Node::open(root)?.delegation_here(caller, action))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn delegation_on(
        &self,
        machine: &str,
        action: crate::delegation::Action,
    ) -> Result<crate::delegation::Answer, String> {
        let selected = match &action {
            crate::delegation::Action::Bound { binding, .. } => Some(binding.home.hex()),
            crate::delegation::Action::ResolveBinding { .. } => {
                Some(self.recognition_target(machine)?.1.hex())
            }
            _ => None,
        };
        let machine = selected.as_deref().unwrap_or(machine);
        if let Some(reply) = self
            .via_serve(ipc::Op::Delegation {
                machine: machine.into(),
                action: action.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Delegation { answer } => {
                    let home = match &action {
                        crate::delegation::Action::Bound { binding, .. } => binding.home,
                        _ => self.recognition_target(machine)?.1,
                    };
                    crate::delegation::validate_answer(&action, home, self.device(), &answer)?;
                    Ok(answer)
                }
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let (_, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.delegation_local(self.device(), action).await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let result = self.delegation_with(&ep, machine, action).await;
        ep.close().await;
        result
    }

    async fn delegation_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        action: crate::delegation::Action,
    ) -> Result<crate::delegation::Answer, String> {
        let (channel, home) = match &action {
            crate::delegation::Action::Bound { binding, .. } => {
                let home = binding.home;
                if home == self.device() {
                    return self.delegation_local(self.device(), action).await;
                }
                let device = self
                    .devices()?
                    .into_iter()
                    .find(|d| d.id == home.hex())
                    .ok_or("Bound delegation home is no longer paired")?;
                (device.name, home)
            }
            _ => self.recognition_target(machine)?,
        };
        if home == self.device() {
            return self.delegation_local(self.device(), action).await;
        }
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Err("Delegation requires a paired khor execution host".into());
        }
        let device = self
            .devices()?
            .into_iter()
            .find(|d| d.id == home.hex())
            .ok_or("Selected delegation home is no longer paired")?;
        let request = Request::Delegation {
            action: action.clone(),
        };
        match self.ask_on(ep, &device, &request).await? {
            Response::Delegation { answer } => {
                crate::delegation::validate_answer(&action, home, self.device(), &answer)?;
                Ok(answer)
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn khor_agent_on(
        &self,
        machine: &str,
        action: crate::khor_agent::Action,
    ) -> Result<crate::khor_agent::Report, String> {
        let _call = crate::khor_agent::runtime::enter(self.root(), &self.agent_generation)?;
        if machine.trim().is_empty() && !matches!(action, crate::khor_agent::Action::Read) {
            return Err(msg::agent_not_configured().into());
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::KhorAgent {
                machine: machine.into(),
                action: action.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::KhorAgent { report } => {
                    self.accept_agent_report(&action, &report)?;
                    Ok(report)
                }
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let (_, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.khor_agent_here(action).await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let result = self.khor_agent_with(&ep, machine, action).await;
        ep.close().await;
        result
    }

    /// The foreground dispatcher owns the live endpoint and never redispatches
    /// an accepted action through its own IPC or a newly bound client.
    pub async fn khor_agent_resident(
        &self,
        machine: &str,
        action: crate::khor_agent::Action,
    ) -> Result<crate::khor_agent::Report, String> {
        if machine.trim().is_empty() && !matches!(action, crate::khor_agent::Action::Read) {
            return Err(msg::agent_not_configured().into());
        }
        let endpoint = self.resident_endpoint()?;
        self.run_resident_within(
            "KhorAgent",
            ipc::DEADLINE_FAR,
            Box::pin(self.handle_agent_action(&endpoint, machine, action)),
        )
        .await?
    }

    async fn handle_agent_action(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        action: crate::khor_agent::Action,
    ) -> Result<crate::khor_agent::Report, String> {
        let report = self.khor_agent_with(ep, machine, action).await?;
        self.nudge(ep, true);
        Ok(report)
    }

    pub async fn open_acp_context_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        request: serde_json::Value,
    ) -> Result<
        (
            crate::khor_agent::Report,
            Vec<crate::khor_agent::KhorAgentAccount>,
        ),
        String,
    > {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "FaceAcpContextOpen",
            ipc::DEADLINE_FAR,
            Box::pin(self.open_acp_context_from_face(&ep, machine, request)),
        )
        .await
        .map_err(msg::session_open_unconfirmed)?
    }

    async fn open_acp_context_from_face(
        self: &std::sync::Arc<Self>,
        ep: &iroh::Endpoint,
        machine: &str,
        request: serde_json::Value,
    ) -> Result<
        (
            crate::khor_agent::Report,
            Vec<crate::khor_agent::KhorAgentAccount>,
        ),
        String,
    > {
        if machine.trim().is_empty() {
            return Err(msg::agent_not_configured().into());
        }
        if request["operation"] != "acp_open" {
            return Err(msg::agent_arguments().into());
        }
        // Read the caller's account view before launching anything, so a
        // local account-table error cannot hide a successful launch.
        let node = self.clone();
        let accounts = self
            .storage_io
            .observations
            .read(move || node.khor_agent_accounts_view())
            .await?;
        let report = self
            .khor_agent_with(ep, machine, crate::khor_agent::Action::Manage { request })
            .await?;
        self.nudge(ep, true);
        Ok((report, accounts))
    }

    async fn khor_agent_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        action: crate::khor_agent::Action,
    ) -> Result<crate::khor_agent::Report, String> {
        let _call = crate::khor_agent::runtime::enter(self.root(), &self.agent_generation)?;
        let (channel, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.khor_agent_here(action).await;
        }
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Err(msg::agent_runtime_missing().into());
        }
        let acp_open_started = matches!(
            &action,
            crate::khor_agent::Action::Manage { request } if request["operation"] == "acp_open"
        )
        .then(std::time::Instant::now);
        let configure_action = action.clone();
        match self
            .ask(ep, &channel, &Request::KhorAgent { action })
            .await?
        {
            Response::KhorAgent { report } => {
                self.accept_agent_report(&configure_action, &report)?;
                if let Some(started) = acp_open_started {
                    let session = report
                        .data
                        .as_ref()
                        .filter(|data| data["status"] == "done")
                        .and_then(|data| data["session"].as_str())
                        .filter(|id| id.starts_with("tui/") && id.len() > 4 && id.len() <= 512)
                        .ok_or_else(|| msg::peer_non_answer("ACP session identity"))?;
                    let left = (ipc::DEADLINE_FAR - Duration::from_secs(3))
                        .saturating_sub(started.elapsed());
                    self.list_what_opened(
                        ep,
                        &channel,
                        &crate::SessionId(session.to_owned()),
                        LISTED_WITHIN.min(left),
                    )
                    .await;
                }
                Ok(report)
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Use this Node and its current endpoint, including on the mobile foreground
    /// path. An unserved legacy Node retains its original cold wait and endpoint.
    pub async fn recognition_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        action: crate::recognition::Action,
    ) -> Result<crate::recognition::Report, String> {
        if machine.trim().is_empty() {
            return Err(msg::recognition_computer().to_owned());
        }
        if self.resident_runtime.get().is_some() {
            let endpoint = self.resident_endpoint()?;
            let node = self.clone();
            let owner = crate::face_io::Owner::node(node.clone())?;
            let machine = machine.to_owned();
            let writes = action != crate::recognition::Action::Read;
            return owner
                .run(
                    "RecognitionOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(async move {
                        node.recognition_owned_with(Some(&endpoint), &machine, action)
                            .await
                    }),
                )
                .await
                .map_err(|why| {
                    if writes {
                        format!("{}: {why}", msg::storage_io_write_pending())
                    } else {
                        why
                    }
                })?;
        }
        let endpoint = self.current_ears();
        let writes = action != crate::recognition::Action::Read;
        let operation = self.recognition_owned_with(endpoint.as_deref(), machine, action);
        if endpoint.is_some() {
            self.run_resident_within("RecognitionOn", ipc::DEADLINE_FAR, Box::pin(operation))
                .await
                .map_err(|why| {
                    if writes {
                        format!("{}: {why}", msg::storage_io_write_pending())
                    } else {
                        why
                    }
                })?
        } else {
            operation.await
        }
    }

    async fn recognition_owned_with(
        self: &std::sync::Arc<Self>,
        ep: Option<&iroh::Endpoint>,
        machine: &str,
        action: crate::recognition::Action,
    ) -> Result<crate::recognition::Report, String> {
        if machine.trim().is_empty() {
            return Err(msg::recognition_computer().to_owned());
        }
        let machine = machine.to_owned();
        let local_action = action.clone();
        let route = crate::recognition::physical(
            self.clone(),
            action != crate::recognition::Action::Read,
            move |node| {
                let (channel, home) = node.recognition_target(&machine)?;
                if home == node.device() {
                    return node
                        .recognition_here(local_action)
                        .map(crate::recognition::Route::Here);
                }
                if node.sat_and_sponsor(&channel)?.is_some() {
                    return Err(msg::recognition_computer().to_owned());
                }
                Ok(crate::recognition::Route::Far(channel))
            },
        )
        .await?;
        let channel = match route {
            crate::recognition::Route::Here(report) => return Ok(report),
            crate::recognition::Route::Far(channel) => channel,
        };
        if let Some(ep) = ep {
            return self.recognition_far(ep, &channel, action).await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let result = self.recognition_far(&ep, &channel, action).await;
        ep.close().await;
        result
    }

    /// Configure only the named khor computer. No empty-target fallback and no
    /// SSH installation: an old peer must refuse rather than modifying here.
    pub async fn recognition_on(
        &self,
        machine: &str,
        action: crate::recognition::Action,
    ) -> Result<crate::recognition::Report, String> {
        if machine.trim().is_empty() {
            return Err(msg::recognition_computer().to_owned());
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::RecognitionOn {
                machine: machine.into(),
                action: action.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Recognition { report } => Ok(report),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let (_, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.recognition_here(action);
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let result = self.recognition_with(&ep, machine, action).await;
        ep.close().await;
        result
    }
    async fn recognition_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        action: crate::recognition::Action,
    ) -> Result<crate::recognition::Report, String> {
        if machine.trim().is_empty() {
            return Err(msg::recognition_computer().to_owned());
        }
        let (channel, home) = self.recognition_target(machine)?;
        if home == self.device() {
            return self.recognition_here(action);
        }
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Err(msg::recognition_computer().to_owned());
        }
        self.recognition_far(ep, &channel, action).await
    }

    async fn recognition_far(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        action: crate::recognition::Action,
    ) -> Result<crate::recognition::Report, String> {
        match self
            .ask(ep, channel, &Request::Recognition { action })
            .await?
        {
            Response::Recognition { report } => Ok(report),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Opens a path or a page **on the machine that holds it**
    /// (工作区第五轮；the user: 都在宿主机器上打开).
    ///
    /// **Not `khor_gui_core::web::open_link`**, which opens on the
    /// machine the face is running on. That one is right for a link a
    /// person wants to read; this one is right for the file a session
    /// just wrote, which exists on the machine the session ran on and
    /// very often nowhere else. The face can be a browser on a phone,
    /// and a phone opening `/Users/…/main.rs` opens nothing.
    ///
    /// **`khor open` was not reused**: that verb starts a session on a
    /// machine, and two meanings on one word is how a person ends up
    /// starting an agent when they meant to look at a picture.
    pub async fn launch(&self, machine: &str, target: &str) -> Result<(), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::LaunchOn {
                machine: machine.to_owned(),
                target: target.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Launched => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.launch_with(&ep, machine, target).await;
        ep.close().await;
        out
    }

    async fn launch_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        target: &str,
    ) -> Result<(), String> {
        // Refused here, before the road is chosen: the satellite road
        // hands the target to an opener khor never sees again.
        crate::files::openable(target)?;
        let (channel, home) = self.resolve_or_here(machine)?;
        // Nothing is opened on a phone (docs/IOS.md): not this one, and
        // not one the table says is a phone — said before a dial, in
        // words, rather than as 「设 KHOR_LAUNCHER」, which is advice for
        // a computer.
        let phone = if home == self.device() {
            !self.hosts()
        } else {
            self.devices()?
                .iter()
                .any(|d| d.name == channel && !d.hosts)
        };
        if phone {
            return Err(msg::launch_needs_a_computer(&channel));
        }
        if home == self.device() {
            let t = target.to_owned();
            return tokio::task::spawn_blocking(move || crate::files::launch(&t))
                .await
                .map_err(|e| e.to_string())?;
        }
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.sponsored_host(&channel)?;
                let t = target.to_owned();
                return tokio::task::spawn_blocking(move || crate::satellite::launch(&host, &t))
                    .await
                    .map_err(|e| e.to_string())?;
            };
            let req = Request::SatLaunch {
                sat,
                target: target.to_owned(),
            };
            return match self.ask(ep, &sponsor, &req).await? {
                Response::Launched => Ok(()),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Launch {
                    target: target.to_owned(),
                },
            )
            .await?
        {
            Response::Launched => Ok(()),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Everything under one directory on any machine that holds the
    /// words — in a name, or in a line (工作区第六轮 第 47 条).
    ///
    /// **The walk happens where the files are**, on every road: this
    /// machine walks its own disk, a peer walks its own, and a
    /// satellite's sponsor greps over ssh. Nothing about a project
    /// crosses the wire but the answer.
    pub async fn search(
        &self,
        machine: &str,
        dir: &str,
        query: &str,
    ) -> Result<crate::files::Found, String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::SearchOn {
                machine: machine.to_owned(),
                dir: dir.to_owned(),
                query: query.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Found { found } => Ok(found),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.search_with(&ep, machine, dir, query).await;
        ep.close().await;
        out
    }

    async fn search_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        dir: &str,
        query: &str,
    ) -> Result<crate::files::Found, String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let (d, q) = (dir.to_owned(), query.to_owned());
            return tokio::task::spawn_blocking(move || crate::files::search(&d, &q))
                .await
                .map_err(|e| e.to_string())?;
        }
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.sponsored_host(&channel)?;
                let (d, q) = (dir.to_owned(), query.to_owned());
                return tokio::task::spawn_blocking(move || {
                    crate::satellite::search(&host, &d, &q)
                })
                .await
                .map_err(|e| e.to_string())?;
            };
            let req = Request::SatSearch {
                sat,
                dir: dir.to_owned(),
                query: query.to_owned(),
            };
            return match self.ask(ep, &sponsor, &req).await? {
                Response::Found { found } => Ok(found),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        let req = Request::Search {
            dir: dir.to_owned(),
            query: query.to_owned(),
        };
        match self.ask(ep, &channel, &req).await? {
            Response::Found { found } => Ok(found),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// **The commands run on a machine, searched** (roadmap 2.6): read
    /// where the history is, as the search above, and only the hits cross
    /// the wire. A satellite keeps none (its shells are not khor's hosts),
    /// and a khor that predates the question answers that it has none.
    pub async fn history(
        &self,
        machine: &str,
        ask: &crate::commands::HistoryAsk,
    ) -> Result<Vec<crate::commands::HistoryHit>, String> {
        if let Some(hits) = crate::client::NodeClient::new(self.root())
            .history_on_resident(machine, ask)
            .await?
        {
            return Ok(hits);
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.history_with(&ep, machine, ask).await;
        ep.close().await;
        out
    }

    async fn history_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        ask: &crate::commands::HistoryAsk,
    ) -> Result<Vec<crate::commands::HistoryHit>, String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let (file, ask) = (crate::commands::history_file(self.root()), ask.clone());
            return tokio::task::spawn_blocking(move || {
                crate::commands::search_history(&file, &ask)
            })
            .await
            .map_err(|e| e.to_string());
        }
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Ok(Vec::new());
        }
        match self
            .ask(ep, &channel, &Request::History { ask: ask.clone() })
            .await?
        {
            Response::History { hits } => Ok(hits),
            // Older than the question: no history kept there.
            Response::Refused { .. } => Ok(Vec::new()),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// **One file's history on any machine** (round UX-4): its log, its
    /// blame, or a revision of it (`crate::git::answer`), asked of the
    /// machine holding the file — as [`Node::git_diff_on`] is.
    pub async fn git_on(
        &self,
        machine: &str,
        ask: &crate::git::GitAsk,
    ) -> Result<crate::git::GitAnswer, String> {
        if machine.is_empty() || machine == self.name() {
            let ask = ask.clone();
            return tokio::task::spawn_blocking(move || crate::git::answer(&ask))
                .await
                .map_err(|e| e.to_string())?;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::GitOn {
                machine: machine.to_owned(),
                ask: ask.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Git { answer } => Ok(answer),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.git_with(&ep, machine, ask).await;
        ep.close().await;
        out
    }

    async fn git_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        ask: &crate::git::GitAsk,
    ) -> Result<crate::git::GitAnswer, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            let ask = ask.clone();
            return tokio::task::spawn_blocking(move || crate::git::answer(&ask))
                .await
                .map_err(|e| e.to_string())?;
        }
        // A satellite's git is read over ssh by its sponsor, a road only
        // the status and the gutter have; its history is said to be out
        // of reach rather than looking empty.
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Err(msg::git_history_satellite().into());
        }
        match self
            .ask(ep, &channel, &Request::Git { ask: ask.clone() })
            .await?
        {
            Response::Git { answer } => Ok(answer),
            Response::Refused { why } if why.trim().is_empty() => Err(msg::git_predates().into()),
            Response::Refused { why } => Err(msg::git_refused(why)),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// When a directory on any machine was last changed — the newest
    /// file mtime under it (`crate::workspace::touched`).
    ///
    /// **One question per row, asked of the machine holding the
    /// files.** Nothing here is cached and nothing is on a beat: the
    /// landing asks when it draws and again when somebody comes back to
    /// the window, which is `WorkspacePane`'s rule for the git marks
    /// and for the same reason.
    pub async fn touched(&self, machine: &str, path: &str) -> Result<i64, String> {
        if let Some(ep) = self.current_ears() {
            return self
                .run_resident_within(
                    "TouchedOn",
                    ipc::DEADLINE_FAR,
                    Box::pin(self.touched_with(&ep, machine, path)),
                )
                .await?;
        }
        if let Some(at_ms) = crate::client::NodeClient::new(self.root())
            .touched_on_resident(machine, path)
            .await?
        {
            return Ok(at_ms);
        }
        let (_, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            return self.touched_here(path).await;
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.touched_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    async fn touched_here(&self, path: &str) -> Result<i64, String> {
        let dir = std::path::PathBuf::from(path);
        crate::face_reads::collect_on_worker(move || Ok(crate::workspace::touched(&dir))).await
    }

    /// Whether a directory on any machine is a checkout
    /// (`crate::git::is_checkout`).
    ///
    /// **Asked beside [`Node::git_status_on`], never after it** — the
    /// workspace row's corner is this answer (docs/SHELL.md 第五轮
    /// 第 6 条), and the status walk is the one that can be slow or
    /// fail. Routed exactly as [`Node::touched`] is, satellites
    /// included, because it is the same shape of question: one row,
    /// the machine holding the files.
    pub async fn checkout_on(&self, machine: &str, path: &str) -> Result<bool, String> {
        if machine.is_empty() || machine == self.name() {
            return Ok(crate::git::is_checkout(std::path::Path::new(path)));
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::CheckoutOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Checkout { yes } => Ok(yes),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.checkout_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    async fn checkout_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<bool, String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let dir = std::path::PathBuf::from(path);
            return tokio::task::spawn_blocking(move || crate::git::is_checkout(&dir))
                .await
                .map_err(|e| e.to_string());
        }
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        // A satellite routes to its sponsor, [`Node::touched`]'s road.
        if let Some(sp) = target.sponsor.clone() {
            let sat = target.id.clone();
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                let path = path.to_owned();
                return tokio::task::spawn_blocking(move || {
                    crate::satellite::is_checkout(&host, &path)
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            let sponsor = self
                .devices_loaded()?
                .doc
                .get(&sp)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            let req = Request::SatCheckout {
                sat,
                path: path.to_owned(),
            };
            return match self.ask(ep, &sponsor.name, &req).await? {
                Response::Checkout { yes } => Ok(yes),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Checkout {
                    path: path.to_owned(),
                },
            )
            .await?
        {
            Response::Checkout { yes } => Ok(yes),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn touched_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<i64, String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            return self.touched_here(path).await;
        }
        // Resolve proved the name microseconds ago, but two reads of
        // one table can straddle a removal.
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        // **A satellite routes to its sponsor**, the road `Ls` and
        // `FetchPath` already take: nothing can dial a satellite — its
        // row carries no addresses on purpose — so asking it directly
        // is a frame that goes nowhere and comes back as「联系不上」
        // about a machine ssh can reach. On the sponsor itself there is
        // no wire to use at all.
        if let Some(sp) = target.sponsor.clone() {
            let sat = target.id.clone();
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                let path = path.to_owned();
                return tokio::task::spawn_blocking(move || {
                    crate::satellite::touched(&host, &path)
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            let sponsor = self
                .devices_loaded()?
                .doc
                .get(&sp)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            let req = Request::SatTouched {
                sat,
                path: path.to_owned(),
            };
            return match self.ask(ep, &sponsor.name, &req).await? {
                Response::Touched { at_ms } => Ok(at_ms),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Touched {
                    path: path.to_owned(),
                },
            )
            .await?
        {
            Response::Touched { at_ms } => Ok(at_ms),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Open a resident-owned observation. Only this step resolves a display
    /// name; subsequent operations use the stable machine id in its answer.
    pub async fn dirs_begin(
        &self,
        machine: &str,
        scopes: Vec<crate::watch::Scope>,
    ) -> Result<crate::watch::Opened, String> {
        crate::NodeClient::new(self.root())
            .dirs_begin(machine, scopes)
            .await
    }

    pub async fn dirs_wait(
        &self,
        machine_id: &str,
        id: &str,
        cursor: Option<&str>,
        wait_ms: u32,
    ) -> Result<crate::watch::Batch, String> {
        crate::NodeClient::new(self.root())
            .dirs_wait(machine_id, id, cursor, wait_ms)
            .await
    }

    pub async fn dirs_leave(&self, machine_id: &str, id: &str) -> Result<(), String> {
        crate::NodeClient::new(self.root())
            .dirs_leave(machine_id, id)
            .await
    }

    pub async fn search_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        dir: &str,
        query: &str,
    ) -> Result<crate::files::Found, String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(
                &ep,
                ipc::Op::SearchOn {
                    machine: machine.into(),
                    dir: dir.into(),
                    query: query.into(),
                },
                None,
                None,
            )
            .await
        {
            ipc::Reply::Found { found } => Ok(found),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn launch_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        target: &str,
    ) -> Result<(), String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(
                &ep,
                ipc::Op::LaunchOn {
                    machine: machine.into(),
                    target: target.into(),
                },
                None,
                None,
            )
            .await
        {
            ipc::Reply::Launched => Ok(()),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn touched_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        path: &str,
    ) -> Result<i64, String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(
                &ep,
                ipc::Op::TouchedOn {
                    machine: machine.into(),
                    path: path.into(),
                },
                None,
                None,
            )
            .await
        {
            ipc::Reply::Touched { at_ms } => Ok(at_ms),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn workspaces_resident(
        self: &std::sync::Arc<Self>,
    ) -> Result<Vec<crate::face_places::WorkspaceRow>, String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(&ep, ipc::Op::FaceWorkspaces, None, None)
            .await
        {
            ipc::Reply::FaceWorkspaces { rows } => Ok(rows),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn recents_resident(
        self: &std::sync::Arc<Self>,
        kind: crate::PlaceKind,
        limit: usize,
    ) -> Result<Vec<crate::face_places::RecentRow>, String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(
                &ep,
                ipc::Op::FaceRecents {
                    kind: kind.as_str().into(),
                    limit,
                },
                None,
                None,
            )
            .await
        {
            ipc::Reply::FaceRecents { rows } => Ok(rows),
            ipc::Reply::Refused { why } => Err(why),
            _ => Err(msg::serve_non_answer("recent list reply")),
        }
    }

    pub async fn place_edit_resident(
        self: &std::sync::Arc<Self>,
        edit: crate::face_edits::PlaceEdit,
    ) -> Result<(), String> {
        self.require_serving()?;
        let ep = self.resident_endpoint()?;
        match self
            .run_handoff_within(&ep, ipc::Op::FacePlaceEdit { edit }, None, None)
            .await
        {
            ipc::Reply::FacePlaceEdited => Ok(()),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_begin_resident(
        self: &std::sync::Arc<Self>,
        machine: &str,
        scopes: Vec<crate::watch::Scope>,
    ) -> Result<crate::watch::Opened, String> {
        let ep = self.resident_endpoint()?;
        let reply = self
            .run_handoff_within(
                &ep,
                ipc::Op::WatchBegin {
                    machine: machine.into(),
                    scopes,
                },
                None,
                None,
            )
            .await;
        match reply {
            ipc::Reply::WatchOpened { opened } => Ok(opened),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_wait_resident(
        self: &std::sync::Arc<Self>,
        machine_id: &str,
        id: &str,
        cursor: Option<&str>,
        wait_ms: u32,
    ) -> Result<crate::watch::Batch, String> {
        let ep = self.resident_endpoint()?;
        let reply = self
            .run_handoff_within(
                &ep,
                ipc::Op::WatchWait {
                    machine_id: machine_id.into(),
                    id: id.into(),
                    cursor: cursor.map(str::to_owned),
                    wait_ms,
                },
                None,
                None,
            )
            .await;
        match reply {
            ipc::Reply::WatchChanged { batch } => Ok(batch),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_leave_resident(
        self: &std::sync::Arc<Self>,
        machine_id: &str,
        id: &str,
    ) -> Result<(), String> {
        let ep = self.resident_endpoint()?;
        let reply = self
            .run_handoff_within(
                &ep,
                ipc::Op::WatchLeave {
                    machine_id: machine_id.into(),
                    id: id.into(),
                },
                None,
                None,
            )
            .await;
        match reply {
            ipc::Reply::WatchLeft => Ok(()),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    fn watch_begin_with(
        self: &std::sync::Arc<Self>,
        ep: &iroh::Endpoint,
        machine: &str,
        scopes: Vec<crate::watch::Scope>,
    ) -> Result<crate::watch::Opened, String> {
        // Only synchronous setup runs in this scope. Every spawned source,
        // native observer and expiry task belongs to the actual serve runtime.
        let _runtime = self
            .resident_runtime
            .get()
            .map(tokio::runtime::Handle::enter);
        let (channel, home) = self.resolve_or_here(machine)?;
        let route = if home == self.device() {
            crate::watch::Route::Here
        } else {
            let target = self
                .devices_loaded()?
                .doc
                .by_name(&channel)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            if target.sponsor.is_some() {
                crate::watch::Route::Unavailable(
                    "This machine cannot observe its hosted filesystem".into(),
                )
            } else {
                crate::watch::Route::Peer {
                    node: std::sync::Arc::downgrade(self),
                    endpoint: ep.clone(),
                    target,
                }
            }
        };
        self.watches.begin(home.hex(), scopes, route)
    }

    async fn list_here(
        &self,
        path: &str,
    ) -> Result<(std::path::PathBuf, Vec<proto::DirEntry>, bool), String> {
        let path = path.to_owned();
        let (dir, mut entries, truncated) = self
            .storage_io
            .file(&path)
            .read(move || crate::files::list_dir(&path))
            .await?;
        if entries.iter().any(|entry| !entry.dir) {
            let (root, listed) = (self.root().to_path_buf(), dir.clone());
            let arrivals = self.receipts.clone();
            // The actual directory can be local while its optional receipt
            // history lives on NFS. Give that history its own bounded lane.
            if let Ok(got) = self
                .storage_io
                .receipts
                .read(move || Ok(arrivals.in_directory(&root, &listed)))
                .await
            {
                crate::road::apply_arrivals(&mut entries, &got);
            }
        }
        Ok((dir, entries, truncated))
    }

    async fn stat_here(&self, path: &str) -> Result<(u64, u64, String), String> {
        let path = path.to_owned();
        self.storage_io
            .file(&path)
            .read(move || crate::files::stat(&path))
            .await
    }

    async fn read_here(&self, path: &str, offset: u64) -> Result<(u64, u64, Vec<u8>), String> {
        self.storage_io.read_slice(path.to_owned(), offset).await
    }

    async fn write_here(
        &self,
        path: &str,
        bytes: &[u8],
        was: &str,
    ) -> Result<(u64, String), String> {
        let (path, bytes, was) = (path.to_owned(), bytes.to_vec(), was.to_owned());
        self.storage_io
            .file(&path)
            .write(move || crate::files::write_whole(&path, &bytes, &was))
            .await
    }

    /// What a file on any machine is now, without its bytes
    /// (`crate::files::stat`): `(size, mtime, digest)`, the digest empty
    /// for a file bigger than one slice.
    pub async fn stat_of(&self, machine: &str, path: &str) -> Result<(u64, u64, String), String> {
        if machine.is_empty() || machine == self.name() {
            return self.stat_here(path).await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::StatOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Stat {
                    total,
                    at_ms,
                    digest,
                } => Ok((total, at_ms, digest)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.stat_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    /// `machine`'s connection journal as JSON lines ([`Request::Journal`]),
    /// through the resident when one holds this key.
    pub(crate) async fn journal_lines_of(
        &self,
        machine: &str,
        peer: Option<String>,
        since: u64,
    ) -> Result<Vec<String>, String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::JournalOn {
                machine: machine.to_owned(),
                peer: peer.clone(),
                since,
            })
            .await
        {
            return match reply? {
                ipc::Reply::Journal { lines } => Ok(lines),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.journal_with(&ep, machine, peer, since).await;
        ep.close().await;
        out
    }

    async fn journal_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        peer: Option<String>,
        since: u64,
    ) -> Result<Vec<String>, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            // Off the runtime: a read waits for the writer (`journal::read`).
            let root = self.root().clone();
            return tokio::task::spawn_blocking(move || {
                crate::journal::lines_since(&root, peer.as_deref(), since)
            })
            .await
            .map_err(|e| e.to_string());
        }
        match self
            .ask(ep, &channel, &Request::Journal { peer, since })
            .await?
        {
            Response::Journal { lines } => Ok(lines),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    pub(crate) async fn stat_resident(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "StatOn",
            ipc::DEADLINE_FAR,
            Box::pin(self.stat_with(&ep, machine, path)),
        )
        .await?
    }

    async fn stat_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        if machine.is_empty() || machine == self.name() {
            return self.stat_here(path).await;
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return self.stat_here(path).await;
        }
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        // A satellite's file is read off its sponsor's staged copy; there
        // is no cheaper question to ask over ssh, so the first slice is
        // the answer, and the digest is taken here.
        if target.sponsor.is_some() {
            let (total, at_ms, bytes) = self.read_at_with(ep, machine, path, 0).await?;
            let digest = if bytes.len() as u64 == total {
                crate::files::digest(&bytes)
            } else {
                String::new()
            };
            return Ok((total, at_ms, digest));
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::Stat {
                    path: path.to_owned(),
                },
            )
            .await?
        {
            Response::Stat {
                total,
                at_ms,
                digest,
            } => Ok((total, at_ms, digest)),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn read_head(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        if machine.is_empty() || machine == self.name() {
            return self.read_here(path, 0).await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::ReadHead {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Head {
                    total,
                    at_ms,
                    bytes,
                } => Ok((total, at_ms, bytes.into_vec())),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.read_head_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    /// **The first slice is `read_at_with`'s first slice** (工作区批7).
    /// This used to dial the named machine itself, which for a
    /// satellite is a row carrying no addresses on purpose — so
    /// `khor read` and `khor put` on a satellite's file answered
    /// 「这不是一个机器 id」 about a file ssh reads fine, while the same
    /// file opened in the app. One routing, not two.
    async fn read_head_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        self.read_at_with(ep, machine, path, 0).await
    }

    /// What differs from HEAD in one checkout on any machine
    /// (`crate::git::status`). `root` is that machine's spelling of the
    /// directory, which is what the workspace list handed over.
    ///
    /// **A refusal is an error here, never an empty list.** An empty
    /// `rows` means「nothing differs from HEAD」— a clean tree, safe to
    /// edit — and that is exactly the wrong thing to paint when khor
    /// could not read the repository at all.
    pub async fn git_status_on(
        &self,
        machine: &str,
        root: &str,
    ) -> Result<crate::git::Status, String> {
        if machine.is_empty() || machine == self.name() {
            return crate::git::status(std::path::Path::new(root));
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::GitStatusOn {
                machine: machine.to_owned(),
                root: root.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::GitStatus {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                } => Ok(crate::git::Status {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                }),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.git_status_with(&ep, machine, root).await;
        ep.close().await;
        out
    }

    async fn git_status_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        root: &str,
    ) -> Result<crate::git::Status, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return crate::git::status(std::path::Path::new(root));
        }
        // A satellite's repository is read by its sponsor over ssh
        // (卫星工作区批): nothing can dial the satellite itself, and
        // the ask below would spend thirteen seconds finding that out
        // before painting 联系不上 over a checkout ssh can read.
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            if sponsor.is_none() {
                let host = self.my_satellite_host(&sat)?;
                let (h, r) = (host, root.to_owned());
                return tokio::task::spawn_blocking(move || crate::satellite::git_status(&h, &r))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let sponsor = sponsor.expect("checked");
            let req = Request::SatGitStatus {
                sat,
                root: root.to_owned(),
            };
            return match self.ask(ep, &sponsor, &req).await? {
                Response::GitStatus {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                } => Ok(crate::git::Status {
                    branch,
                    rows,
                    more,
                    ahead,
                    behind,
                    fetched_ms,
                }),
                Response::Refused { why } if why.trim().is_empty() => {
                    Err(msg::git_predates().into())
                }
                Response::Refused { why } => Err(msg::git_refused(why)),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        let req = Request::GitStatus {
            root: root.to_owned(),
        };
        match self.ask(ep, &channel, &req).await? {
            Response::GitStatus {
                branch,
                rows,
                more,
                ahead,
                behind,
                fetched_ms,
            } => Ok(crate::git::Status {
                branch,
                rows,
                more,
                ahead,
                behind,
                fetched_ms,
            }),
            // Wordless means the op is unknown over there; words mean
            // that machine answered and its answer is the one to show
            // (the `load-*` pair's measured lesson, zh.toml).
            Response::Refused { why } if why.trim().is_empty() => Err(msg::git_predates().into()),
            Response::Refused { why } => Err(msg::git_refused(why)),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Where one file differs from HEAD on any machine
    /// (`crate::git::diff`). Refuses out loud for [`Node::git_status_on`]'s
    /// reason: no hunks means the file matches HEAD.
    pub async fn git_diff_on(&self, machine: &str, path: &str) -> Result<crate::git::Diff, String> {
        if machine.is_empty() || machine == self.name() {
            return crate::git::diff(std::path::Path::new(path));
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::GitDiffOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::GitDiff { hunks, more } => Ok(crate::git::Diff { hunks, more }),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.git_diff_with(&ep, machine, path).await;
        ep.close().await;
        out
    }

    async fn git_diff_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<crate::git::Diff, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return crate::git::diff(std::path::Path::new(path));
        }
        if let Some((sat, sponsor)) = self.sat_and_sponsor(&channel)? {
            let Some(sponsor) = sponsor else {
                let host = self.my_satellite_host(&sat)?;
                let (h, p) = (host, path.to_owned());
                return tokio::task::spawn_blocking(move || crate::satellite::git_diff(&h, &p))
                    .await
                    .map_err(|e| e.to_string())?;
            };
            let req = Request::SatGitDiff {
                sat,
                path: path.to_owned(),
            };
            return match self.ask(ep, &sponsor, &req).await? {
                Response::GitDiff { hunks, more } => Ok(crate::git::Diff { hunks, more }),
                Response::Refused { why } if why.trim().is_empty() => {
                    Err(msg::git_predates().into())
                }
                Response::Refused { why } => Err(msg::git_refused(why)),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        let req = Request::GitDiff {
            path: path.to_owned(),
        };
        match self.ask(ep, &channel, &req).await? {
            Response::GitDiff { hunks, more } => Ok(crate::git::Diff { hunks, more }),
            Response::Refused { why } if why.trim().is_empty() => Err(msg::git_predates().into()),
            Response::Refused { why } => Err(msg::git_refused(why)),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Saves a whole file onto any machine (`crate::files::write_whole`).
    ///
    /// **A refusal is an error and is never softened.** Every other
    /// asker in this file has to decide whether an empty answer is a
    /// fact or a failure; this one does not get to — a save that
    /// answered「fine」while writing nothing is the single worst thing
    /// this module could do, so every path out of here either wrote the
    /// file or says why it did not.
    pub async fn write_path(
        &self,
        machine: &str,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<(u64, String), String> {
        if machine.is_empty() || machine == self.name() {
            return self.write_here(path, bytes, was).await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::WritePathOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
                was: was.to_owned(),
                bytes: serde_bytes::ByteBuf::from(bytes.to_vec()),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Wrote { at_ms, digest } => Ok((at_ms, digest)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.write_path_with(&ep, machine, path, was, bytes).await;
        ep.close().await;
        out
    }

    async fn write_path_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<(u64, String), String> {
        let (_, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            return self.write_here(path, bytes, was).await;
        }
        self.write_path_to_peer(ep, home, path, was, bytes)
            .await
            .map_err(crate::files::SaveError::words)
    }

    async fn write_path_to_peer(
        &self,
        ep: &iroh::Endpoint,
        home: khor_core::DeviceId,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<(u64, String), crate::files::SaveError> {
        use crate::files::SaveError;

        // Keep the machine selected when the save was admitted, even if
        // labels or machine names change while the body is arriving.
        let target = self
            .devices_loaded()?
            .doc
            .get(&home.hex())
            .ok_or_else(|| msg::machine_left_table(home.hex()))?;
        let (peer, request) = if let Some(sponsor) = target.sponsor.as_deref() {
            if sponsor == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&target.name))?;
                return self
                    .sat_write(&target.id, &host, path, was, bytes)
                    .await
                    .map_err(SaveError::Unconfirmed);
            }
            let peer = self
                .devices_loaded()?
                .doc
                .get(sponsor)
                .ok_or_else(|| msg::machine_left_table(&target.name))?;
            (
                peer,
                Request::SatWrite {
                    sat: target.id,
                    path: path.to_owned(),
                    was: was.to_owned(),
                    bytes: serde_bytes::ByteBuf::from(bytes.to_vec()),
                },
            )
        } else {
            (
                target,
                Request::WritePath {
                    path: path.to_owned(),
                    was: was.to_owned(),
                    bytes: serde_bytes::ByteBuf::from(bytes.to_vec()),
                },
            )
        };
        match self
            .ask_on(ep, &peer, &request)
            .await
            .map_err(SaveError::Unconfirmed)?
        {
            Response::Wrote { at_ms, digest } => Ok((at_ms, digest)),
            Response::Refused { why } if why.trim().is_empty() => {
                Err(msg::write_predates().to_owned().into())
            }
            // Older peers report a worker deadline through the existing
            // refusal envelope. Reuse the catalog's cross-language decoder.
            Response::Refused { why }
                if khor_catalog::reword(&why).as_deref().unwrap_or(&why)
                    == msg::storage_io_write_pending() =>
            {
                Err(SaveError::Unconfirmed(why))
            }
            Response::Refused { why } => Err(SaveError::Refused(why)),
            _ => Err(SaveError::Unconfirmed(
                msg::file_edit_unexpected_reply().to_owned(),
            )),
        }
    }

    /// Whether a machine has VS Code, which version, and whether
    /// `serve-web`'s server is already unpacked there
    /// (`crate::code::Editor`; an empty version means none).
    ///
    /// **The one asker in this file whose refusal is swallowed by its
    /// consumer**, and the reason is written at
    /// [`crate::proto::Request::CodeHere`]: a machine that cannot
    /// answer and a machine with no editor are two facts with one next
    /// move, which is to draw no button. The error still comes back
    /// here — swallowing it is the face's decision, made where the
    /// button would have been.
    pub async fn code_here(&self, machine: &str) -> Result<crate::code::Editor, String> {
        if machine.is_empty() || machine == self.name() {
            return Ok(crate::code::probe());
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::CodeHereOn {
                machine: machine.to_owned(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::CodeHere { version, ready } => {
                    Ok(crate::code::Editor { version, ready })
                }
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.code_here_with(&ep, machine).await;
        ep.close().await;
        out
    }

    async fn code_here_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<crate::code::Editor, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return Ok(crate::code::probe());
        }
        // **A satellite answers「no editor」without being asked**, and
        // the reason is what a satellite is, not what ssh can do
        // (docs/NET.md「它身上不留东西」). `ssh -L` is a tunnel and
        // `code serve-web` is a command, so this is buildable; what it
        // would cost is ~640 MB of Microsoft's server unpacked into
        // that machine's home and a long-lived process left running
        // there — the first thing khor would ever leave behind on a
        // machine somebody deliberately did not install it on. The
        // earlier reason given here (「needs a khor over there to hold
        // the tunnel」) was wrong and is corrected rather than kept.
        //
        // Asked the ordinary way it would also dial a machine with no
        // addresses and spend thirteen seconds finding out, once per
        // workspace opened, to arrive at this same answer.
        if self.sat_and_sponsor(&channel)?.is_some() {
            return Ok(crate::code::Editor::default());
        }
        match self.ask(ep, &channel, &Request::CodeHere).await? {
            Response::CodeHere { version, ready } => Ok(crate::code::Editor { version, ready }),
            // **No version arm.** An older khor refuses wordlessly and
            // an editor-less machine answers an empty string, and the
            // consumer does the same thing with both — so inventing a
            // sentence here would be inventing a difference.
            Response::Refused { .. } => Ok(crate::code::Editor::default()),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Opens this machine's or another's VS Code web face and hands
    /// back an address **on this machine** plus the token it wants.
    ///
    /// **The pipe is this side's, not a field in the answer.** The far
    /// machine can only say which of its own loopback ports the editor
    /// is on; a browser here cannot point at that, so this stands a
    /// local listener in front of a tunnel the same way
    /// [`Node::reach`] does for a terminal (docs/NET.md 出口是一层 —
    /// one tunnel, many consumers).
    ///
    /// **Needs a resident serve, even for this machine's own editor**,
    /// and that is the difference from every other verb here. The
    /// server is a child process that has to outlive the call: a
    /// one-shot `khor code` that started it would hand back a link and
    /// then exit, and on the next invocation nothing would remember the
    /// server — measured on 2026-09-12, two orphaned server trees and a
    /// third started for the same folder.
    pub async fn code_open(&self, machine: &str) -> Result<(String, String), String> {
        match self
            .via_serve(ipc::Op::CodeOpenOn {
                machine: machine.to_owned(),
                root: String::new(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::CodeAt { addr, token } => Ok((addr, token)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Err(msg::reach_needs_serve().into()),
        }
    }

    async fn code_open_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<(std::net::SocketAddr, String), String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            // This machine's own editor needs no pipe at all — the
            // browser and the server are already on one loopback.
            let (port, token) = crate::code::serve()?;
            return Ok((([127, 0, 0, 1], port).into(), token));
        }
        let (port, token) = match self
            .ask(
                ep,
                &channel,
                &Request::CodeServe {
                    root: String::new(),
                },
            )
            .await?
        {
            Response::CodeServing { port, token } => (port, token),
            Response::Refused { why } if why.trim().is_empty() => {
                return Err(msg::code_predates().into());
            }
            Response::Refused { why } => return Err(why),
            other => return Err(msg::peer_non_answer(format_args!("{other:?}"))),
        };
        let key = machine.to_owned();
        {
            let mut held = self.codes.lock().await;
            match held.get(&key) {
                // **The far port is checked, like `reaches` checks
                // its own.** `code::serve` above either handed back the
                // server that was already running or started a new one
                // on a new port; a pipe aimed at the old number would
                // pipe into nothing and read as a dead editor.
                Some((addr, far, handle)) if !handle.is_finished() && *far == port => {
                    return Ok((*addr, token));
                }
                Some((_, _, handle)) => {
                    handle.abort();
                    held.remove(&key);
                }
                None => {}
            }
        }
        let borrow = self.tunnel_on(ep, machine).await?;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let target = format!("127.0.0.1:{port}");
        let handle = tokio::spawn(async move {
            let _ = crate::tunnel::serve_fixed(std::sync::Arc::new(borrow), listener, target).await;
        });
        self.codes.lock().await.insert(key, (addr, port, handle));
        Ok((addr, token))
    }

    /// Stops a machine's web face and drops this side's pipe. Answers
    /// the same whether either existed.
    pub async fn code_stop(&self, machine: &str) -> Result<(), String> {
        match self
            .via_serve(ipc::Op::CodeStopOn {
                machine: machine.to_owned(),
                root: String::new(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::Accepted { .. } => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Err(msg::reach_needs_serve().into()),
        }
    }

    async fn code_stop_with(&self, ep: &iroh::Endpoint, machine: &str) -> Result<(), String> {
        // This side first, and unconditionally: the pipe is this
        // machine's and giving it back must not depend on the far one
        // being reachable.
        if let Some((_, _, handle)) = self.codes.lock().await.remove(machine) {
            handle.abort();
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return crate::code::stop();
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::CodeStop {
                    root: String::new(),
                },
            )
            .await?
        {
            Response::Acted { .. } => Ok(()),
            // Nothing to stop over there reads as done, for the same
            // reason `DropBorrow` does: the caller wanted it gone.
            Response::Refused { .. } => Ok(()),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Browser resources are resolved and confined where the file lives, before
    /// bytes leave that machine. Each response is one bounded existing file slice.
    pub async fn file_resource(
        &self,
        machine: &str,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<crate::file_resource::Slice, String> {
        if machine.is_empty() || machine == self.name() {
            return self
                .file_resource_here(anchor, resource, offset, limit)
                .await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::FileResource {
                machine: machine.into(),
                anchor: anchor.into(),
                resource: resource.into(),
                offset,
                limit,
            })
            .await
        {
            return match reply? {
                ipc::Reply::FileResource { slice } => Ok(slice),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let result = self
            .file_resource_with(&ep, machine, anchor, resource, offset, limit)
            .await;
        ep.close().await;
        result
    }

    pub async fn file_resource_resident(
        &self,
        machine: &str,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<crate::file_resource::Slice, String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "FileResource",
            ipc::DEADLINE_FAR,
            Box::pin(self.file_resource_with(&ep, machine, anchor, resource, offset, limit)),
        )
        .await?
    }

    async fn file_resource_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<crate::file_resource::Slice, String> {
        if machine.is_empty() || machine == self.name() {
            return self
                .file_resource_here(anchor, resource, offset, limit)
                .await;
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return self
                .file_resource_here(anchor, resource, offset, limit)
                .await;
        }
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        let (peer, sat) = if let Some(sp) = target.sponsor.clone() {
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                let (anchor, resource) = (anchor.to_owned(), resource.to_owned());
                return tokio::task::spawn_blocking(move || {
                    crate::satellite::file_resource(&host, &anchor, &resource, offset, limit)
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            let sponsor = self
                .devices_loaded()?
                .doc
                .get(&sp)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            (sponsor.name, Some(target.id))
        } else {
            (channel, None)
        };
        match self
            .ask(
                ep,
                &peer,
                &Request::FileResource {
                    sat,
                    anchor: anchor.into(),
                    resource: resource.into(),
                    offset,
                    limit,
                },
            )
            .await?
        {
            Response::FileResource { slice } => Ok(slice),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn file_resource_here(
        &self,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<crate::file_resource::Slice, String> {
        let workspaces = match self.me() {
            Some(node) => {
                self.storage_io
                    .observations
                    .read(move || node.workspaces())
                    .await?
            }
            None => self.workspaces()?,
        };
        let workspaces = workspaces
            .into_iter()
            .filter(|w| w.device == self.device_str())
            .map(|w| w.path)
            .collect::<Vec<_>>();
        let (anchor, resource) = (anchor.to_owned(), resource.to_owned());
        self.storage_io
            .file(&anchor)
            .read(move || {
                crate::file_resource::read(&anchor, &resource, offset, limit, &workspaces)
            })
            .await
    }

    /// One slice of a file at `offset`, off any machine. The general
    /// case [`Node::read_head`] is the zero-offset instance of.
    pub async fn read_at(
        &self,
        machine: &str,
        path: &str,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        if machine.is_empty() || machine == self.name() {
            return self.read_here(path, offset).await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::ReadAt {
                machine: machine.to_owned(),
                path: path.to_owned(),
                offset,
            })
            .await
        {
            return match reply? {
                ipc::Reply::Head {
                    total,
                    at_ms,
                    bytes,
                } => Ok((total, at_ms, bytes.into_vec())),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.read_at_with(&ep, machine, path, offset).await;
        ep.close().await;
        out
    }

    pub(crate) async fn read_at_resident(
        &self,
        machine: &str,
        path: &str,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "ReadAt",
            ipc::DEADLINE_FAR,
            Box::pin(self.read_at_with(&ep, machine, path, offset)),
        )
        .await?
    }

    async fn read_at_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        if machine.is_empty() || machine == self.name() {
            return self.read_here(path, offset).await;
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return self.read_here(path, offset).await;
        }
        // A satellite's file comes off its sponsor's staged copy, the
        // road `pull_path` already takes (卫星工作区批). Without this
        // the file view dialled a machine with no addresses and painted
        // 联系不上 over a file ssh could read — so a satellite's
        // workspace opened, its tree walked, and every file in it was
        // unreadable.
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        if let Some(sp) = target.sponsor.clone() {
            let sat = target.id.clone();
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                return self.sat_slice(&sat, &host, path, offset).await;
            }
            let sponsor = self
                .devices_loaded()?
                .doc
                .get(&sp)
                .ok_or_else(|| msg::machine_left_table(&channel))?;
            let ask = Request::SatFetchPath {
                sat,
                path: path.to_owned(),
                offset,
            };
            return match self.ask(ep, &sponsor.name, &ask).await? {
                Response::PathSlice {
                    total,
                    at_ms,
                    bytes,
                } => Ok((total, at_ms, bytes.into_vec())),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask(
                ep,
                &channel,
                &Request::FetchPath {
                    path: path.to_owned(),
                    offset,
                },
            )
            .await?
        {
            Response::PathSlice {
                total,
                at_ms,
                bytes,
            } => Ok((total, at_ms, bytes.into_vec())),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// A whole file, up to `cap` bytes, for looking at rather than
    /// taking (`Node::pull_path` is the one that spends a disk).
    ///
    /// Answers `(total, at_ms, bytes, cut)` — `cut` meaning the file is
    /// bigger than `cap` and what came back is its beginning.
    ///
    /// **Why a loop here and not a bigger frame.** One slice is
    /// [`crate::proto::SLICE`] and one frame is `MAX_FRAME`; a 4 MB
    /// image in one answer would be eight frames' worth. So the asker
    /// loops, and every reply on that road stays the size every shipped
    /// khor already decodes.
    ///
    /// **The change contract is honoured here, and `pull_path` does not
    /// honour it.** `PathSlice` carries `total` and `at_ms` on every
    /// slice precisely so a reader can notice the file moving under it
    /// — no digest guards this road. A file rewritten between slice 3
    /// and slice 4 would otherwise be assembled out of two different
    /// files and painted as one, which for an image is a picture that
    /// never existed. That `pull_path` skips this check is an older
    /// gap, on the ledger rather than copied.
    pub async fn read_all(
        &self,
        machine: &str,
        path: &str,
        cap: u64,
    ) -> Result<(u64, u64, Vec<u8>, bool), String> {
        self.read_capped(machine, path, cap, false).await
    }

    /// Like read_all, but a file over the limit returns its size and no body.
    /// A renderer that requires an intact archive cannot use a prefix.
    pub async fn read_complete(
        &self,
        machine: &str,
        path: &str,
        cap: u64,
    ) -> Result<(u64, u64, Vec<u8>, bool), String> {
        self.read_capped(machine, path, cap, true).await
    }

    async fn read_capped(
        &self,
        machine: &str,
        path: &str,
        cap: u64,
        complete: bool,
    ) -> Result<(u64, u64, Vec<u8>, bool), String> {
        read_capped_file(path, cap, complete, |at| self.read_at(machine, path, at)).await
    }

    async fn places_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<Vec<(String, String, u32, i64)>, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return Ok(self.places_shown());
        }
        match self.ask(ep, &channel, &Request::Places).await? {
            Response::Places { places } => Ok(places),
            // A khor over there that predates the op: no list, not a
            // fault — the wizard says nothing where it has nothing.
            //
            // **This is the same swallow `load_on_with` was fixed for,
            // and it is still here on purpose** (2026-09-04). There the
            // `why` was dropped and every refusal became one sentence
            // about the far side's version; the measured cost was a
            // machine that refused *one unreadable word* being reported
            // as unable to do the whole op. Here the swallow is wider:
            // a refusal for any reason at all becomes 「没有常去的地
            // 方」 — a refusal translated into an absence, which is the
            // reading nobody can tell from the truth.
            //
            // Left alone because unswallowing it changes what the
            // wizard shows, and that is a product decision rather than
            // a bug fix. **If you are here because a machine's 常去的
            // 地方 came back empty and you cannot see why: this line is
            // why. It is not evidence the list is empty.**
            Response::Refused { .. } => Ok(Vec::new()),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Where to speak to a session's terminal, wherever it lives: a
    /// local address and the cookie behind it. **Needs the resident
    /// serve** for the same reason a borrow does — the pipe has to
    /// outlive the verb that asked for it, and only the resident process
    /// is still there afterwards. A session on this machine answers with
    /// its own host's port, and then there is no pipe at all.
    pub async fn reach(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(String, String), String> {
        crate::NodeClient::new(self.root())
            .reach(machine, session)
            .await
    }

    /// [`Self::reach`] for a face whose pipe to that session just ended
    /// (docs/IOS.md 第三步) — and the answer says whether to try again.
    ///
    /// **The same reach, not a second road**: the resident binds a pipe
    /// onto the far host on its own endpoint (a fresh one after
    /// [`resume`]), and the far host pours its ring to the new client as
    /// it does for every attacher — so what happened while the old pipe
    /// was dead is on the screen again. The difference is the answer:
    /// [`Rejoin::Unreached`] when the far machine was not reached (worth
    /// asking again, after the next [`resume`] or a beat), [`Rejoin::Gone`]
    /// when it answered and the session is not there.
    pub async fn rejoin(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(String, String), Rejoin> {
        crate::NodeClient::new(self.root())
            .rejoin(machine, session)
            .await
    }

    /// Ends a session that lives on another machine (`Act` "close").
    /// The row's own machine runs it — the same rule every Act follows,
    /// so nothing bounces and the far side's refusals stay its own.
    pub async fn close_on(&self, machine: &str, session: &crate::SessionId) -> Result<(), String> {
        let op = ipc::Op::CloseOn {
            machine: machine.to_owned(),
            session: session.0.clone(),
        };
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::Accepted { .. } => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.close_on_with(&ep, machine, session).await;
        ep.close().await;
        outcome
    }

    pub async fn close_session_resident(
        self: &std::sync::Arc<Self>,
        id: crate::SessionId,
    ) -> Result<(), String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "FaceSessionClose",
            ipc::DEADLINE_FAR,
            Box::pin(self.close_from_face(&ep, id)),
        )
        .await
        .map_err(msg::session_edit_unconfirmed)?
    }

    async fn close_from_face(
        self: &std::sync::Arc<Self>,
        ep: &iroh::Endpoint,
        id: crate::SessionId,
    ) -> Result<(), String> {
        let permit = crate::face_recovery::CLOSES
            .acquire()
            .await
            .map_err(|error| error.to_string())?;
        let node = self.clone();
        let owner = crate::face_io::Owner::node(node.clone())?;
        let by = crate::deadline::current();
        let (_permit, id, machine) = owner
            .runtime()
            .spawn_blocking(move || {
                // A blocking close may finish after its caller has left.
                owner.check()?;
                let _owner = owner;
                if crate::deadline::expired(by) {
                    return Err(msg::session_edit_unconfirmed("close deadline"));
                }
                let machine = node.close_or_route(&id)?;
                Ok::<_, String>((permit, id, machine))
            })
            .await
            .map_err(|error| error.to_string())??;
        if let Some(machine) = machine {
            let node = self.clone();
            let owner = crate::face_io::Owner::node(node.clone())?;
            let endpoint = (*ep).clone();
            let task = owner.runtime().spawn(Box::pin(async move {
                let _held = (_permit, owner);
                let operation = node.close_on_with(&endpoint, &machine, &id);
                match by {
                    Some(by) => crate::deadline::scope(by, operation).await,
                    None => operation.await,
                }
            }));
            crate::deadline::wait(by, task)
                .await
                .map_err(|_| msg::session_edit_unconfirmed("remote close deadline"))?
                .map_err(|error| msg::session_edit_unconfirmed(error.to_string()))??;
        }
        Ok(())
    }

    async fn close_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(), String> {
        let _change = self.reaches.change(session).await;
        let (channel, _) = if let Some(node) = self.me() {
            let machine = machine.to_owned();
            crate::face_reads::node_query(node, None, move |node| node.resolve(&machine)).await?
        } else {
            self.resolve(machine)?
        };
        let req = Request::Act {
            session: session.0.clone(),
            action: "close".into(),
        };
        match self.ask(ep, &channel, &req).await? {
            Response::Acted { .. } => {
                // The peer's original acknowledgement remains authoritative.
                // Only then retire our local proxy, including one whose
                // client never connected. A racing reach cannot republish it.
                self.reaches.close(session).await;
                Ok(())
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// **Moves between the shell prompts of a tmux row** (item 21,
    /// `LiveKind::jump_prompt`), on the machine the row lives on: `Act`
    /// "prompt-up" or "prompt-down" there, as closing is.
    pub async fn jump_prompt_anywhere(
        &self,
        id: &crate::SessionId,
        up: bool,
    ) -> Result<(), String> {
        if let Some(machine) = self.far_machine(id)? {
            return self.jump_prompt_on_machine(&machine, id, up).await;
        }
        let live = self.live.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || live.jump_prompt(&id, up))
            .await
            .map_err(|e| e.to_string())?
    }

    pub(crate) async fn jump_prompt_on_machine(
        &self,
        machine: &str,
        id: &crate::SessionId,
        up: bool,
    ) -> Result<(), String> {
        let action = if up { "prompt-up" } else { "prompt-down" };
        let op = ipc::Op::ActOn {
            machine: machine.to_owned(),
            session: id.0.clone(),
            action: action.into(),
        };
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::Accepted { .. } => Ok(()),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.act_on_with(&ep, machine, &id.0, action).await;
        ep.close().await;
        outcome
    }

    /// **The wheel over a shell's own tmux client** (item 58,
    /// `LiveKind::tmux_wheel`), on the machine the row lives on: `Act`
    /// "wheel:<rows>" there. `Ok(false)` when no tmux client is in front,
    /// or a khor there predates the question: the face keeps the wheel.
    pub async fn tmux_wheel_anywhere(
        &self,
        id: &crate::SessionId,
        rows: i32,
    ) -> Result<bool, String> {
        if let Some(machine) = self.far_machine(id)? {
            return self.tmux_wheel_on_machine(&machine, id, rows).await;
        }
        let live = self.live.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || live.tmux_wheel(&id, rows))
            .await
            .map_err(|e| e.to_string())?
    }

    pub(crate) async fn tmux_wheel_on_machine(
        &self,
        machine: &str,
        id: &crate::SessionId,
        rows: i32,
    ) -> Result<bool, String> {
        let action = format!("wheel:{rows}");
        let op = ipc::Op::ActOn {
            machine: machine.to_owned(),
            session: id.0.clone(),
            action: action.clone(),
        };
        let reply = match self.via_serve(op).await {
            Some(reply) => match reply? {
                ipc::Reply::Accepted { moved, .. } => Ok(moved > 0),
                ipc::Reply::Refused { .. } => Ok(false),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => {
                let ep = self
                    .bind_client(self.secret_key().clone())
                    .await
                    .map_err(|e| e.to_string())?;
                let outcome = self.act_on_moved(&ep, machine, &id.0, &action).await;
                ep.close().await;
                outcome.map(|moved| moved > 0).or(Ok(false))
            }
        };
        reply
    }

    /// **A tmux row's front pane history** (item 31,
    /// `LiveKind::tmux_history`), on the machine the row lives on: what a
    /// phone scrolls locally. A khor there that predates the question
    /// refuses it, and the face keeps tmux's own scrolling.
    pub async fn pane_history_anywhere(
        &self,
        id: &crate::SessionId,
        since: Option<crate::adaptor::tmux::HistoryAnchor>,
    ) -> Result<crate::adaptor::tmux::PaneHistory, String> {
        if let Some(machine) = self.far_machine(id)? {
            return self.pane_history(&machine, &id.0, since).await;
        }
        let live = self.live.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || live.tmux_history(&id, since.as_ref()))
            .await
            .map_err(|e| e.to_string())?
    }

    /// [`Node::pane_history_anywhere`] asked of a named machine (`""` is
    /// this one), as [`Node::history`] is.
    pub async fn pane_history(
        &self,
        machine: &str,
        session: &str,
        since: Option<crate::adaptor::tmux::HistoryAnchor>,
    ) -> Result<crate::adaptor::tmux::PaneHistory, String> {
        let op = ipc::Op::PaneHistoryOn {
            machine: machine.to_owned(),
            session: session.to_owned(),
            since: since.clone(),
        };
        if let Some(reply) = self.via_serve(op).await {
            return match reply? {
                ipc::Reply::PaneHistory { history } => Ok(history),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.pane_history_with(&ep, machine, session, since).await;
        ep.close().await;
        out
    }

    async fn pane_history_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &str,
        since: Option<crate::adaptor::tmux::HistoryAnchor>,
    ) -> Result<crate::adaptor::tmux::PaneHistory, String> {
        let (channel, home) = self.resolve_or_here(machine)?;
        if home == self.device() {
            let live = self.live.clone();
            let id = crate::SessionId(session.to_owned());
            return tokio::task::spawn_blocking(move || live.tmux_history(&id, since.as_ref()))
                .await
                .map_err(|e| e.to_string())?;
        }
        let req = Request::PaneHistory {
            session: session.to_owned(),
            since,
        };
        match self.ask(ep, &channel, &req).await? {
            Response::PaneHistory { history } => Ok(history),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    async fn act_on_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &str,
        action: &str,
    ) -> Result<(), String> {
        self.act_on_moved(ep, machine, session, action)
            .await
            .map(|_| ())
    }

    /// [`Node::act_on_with`], keeping what the act says it moved (the
    /// wheel's "taken", item 58).
    async fn act_on_moved(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        session: &str,
        action: &str,
    ) -> Result<u64, String> {
        let (channel, _) = self.resolve(machine)?;
        let req = Request::Act {
            session: session.to_owned(),
            action: action.to_owned(),
        };
        match self.ask(ep, &channel, &req).await? {
            Response::Acted { moved, .. } => Ok(moved),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Read through the resident's current endpoint when the app runs it in
    /// this process. The same handler and deadline serve loopback clients.
    pub async fn ls_in_app(
        root: &std::path::Path,
        machine: &str,
        path: &str,
    ) -> Option<Result<(String, Vec<proto::DirEntry>, bool), String>> {
        let door = door(root)?;
        let op = ipc::Op::Ls {
            machine: machine.to_owned(),
            path: path.to_owned(),
        };
        let (name, budget) = (op.name(), op.deadline());
        let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + budget))
            .expect("a directory read supplies its deadline");
        let (reply, answer) = tokio::sync::oneshot::channel();
        directory_timing::mark(DirectoryStage::ResidentQueued);
        if door
            .send(Wake::AppDirectory {
                op: Box::new(op),
                by,
                timing: directory_timing::current(),
                reply,
            })
            .is_err()
        {
            return Some(Err(msg::serve_gone_midway().into()));
        }
        Some(match crate::deadline::wait(Some(by), answer).await {
            Ok(Ok(reply)) => Self::directory_reply(reply),
            Ok(Err(_)) => Err(msg::serve_gone_midway().into()),
            Err(_) => Err(msg::serve_op_timed_out(name, budget.as_secs())),
        })
    }

    fn directory_reply(reply: ipc::Reply) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        match reply {
            ipc::Reply::Dir {
                path,
                entries,
                truncated,
            } => Ok((path, entries, truncated)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// A machine's directory listing, for the files landing. Routed the
    /// way every one-shot verb is: through the resident serve when one
    /// holds this key, on a bound-and-closed endpoint otherwise.
    pub async fn ls_of(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        if let Some(reply) = self
            .via_serve(ipc::Op::Ls {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        {
            return Self::directory_reply(reply?);
        }
        // **This machine answers without an endpoint.** Binding one is the
        // expensive half of a local listing — mDNS, a socket, and a
        // shutdown drain — and the answer never touches the wire;
        // `ls_with` says so once it is inside, but by then the endpoint
        // already exists. Asking one step earlier keeps a one-shot CLI
        // from paying for a network it does not use. Measured on Windows
        // as the whole of a ~1.08 s local listing, in samples that came
        // in two clusters (1150/1133/1117 ms with the bind, 132/119 ms
        // without).
        let (_, here) = self.resolve_or_here(machine)?;
        if here == self.device() {
            let (at, entries, truncated) = self.list_here(path).await?;
            return Ok((at.display().to_string(), entries, truncated));
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.ls_with(&ep, machine, path).await;
        ep.close().await;
        outcome
    }

    /// A foreground read may borrow a live owner, never a retired endpoint.
    pub fn require_serving(&self) -> Result<(), String> {
        self.current_ears()
            .filter(|endpoint| !endpoint.is_closed())
            .map(|_| ())
            .ok_or_else(|| msg::reach_needs_serve().to_owned())
    }

    /// Console completion reads the original raw sequences, without the
    /// session list's presentation sorting or another client-side Node.
    /// Physical reads retain their existing owner and shared seat on cancel.
    pub async fn completion_rows(
        self: &std::sync::Arc<Self>,
        machines: bool,
        sessions: bool,
        home: Option<crate::SessionId>,
    ) -> Result<(Vec<DeviceInfo>, Vec<crate::SessionView>, Option<String>), String> {
        self.require_serving()?;
        let node = self.clone();
        crate::face_reads::bounded_query_until(crate::deadline::earlier(None), move || {
            Ok((
                if machines {
                    node.devices()?
                } else {
                    Vec::new()
                },
                if sessions {
                    node.sessions()?
                } else {
                    Vec::new()
                },
                match home {
                    Some(id) => node.far_machine(&id)?,
                    None => None,
                },
            ))
        })
        .await
    }

    pub(crate) async fn list_resident(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "Ls",
            ipc::DEADLINE_FAR,
            Box::pin(self.ls_with(&ep, machine, path)),
        )
        .await?
    }

    /// The listing on an endpoint the caller owns. The asked machine may
    /// be this one — the files landing lists every machine, this one
    /// included — and then the answer never touches the wire.
    async fn ls_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
    ) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        directory_timing::mark(DirectoryStage::DirectoryStarted);
        // `""` is this machine, the spelling every other verb takes
        // (`resolve_or_here`); through `resolve` alone it was refused as
        // 「这个机器名进不了路径」 — the directory picker's 本机 row
        // asked exactly that and drew nothing (2026-09-15).
        if machine.is_empty() {
            let (at, entries, truncated) = self.list_here(path).await?;
            return Ok((at.display().to_string(), entries, truncated));
        }
        let all = self.routing_devices().await?;
        let target = Self::resolve_device(&all, machine)?;
        if crate::device_id_from_hex(&target.id)? == self.device() {
            let (at, entries, truncated) = self.list_here(path).await?;
            return Ok((at.display().to_string(), entries, truncated));
        }
        // A satellite's home is its sponsor (附属机器批): the listing
        // runs there, over ssh — the same "ask home" this function
        // already is, with one more hop written in the table. On the
        // sponsor itself no wire is needed at all.
        if let Some(sp) = target.sponsor.as_deref() {
            if sp == self.device_str() {
                let host = crate::satellite::Dest::of(target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&target.name))?;
                let path = path.to_owned();
                return tokio::task::spawn_blocking(move || crate::satellite::ls(&host, &path))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let sponsor = all
                .iter()
                .find(|row| row.id == sp)
                .ok_or_else(|| msg::machine_left_table(&target.name))?;
            return match self
                .ask_on(
                    ep,
                    sponsor,
                    &Request::SatLs {
                        sat: target.id.clone(),
                        path: path.to_owned(),
                    },
                )
                .await?
            {
                Response::Dir {
                    path,
                    entries,
                    truncated,
                } => Ok((path, entries, truncated)),
                Response::Refused { why } => Err(why),
                other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
            };
        }
        match self
            .ask_on(
                ep,
                target,
                &Request::Ls {
                    path: path.to_owned(),
                },
            )
            .await?
        {
            Response::Dir {
                path,
                entries,
                truncated,
            } => Ok((path, entries, truncated)),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Takes one file off a machine by path, into `dir` — the
    /// browse-then-take half of the files landing. Whole-file only (the
    /// rsync-shaped delta is on the ledger, waiting for the repeat-pull
    /// case to exist). Returns bytes moved and where the file landed.
    pub async fn pull_path(
        &self,
        machine: &str,
        path: &str,
        dir: &std::path::Path,
    ) -> Result<(u64, std::path::PathBuf), String> {
        // A relative dir crosses the ipc boundary as a bare string, and
        // the resident serve would resolve it in *its* cwd — the caller
        // would then read "落在 ./x" about a file that landed somewhere
        // else entirely (2026-08-19, the netprobe pull). The caller's
        // "." becomes absolute before it leaves this process.
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        let dir = dir.as_path();
        if let Some(reply) = self
            .via_serve(ipc::Op::Pull {
                machine: machine.to_owned(),
                path: path.to_owned(),
                dir: dir.display().to_string(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::Pulled { moved, dest } => Ok((moved, std::path::PathBuf::from(dest))),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let outcome = self.pull_path_with(&ep, machine, path, dir).await;
        ep.close().await;
        outcome
    }

    /// An app-owned temporary copy with progress and cancellation. Uses
    /// the same file road as pulls and drops, without a drop's size cap
    /// or a receive-directory receipt. It is valid on a non-hosting phone.
    pub async fn pull_path_progress(
        &self,
        machine: &str,
        path: &str,
        dir: &std::path::Path,
        job: &crate::road::Job,
    ) -> Result<std::path::PathBuf, String> {
        use crate::road::{Dest, Mode, Parcel, Source};
        let _call =
            crate::khor_agent::runtime::enter_observer_for(self.root(), &self.agent_generation)?;
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        let (ep, temporary_endpoint) =
            match self.current_ears().filter(|endpoint| !endpoint.is_closed()) {
                Some(endpoint) => (endpoint, false),
                None if self.me.get().is_some() => return Err(msg::reach_needs_serve().into()),
                None => (
                    std::sync::Arc::new(
                        self.bind_client(self.secret_key().clone())
                            .await
                            .map_err(|e| e.to_string())?,
                    ),
                    true,
                ),
            };
        let result = self
            .land(
                &ep,
                &Parcel {
                    mode: Mode::Direct,
                    source: Source::Path {
                        machine: machine.to_owned(),
                        path: path.to_owned(),
                    },
                    into: Dest::Dir(dir),
                    cap: None,
                    resume: false,
                },
                Some(job),
            )
            .await;
        if temporary_endpoint {
            ep.close().await;
        }
        result.map(|landed| landed.path)
    }

    /// The pull on an endpoint the caller owns. Asking this very
    /// machine is a plain copy through the same refusals — the files
    /// landing lists this machine too, and "download from myself" must
    /// not need a wire to work.
    async fn pull_path_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
        dir: &std::path::Path,
    ) -> Result<(u64, std::path::PathBuf), String> {
        let fell = crate::files::landing(path, dir)?;
        self.pull_into(ep, machine, path, fell, None, None, true)
            .await
    }

    /// The pull into a landing already chosen. `job`, when given, is
    /// told the bytes as they land, and a job cancelled
    /// (`crate::road::stop`, item 71) stops before its next slice. The
    /// size is held to `cap` from the first slice; without `resume` a
    /// pull that stops for any reason leaves no part file behind — a
    /// drop is asked again by dropping again, not carried on
    /// (`crate::road::Parcel`).
    #[allow(clippy::too_many_arguments)]
    async fn pull_into(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
        fell: crate::files::Landing,
        job: Option<&crate::drops::Job>,
        cap: Option<u64>,
        resume: bool,
    ) -> Result<(u64, std::path::PathBuf), String> {
        let separate =
            std::env::var("KHOR_EXPERIMENT_PULL_WIRE").is_ok_and(|layout| layout == "separate");
        self.pull_into_with_layout(ep, machine, path, fell, job, cap, resume, separate)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn pull_into_with_layout(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        path: &str,
        fell: crate::files::Landing,
        job: Option<&crate::drops::Job>,
        cap: Option<u64>,
        resume: bool,
        separate: bool,
    ) -> Result<(u64, std::path::PathBuf), String> {
        use std::io::Write;
        let _call =
            crate::khor_agent::runtime::enter_observer_for(self.root(), &self.agent_generation)?;
        let (channel, home) = self.resolve(machine)?;
        let stopped = job.map(|j| j.stopped.clone());
        let is_stopped = move || {
            stopped
                .as_ref()
                .is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed))
        };
        if home == self.device() {
            let (tx, mut rx) = tokio::sync::mpsc::channel(1);
            let (path, part, is_stopped) = (path.to_owned(), fell.part.clone(), is_stopped.clone());
            // Bound progress to one queued slice. The async caller owns
            // the borrowed job; no atomics are borrowed by a worker.
            let worker = self
                .storage_io
                .transfers
                .write(move || -> Result<u64, String> {
                    // Through read_slice rather than fs::copy so the local
                    // pull refuses exactly what the remote one refuses
                    // (relative paths, directories).
                    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
                    let mut offset = 0u64;
                    let mut stamp = None;
                    loop {
                        if is_stopped() {
                            return Err(crate::drops::cancelled());
                        }
                        let (total, at_ms, bytes) = crate::files::read_slice(&path, offset)?;
                        if let Some(cap) = cap {
                            if total > cap {
                                return Err(msg::drop_too_big(cap >> 20, &path));
                            }
                        }
                        if stamp.is_some_and(|stamp| stamp != (total, at_ms)) {
                            return Err(msg::file_changed_mid_pull().into());
                        }
                        stamp = Some((total, at_ms));
                        out.write_all(&bytes).map_err(|e| e.to_string())?;
                        offset += bytes.len() as u64;
                        let _ = tx.blocking_send((total, offset));
                        if offset >= total {
                            return Ok(offset);
                        }
                    }
                });
            tokio::pin!(worker);
            let report = |total, moved| {
                if let Some(job) = job {
                    job.total.store(total, std::sync::atomic::Ordering::Relaxed);
                    job.moved.store(moved, std::sync::atomic::Ordering::Relaxed);
                }
            };
            let moved = loop {
                tokio::select! {
                    result = &mut worker => break result,
                    Some((total, moved)) = rx.recv() => report(total, moved),
                }
            };
            while let Ok((total, moved)) = rx.try_recv() {
                report(total, moved);
            }
            return match moved {
                Ok(moved) => {
                    std::fs::rename(&fell.part, &fell.dest).map_err(|e| e.to_string())?;
                    Ok((moved, fell.dest))
                }
                Err(why) => {
                    let _ = std::fs::remove_file(&fell.part);
                    Err(why)
                }
            };
        }
        let target = self
            .devices_loaded()?
            .doc
            .by_name(&channel)
            .ok_or_else(|| msg::machine_left_table(&channel))?;
        // A satellite's pull routes to its sponsor (附属机器批): on the
        // sponsor itself one scp lands the file whole; from anywhere
        // else the slices come off the sponsor's staging copy
        // (`Request::SatFetchPath`).
        let (dial_to, sat) = match target.sponsor.clone() {
            Some(sp) if sp == self.device_str() => {
                let host = crate::satellite::Dest::of(&target)
                    .ok_or_else(|| msg::sat_no_ssh_host(&channel))?;
                let (h, p, part) = (host, path.to_owned(), fell.part.clone());
                let moved = self
                    .storage_io
                    .transfers
                    .write(move || crate::satellite::pull_file(&h, &p, &part))
                    .await
                    // scp says no size before it lands, so a drop's cap
                    // is held after — and a cancel, which one scp
                    // cannot hear.
                    .and_then(|moved| match cap {
                        Some(cap) if moved > cap => Err(msg::drop_too_big(cap >> 20, path)),
                        _ if is_stopped() => Err(crate::drops::cancelled()),
                        _ => Ok(moved),
                    });
                return match moved {
                    Ok(moved) => {
                        std::fs::rename(&fell.part, &fell.dest).map_err(|e| e.to_string())?;
                        Ok((moved, fell.dest))
                    }
                    Err(why) => {
                        let _ = std::fs::remove_file(&fell.part);
                        Err(why)
                    }
                };
            }
            Some(sp) => {
                let sponsor = self
                    .devices_loaded()?
                    .doc
                    .get(&sp)
                    .ok_or_else(|| msg::machine_left_table(&channel))?;
                (sponsor, Some(target.id.clone()))
            }
            None => (target, None),
        };
        // The wire first, so a machine that cannot be reached is said
        // before a partial file is made for it. Each slice is then asked
        // on its own: a reading, so a wire that dies mid-file costs one
        // slice asked again on a fresh wire, not the whole pull.
        let stopped = async {
            match job {
                Some(job) => job.wait_stopped().await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(stopped);
        tokio::select! {
            biased;
            _ = &mut stopped => {
                let _ = std::fs::remove_file(&fell.part);
                let _ = std::fs::remove_file(PullNote::path_of(&fell.part));
                return Err(crate::drops::cancelled());
            }
            line = self.line_to(ep, &dial_to, wires::Proto::Main) => {
                line.map_err(|e| unreached_words(&dial_to.name, e))?;
            }
        }
        let pool = if separate {
            self.pull_peer(ep, &dial_to)
        } else {
            None
        };
        let mut transfer: Option<std::sync::Arc<pull_pool::Lease>> = None;
        let mut opening: Option<
            std::pin::Pin<
                Box<
                    dyn std::future::Future<
                            Output = Result<std::sync::Arc<pull_pool::Lease>, PreparationFailure>,
                        > + Send
                        + '_,
                >,
            >,
        > = None;
        let mut attempted_transfer = pool.is_none();
        // **A pull resumes from what it already has** (round NET-4), the
        // way an offer does from its `.partial`: the bytes so far stay in
        // the part file, and beside it what they are bytes *of* — which
        // machine, which path, and the (size, mtime) every slice was
        // checked against. A pull of the same file into the same place
        // carries on from there if the far file still answers to that
        // reading, and starts over if it does not.
        let note_path = PullNote::path_of(&fell.part);
        let held = PullNote::read(&note_path)
            .filter(|n| n.machine == dial_to.id && n.sat == sat && n.path == path)
            .and_then(|n| {
                let had = std::fs::metadata(&fell.part).ok()?.len();
                (had <= n.total).then_some((n, had))
            });
        let (mut out, mut contract, mut offset) = match held {
            Some((note, had)) => (
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&fell.part)
                    .map_err(|e| e.to_string())?,
                Some((note.total, note.at_ms)),
                had,
            ),
            None => (
                std::fs::File::create(&fell.part).map_err(|e| e.to_string())?,
                None,
                0,
            ),
        };
        let resumed_from = offset;
        let progress = pool
            .as_ref()
            .map(|_| std::sync::Arc::new(pull_pool::Progress::new(offset)));
        let ask = |at: u64| match &sat {
            Some(s) => Request::SatFetchPath {
                sat: s.clone(),
                path: path.to_owned(),
                offset: at,
            },
            None => Request::FetchPath {
                path: path.to_owned(),
                offset: at,
            },
        };
        // Why a pull stopped: the far machine not reached (the part file
        // stays, to be carried on from), or something the part cannot be
        // carried on from (it goes).
        enum Stop {
            Unreached(String),
            Spoiled(String),
        }
        let outcome: Result<u64, Stop> = 'pull: loop {
            let preparing = pool.is_some() && (!attempted_transfer || opening.is_some());
            let mut window =
                pull_window::Window::new(offset, if preparing { 1 } else { PULL_AHEAD as usize });
            let target = &dial_to;
            loop {
                // No detached work: cancellation or a version/offset restart
                // drops both pending requests and ready out-of-order slices.
                if is_stopped() {
                    break 'pull Err(Stop::Spoiled(crate::drops::cancelled()));
                }
                let next = tokio::select! {
                    biased;
                    _ = &mut stopped => {
                        break 'pull Err(Stop::Spoiled(crate::drops::cancelled()));
                    }
                    prepared = async { opening.as_mut().unwrap().as_mut().await }, if opening.is_some() => {
                        opening = None;
                        match prepared {
                            Ok(line) => transfer = Some(line),
                            Err(PreparationFailure::RetryCached(_words)) => {}
                            Err(PreparationFailure::Stop(words)) => {
                                break 'pull Err(Stop::Unreached(words));
                            }
                        }
                        window.widen(PULL_AHEAD as usize);
                        continue;
                    }
                    next = window.next(contract.map(|(total, _)| total), |at| {
                        let req = ask(at);
                        let line = transfer.clone();
                        let peer = pool.clone();
                        let progress = progress.clone();
                        let first = at == resumed_from;
                        async move {
                            let by = crate::deadline::current().unwrap_or_else(|| {
                                tokio::time::Instant::now() + req.budget()
                                    .saturating_add(DIAL_MOST)
                                    .saturating_add(crate::hop::HOP_WITHIN)
                                    .saturating_add(wires::RTT_BUDGET_MOST)
                            });
                            let (answer, credit) = crate::deadline::scope(by, async {
                                let credit = match peer {
                                    Some(peer) => match peer.credit(first, at, progress.as_deref().unwrap()).await {
                                        Ok(credit) => Some(credit),
                                        Err(error) => return (Err(error), None),
                                    },
                                    None => None,
                                };
                                let answer = match line {
                                    Some(line) => self.ask_on_transfer(ep, target, &req, &line.line.0).await,
                                    None => self.ask_on(ep, target, &req).await,
                                };
                                let answer = match answer {
                                    Ok(Response::PathSlice { bytes, .. }) if bytes.len() > proto::SLICE as usize => {
                                        Err("file slice exceeds protocol limit".into())
                                    }
                                    other => other,
                                };
                                (answer, credit)
                            }).await;
                            #[cfg(test)]
                            let credit = credit.map(|mut credit| {
                                if matches!(&answer, Ok(Response::PathSlice { .. })) {
                                    credit.decoded();
                                }
                                credit
                            });
                            (at, answer, credit)
                        }
                    }) => next,
                };
                if is_stopped() {
                    break 'pull Err(Stop::Spoiled(crate::drops::cancelled()));
                }
                let Some((at, resp, _credit)) = next else {
                    break 'pull Ok(offset);
                };
                if at != offset {
                    continue 'pull;
                }
                match resp {
                    Ok(Response::PathSlice {
                        total,
                        at_ms,
                        bytes,
                    }) => {
                        match contract {
                            None => {
                                if let Some(cap) = cap
                                    && total > cap
                                {
                                    break 'pull Err(Stop::Spoiled(msg::drop_too_big(
                                        cap >> 20,
                                        path,
                                    )));
                                }
                                if let Some(job) = job {
                                    job.total.store(total, std::sync::atomic::Ordering::Relaxed);
                                }
                                contract = Some((total, at_ms));
                                let _ = PullNote {
                                    machine: dial_to.id.clone(),
                                    sat: sat.clone(),
                                    path: path.to_owned(),
                                    total,
                                    at_ms,
                                }
                                .write(&note_path);
                            }
                            // The file changed since the bytes held were
                            // read: they are another file's. A resumed
                            // pull starts over; one under way says so.
                            Some(c) if c != (total, at_ms) => {
                                if offset == resumed_from && resumed_from > 0 {
                                    let _ = out.set_len(0);
                                    offset = 0;
                                    if let Some(progress) = &progress {
                                        progress.advance(0);
                                    }
                                    contract = None;
                                    continue 'pull;
                                }
                                break 'pull Err(Stop::Spoiled(
                                    msg::file_changed_mid_pull().into(),
                                ));
                            }
                            Some(_) => {}
                        }
                        if bytes.is_empty() && total > 0 {
                            break 'pull Err(Stop::Spoiled(msg::empty_slice().into()));
                        }
                        if let Err(e) = out.write_all(&bytes) {
                            break 'pull Err(Stop::Spoiled(e.to_string()));
                        }
                        offset += bytes.len() as u64;
                        if let Some(progress) = &progress {
                            progress.advance(offset);
                        }
                        if let Some(job) = job {
                            job.moved
                                .store(offset, std::sync::atomic::Ordering::Relaxed);
                        }
                        if offset >= total {
                            break 'pull Ok(offset);
                        }
                        if !attempted_transfer {
                            attempted_transfer = true;
                            opening = Some(Box::pin(self.pooled_transfer(
                                ep,
                                &dial_to,
                                pool.as_ref().unwrap(),
                            )));
                            // Drop the first-slice window before preparing the rest.
                            continue 'pull;
                        }
                        // A cached request can keep the original window moving even
                        // when optional preparation is still waiting for a handshake.
                        window.widen(PULL_AHEAD as usize);
                        // A legitimate short read resumes from the bytes
                        // committed, rather than using precomputed later offsets.
                        if (bytes.len() as u64) < proto::SLICE {
                            continue 'pull;
                        }
                    }
                    Ok(Response::Refused { why }) => break 'pull Err(Stop::Spoiled(why)),
                    Ok(other) => {
                        break 'pull Err(Stop::Spoiled(msg::peer_non_answer(format_args!(
                            "{other:?}"
                        ))));
                    }
                    Err(e) => break 'pull Err(Stop::Unreached(e)),
                }
            }
        };
        drop(out);
        let outcome = if is_stopped() {
            Err(Stop::Spoiled(crate::drops::cancelled()))
        } else {
            outcome
        };
        match outcome {
            Ok(total) => {
                std::fs::rename(&fell.part, &fell.dest).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_file(&note_path);
                Ok((total - resumed_from.min(total), fell.dest))
            }
            Err(Stop::Unreached(why)) if resume => Err(why),
            Err(Stop::Unreached(why) | Stop::Spoiled(why)) => {
                let _ = std::fs::remove_file(&fell.part);
                let _ = std::fs::remove_file(&note_path);
                Err(why)
            }
        }
    }

    /// Where a file dropped onto a terminal lands on this machine: its
    /// receive directory (`Node::receive_dir`).
    pub fn drop_dir(&self) -> Result<std::path::PathBuf, String> {
        self.receive_dir()
    }

    /// **Puts a file where a session's machine can read it** (item 60,
    /// `crate::drops`) and answers its absolute path there. `from` is
    /// the machine that has the file and `to` the session's machine,
    /// each by name, the empty name meaning this machine; `path` is
    /// absolute on `from`. `on` is told how far it got after every ask.
    ///
    /// The same machine moves nothing. Otherwise the file lands in `to`'s
    /// drop directory, pulled there by `to` itself — this machine only
    /// orders it and asks after it, every [`DROP_ASK_EVERY`], until it
    /// has landed or failed.
    ///
    /// **`into`, a directory absolute on `to`** (item 60 part 5, 「放到当
    /// 前目录」, the shell's current directory): the file lands there in
    /// place of the drop directory, under the same naming, and a file
    /// already on `to` is copied there — unless it already sits in it.
    pub async fn drop_file(
        &self,
        from: &str,
        path: &str,
        to: &str,
        into: Option<&str>,
        on: impl FnMut(&crate::drops::DropState),
    ) -> Result<String, String> {
        self.drop_file_until(from, path, to, into, on, || false)
            .await
    }

    /// [`Node::drop_file`], **cancelled when `stopped` says so** (item
    /// 71, the pill's ×): the machine that pulls is told to stop, by the
    /// job's token, and this answers `crate::drops::cancelled` at once —
    /// whatever that machine does with the order. A machine whose khor
    /// predates the order refuses it; its pull then lands quietly in its
    /// drop directory, and nothing of it is pasted here either.
    pub async fn drop_file_until(
        &self,
        from: &str,
        path: &str,
        to: &str,
        into: Option<&str>,
        on: impl FnMut(&crate::drops::DropState),
        stopped: impl Fn() -> bool,
    ) -> Result<String, String> {
        self.transfer_drop(
            DropTarget {
                from,
                path,
                to,
                into,
            },
            false,
            on,
            stopped,
        )
        .await
    }

    /// Deliver a file from an attached face through the current resident.
    pub async fn drop_file_resident_until(
        &self,
        from: &str,
        path: &str,
        to: &str,
        into: Option<&str>,
        on: impl FnMut(&crate::drops::DropState),
        stopped: impl Fn() -> bool,
    ) -> Result<String, String> {
        self.transfer_drop(
            DropTarget {
                from,
                path,
                to,
                into,
            },
            true,
            on,
            stopped,
        )
        .await
    }

    async fn transfer_drop(
        &self,
        target: DropTarget<'_>,
        in_process: bool,
        mut on: impl FnMut(&crate::drops::DropState),
        stopped: impl Fn() -> bool,
    ) -> Result<String, String> {
        let DropTarget {
            from,
            path,
            to,
            into,
        } = target;
        if stopped() {
            return Err(crate::drops::cancelled());
        }
        let token = fresh_hex()?;
        let op = || match into {
            None => ipc::Op::DropOn {
                token: token.clone(),
                from: from.to_owned(),
                path: path.to_owned(),
                to: to.to_owned(),
            },
            Some(dir) => ipc::Op::DropInto {
                token: token.clone(),
                from: from.to_owned(),
                path: path.to_owned(),
                to: to.to_owned(),
                dir: dir.to_owned(),
            },
        };
        let from_serve = |reply: Result<ipc::Reply, String>| match reply? {
            ipc::Reply::DropFile { state } => Ok(state),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        };
        // Through the resident when there is one: it holds the key's one
        // endpoint, and a pull this machine runs must outlive this call.
        // Else on an endpoint of this call's, kept for the whole drop.
        let first = async {
            if in_process {
                return (
                    self.drop_step_resident(&token, &target).await,
                    DropRoute::Resident,
                );
            }
            match self.via_serve(op()).await {
                Some(reply) => (from_serve(reply), DropRoute::Handoff),
                None => match self.bind_client(self.secret_key().clone()).await {
                    Ok(e) => (
                        self.drop_step_with(&e, &token, from, path, to, into).await,
                        DropRoute::Standalone(e),
                    ),
                    Err(e) => (Err(e.to_string()), DropRoute::Handoff),
                },
            }
        };
        // **A cancel during the first ask.** With no resident, a pull
        // that lands here runs inside that ask, in this process: its job
        // is told here, and the ask ends at the pull's next slice. It is
        // never dropped mid-pull — that would leave its part file.
        tokio::pin!(first);
        let (mut answer, route) = loop {
            tokio::select! {
                a = &mut first => break a,
                () = tokio::time::sleep(DROP_STOP_LOOK) => {
                    if stopped() {
                        crate::drops::stop(&token);
                    }
                }
            }
        };
        let outcome = loop {
            match answer {
                Ok(state) => {
                    on(&state);
                    if state.done {
                        break Ok(state.dest);
                    }
                }
                Err(why) => break Err(why),
            }
            let next = tokio::time::Instant::now() + DROP_ASK_EVERY;
            while !stopped() && tokio::time::Instant::now() < next {
                tokio::time::sleep_until(next.min(tokio::time::Instant::now() + DROP_STOP_LOOK))
                    .await;
            }
            if stopped() {
                break Err(crate::drops::cancelled());
            }
            answer = match &route {
                DropRoute::Resident => self.drop_step_resident(&token, &target).await,
                DropRoute::Standalone(ep) => {
                    self.drop_step_with(ep, &token, from, path, to, into).await
                }
                DropRoute::Handoff => match self.via_serve(op()).await {
                    Some(reply) => from_serve(reply),
                    None => Err(msg::drop_serve_gone().into()),
                },
            };
        };
        // **Cancelled: the machine that pulls is told** (item 71), by the
        // road the asks took. What it answers changes nothing here — an
        // older khor refuses the order, and its pull lands quietly.
        if stopped() && outcome.is_err() {
            let _ = match &route {
                DropRoute::Resident => self.drop_stop_resident(&token, to).await,
                DropRoute::Standalone(ep) => self.drop_stop_with(ep, &token, to).await,
                DropRoute::Handoff => match self
                    .via_serve(ipc::Op::DropStop {
                        token: token.clone(),
                        to: to.to_owned(),
                    })
                    .await
                {
                    Some(Ok(ipc::Reply::Noted)) => Ok(()),
                    Some(Ok(ipc::Reply::Refused { why })) => Err(why),
                    Some(Ok(other)) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                    Some(Err(why)) => Err(why),
                    None => Err(msg::drop_serve_gone().into()),
                },
            };
        }
        if let DropRoute::Standalone(ep) = route {
            ep.close().await;
        }
        outcome
    }

    async fn drop_step_resident(
        &self,
        token: &str,
        target: &DropTarget<'_>,
    ) -> Result<crate::drops::DropState, String> {
        let ep = self.resident_endpoint()?;
        let name = if target.into.is_some() {
            "DropInto"
        } else {
            "DropOn"
        };
        self.run_resident_within(
            name,
            ipc::DEADLINE_FAR,
            Box::pin(self.drop_step_with(
                &ep,
                token,
                target.from,
                target.path,
                target.to,
                target.into,
            )),
        )
        .await?
    }

    async fn drop_stop_resident(&self, token: &str, to: &str) -> Result<(), String> {
        let ep = self.resident_endpoint()?;
        self.run_resident_within(
            "DropStop",
            ipc::DEADLINE_FAR,
            Box::pin(self.drop_stop_with(&ep, token, to)),
        )
        .await?
    }

    /// **The order to stop a drop** (item 71), on an endpoint the caller
    /// owns: the job `token` names on `to`, the machine that pulls. Here,
    /// it is told at once; another machine is asked (`Request::DropStop`).
    pub(crate) async fn drop_stop_with(
        &self,
        ep: &iroh::Endpoint,
        token: &str,
        to: &str,
    ) -> Result<(), String> {
        let (dst_channel, dst) = self.resolve_or_here(to)?;
        if dst == self.device() {
            crate::drops::stop(token);
            return Ok(());
        }
        match self
            .ask(
                ep,
                &dst_channel,
                &Request::DropStop {
                    token: token.to_owned(),
                },
            )
            .await?
        {
            Response::DropStopped => Ok(()),
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// **Adds the machine at `to` from `machine`** (添加机器 通过 khor
    /// 主机, 2026-10-08 owner ruling b): that machine becomes the sponsor
    /// and runs the add over its own ssh road ([`crate::join`]); this
    /// one asks it every [`ADD_ASK_EVERY`] and hands each new mark to
    /// `on` as it comes. Key login only: a password is kept only on the
    /// machine that runs ssh and never crosses the wire, so a password
    /// road is refused here in one sentence.
    pub async fn add_on(
        &self,
        machine: &str,
        to: &crate::satellite::Dest,
        name: Option<&str>,
        satellite_only: bool,
        mut on: impl FnMut(crate::join::Step, crate::join::Mark),
    ) -> Result<crate::join::Added, String> {
        if to.password {
            return Err(msg::add_on_no_password(machine));
        }
        if to.passphrase {
            return Err(msg::add_on_no_passphrase(machine));
        }
        let req = Request::AddOverSsh {
            token: fresh_hex()?,
            host: to.host.clone(),
            port: to.port,
            jump: to.jump.clone(),
            identity: to.identity.clone(),
            name: name.map(str::to_owned),
            satellite_only,
        };
        let op = || match req.clone() {
            Request::AddOverSsh {
                token,
                host,
                port,
                jump,
                identity,
                name,
                satellite_only,
            } => ipc::Op::AddOn {
                machine: machine.to_owned(),
                token,
                host,
                port,
                jump,
                identity,
                name,
                satellite_only,
            },
            _ => unreachable!("built above"),
        };
        // Through the resident when there is one, else on an endpoint of
        // this call's, kept for the whole add.
        let mut ep: Option<iroh::Endpoint> = None;
        let mut seen = 0;
        let out = loop {
            let answer = match &ep {
                Some(e) => self.add_ask_with(e, machine, &req).await,
                None => match self.via_serve(op()).await {
                    Some(reply) => match reply {
                        Ok(ipc::Reply::Adding { run }) => Ok(run),
                        Ok(ipc::Reply::Refused { why }) => Err(why),
                        Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
                        Err(e) => Err(e),
                    },
                    None => {
                        let e = self
                            .bind_client(self.secret_key().clone())
                            .await
                            .map_err(|e| e.to_string())?;
                        let a = self.add_ask_with(&e, machine, &req).await;
                        ep = Some(e);
                        a
                    }
                },
            };
            let run = match answer {
                Ok(run) => run,
                Err(why) => break Err(why),
            };
            for (s, m) in run.marks.iter().skip(seen) {
                on(*s, m.clone());
            }
            seen = run.marks.len();
            if let Some(done) = run.done {
                break done;
            }
            tokio::time::sleep(ADD_ASK_EVERY).await;
        };
        if let Some(e) = ep {
            e.close().await;
        }
        out
    }

    /// One ask of a routed add on an endpoint the caller owns.
    pub(crate) async fn add_on_resident(
        &self,
        machine: &str,
        to: &crate::satellite::Dest,
        name: Option<&str>,
        satellite_only: bool,
        mut on: impl FnMut(crate::join::Step, crate::join::Mark),
    ) -> Result<crate::join::Added, String> {
        if to.password {
            return Err(msg::add_on_no_password(machine));
        }
        if to.passphrase {
            return Err(msg::add_on_no_passphrase(machine));
        }
        let req = Request::AddOverSsh {
            token: fresh_hex()?,
            host: to.host.clone(),
            port: to.port,
            jump: to.jump.clone(),
            identity: to.identity.clone(),
            name: name.map(str::to_owned),
            satellite_only,
        };
        let mut seen = 0;
        loop {
            self.require_serving()?;
            let ep = self.resident_endpoint()?;
            let run = self.add_ask_with(&ep, machine, &req).await?;
            for (step, mark) in run.marks.iter().skip(seen) {
                on(*step, mark.clone());
            }
            seen = run.marks.len();
            if let Some(done) = run.done {
                return done;
            }
            tokio::time::sleep(ADD_ASK_EVERY).await;
        }
    }

    /// One ask of a routed add on an endpoint the caller owns.
    async fn add_ask_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        req: &Request,
    ) -> Result<crate::join::Run, String> {
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return Err(msg::add_on_self().to_owned());
        }
        match self.ask(ep, &channel, req).await? {
            Response::Adding { run } => Ok(run),
            Response::Refused { why } if why.contains("AddOverSsh") => {
                Err(msg::add_on_predates(&channel))
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// One ask of a drop on an endpoint the caller owns: started by the
    /// first, read by every later one with the same token.
    async fn drop_step_with(
        &self,
        ep: &iroh::Endpoint,
        token: &str,
        from: &str,
        path: &str,
        to: &str,
        into: Option<&str>,
    ) -> Result<crate::drops::DropState, String> {
        let (src_channel, src) = self.resolve_or_here(from)?;
        let (dst_channel, dst) = self.resolve_or_here(to)?;
        if src == dst && into.is_none() {
            return Ok(crate::drops::DropState::there(path));
        }
        if dst == self.device() {
            return match into {
                Some(dir) if src == dst => self.copy_here(token, path, dir).await,
                _ => self.drop_here(ep, token, &src_channel, path, into).await,
            };
        }
        let req = match into {
            None => Request::DropFile {
                token: token.to_owned(),
                from: src.hex(),
                path: path.to_owned(),
            },
            Some(dir) => Request::DropFileInto {
                token: token.to_owned(),
                from: src.hex(),
                path: path.to_owned(),
                dir: dir.to_owned(),
            },
        };
        match self.ask(ep, &dst_channel, &req).await? {
            Response::DropFile {
                moved,
                total,
                dest,
                done,
            } => Ok(crate::drops::DropState {
                moved,
                total,
                dest,
                done,
            }),
            Response::Refused { why } if why.contains("DropFile") => {
                Err(msg::drop_predates().into())
            }
            Response::Refused { why } => Err(why),
            other => Err(msg::peer_non_answer(format_args!("{other:?}"))),
        }
    }

    /// A drop that lands **here**: the job this token names, started on
    /// the first ask — a pull off `channel` into this machine's drop
    /// directory, on a task of its own in a resident so it outlives the
    /// ask (a one-shot runs it inside the first ask, which then answers
    /// the end).
    async fn drop_here(
        &self,
        ep: &iroh::Endpoint,
        token: &str,
        channel: &str,
        path: &str,
        into: Option<&str>,
    ) -> Result<crate::drops::DropState, String> {
        if !crate::once::valid(token) {
            return Err(msg::create_token_bad().into());
        }
        let dir = match into {
            Some(dir) => crate::road::Dest::Dir(crate::drops::named_dir(dir)?),
            None => crate::road::Dest::Receive,
        };
        let (job, fresh) = crate::drops::job(token);
        if fresh {
            match self.me() {
                Some(node) => {
                    let (ep, channel, path, job) =
                        (ep.clone(), channel.to_owned(), path.to_owned(), job.clone());
                    tokio::spawn(
                        async move { node.run_drop(&ep, &channel, &path, dir, &job).await },
                    );
                }
                None => self.run_drop(ep, channel, path, dir, &job).await,
            }
        }
        job.state()
    }

    /// A drop into `dir` of a file already on this machine (item 60 part
    /// 5): copied there under the drop's naming, as the job this token
    /// names, on a blocking thread — the file sits in `dir` already:
    /// nothing moves.
    async fn copy_here(
        &self,
        token: &str,
        path: &str,
        dir: &str,
    ) -> Result<crate::drops::DropState, String> {
        if !crate::once::valid(token) {
            return Err(msg::create_token_bad().into());
        }
        let dir = crate::drops::named_dir(dir)?;
        let (job, fresh) = crate::drops::job(token);
        if fresh {
            let (path, job) = (path.to_owned(), job.clone());
            let copy = async move {
                let held = job.clone();
                let copied = tokio::task::spawn_blocking(move || {
                    crate::drops::copy_into(std::path::Path::new(&path), &dir, &held)
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);
                job.finish(copied.map(|p| p.display().to_string()));
            };
            if self.me().is_some() {
                tokio::spawn(copy);
            } else {
                copy.await;
            }
        }
        job.state()
    }

    /// One drop's pull, start to end, told to its job: the file road's
    /// direct mode (`crate::road`), capped, never carried on.
    async fn run_drop(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        path: &str,
        into: crate::road::Dest,
        job: &crate::drops::Job,
    ) {
        let parcel = crate::road::Parcel {
            mode: crate::road::Mode::Direct,
            source: crate::road::Source::Path {
                machine: channel.to_owned(),
                path: path.to_owned(),
            },
            into,
            cap: Some(crate::drops::CAP),
            resume: false,
        };
        let landed = match self.tree_snapshot(ep, channel, path).await {
            Ok(Some(manifest)) => {
                self.land_tree(ep, channel, path, &parcel.into, manifest, job)
                    .await
            }
            Ok(None) => self
                .land(ep, &parcel, Some(job))
                .await
                .map(|l| l.path.display().to_string()),
            Err(why) => Err(why),
        };
        job.finish(landed);
    }

    /// **The file road's one landing** (`crate::road`, STORE-BRIEF
    /// foundation A): `parcel`'s bytes pulled onto this machine, into its
    /// receive directory or the directory named, told to `job` as they
    /// land. A path is pulled by slices (`FetchPath`) under the parcel's
    /// cap and resume; an offer by its digest (`Fetch`), verified before
    /// it gets its name and carried on from its partial. What lands in
    /// the receive directory is recorded by digest (`road::Receipt`).
    pub(crate) async fn land(
        &self,
        ep: &iroh::Endpoint,
        parcel: &crate::road::Parcel,
        job: Option<&crate::road::Job>,
    ) -> Result<crate::road::Landed, String> {
        use crate::road::{Dest, Source};
        let (dir, receive) = match &parcel.into {
            Dest::Receive => (self.receive_dir()?, true),
            Dest::Dir(d) => (d.clone(), false),
        };
        match &parcel.source {
            Source::Path { machine, path } => {
                let fell = crate::drops::landing(&dir, &crate::drops::name_of(path)?)?;
                let part = fell.part.clone();
                let out = self
                    .pull_into(ep, machine, path, fell, job, parcel.cap, parcel.resume)
                    .await;
                let (moved, dest) = match out {
                    Ok(o) => o,
                    Err(why) => {
                        // Whatever stopped it, before the slices or during
                        // them: the part file reserved for it goes too,
                        // unless the parcel is carried on from.
                        if !parcel.resume {
                            let _ = std::fs::remove_file(PullNote::path_of(&part));
                            let _ = std::fs::remove_file(&part);
                        }
                        return Err(why);
                    }
                };
                let digest = if receive {
                    let (d, from) = (
                        dest.clone(),
                        self.resolve(machine)
                            .map(|(_, id)| id.hex())
                            .unwrap_or_default(),
                    );
                    let root = self.root().to_path_buf();
                    let name = crate::drops::name_of(path)?;
                    let mode = parcel.mode;
                    tokio::task::spawn_blocking(move || -> Option<String> {
                        let (digest, size) = crate::transfer::digest_file(&d).ok()?;
                        let r = crate::road::Receipt {
                            digest: digest.clone(),
                            name,
                            path: d,
                            size,
                            from,
                            at_ms: crate::road::now_ms(),
                            mode,
                        };
                        crate::road::record(&root, &r).ok()?;
                        Some(digest)
                    })
                    .await
                    .ok()
                    .flatten()
                } else {
                    None
                };
                Ok(crate::road::Landed {
                    moved,
                    path: dest,
                    digest,
                })
            }
            Source::Offer { from, file } => {
                let home = self
                    .devices_loaded()?
                    .doc
                    .get(from)
                    .ok_or(msg::offerer_left_table())?;
                self.pull_offer(ep, &home, file, &dir, parcel.mode, job)
                    .await
            }
        }
    }

    /// The offer behind `transfer/<msg_id>`, driving the sync axis once
    /// when it is not here yet.
    ///
    /// The summary travels the CRDT (docs/NET.md 同步), so `khor send`
    /// over there and `khor accept` over here are a race: for a window
    /// the id is real and the summary has not landed. That window used
    /// to be refused with [`msg::no_such_transfer`] — the words for an
    /// id that does not exist — so the only way through was to guess
    /// which of the two had happened and try again ten seconds later
    /// (2026-08-26, twice, on the upgrade path that exists *because*
    /// ssh does not).
    ///
    /// **The wait is one sync round, not a number of seconds.** Nothing
    /// here is a threshold anybody picked: a complete round is exactly
    /// what it takes for whatever exists on a reachable machine to be
    /// here, and a second round only re-asks machines that just
    /// answered. The round's own budget is already written down —
    /// [`DIAL_TIMEOUT`] per device, and a device that reported no roads
    /// is not dialled at all.
    ///
    /// The round visits every machine in parallel (`Self::sync_peers`),
    /// so the offerer that is up answers in its own round's time whatever
    /// dark machines share the table with it.
    ///
    /// **The outcomes are what separate the two misses**, with evidence
    /// rather than wording: every peer answered and it is still absent —
    /// then it is absent. Somebody did not answer — then khor does not
    /// know, and painting 不知道 as 没有 is the thing this repo keeps
    /// re-learning not to do (docs/SESSION.md 离线不是第七个词).
    ///
    /// **Who sees the wait, and who does not.** The CLI says what it is
    /// about to wait for before it goes quiet (`cli::syncing-for-offer`,
    /// with the machine count and this budget in it). **The GUI shows
    /// nothing**: `khor_gui_core::accept_transfer` awaits this call and
    /// gets one answer at the end of it, and there is no channel out of
    /// here to say more — `NodeEvent` has no notice to carry, `watch()`
    /// has no subscriber outside this crate's own tests, and when a
    /// serve holds the key the wait runs in the serve process, whose
    /// stderr is nobody's screen. So a face that presses 收下 on an
    /// offer it has not replicated yet sits still for up to a round.
    /// Written down rather than left to be rediscovered as a hang: the
    /// remedy is a progress channel, which is a batch of its own and not
    /// this one.
    ///
    /// **What it deliberately does not do is check the id's shape.** A
    /// syntactic gate would be the cheapest of the three answers, but it
    /// would put the message-id format in a second place (`khor_sync`
    /// mints them) and would start refusing real ids the day that format
    /// moves — buying a fast refusal at the price of a wrong one.
    async fn transfer_after_sync(
        &self,
        ep: &iroh::Endpoint,
        id: &crate::SessionId,
        msg_id: &str,
    ) -> Result<(String, chat::Message), String> {
        if let Ok(found) = self.find_transfer(msg_id) {
            return Ok(found);
        }
        // One round with everyone, in parallel — so the case this exists
        // for (the offerer is up and wrote the summary a second ago) costs
        // that one machine's round, not a walk past every dark machine
        // that sorts ahead of it.
        let outcomes = self.sync_peers(ep, true).await;
        if let Ok(found) = self.find_transfer(msg_id) {
            return Ok(found);
        }
        // A mesh of one: there was no round to wait out, so nothing is
        // pending behind this and the plain refusal is the whole truth.
        if outcomes.is_empty() {
            return Err(msg::no_such_transfer(&id.0));
        }
        let dark: Vec<&str> = outcomes
            .iter()
            .filter(|(_, verdict)| verdict.is_err())
            .map(|(name, _)| name.as_str())
            .collect();
        if dark.is_empty() {
            return Err(msg::transfer_absent_after_sync(&id.0));
        }
        Err(msg::transfer_not_synced_yet(
            &id.0,
            dark.len(),
            dark.join("、"),
        ))
    }

    /// A take or a stop on an endpoint the caller owns: run here when
    /// this machine is the receiver, otherwise routed to the receiver's
    /// serve — 动作从哪台设备发都行 (docs/SESSION.md).
    async fn take_with(
        &self,
        ep: &iroh::Endpoint,
        id: &crate::SessionId,
        action: &str,
    ) -> Result<(u64, Vec<String>), String> {
        let Some(msg_id) = id.0.strip_prefix("transfer/") else {
            return Err(msg::no_such_transfer(&id.0));
        };
        // A broadcast file is taken by whichever machine asks for it: each
        // one answers the offer for itself (STORE-BRIEF phase 3). ⚠️ 墓碑
        // (phase 5): a machine's conversation file was routed to that
        // machine from here; that conversation is gone.
        self.transfer_after_sync(ep, id, msg_id).await?;
        self.take_local(ep, id, action).await
    }

    /// The take or the stop itself, only ever on the receiver. Never
    /// re-routes an incoming Act — what lands wrong is refused, or two
    /// serves could bounce one forever.
    async fn take_local(
        &self,
        ep: &iroh::Endpoint,
        id: &crate::SessionId,
        action: &str,
    ) -> Result<(u64, Vec<String>), String> {
        let Some(msg_id) = id.0.strip_prefix("transfer/") else {
            return Err(msg::no_such_transfer(&id.0));
        };
        // Also here, not only in `take_with`: an incoming Act lands
        // straight on this one (`handle`), and the receiver can be behind
        // on the very message it is asked about.
        let (channel, m) = self.transfer_after_sync(ep, id, msg_id).await?;
        // The machine that offered it has the bytes already.
        if m.from.id == self.device_str() {
            return Err(msg::own_broadcast_file().to_owned());
        }
        if action == "stop" {
            self.stop_sent(&channel, &m)?;
            return Ok((0, Vec::new()));
        }
        // **A push its sender could not finish** (the phone's grace ran
        // out, `post`'s module head): the pull ends before its next
        // slice and says so as its fate; what came so far is kept, so the
        // person's next send of the same bytes carries on from it.
        if action == "cut" {
            let key = crate::road::sent_key(&m.id, self.device_str());
            let (job, fresh) = crate::road::job(&key);
            if fresh {
                // Nothing was running: nothing to cut, and no job left
                // behind to make the next take think one is.
                crate::road::forget_job(&key);
            } else {
                job.cut(msg::push_cut_suspended());
            }
            return Ok((0, Vec::new()));
        }
        self.run_take(ep, &channel, &m, true).await
    }

    /// **The files pushed to this machine, pulled now** (STORE-BRIEF
    /// phase 5): every broadcast message that names this machine and that
    /// it has not answered is landed, each on a task of its own. Called by
    /// the resident when it starts and whenever a sync moves the
    /// broadcast. A move that failed or was cancelled is not started
    /// again here — that is a person's retry.
    pub(crate) fn take_arrived(&self) {
        let (Some(n), Some(ep)) = (self.me(), self.current_ears()) else {
            return;
        };
        let me = self.device_str().to_owned();
        let mut due: Vec<(String, chat::Message)> = Vec::new();
        // **Pushed to this machine** (STORE-BRIEF phase 5): a broadcast
        // message that names it is taken as soon as it is here, whether
        // or not its sender's ask arrives — the sender's ask joins this
        // move (`run_take`'s job) rather than starting a second.
        if let Ok(log) = self.chat.log(crate::wide::BROADCAST) {
            due.extend(
                log.messages
                    .into_iter()
                    .filter(|m| {
                        m.to.iter().any(|t| t.device == me)
                            && !m.fates.contains_key(&me)
                            && m.from.id != me
                    })
                    .map(|m| (crate::wide::BROADCAST.to_owned(), m)),
            );
        }
        for (channel, m) in due {
            if !matches!(&m.body, crate::MsgBody::Files(fs) if !fs.is_empty()) || m.retracted {
                continue;
            }
            let (n, ep) = (n.clone(), ep.clone());
            tokio::spawn(async move {
                if let Err(why) = n.run_take(&ep, &channel, &m, false).await {
                    eprintln!("{why}");
                }
            });
        }
    }

    /// One conversation file's move on its receiver, told to the
    /// message for every device to read (`khor_sync::chat::Fate`; in the
    /// broadcast, under this machine's own key, as an accepted offer) and to
    /// a job keyed by the message (`road::job`), so a second ask joins
    /// the running one instead of pulling twice. `asked`: a person asked
    /// (a retry, a delivery waiting on it) — an ended move starts again
    /// and a running one is waited for; otherwise (the move starting by
    /// itself) a move that has a job already is left alone.
    pub(crate) async fn run_take(
        &self,
        ep: &iroh::Endpoint,
        channel: &str,
        m: &chat::Message,
        asked: bool,
    ) -> Result<(u64, Vec<String>), String> {
        use khor_sync::chat::{Fate, Step};
        let crate::MsgBody::Files(files) = &m.body else {
            return Err(msg::no_such_transfer(&m.id));
        };
        // A broadcast file landed here is served from here too, to whoever
        // cannot reach the sender (`transfer::hold`, which keeps a record
        // that serves) — also when a 收下 finds it landed already and the
        // record went, or it landed before holding was a thing.
        let hold = |landed: &[String]| {
            if channel.starts_with(chat::WIDE) {
                for (f, at) in files.iter().zip(landed) {
                    if let Err(e) = crate::transfer::hold(self.root(), f, std::path::Path::new(at))
                    {
                        eprintln!("{e}");
                    }
                }
            }
        };
        let key = crate::road::sent_key(&m.id, self.device_str());
        let (mut job, fresh) = crate::road::job(&key);
        if !fresh {
            if !asked {
                return Ok((0, Vec::new()));
            }
            match job.state() {
                Ok(s) if s.done && s.dest.lines().all(|p| std::path::Path::new(p).is_file()) => {
                    let landed: Vec<String> = s.dest.lines().map(str::to_owned).collect();
                    hold(&landed);
                    return Ok((0, landed));
                }
                Ok(s) if !s.done => return wait_for(&job).await,
                // Ended without landing, or what landed is gone since: a
                // retry is a new move.
                _ => {
                    crate::road::forget_job(&key);
                    job = crate::road::job(&key).0;
                }
            }
        }
        // Landed already (a retry pressed after it arrived): the answer
        // as it stands, while every file is still where it landed.
        if let Some(f) = self
            .chat
            .fate_here(channel, m)
            .filter(|f| f.step == Step::Landed && f.landed.len() == files.len())
            && f.landed.iter().all(|p| std::path::Path::new(p).is_file())
        {
            hold(&f.landed);
            job.finish(Ok(f.landed.join("\n")));
            return Ok((0, f.landed.clone()));
        }
        let size: i64 = files.iter().map(|f| f.size.max(0)).sum();
        let tell = |step: Step, moved: i64, landed: Vec<String>, why: String, via: String| {
            let fate = Fate {
                step,
                moved,
                landed,
                why,
                via,
            };
            if let Err(e) = self.chat.set_fate(channel, &m.id, &fate) {
                eprintln!("{e}");
            }
        };
        tell(Step::Moving, 0, Vec::new(), String::new(), String::new());
        // **Pushed here, or offered** (STORE-BRIEF phase 5): a message that
        // names this machine lands where it says, made if it is not there
        // yet, with nobody asked; any other broadcast file waited for this
        // machine's yes and lands in its receive location.
        let target = m.to.iter().find(|t| t.device == self.device_str());
        let pull = async {
            let named = target.map_or("", |t| t.path.as_str());
            let into = if named.is_empty() {
                crate::road::Dest::Receive
            } else {
                let dir = crate::road::expand(self.root(), named);
                if target.is_some() {
                    let _ = fs::create_dir_all(&dir);
                }
                if !dir.is_dir() {
                    return Err(msg::no_such_dir(dir.display()));
                }
                crate::road::Dest::Dir(dir)
            };
            let mode = if target.is_none() {
                crate::road::Mode::Offer
            } else {
                crate::road::Mode::Direct
            };
            let table = self.devices_loaded()?.doc;
            // **A broadcast file comes from whoever has it** (BCAST-BRIEF):
            // its holder — the sender, or the machine it was on when the
            // message was composed (`FileRef::holder`), never through the
            // sender — then any machine that landed it before
            // (`holders_of`). The partial is kept by digest and pulled by
            // offset, and every source serves the same bytes, so a pull
            // broken on one carries on from the next; the digest checks
            // the whole at the end. Each source is dialled before it is
            // asked, so the failure says which were unreachable and which
            // answered with a refusal — unless the file is here already
            // and nothing needs a wire. File by file: one message may
            // carry files from different machines.
            let holders = self.holders_of(m, &table);
            let mut moved = 0u64;
            let mut landed = Vec::with_capacity(files.len());
            let mut via = String::new();
            for f in files {
                let here = crate::road::receipt(self.root(), &f.digest).is_some();
                let origin_id = if f.holder.is_empty() {
                    m.from.id.as_str()
                } else {
                    f.holder.as_str()
                };
                let origin = table.get(origin_id);
                let mut tried = Vec::new();
                if origin.is_none() {
                    tried.push(msg::take_sender_failed(
                        &m.from.name,
                        msg::offerer_left_table(),
                    ));
                }
                // In the order the wires know them (`wire_rank`), the origin
                // ahead of every holder unless its dials are failing: a
                // phone in the background is a dial's whole timeout per
                // 收下, and a holder with a live wire answers at once.
                let mut sources: Vec<(bool, DeviceInfo)> = origin
                    .into_iter()
                    .map(|d| (true, d))
                    .chain(
                        holders
                            .iter()
                            .filter(|d| d.id != origin_id)
                            .cloned()
                            .map(|d| (false, d)),
                    )
                    .collect();
                sources.sort_by_cached_key(|(is_origin, d)| {
                    let (rank, rtt) = self.wire_rank(&d.id);
                    let rank = if *is_origin && rank < 2 { 0 } else { rank + 1 };
                    (rank, rtt, !*is_origin, d.name.clone())
                });
                let mut got = None;
                for (is_origin, d) in sources {
                    if !here && let Err(e) = self.line_to(ep, &d, wires::Proto::Main).await {
                        tried.push(match (is_origin, e) {
                            (_, DialFailure::CallerExpired) => msg::dial_timed_out().to_string(),
                            (true, DialFailure::TimedOut) => msg::take_sender_down(&d.name),
                            (false, DialFailure::TimedOut) => msg::take_holder_down(&d.name),
                            (
                                true,
                                DialFailure::Refused(why)
                                | DialFailure::Transport(why)
                                | DialFailure::Asleep(why),
                            ) => msg::take_sender_failed(&d.name, why),
                            (
                                false,
                                DialFailure::Refused(why)
                                | DialFailure::Transport(why)
                                | DialFailure::Asleep(why),
                            ) => msg::take_holder_failed(&d.name, why),
                        });
                        continue;
                    }
                    match self
                        .take_from(ep, &d, std::slice::from_ref(f), &into, mode, &job)
                        .await
                    {
                        Ok((n, paths)) => {
                            got = Some((n, paths, d.id));
                            break;
                        }
                        Err(why) if job.is_stopped() => return Err(why),
                        Err(why) if is_origin => tried.push(msg::take_sender_failed(&d.name, why)),
                        Err(why) => tried.push(msg::take_holder_failed(&d.name, why)),
                    }
                }
                let Some((n, paths, from)) = got else {
                    if holders.is_empty() {
                        tried.push(msg::take_no_holder().to_owned());
                    }
                    return Err(tried.join(msg::take_tried_separator()));
                };
                moved += n;
                landed.extend(paths);
                via = from;
            }
            Ok((moved, landed, via))
        };
        // The progress beat: the bytes on this machine, written to the
        // message at most once a second and only when the percent moved,
        // so a long pull costs the document at most a hundred small ops.
        tokio::pin!(pull);
        let mut beat = tokio::time::interval(Duration::from_secs(1));
        let mut said = 0i64;
        let outcome = loop {
            tokio::select! {
                out = &mut pull => break out,
                _ = beat.tick() => {
                    let now = job.moved.load(std::sync::atomic::Ordering::Relaxed) as i64;
                    if size > 0 && now * 100 / size != said * 100 / size {
                        said = now;
                        tell(Step::Moving, now, Vec::new(), String::new(), String::new());
                    }
                }
            }
        };
        match &outcome {
            Ok((_, landed, via)) => {
                hold(landed);
                tell(
                    Step::Landed,
                    size,
                    landed.clone(),
                    String::new(),
                    via.clone(),
                );
                job.finish(Ok(landed.join("\n")));
            }
            Err(_)
                if job.is_stopped()
                    && let Some(why) = job.cut_why() =>
            {
                let moved = job.moved.load(std::sync::atomic::Ordering::Relaxed) as i64;
                tell(Step::Failed, moved, Vec::new(), why.clone(), String::new());
                job.finish(Err(why));
            }
            Err(_) if job.is_stopped() => {
                // A cancel keeps nothing: the bytes so far go with it.
                for f in files {
                    for p in [
                        crate::road::partial_of(self.root(), &f.digest),
                        crate::road::marker_of(self.root(), &f.digest),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let _ = fs::remove_file(p);
                    }
                }
                tell(Step::Stopped, 0, Vec::new(), String::new(), String::new());
                job.finish(Err(crate::road::cancelled()));
            }
            Err(why) => {
                let moved = job.moved.load(std::sync::atomic::Ordering::Relaxed) as i64;
                tell(Step::Failed, moved, Vec::new(), why.clone(), String::new());
                job.finish(Err(why.clone()));
            }
        }
        let _ = self.emit_row_of(&crate::transfer::TransferKind::session_id(&m.id));
        if channel.starts_with(chat::WIDE) {
            let _ = self.emit_row_of(&crate::SessionId(channel.to_owned()));
        }
        // Everyone else reads the new state at once, not at the next beat.
        self.nudge(ep, false);
        if job.is_stopped() && outcome.is_err() {
            return Err(job.cut_why().unwrap_or_else(crate::road::cancelled));
        }
        outcome.map(|(moved, landed, _)| (moved, landed))
    }

    /// One source's turn at a file message: each file pulled from `home`
    /// by digest (`land`), in the message's order.
    async fn take_from(
        &self,
        ep: &iroh::Endpoint,
        home: &DeviceInfo,
        files: &[khor_sync::chat::FileRef],
        into: &crate::road::Dest,
        mode: crate::road::Mode,
        job: &crate::road::Job,
    ) -> Result<(u64, Vec<String>), String> {
        let mut moved = 0u64;
        let mut landed = Vec::with_capacity(files.len());
        for f in files {
            let parcel = crate::road::Parcel {
                mode,
                source: crate::road::Source::Offer {
                    from: home.id.clone(),
                    file: f.clone(),
                },
                into: into.clone(),
                cap: None,
                resume: true,
            };
            let got = self.land(ep, &parcel, Some(job)).await?;
            moved += got.moved;
            landed.push(got.path.display().to_string());
        }
        Ok((moved, landed))
    }

    /// **Who else has a broadcast file's bytes** (BCAST-BRIEF): every
    /// machine whose own record on the message says landed — the
    /// document every machine syncs, so it is known here without asking
    /// anyone — but this one and the sender.
    fn holders_of(
        &self,
        m: &chat::Message,
        table: &khor_sync::devices::DeviceDoc,
    ) -> Vec<DeviceInfo> {
        use khor_sync::chat::Step;
        let me = self.device_str();
        m.fates
            .iter()
            .filter(|(id, f)| f.step == Step::Landed && id.as_str() != me && **id != m.from.id)
            .filter_map(|(id, _)| table.get(id))
            .collect()
    }

    /// What the wires know of a machine, best first: a live wire, by its
    /// round trip; then nothing against it; then dials failing since it
    /// was last heard.
    fn wire_rank(&self, id: &str) -> (u8, Duration) {
        match self.wires.peer_view(id).0 {
            Some(rtt) => (0, rtt),
            None if self.wires.next_backoff(id, wires::Proto::Main).0 > 1 => (2, Duration::ZERO),
            None => (1, Duration::ZERO),
        }
    }

    /// A cancel on the receiver: the running pull stops before its next
    /// slice and cleans up after itself (`run_take`); a move that has not
    /// started is marked cancelled so it does not start by itself.
    fn stop_sent(&self, channel: &str, m: &chat::Message) -> Result<(), String> {
        use khor_sync::chat::{Fate, Step};
        let key = crate::road::sent_key(&m.id, self.device_str());
        let (job, fresh) = crate::road::job(&key);
        let ended = job.state();
        if !fresh && ended.as_ref().is_ok_and(|s| !s.done) {
            job.request_stop();
            return Ok(());
        }
        if fresh || ended.is_err() {
            job.request_stop();
            job.finish(Err(crate::road::cancelled()));
        }
        if self
            .chat
            .fate_here(channel, m)
            .is_none_or(|f| f.step != Step::Landed)
        {
            self.chat.set_fate(
                channel,
                &m.id,
                &Fate {
                    step: Step::Stopped,
                    moved: 0,
                    landed: Vec::new(),
                    why: String::new(),
                    via: String::new(),
                },
            )?;
        }
        Ok(())
    }

    /// Winds this machine's khor down: the serve (keeper and inner
    /// both) and every session host with a live recorded pid. Processes
    /// only — every file stays, and the next `khor serve` (or the
    /// guardian's next boot pull-up) brings it all back.
    ///
    /// Kills go by **recorded pid**, never by name: on a shared machine
    /// a name matches somebody else's khor too (账本: 后台进程怎么起就
    /// 怎么收). Returns (whether a serve was told to stop, how many
    /// session hosts were).
    pub fn quit(&self) -> Result<(bool, usize), String> {
        Self::quit_at(self.root())
    }

    /// Read process receipts from this machine's store without initializing
    /// the node. Stopping must work while document initialization is blocked.
    pub fn quit_at(root: &std::path::Path) -> Result<(bool, usize), String> {
        let dot = root.join(".khor");
        if !dot.try_exists().map_err(|error| error.to_string())? {
            return Ok((false, 0));
        }
        crate::claim_store_stamp(root)?;
        // The serve's front door is the keeper: its pid is in
        // serve.pid (written at its own birth), TERM forwards to the
        // inner, and a clean stop stays stopped — nothing resurrects
        // it but the guardian's next boot.
        let keeper = fs::read_to_string(dot.join("serve.pid"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|&p| pid_running(p));
        let endpoint = endpoint_file_at(root)?;
        // **An app is not this verb's to stop.** Its resident is the app
        // process itself: a TERM here was the whole window going, with
        // nothing on it to say why (round NET-FIX). The person closes it.
        if keeper.is_none()
            && let Some(e) = endpoint.as_ref().filter(|e| e.app && pid_running(e.pid))
        {
            return Err(msg::quit_app_resident(e.pid));
        }
        let inner = endpoint.map(|e| e.pid);
        let served = keeper.is_some() || inner.is_some();
        #[cfg(unix)]
        if let Some(pid) = keeper {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
        } else if let Some(pid) = inner {
            // A serve from before the pid file, or started by hand:
            // the endpoint names the inner, and its process group is
            // the keeper's session (setsid at birth groups exactly the
            // pair) — the group signal reaches both without guessing
            // anybody's ppid. TERM straight at the inner would only
            // teach the keeper to respawn it.
            unsafe {
                let group = libc::getpgid(pid as libc::pid_t);
                if group > 0 {
                    libc::kill(-group, libc::SIGTERM);
                } else {
                    libc::kill(pid as libc::pid_t, libc::SIGTERM);
                }
            }
        }
        #[cfg(windows)]
        {
            // Stop the supervisor before its child, so it cannot respawn it.
            if let Some(pid) = keeper {
                crate::win_process::terminate(pid, false)?;
            }
            if let Some(pid) = inner {
                crate::win_process::terminate(pid, false)?;
            }
        }
        if served {
            // Let both lives leave before sweeping hosts, so the
            // count below cannot race a keeper mid-handover.
            for _ in 0..30 {
                let keeper_gone = keeper.is_none_or(|p| !pid_running(p));
                let inner_gone = inner.is_none_or(|p| !pid_running(p));
                if keeper_gone && inner_gone {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        let mut hosts = 0usize;
        if let Ok(entries) = fs::read_dir(crate::live::sessions_dir(root)) {
            for entry in entries.flatten() {
                let Ok(hf) = crate::host::read_host_file(&entry.path()) else {
                    continue;
                };
                if !pid_running(hf.host_pid) {
                    continue;
                }
                hosts += 1;
                #[cfg(unix)]
                unsafe {
                    // The child's group first (the shell or agent under
                    // the pty), then the host — the order `close` uses.
                    libc::kill(-(hf.child_pid as libc::pid_t), libc::SIGTERM);
                    libc::kill(hf.host_pid as libc::pid_t, libc::SIGTERM);
                }
                #[cfg(windows)]
                {
                    crate::win_process::terminate(hf.child_pid, true)?;
                    crate::win_process::terminate(hf.host_pid, false)?;
                }
            }
        }
        Ok((served, hosts))
    }

    /// The app's resident holding this home right now, by pid — `None`
    /// when the resident is a kept `khor serve`, or there is none. What
    /// keeps a second resident from starting beside the app (`khor serve`,
    /// `khor-serve-up`, the installer): two endpoints on one key knock
    /// each other off the relay (`endpoint::bind`).
    pub fn app_resident(&self) -> Option<u32> {
        app_resident_pid(self.root())
    }

    /// The keeper can recognize an app serving a locally claimed store
    /// before constructing a node or taking the store initialization lock.
    pub fn app_resident_at(root: &std::path::Path) -> Option<u32> {
        let pid = app_resident_pid(root)?;
        let claim = fs::read_to_string(root.join(".khor/owner")).ok()?;
        let here = gethostname::gethostname().to_string_lossy().into_owned();
        crate::store_owner::Owner::parse(&claim)
            .is_mine(&here, crate::hardware::fingerprint().as_deref())
            .then_some(pid)
    }

    /// A running keeper recorded for this home.
    pub fn kept_resident(&self) -> Option<u32> {
        Self::kept_resident_at(self.root())
    }

    fn kept_resident_at(root: &std::path::Path) -> Option<u32> {
        fs::read_to_string(root.join(".khor").join("serve.pid"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .filter(|&p| p != std::process::id() && pid_running(p))
    }

    /// Release this home's recorded keeper and resident for App takeover.
    /// Durable session hosts retain their own leases and are not retired here.
    pub fn release_kept_resident(&self, expected: u32) -> Result<bool, String> {
        if self.kept_resident() != Some(expected) {
            return Ok(false);
        }
        #[cfg(unix)]
        if unsafe { libc::kill(expected as libc::pid_t, libc::SIGTERM) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        #[cfg(windows)]
        {
            let inner = self
                .endpoint_file()?
                .filter(|endpoint| !endpoint.app && endpoint.pid != std::process::id());
            crate::win_process::terminate(expected, false)?;
            if let Some(inner) = inner {
                crate::win_process::terminate(inner.pid, false)?;
            }
        }
        Ok(true)
    }

    /// Creates a one-time pairing ticket. Needs `khor serve` running —
    /// the ticket carries the live endpoint's addresses.
    ///
    /// The ticket is also **one-time in time**: see [`INVITE_WINDOW_MS`].
    /// Minting sweeps the expired ones first, which is the whole of the
    /// cleanup story — khor has no timer to hang a sweep on, and the one
    /// moment somebody is certainly thinking about invites is the moment
    /// they ask for one.
    pub fn invite(&self) -> Result<String, String> {
        // **Before the serve check**, because it is the more specific
        // truth: a paused machine's serve is running and answering
        // locally, so 「serve 没在跑」 would send somebody to start one
        // that is already there (docs/MORE.md 暂停).
        if self.paused() {
            return Err(msg::paired_while_paused().to_owned());
        }
        let file = self
            .endpoint_file()?
            .ok_or(msg::serve_not_running_for_invite())?;
        self.mint_invite(file.addrs, file.relays)
    }

    pub(crate) fn invite_from_endpoint(&self, ep: &iroh::Endpoint) -> Result<String, String> {
        if self.paused() {
            return Err(msg::paired_while_paused().to_owned());
        }
        self.mint_invite(endpoint::local_addrs(ep), self.published_relays(ep))
    }

    fn mint_invite(&self, direct: Vec<String>, relays: Vec<String>) -> Result<String, String> {
        let token = fresh_hex()?;
        let dir = self.root().join(".khor").join("invites");
        fs::create_dir_all(&dir).map_err(msg::cant_make_invites_dir)?;
        self.sweep_expired_invites(&dir);
        // The file **is** the mint instant. It used to be empty, and the
        // window is enforced from what is written here rather than from
        // anything in the ticket: one clock decides, and it is the
        // issuer's, so there is no skew between two machines to reason
        // about and nothing the holder of a ticket can edit.
        fs::write(self.invite_path(&token)?, crate::live::now_ms().to_string())
            .map_err(msg::cant_save_invite)?;
        Ticket {
            id: self.device_str().to_owned(),
            name: self.name().to_owned(),
            direct,
            relays,
            token,
        }
        .encode()
        .map_err(|e| e.to_string())
    }

    fn invite_path(&self, token: &str) -> Result<std::path::PathBuf, String> {
        // Only the one-way hash is stored beside the claim. The raw ticket
        // remains the credential on the first Start, never a journal field.
        let hash = crate::doc_transfer_state::pairing::token_hash(token).map_err(String::from)?;
        Ok(self
            .root()
            .join(".khor/invites")
            .join(khor_net::trust::id_hex(&hash)))
    }

    /// Whether a token file is still inside its window.
    ///
    /// **An unreadable mint instant is expired**, and that covers the
    /// only compatibility case there is: a ticket minted by a khor from
    /// before this rule wrote an empty file, and "I cannot tell when
    /// this was minted" has exactly one safe reading. The cost is that
    /// upgrading invalidates a ticket in flight, and the fix is to type
    /// `khor invite` again.
    fn invite_is_fresh(path: &std::path::Path) -> bool {
        let Ok(text) = fs::read_to_string(path) else {
            return false;
        };
        let Ok(minted) = text.trim().parse::<i64>() else {
            return false;
        };
        crate::live::now_ms().saturating_sub(minted) <= INVITE_WINDOW_MS
    }

    /// Deletes every ticket that can no longer be used.
    ///
    /// Best effort on purpose: a file that will not go away is a ticket
    /// that is already refused, so failing here costs a stale byte, not
    /// a door left open. Nothing is reported, because nobody asked about
    /// old tickets — they asked for a new one.
    fn sweep_expired_invites(&self, dir: &std::path::Path) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_file() && !Self::invite_is_fresh(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Accepts a ticket: dial the issuer, burn the token, merge its
    /// device table. When this returns, **both** tables know both
    /// machines — pairing has no direction (docs/NET.md). Routed through
    /// the resident serve when one holds the key.
    pub async fn pair(&self, ticket: &str) -> Result<String, String> {
        if let Some(name) = crate::NodeClient::new(self.root())
            .pair_on_resident(ticket)
            .await?
        {
            return Ok(name);
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        // A one-shot endpoint's addresses die with it — better none than
        // stale; the far side learns real ones through table sync.
        let outcome = self.pair_with(&ep, ticket, vec![]).await;
        // Close before returning on every path: a dropped-but-unclosed
        // endpoint leaves the far side's stream wait dangling until QUIC
        // times out.
        ep.close().await;
        outcome
    }

    /// The pairing itself, on an endpoint the caller owns and outlives.
    async fn pair_with(
        &self,
        ep: &iroh::Endpoint,
        ticket: &str,
        report_addrs: Vec<String>,
    ) -> Result<String, String> {
        let t = Ticket::decode(ticket).map_err(|e| e.to_string())?;
        // Own relays join the ticket's: the issuer may sit behind a relay
        // it did not think to advertise.
        let mut relays = t.relays.clone();
        relays.extend(self.published_relays(ep));
        // **Asked beside the dial, read only if it times out** (UX-8):
        // whether any relay answers here is what tells 「no road out of
        // this machine」 — no network, or no relay it can reach — from
        // 「the machine that issued the ticket is not answering」, and the
        // two are checked in different places. Beside, so the answer is in
        // by the time the dial gives up rather than three seconds after.
        let mut probe = Aborts(Some(tokio::spawn(crate::doctor::any_relay_answers(
            relays.clone(),
        ))));
        let dialled = crate::journal::BY
            .scope(
                crate::journal::By::Pair,
                self.dial_with(
                    ep,
                    &t.id,
                    &t.direct,
                    &relays,
                    ALPN,
                    DialWindow {
                        within: DIAL_TIMEOUT,
                        by: None,
                    },
                ),
            )
            .await;
        let conn = match dialled {
            Ok(conn) => conn,
            Err(DialFailure::TimedOut) => {
                let answer = probe.0.as_mut().expect("pairing probe is owned");
                return Err(if answer.await.unwrap_or(true) {
                    msg::inviter_unreachable_timeout().to_string()
                } else {
                    msg::no_relay_reached().to_string()
                });
            }
            Err(DialFailure::CallerExpired) => {
                return Err(msg::dial_timed_out().to_string());
            }
            Err(
                DialFailure::Refused(why) | DialFailure::Transport(why) | DialFailure::Asleep(why),
            ) => {
                return Err(msg::inviter_unreachable(why));
            }
        };
        // The dial has answered; no diagnostic task should outlive it while
        // the pairing exchange uses the connection it established.
        drop(probe);
        self.pair_over(&conn, &t, report_addrs).await
    }

    /// Takes **this** machine out of the network (docs/MORE.md 离开).
    ///
    /// # The other half of the refusal `forget` makes
    ///
    /// `Node::forget_device` refuses this machine by name, and its
    /// reason is that a machine which removed itself from the table
    /// would keep every row it holds while becoming a stranger to
    /// everybody else — 「not left the network, broken in a way with no
    /// word for it」. Leaving supplies the missing half: the table is
    /// emptied too, so what is left is a machine that is in no network,
    /// which is a state khor has a word for and can be undone by
    /// pairing.
    ///
    /// # Three steps, in this order
    ///
    /// 1. **Tell the network first**, with the same tombstone `forget`
    ///    writes and down the same road ([`DeviceDoc::set_gone`] has why
    ///    leaving must travel the way joining does). The bit goes onto
    ///    this machine's *own* row and is pushed while the connections
    ///    are still up — after step 3 there is nobody left to push to.
    /// 2. **Empty the table down to this machine** (`keep_only`), and
    ///    clear the tombstone off the row that stays: a machine is not
    ///    gone from its own table. The bit that was sent is the peers'
    ///    copy now, and it is the copy that matters.
    /// 3. **Drop what the others left here** — their cached session
    ///    reports, readings and watch lists, and their rows on the
    ///    workspace list. Sessions need no step of their own: every row
    ///    is derived through the device table, so they leave with it
    ///    (the same thing that happens to a forgotten machine's rows).
    ///    Workspaces do need one — those rows survive a machine leaving
    ///    the table on purpose, so that a row whose machine is gone can
    ///    still be taken off the list — so leaving takes them off.
    ///
    /// **This machine's own sessions, workspaces, identity and settings
    /// are untouched.** Leaving a network is not leaving khor.
    ///
    /// # It works with nobody reachable, and says so
    ///
    /// A machine that cannot dial anyone still leaves — the alternative
    /// is a network you can only leave with the network's permission.
    /// What it cannot do is make the others believe it, so the two
    /// endings are reported apart ([`Left`]) and said in two sentences,
    /// never folded into one: 「everybody knows」 and 「they will go on
    /// seeing you offline until somebody over there runs `khor forget`」
    /// are different situations with different things left to do.
    ///
    /// **The machine's own name is the confirmation**, checked here
    /// rather than on a screen — `lock::reset_identity`'s rule, for its
    /// reason: a flag on the verb and a dialog on the page would be two
    /// rules about one act, and the one that drifted would be the one
    /// nobody ran. Naming another machine is not a typo worth guessing
    /// at, it is somebody reaching for `khor forget`, so it is answered
    /// with that.
    pub async fn leave(&self, name_typed: &str) -> Result<Left, String> {
        let others = self.leave_begin(name_typed)?;
        let outcomes = self.sync_now().await.unwrap_or_default();
        self.leave_finish(others, outcomes)
    }

    pub(crate) fn leave_begin(&self, name_typed: &str) -> Result<Vec<DeviceInfo>, String> {
        // Resolved through the same door `forget` uses, so either name
        // works and an unknown one is refused with the table listed.
        let (_, home) = self.resolve(name_typed)?;
        let all = self.devices()?;
        if home != self.device() {
            // Named by what is on the glass, like every refusal that
            // lists machines (`Node::resolve`): the channel is not what
            // somebody would type next into `khor forget`.
            let shown = all
                .iter()
                .find(|d| d.id == home.hex())
                .map(|d| d.shown().to_owned())
                .unwrap_or_else(|| name_typed.trim().to_owned());
            return Err(msg::leave_names_another_machine(&shown));
        }
        let others: Vec<DeviceInfo> = all
            .into_iter()
            .filter(|d| d.id != self.device_str())
            .collect();
        if others.is_empty() {
            // Refused by name rather than answered with a cheerful
            // nothing: this machine is not in a network, and 「left」
            // would be a sentence about an act that did not happen.
            return Err(msg::leave_with_no_network().into());
        }

        // 1 — the tombstone, onto this machine's own row.
        {
            let _trust = self.root_mutation_guard()?;
            let loaded = self.devices_loaded()?;
            loaded.doc.set_gone(self.device_str(), true)?;
            let mut store = loaded.store;
            store.flush(&loaded.doc)?;
        }
        Ok(others)
    }

    pub(crate) fn leave_finish(
        &self,
        others: Vec<DeviceInfo>,
        outcomes: Vec<(String, Result<String, String>)>,
    ) -> Result<Left, String> {
        // The caller pushed while the table still existed. No reachable
        // endpoint has the same ending as nobody hearing the news.
        // **Walked over the table, not over the outcomes.** Every row
        // gets exactly one ending that way — a machine the sync never
        // visited at all was not told, which is an answer, while a
        // machine missing from this list would be a machine khor said
        // nothing about. And the names come out as `shown()`, one
        // spelling: `sync_peers` reports the channel, and on a
        // renamed machine that is a word nobody can see on any screen.
        let mut left = Left::default();
        for d in &others {
            let heard = outcomes
                .iter()
                .any(|(name, verdict)| name == &d.name && verdict.is_ok());
            if heard {
                left.told.push(d.shown().to_owned());
            } else {
                left.untold.push(d.shown().to_owned());
            }
        }

        // 2 — the table, down to this machine. The network's trust goes
        // with it (`Node::leave_trust`: a holder keeps the root, which is
        // the network's and not this machine's).
        {
            let _trust = self.root_mutation_guard()?;
            let loaded = self.devices_loaded()?;
            loaded.doc.keep_only(self.device_str())?;
            loaded.doc.set_gone(self.device_str(), false)?;
            self.leave_trust(&loaded.doc)?;
            let mut store = loaded.store;
            store.flush(&loaded.doc)?;
        }

        // 3 — what the others left on this disk. Best effort, each on
        // its own: a cache that will not go away is a stale byte nobody
        // paints (every reader of these walks the device table first),
        // and failing the leave over one would leave a machine half out
        // of a network it has already been said goodbye to.
        for dir in self.peer_caches() {
            let _ = fs::remove_dir_all(dir);
        }
        for ws in self.workspaces().unwrap_or_default() {
            if ws.device != self.device_str() {
                let _ = self.ws_rm(&ws.device, &ws.path);
            }
        }
        Ok(left)
    }

    pub(crate) fn diagnostic_links(&self) -> Vec<(String, khor_core::Link)> {
        if self.current_ears().is_some() {
            let links = self.links_now();
            last_links::keep(self.root(), &links);
            return links;
        }
        self.devices()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.id != self.device_str())
            .map(|d| {
                (
                    d.id,
                    khor_core::Link {
                        hop: khor_core::Hop::NoServe,
                        heard_ms: None,
                        rtt_ms: None,
                        relay: None,
                        down_ms: None,
                        last_rtt_ms: None,
                        since_ms: None,
                        last_hop: None,
                        via: None,
                    },
                )
            })
            .collect()
    }
    pub(crate) fn diagnostic_roads(&self) -> Option<Vec<(String, khor_core::RoadTally)>> {
        self.current_ears()
            .map(|_| crate::roads::tally(&self.roads))
    }
    pub(crate) fn diagnostic_wire_counts(&self) -> Option<khor_core::WireCounts> {
        self.current_ears().map(|_| self.wires.counts_now())
    }

    /// **Each machine's link as the resident holds it**: the road its
    /// wire is on and how long since it was last heard
    /// (`khor_core::Link`).
    ///
    /// **No fallback to a fresh endpoint, unlike every other verb here.**
    /// `sync_now` binds its own when no resident holds the key, because
    /// syncing from a new endpoint is still syncing. A *reading* taken
    /// from a new endpoint is not the same reading: it holds no wire, so
    /// every machine would come back not connected — a confident, wrong,
    /// and completely plausible answer. With no resident the answer is
    /// [`khor_core::Hop::NoServe`], which has a remedy in it.
    ///
    /// **A resident that does not answer in time keeps the last reading**
    /// (aged by the time since), rather than painting every row with a
    /// word for "the question failed" (audit/net.md F4: that was half of
    /// the owner's 「unknown」). Only with no reading at all does this
    /// say [`RoadsUnread::Unanswered`], and a face then draws no word.
    pub async fn links(&self) -> Result<Vec<(String, khor_core::Link)>, RoadsUnread> {
        match self.via_serve(ipc::Op::Hops).await {
            Some(Ok(ipc::Reply::Hops { by_device })) => {
                last_links::keep(self.root(), &by_device);
                Ok(by_device)
            }
            None => Ok(self
                .devices()
                .unwrap_or_default()
                .into_iter()
                .filter(|d| d.id != self.device_str())
                .map(|d| {
                    (
                        d.id,
                        khor_core::Link {
                            hop: khor_core::Hop::NoServe,
                            heard_ms: None,
                            rtt_ms: None,
                            relay: None,
                            down_ms: None,
                            last_rtt_ms: None,
                            since_ms: None,
                            last_hop: None,
                            via: None,
                        },
                    )
                })
                .collect()),
            Some(_) => last_links::recall(self.root()).ok_or(RoadsUnread::Unanswered),
        }
    }

    /// The resident's own answer to [`Self::links`]: every machine in the
    /// table but this one, read off the wires.
    pub(crate) fn links_now(&self) -> Vec<(String, khor_core::Link)> {
        self.links_of_devices(
            self.devices()
                .unwrap_or_default()
                .into_iter()
                .map(|device| device.id)
                .filter(|id| id != self.device_str()),
        )
    }

    pub(crate) fn links_of_devices(
        &self,
        devices: impl IntoIterator<Item = String>,
    ) -> Vec<(String, khor_core::Link)> {
        use std::sync::atomic::Ordering::Relaxed;
        devices
            .into_iter()
            .map(|id| {
                let r = self.wires.link(&id);
                let hop = match r.road {
                    Some(khor_net::path::PathKind::Direct) => {
                        self.wires.counts.read_direct.fetch_add(1, Relaxed);
                        khor_core::Hop::Direct
                    }
                    Some(khor_net::path::PathKind::Relay) => {
                        self.wires.counts.read_relay.fetch_add(1, Relaxed);
                        khor_core::Hop::Relay
                    }
                    Some(khor_net::path::PathKind::Carried) => self.carried_hop(&id),
                    _ => {
                        if r.down.is_some() {
                            self.wires.counts.read_down.fetch_add(1, Relaxed);
                        } else {
                            self.wires.counts.read_idle.fetch_add(1, Relaxed);
                        }
                        khor_core::Hop::Idle
                    }
                };
                // The road the last settled wire was on, live or gone: an
                // idle row says it (UX-48), dated by `since_ms`.
                let last_hop = r.last_road.and_then(|k| match k {
                    khor_net::path::PathKind::Direct => Some(khor_core::Hop::Direct),
                    khor_net::path::PathKind::Relay => Some(khor_core::Hop::Relay),
                    khor_net::path::PathKind::Carried => Some(self.carried_hop(&id)),
                    _ => None,
                });
                // The middle of a peer hop (round ROAD-3).
                let via = match id.parse().ok().and_then(|p| self.carry.last_carrier(&p)) {
                    Some(khor_net::carry::Carrier::Hop { via })
                        if hop == khor_core::Hop::Forwarded =>
                    {
                        Some(via.to_string())
                    }
                    _ => None,
                };
                let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
                // Whole milliseconds, never 0 for a wire that has one: a
                // loopback wire's 0.3 ms reads as 1 ms, not as nothing.
                let whole =
                    |t: Duration| (t.as_micros().div_ceil(1000)).min(u128::from(u32::MAX)) as u32;
                (
                    id,
                    khor_core::Link {
                        hop,
                        heard_ms: r.heard.map(ms),
                        rtt_ms: r.rtt.map(whole),
                        relay: r.relay,
                        down_ms: r.down.map(ms),
                        last_rtt_ms: r.last_rtt.map(whole),
                        since_ms: last_hop.and(r.since).map(ms),
                        last_hop,
                        via,
                    },
                )
            })
            .collect()
    }

    /// **This machine's connections, as the 网络 page shows them**
    /// (`khor_core::ConnectionsView`). Only the resident can answer — the
    /// wires and the home relay are its.
    pub async fn connections(&self) -> Result<khor_core::ConnectionsView, RoadsUnread> {
        crate::NodeClient::new(self.root()).connections().await
    }

    /// The resident's own answer to [`Self::connections`].
    async fn connections_now(&self, ep: &iroh::Endpoint) -> khor_core::ConnectionsView {
        use iroh::Watcher;
        let home = ep.home_relay_status().get().into_iter().next();
        let urls = self.relays().to_vec();
        let measured = join_all(
            urls.iter()
                .map(|u| async move { crate::doctor::relay_round_trip(u).await })
                .collect(),
        )
        .await;
        let relays = urls
            .into_iter()
            .zip(measured)
            .map(|(url, rtt_ms)| khor_core::RelayReading { url, rtt_ms })
            .collect();
        let links = self.links_now();
        let peers = links
            .into_iter()
            .map(|(id, link)| {
                let (rtt, failure, failed, unanswered) = self.wires.peer_view(&id);
                let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
                khor_core::PeerConnection {
                    id,
                    hop: link.hop,
                    heard_ms: link.heard_ms,
                    rtt_ms: rtt.filter(|r| !r.is_zero()).map(ms),
                    failure_ago_ms: failure.as_ref().map(|(_, ago)| ms(*ago)),
                    last_failure: failure.map(|(w, _)| w),
                    failed,
                    unanswered,
                }
            })
            .collect();
        khor_core::ConnectionsView {
            home_connected: home.as_ref().is_some_and(|h| h.is_connected()),
            home_error: home
                .as_ref()
                .and_then(|h| h.last_error())
                .map(|e| e.to_string()),
            home_relay: home.map(|h| h.url().to_string()),
            preferred_relay: self.preferred_relay(),
            relays,
            peers,
        }
    }

    /// **A round now, out of turn, at most once a [`SYNC_EVERY`]** (round
    /// NET-6): for a face arriving, a machine just paired, and a stranger
    /// knocking — the three moments the quiet pace would otherwise make
    /// somebody wait up to [`QUIET_PACE`] for what a round brings. The
    /// limit keeps a stranger who knocks on every beat from buying more
    /// than the pace a face gets. `force` dials the backed-off too (a
    /// face arriving); answers whether a round was started.
    pub(crate) fn nudge(&self, ep: &iroh::Endpoint, force: bool) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let now = crate::now_ms();
        let last = self.nudged.load(Relaxed);
        if now.saturating_sub(last) < SYNC_EVERY.as_millis() as u64
            || self
                .nudged
                .compare_exchange(last, now, Relaxed, Relaxed)
                .is_err()
        {
            return false;
        }
        let Some(n) = self.me() else { return false };
        let e = ep.clone();
        tokio::spawn(async move {
            n.wires.counts.pump_rounds.fetch_add(1, Relaxed);
            let _ = n.sync_peers(&e, force).await;
        });
        true
    }

    /// Whether a machine page's [`ipc::Op::Visit`] for `id` may start a
    /// round: at most one a [`SYNC_EVERY`] per machine, so a page flicked
    /// open and shut buys no more than the pump's own pace.
    fn visit_due(&self, id: &str) -> bool {
        let mut visited = self.visited.lock().unwrap_or_else(|p| p.into_inner());
        let now = std::time::Instant::now();
        visited.retain(|_, at| now.saturating_duration_since(*at) < SYNC_EVERY);
        if visited.contains_key(id) {
            return false;
        }
        visited.insert(id.to_owned(), now);
        true
    }

    /// The workspaces this machine keeps facts for, made the table's own
    /// (`crate::wsfacts`, round NET-8): the resident's tidy beat.
    pub(crate) fn reconcile_workspace_facts(&self) {
        let Some(keeper) = self
            .wsfacts
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        else {
            return;
        };
        let Ok(all) = self.workspaces() else { return };
        let mine: Vec<String> = all
            .into_iter()
            .filter(|w| w.device == self.device_str())
            .map(|w| w.path)
            .collect();
        keeper.reconcile(&mine);
    }

    /// One machine's workspace facts as this machine last knew them —
    /// its own resident's for this machine, the last round's for another
    /// (`crate::wsfacts`). Empty when there are none yet.
    pub fn workspace_facts_of(&self, device: &str) -> Vec<khor_core::WorkspaceFact> {
        crate::wsfacts::read(self.root(), device)
            .map(|k| k.facts)
            .unwrap_or_default()
    }

    /// **Whether a face is on screen** (`ipc::Op::FaceHere`): one said so
    /// within three of its beats.
    pub(crate) fn face_here(&self) -> bool {
        self.face_seen
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some_and(|at| at.elapsed() < ipc::FACE_BEAT * 3)
    }

    /// A face says it is on screen, or stopped being (`ipc::Op::FaceHere`).
    pub async fn face_is_here(&self, visible: bool) -> Result<(), RoadsUnread> {
        crate::NodeClient::new(self.root())
            .face_is_here(visible)
            .await
    }

    /// A machine's page was opened (`ipc::Op::Visit`).
    pub async fn visit(&self, machine: &str) -> Result<(), RoadsUnread> {
        crate::NodeClient::new(self.root()).visit(machine).await
    }

    /// Retires the resident's wires to `machine` (`ipc::Op::LetGo`).
    pub async fn let_go_of(&self, machine: &str) -> Result<khor_core::WireCounts, RoadsUnread> {
        match self
            .via_serve(ipc::Op::LetGo {
                machine: machine.to_owned(),
            })
            .await
        {
            Some(Ok(ipc::Reply::Wires { counts })) => Ok(counts),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// How the resident's wires have fared since it started
    /// (`khor_core::WireCounts`), for `khor doctor`. Only the resident
    /// can answer, for the reason [`Self::links`] gives.
    pub async fn wire_counts(&self) -> Result<khor_core::WireCounts, RoadsUnread> {
        match self.via_serve(ipc::Op::Wires).await {
            Some(Ok(ipc::Reply::Wires { counts })) => Ok(counts),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// How the resident's recent dials went, per far machine
    /// (`khor_core::RoadTally`). Machines it has not dialled since it
    /// started are absent — that is「no reading」, not「zero」.
    ///
    /// **Only the resident can answer**, for the reason [`Node::hops`]
    /// gives: a one-shot verb has dialled nothing. `Err` says which of
    /// the two silences it is, because only one has a remedy: no serve
    /// at all ([`RoadsUnread::NoServe`]), or a serve that did not
    /// understand the question — one older than this op, which decodes
    /// it as garbage and answers `Refused` — or did not answer in time
    /// ([`RoadsUnread::Unanswered`]).
    pub async fn road_tallies(&self) -> Result<Vec<(String, khor_core::RoadTally)>, RoadsUnread> {
        match self.via_serve(ipc::Op::Roads).await {
            Some(Ok(ipc::Reply::Roads { by_device })) => Ok(by_device),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// One sync visit to every known device, now. Returns per-device
    /// outcomes — "moved nothing" and "failed" wear different faces.
    /// Routed through the resident serve when one holds the key.
    pub async fn sync_now(&self) -> Result<Vec<(String, Result<String, String>)>, String> {
        if let Some(outcomes) = crate::NodeClient::new(self.root())
            .sync_now_on_resident()
            .await?
        {
            return Ok(outcomes);
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|e| e.to_string())?;
        let out = self.sync_peers(&ep, true).await;
        ep.close().await;
        Ok(out)
    }

    /// **One visit to every machine, in parallel, each on its own wire
    /// and budget.** A machine already in a round — started by the
    /// pump's last beat, or by somebody else's 同步 — is joined, not
    /// visited twice. A machine whose dials keep failing is left alone
    /// until its backoff is over (`crate::wires`: 5 s doubling to a
    /// minute) unless `force`, which is a person asking, a wake, or a
    /// return from the background.
    ///
    /// ⚠️ 墓碑 (2026-10-03, audit/net.md F8): the round used to visit the
    /// machines one after another, each dark one costing its full 10 s
    /// dial before the next was asked, under one gate an explicit sync
    /// queued behind — a phone in someone's pocket cost the desk ten
    /// seconds of every round.
    pub(crate) async fn sync_peers(
        &self,
        ep: &iroh::Endpoint,
        force: bool,
    ) -> Vec<(String, Result<String, String>)> {
        self.sync_peers_telling(ep, force, &[]).await
    }

    /// Read the resident's in-memory ownership and most recent sync reports.
    /// A running or failed peer has not supplied a usable backlog reading.
    pub fn runtime_activity(&self) -> RuntimeActivity {
        let mut sync = SyncActivity::default();
        for round in self.rounds.lock().unwrap().values() {
            match round.result.borrow().as_ref() {
                None => sync.running_peers += 1,
                Some(Err(_)) => sync.failed_peers += 1,
                Some(Ok(outcome)) => {
                    sync.reported_peers += 1;
                    sync.pending_documents += outcome.pending;
                    sync.apart_documents += outcome.apart;
                }
            }
        }
        RuntimeActivity {
            event_registrations: self.subscribers.lock().unwrap().len(),
            session_waiters: self.session_revision.receiver_count(),
            directory_leases: self.watches.lease_count(),
            sync,
            connections: self.wires.runtime_activity(),
        }
    }

    /// [`Self::sync_peers`], each machine's outcome also told to `each`
    /// the moment it lands (`Resuming::answered`).
    async fn sync_peers_telling(
        &self,
        ep: &iroh::Endpoint,
        force: bool,
        each: &[Answers],
    ) -> Vec<(String, Result<String, String>)> {
        // Backgrounded: a round already under way when the app went
        // stops here rather than redialling what the suspension let go.
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Vec::new();
        }
        let list: Vec<DeviceInfo> = self
            .devices_loaded()
            .map(|l| l.doc.all())
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.id != self.device_str())
            .collect();
        let visits = list
            .iter()
            .map(|d| async move {
                let out = (d.name.clone(), self.round_with(ep, d, force).await);
                for tx in each {
                    let _ = tx.send(out.clone());
                }
                out
            })
            .collect();
        join_all(visits).await
    }

    /// A round with one machine by id, now — backoff or not. Nothing for
    /// a key not in the table (a stranger pairing).
    async fn visit_now(&self, ep: &iroh::Endpoint, id: &str) {
        let Ok(loaded) = self.devices_loaded() else {
            return;
        };
        let Some(d) = loaded.doc.get(id) else { return };
        drop(loaded);
        let _ = self.round_with(ep, &d, true).await;
    }

    /// One machine's round: skipped with a reason, joined, or run.
    pub(crate) async fn round_with(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        force: bool,
    ) -> Result<String, String> {
        // The journal's word for who wanted the dials below.
        let by = if force {
            crate::journal::By::Forced
        } else {
            crate::journal::By::Pump
        };
        crate::journal::BY
            .scope(by, self.round_with_inner(ep, d, force))
            .await
    }

    async fn round_with_inner(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
        force: bool,
    ) -> Result<String, String> {
        if self.resting.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(msg::round_cancelled().into());
        }
        // A device that never reported a road (one-shot pairings) cannot
        // be dialed, only dial us — probing it burns a full DIAL_TIMEOUT
        // for nothing.
        if d.addrs.is_empty() {
            return Err(msg::no_roads_reported().into());
        }
        // Not on the roster (waiting, or revoked): nothing is pulled from
        // it or pushed to it. Its own requests are refused at the gate;
        // this is the same rule from the dialing side.
        if !self.standing_of(&d.id).admitted() {
            return Err(msg::peer_not_in_roster().into());
        }
        if !force && let Some(left) = self.wires.backing_off(&d.id) {
            return Err(msg::peer_backing_off(left.as_secs().max(1)));
        }
        // Its relay said it left: it will dial when it is back
        // (`wires::LEFT_ALONE_FOR`).
        if !force && self.wires.left_alone(&d.id) {
            return Err(msg::peer_left_its_relay().into());
        }
        let asked = std::time::Instant::now();
        loop {
            let joined = {
                let mut rounds = self.rounds.lock().unwrap_or_else(|p| p.into_inner());
                match rounds.get(&d.id) {
                    Some(round) if round.result.borrow().is_none() => {
                        Ok((round.began, round.result.clone()))
                    }
                    _ => {
                        let (tx, rx) = tokio::sync::watch::channel(None);
                        let last_document = rounds
                            .get(&d.id)
                            .and_then(|round| round.last_document.clone());
                        rounds.insert(
                            d.id.clone(),
                            RoundWatch {
                                began: std::time::Instant::now(),
                                result: rx,
                                last_document,
                            },
                        );
                        Err(RoundDone(Some(tx)))
                    }
                }
            };
            match joined {
                Ok((began, mut running)) => {
                    let out = loop {
                        if let Some(out) = running.borrow().clone() {
                            break out;
                        }
                        if running.changed().await.is_err() {
                            break Err(msg::round_cancelled().into());
                        }
                    };
                    // **A person's 同步 carries what changed before they
                    // asked.** A round that began earlier may have read
                    // the store before the change (a machine paired a
                    // moment ago), so its end is where theirs starts,
                    // not their answer. The pump joins as before.
                    if force && began < asked {
                        continue;
                    }
                    return out.map(|round| round.description);
                }
                Err(mut done) => {
                    let out = {
                        self.sync_device(ep, d).await.map(|summary| RoundOutcome {
                            pending: summary.pending.len(),
                            apart: summary.apart.len(),
                            description: summary.description(),
                        })
                    };
                    done.finish(out.clone());
                    return out.map(|round| round.description);
                }
            }
        }
    }

    async fn sync_device(
        &self,
        ep: &iroh::Endpoint,
        d: &DeviceInfo,
    ) -> Result<SyncSummary, String> {
        let store = std::sync::Arc::new(self.store_gate.clone().read_owned().await);
        let unreached = |e| match e {
            DialFailure::TimedOut | DialFailure::CallerExpired => msg::dial_timed_out().to_string(),
            DialFailure::Refused(why) | DialFailure::Transport(why) | DialFailure::Asleep(why) => {
                msg::cant_reach_plain(why)
            }
        };
        // **The round's opening question rides a redial's handshake**
        // (`Node::ask_early`): it is a reading, so after a wake or a
        // dropped wire the round's first answer comes a round trip sooner.
        let opening = self.opening(d, store.clone()).await?;
        let early = match self.ask_early(ep, d, &opening.request, None).await {
            Early::Answered(resp) => Some(resp),
            Early::Failed(e) => return Err(unreached(e)),
            Early::NotTaken => None,
        };
        let line = self
            .line_to(ep, d, wires::Proto::Main)
            .await
            .map_err(unreached)?;
        let mut answer = match early {
            Some(answer) => answer,
            None => self
                .exchange_on(&line, &opening.request)
                .await
                .map_err(Miss::words)?,
        };
        if matches!(&answer, Response::InventoryNotAdmitted { .. }) && self.vouch_to(&line, d).await
        {
            answer = self
                .exchange_on(&line, &opening.request)
                .await
                .map_err(Miss::words)?;
        }
        self.sync_what_changed(&line, d, opening, answer).await
    }

    /// **Vouches for this machine to one that refused a round's
    /// opening** ([`Request::Vouch`], round NET-10), and answers whether
    /// it was taken. A machine on this side's roster that refuses every
    /// request is most often one whose table lost its rows, and it cannot
    /// bring them back by itself (`Node::take_vouch` has the case).
    ///
    /// Only a typed admission failure triggers this repair. At most once
    /// per [`VOUCH_EVERY`] for each machine; revocation still cannot be bypassed.
    async fn vouch_to(&self, line: &Line, d: &DeviceInfo) -> bool {
        {
            let mut last = self.vouched.lock().unwrap_or_else(|p| p.into_inner());
            if last.get(&d.id).is_some_and(|t| t.elapsed() < VOUCH_EVERY) {
                return false;
            }
            last.insert(d.id.clone(), std::time::Instant::now());
        }
        let Some((name, addrs, roster)) = self.vouch_offer() else {
            return false;
        };
        self.vouch_over(line, name, addrs, roster).await.is_ok()
    }

    /// **A round by what changed** (round NET-3). One exchange first,
    /// [`Request::Versions`]: a digest of every document's version and
    /// of every reading this node holds of that machine. Then only the
    /// documents whose versions differ through the bounded fair pump, and the
    /// readings that changed came back in the answer itself. A quiet
    /// round is the one exchange.
    ///
    /// The shape is the one CouchDB (`_revs_diff`), Syncthing (index id
    /// and max sequence before an index update) and Automerge (heads
    /// before changes) share: say where you are, then send only the
    /// difference. Inventory digests describe the document itself; the
    /// transfer journal separately pins each published body/target until its
    /// authenticated completion and receipt acknowledgement survive restart.
    ///
    async fn sync_what_changed(
        &self,
        line: &Line,
        d: &DeviceInfo,
        opening: RoundOpening,
        answer: Response,
    ) -> Result<SyncSummary, String> {
        let (differ, changed) = versions_answer(answer)?;
        let mut differ = self
            .resolve_doc_inventory(line, &opening.request, differ)
            .await?;
        self.take_readings(line, d, &opening.kinds, changed).await;
        differ.extend(
            opening
                .failures
                .into_iter()
                .map(|(name, why)| (name, DocumentInventory::Failed { why })),
        );
        let order: std::collections::BTreeMap<_, _> = opening
            .names
            .iter()
            .enumerate()
            .map(|(index, name)| (name.as_str(), index))
            .collect();
        differ.sort_by_key(|(name, _)| order.get(name.as_str()).copied().unwrap_or(usize::MAX));
        let pending_result = self.pending_doc_transfers(&line.id).await;
        let (pending, pending_error) = match pending_result {
            Ok(names) => (names, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        for name in pending {
            if !differ.iter().any(|(selected, _)| selected == &name) {
                // Query this current document even when the digest is equal:
                // completion/receipt cleanup can outlive the last data reply.
                let asked = self.versions_request(
                    d,
                    &[],
                    vec![(name.clone(), serde_bytes::ByteBuf::new())],
                );
                let answer = self.exchange_on(line, &asked).await.map_err(Miss::words)?;
                differ.extend(versions_answer(answer)?.0);
            }
        }
        differ.sort_by_key(|(name, _)| order.get(name.as_str()).copied().unwrap_or(usize::MAX));
        let mut progress = self.transfer_documents(line, differ).await;
        if let Some(error) = pending_error {
            if error.kind == proto::DocTransferFailure::Busy {
                progress.pending.push("receipts".into());
            } else {
                progress.fail(error.why);
            }
        }
        // Readings can depend on documents that did advance, even in a partial round.
        if progress.moved > 0 {
            let refreshed = async {
                let again = self.versions_request(d, &opening.kinds, Vec::new());
                let answer = self.exchange_on(line, &again).await.map_err(Miss::words)?;
                let (_, changed) = versions_answer(answer)?;
                self.take_readings(line, d, &opening.kinds, changed).await;
                Ok::<(), String>(())
            }
            .await;
            if let Err(why) = refreshed {
                progress.fail(why);
            }
        }
        progress.finish()
    }

    /// A round's opening [`Request::Versions`] for `d`: every document's
    /// digest and every reading held, and the readings' kinds.
    async fn opening(
        &self,
        d: &DeviceInfo,
        round: std::sync::Arc<tokio::sync::OwnedRwLockReadGuard<()>>,
    ) -> Result<RoundOpening, String> {
        let opening = inventory::opening(
            self.doc_context().map_err(String::from)?,
            d.id.clone(),
            round,
        )
        .await?;
        let request = self.versions_request(d, &opening.kinds, opening.docs);
        Ok(RoundOpening {
            request,
            kinds: opening.kinds,
            names: opening.names,
            failures: opening.failures,
        })
    }

    /// A [`Request::Versions`]: these documents' digests and the digests
    /// of the readings held of `d`.
    fn versions_request(
        &self,
        d: &DeviceInfo,
        kinds: &[String],
        docs: Vec<(String, serde_bytes::ByteBuf)>,
    ) -> Request {
        let all = self.readings_held.lock().unwrap_or_else(|p| p.into_inner());
        let readings = kinds
            .iter()
            .map(|k| {
                let held = all.get(&(d.id.clone(), k.clone()));
                let digest = held.map(|h| h.digest.clone()).unwrap_or_default();
                // The day is asked as the minutes since the copy held.
                let asked = match held.map(|h| &h.answer) {
                    Some(Response::Days { day }) => match crate::day::Day::end_of_wire(day) {
                        Some(end) => format!("days@{end}"),
                        None => k.clone(),
                    },
                    _ => k.clone(),
                };
                (asked, serde_bytes::ByteBuf::from(digest))
            })
            .collect::<Vec<_>>();
        // **This asker takes the rows as a change** (round NET-6): an
        // answerer that knows the marker may send `SessionRowsSince`; one
        // that does not finds no request for it and skips it, answering
        // the rows whole as before.
        let mut readings = readings;
        if kinds.iter().any(|k| k == "sessions") {
            readings.push((ROWS_BY_CHANGE.to_owned(), serde_bytes::ByteBuf::new()));
        }
        Request::Versions { docs, readings }
    }

    /// The readings a [`Request::Versions`] answer carried, into the
    /// caches and the held set; every reading it did not name is the one
    /// already held, written again so its age is this round's.
    async fn take_readings(
        &self,
        line: &Line,
        d: &DeviceInfo,
        kinds: &[String],
        changed: Vec<(String, serde_bytes::ByteBuf)>,
    ) {
        let held: std::collections::HashMap<String, HeldReading> = {
            let all = self.readings_held.lock().unwrap_or_else(|p| p.into_inner());
            kinds
                .iter()
                .filter_map(|k| {
                    all.get(&(d.id.clone(), k.clone()))
                        .map(|h| (k.clone(), h.clone()))
                })
                .collect()
        };
        let mut fresh: std::collections::HashMap<String, Option<HeldReading>> = Default::default();
        for (asked, frame) in changed {
            let kind = asked.split('@').next().unwrap_or_default().to_owned();
            if frame.is_empty() {
                fresh.insert(kind, None);
                continue;
            }
            let reading = match proto::decode::<Response>(&frame) {
                Ok(Response::SessionRowsSince { order, rows, full }) => {
                    // Rebuilt from the copy held and checked against the
                    // whole answer's digest; asked whole when they differ.
                    let rebuilt = match held.get(&kind).map(|h| &h.answer) {
                        Some(Response::SessionRows { rows: was }) => {
                            rows_rebuilt(was, &order, rows)
                        }
                        _ => None,
                    }
                    .map(|rows| Response::SessionRows { rows })
                    .and_then(|answer| {
                        let digest = reading_digest(&proto::encode(&answer).ok()?);
                        (digest[..] == full[..]).then_some(HeldReading { digest, answer })
                    });
                    match rebuilt {
                        Some(reading) => Some(reading),
                        None => match self.exchange_on(line, &Request::Sessions).await {
                            Ok(answer @ Response::SessionRows { .. }) => {
                                proto::encode(&answer).ok().map(|frame| HeldReading {
                                    digest: reading_digest(&frame),
                                    answer,
                                })
                            }
                            _ => None,
                        },
                    }
                }
                Ok(Response::DaySince { since, full }) => {
                    // Rebuilt from the copy held, and checked against the
                    // whole answer's digest; asked whole when they differ.
                    let rebuilt = match held.get(&kind).map(|h| &h.answer) {
                        Some(Response::Days { day }) => crate::day::apply_since(day, &since),
                        _ => None,
                    }
                    .map(|day| Response::Days { day })
                    .and_then(|answer| {
                        let digest = reading_digest(&proto::encode(&answer).ok()?);
                        (digest[..] == full[..]).then_some(HeldReading { digest, answer })
                    });
                    match rebuilt {
                        Some(reading) => Some(reading),
                        None => match self.exchange_on(line, &Request::Days).await {
                            Ok(answer @ Response::Days { .. }) => {
                                proto::encode(&answer).ok().map(|frame| HeldReading {
                                    digest: reading_digest(&frame),
                                    answer,
                                })
                            }
                            _ => None,
                        },
                    }
                }
                Ok(Response::ReadingDeferred) => match reading_request(&asked) {
                    Some(request) => match self.exchange_on(line, &request).await {
                        Ok(answer) if !matches!(&answer, Response::Refused { .. }) => {
                            proto::encode(&answer).ok().map(|frame| HeldReading {
                                digest: reading_digest(&frame),
                                answer,
                            })
                        }
                        _ => None,
                    },
                    None => None,
                },
                Ok(answer) => Some(HeldReading {
                    digest: reading_digest(&frame),
                    answer,
                }),
                Err(_) => None,
            };
            fresh.insert(kind, reading);
        }
        for kind in kinds {
            let now = match fresh.remove(kind) {
                Some(now) => now,
                // Not named: unchanged, the one already held.
                None => held.get(kind).cloned(),
            };
            let key = (d.id.clone(), kind.clone());
            let mut all = self.readings_held.lock().unwrap_or_else(|p| p.into_inner());
            match now {
                Some(reading) => {
                    self.keep_reading(d, kind, &reading.answer);
                    all.insert(key, reading);
                }
                None => {
                    all.remove(&key);
                }
            }
        }
    }

    /// Store each reading in the cache for its own kind and freshness clock.
    fn keep_reading(&self, d: &DeviceInfo, kind: &str, answer: &Response) {
        match answer {
            Response::SessionRows { rows } => {
                let _ = self.cache_peer_rows(&d.id, &d.name, rows);
            }
            Response::Vitals { vitals } => {
                let _ = self.cache_peer_vitals(&d.id, vitals);
            }
            Response::Watched { rows } => {
                let _ = self.cache_peer_watched(&d.id, rows);
            }
            Response::Days { day } => {
                let _ = self.cache_peer_day(&d.id, day);
            }
            Response::Quotas { readings } => {
                let _ = self.cache_peer_quotas(&d.id, readings);
            }
            Response::Usage { usage } => {
                let _ = self.cache_peer_usage(&d.id, usage);
            }
            Response::WorkspaceFacts { facts } => {
                crate::wsfacts::write(self.root(), &d.id, facts);
            }
            Response::SatVitals { vitals, age_ms } => {
                if let Some(sat) = kind.strip_prefix("sat/") {
                    let _ = self.cache_peer_vitals_aged(sat, vitals, *age_ms);
                }
            }
            _ => {}
        }
    }

    /// [`Request::Versions`], answered: only what differs.
    async fn answer_versions(
        &self,
        remote: &str,
        docs: Vec<(String, serde_bytes::ByteBuf)>,
        readings: Vec<(String, serde_bytes::ByteBuf)>,
        ep: &iroh::Endpoint,
    ) -> Result<Response, String> {
        let differ = inventory::answer(self.doc_context().map_err(String::from)?, docs).await?;
        let by_change = readings.iter().any(|(k, _)| k == ROWS_BY_CHANGE);
        // **Each reading by its deadline, all at once** (fix/front): one
        // slow reading — a quota read waiting on a provider, the first
        // tally of a machine's transcripts — used to hold this whole
        // answer, so the asker's round waited on it past the opening's
        // own budget. One not ready by [`READING_BY`] is left out, which
        // the asker reads as unchanged and keeps the copy it holds
        // (`take_readings`); the work goes on where it runs, and the
        // next round has it.
        let answers = join_all(
            readings
                .into_iter()
                .filter_map(|(kind, held)| Some((reading_request(&kind)?, kind, held)))
                .map(|(req, kind, held)| async move {
                    let answer = tokio::time::timeout(
                        READING_BY,
                        Box::pin(self.dispatch(remote, req, ep, None)),
                    )
                    .await;
                    (kind, held, answer)
                })
                .collect(),
        )
        .await;
        let mut changed = Vec::new();
        for (kind, held, answer) in answers {
            let Ok(answer) = answer else {
                continue;
            };
            let frame = match &answer {
                Response::Refused { .. } => Vec::new(),
                answer => proto::encode(answer)?,
            };
            // The rows this asker will hold after this answer, and the
            // ones it held before if they were the last sent it.
            let rows_before = match &answer {
                Response::SessionRows { rows } if kind == "sessions" && !frame.is_empty() => {
                    let mut sent = self.rows_sent.lock().unwrap_or_else(|p| p.into_inner());
                    sent.insert(remote.to_owned(), (reading_digest(&frame), rows.clone()))
                        .filter(|(digest, _)| digest[..] == held[..])
                        .map(|(_, rows)| rows)
                }
                _ => None,
            };
            if !frame.is_empty() && reading_digest(&frame)[..] == held[..] {
                continue;
            }
            // **Only what changed**, to an asker that takes it and holds
            // the copy last sent it — and only when that is smaller.
            let since = match (&answer, rows_before) {
                (Response::SessionRows { rows }, Some(was)) if by_change => rows_since(&was, rows)
                    .and_then(|(order, rows)| {
                        proto::encode(&Response::SessionRowsSince {
                            order,
                            rows,
                            full: serde_bytes::ByteBuf::from(reading_digest(&frame)),
                        })
                        .ok()
                    })
                    .filter(|since| since.len() < frame.len()),
                _ => None,
            };
            let frame = since.unwrap_or(frame);
            // The day, as the minutes since the asker's copy, when it
            // holds one this record still overlaps (`crate::day::DaySince`).
            let frame = match (
                &answer,
                kind.strip_prefix("days@").and_then(|m| m.parse().ok()),
            ) {
                (Response::Days { day }, Some(held_end)) => {
                    match crate::day::Day::from_wire(day, crate::live::now_ms())
                        .and_then(|d| d.since(held_end))
                    {
                        Some(since) => proto::encode(&Response::DaySince {
                            since,
                            full: serde_bytes::ByteBuf::from(reading_digest(&frame)),
                        })?,
                        None => frame,
                    }
                }
                _ => frame,
            };
            let previous = changed.len();
            changed.push((kind.clone(), serde_bytes::ByteBuf::from(frame)));
            if proto::encode(&Response::Versions {
                docs: differ.clone(),
                readings: changed.clone(),
            })?
            .len()
                > MAX_FRAME
            {
                changed.truncate(previous);
                changed.push((kind, proto::encode(&Response::ReadingDeferred)?.into()));
                while proto::encode(&Response::Versions {
                    docs: differ.clone(),
                    readings: changed.clone(),
                })?
                .len()
                    > MAX_FRAME
                {
                    let Some(position) = changed.iter().position(|(_, frame)| frame.len() > 1024)
                    else {
                        return Err("inventory metadata exceeds the current frame budget".into());
                    };
                    changed[position].1 = proto::encode(&Response::ReadingDeferred)?.into();
                }
            }
        }
        Ok(Response::Versions {
            docs: differ,
            readings: changed,
        })
    }

    /// A pen retired while taking in what `peer` sent
    /// (`khor_sync::store::BlockStore::took_in`): one journal line.
    fn say_retired(&self, peer: &str, doc: &str, store: &khor_sync::store::BlockStore) {
        if let Some(name) = store.retired() {
            self.wires.note(
                Some(peer),
                crate::journal::What::PenRetired {
                    doc: doc.to_owned(),
                    name: format!("{name:016x}"),
                },
            );
        }
    }

    /// The khor-wide conversations worth syncing, by board name
    /// (`wide/<name>`): the broadcast always — every machine keeps it,
    /// written to or not — plus any already on disk.
    pub(crate) fn known_wide(&self) -> BTreeSet<String> {
        inventory::known_wide(self.root())
    }

    /// The pid of the resident `khor serve` holding this key, or `None`
    /// when nothing is.
    ///
    /// **Half an answer on purpose.** A live pid is not a serve that
    /// answers — the socket can be wedged while the process is alive —
    /// and `khor doctor` reports the two apart (`doctor::check_serve`).
    /// This side only says whether anything claims the key.
    pub fn serve_pid(&self) -> Option<u32> {
        self.endpoint_file().ok().flatten().map(|f| f.pid)
    }

    fn content_response_permit(
        &self,
    ) -> Result<crate::session_content::remote::ResponsePermit, String> {
        self.content_responses
            .clone()
            .try_acquire_owned()
            .map(std::sync::Arc::new)
            .map_err(|_| "too many buffered content responses".into())
    }

    /// Independent content reads never pass through session reach/attach.
    pub async fn content_read(
        &self,
        action: crate::session_content::remote::Action,
    ) -> Result<crate::session_content::remote::Reply, String> {
        use crate::session_content::requests;
        action.validate()?;
        if action.home() == self.device() {
            return self
                .content_read_here(requests::Reader::local(self.root()), action, None)
                .await;
        }
        if let Some(reply) = self
            .via_serve(ipc::Op::ContentRead {
                action: action.clone(),
            })
            .await
        {
            return match reply? {
                ipc::Reply::ContentRead { reply } => {
                    reply.validate_for(&action)?;
                    Ok(reply)
                }
                ipc::Reply::Refused { why } => Err(why),
                _ => Err("resident returned another content reply".into()),
            };
        }
        let ep = self
            .bind_client(self.secret_key().clone())
            .await
            .map_err(|error| error.to_string())?;
        let answer = self.content_read_with(&ep, action, None).await;
        ep.close().await;
        answer
    }

    async fn content_read_with(
        &self,
        ep: &iroh::Endpoint,
        action: crate::session_content::remote::Action,
        response: Option<crate::session_content::remote::ResponsePermit>,
    ) -> Result<crate::session_content::remote::Reply, String> {
        use crate::session_content::requests;
        action.validate()?;
        let home = action.home();
        if home == self.device() {
            return self
                .content_read_here(requests::Reader::local(self.root()), action, response)
                .await;
        }
        let device = self
            .devices()?
            .into_iter()
            .find(|device| device.id == home.hex())
            .ok_or("content home is no longer paired")?;
        let request = Request::ContentRead {
            action: action.clone(),
        };
        match self.ask_on(ep, &device, &request).await? {
            Response::ContentRead { reply } => {
                reply.validate_for(&action)?;
                Ok(reply)
            }
            Response::Refused { why } => Err(why),
            _ => Err("peer returned another content reply".into()),
        }
    }

    /// Run an embedded face's authenticated request on this resident.
    pub(crate) async fn content_read_resident(
        &self,
        action: crate::session_content::remote::Action,
    ) -> Result<crate::session_content::remote::Received, String> {
        use crate::session_content::{
            remote::{Action, Received},
            requests::Reader,
        };

        let permit = if matches!(action, Action::Window { .. } | Action::Record { .. }) {
            Some(self.content_response_permit()?)
        } else {
            None
        };
        let reply = self
            .run_resident_within(
                "ContentRead",
                ipc::DEADLINE_FAR,
                Box::pin(async {
                    if action.home() == self.device() {
                        self.content_read_here(Reader::local(self.root()), action, permit.clone())
                            .await
                    } else {
                        let ep = self.resident_endpoint()?;
                        self.content_read_with(&ep, action, permit.clone()).await
                    }
                }),
            )
            .await??;
        Ok(Received { reply, permit })
    }

    async fn content_read_here(
        &self,
        reader: crate::session_content::requests::Reader,
        action: crate::session_content::remote::Action,
        response: Option<crate::session_content::remote::ResponsePermit>,
    ) -> Result<crate::session_content::remote::Reply, String> {
        use crate::session_content::remote::{self, Action};
        action.validate()?;
        let (root, home) = (self.root().to_path_buf(), self.device());
        let active = remote::admit_here(home, &reader, &action)?;
        if matches!(action, Action::Begin { .. } | Action::Cancel { .. }) {
            return remote::execute_here(&root, home, reader, action, active, None);
        }
        let resident = matches!(action, Action::Resolve { .. })
            .then(|| self.me())
            .flatten();
        // Claim and move into the worker before yielding: cancellation of this await
        // cannot release capacity while its blocking worker is still running.
        let (reply, _response) = tokio::task::spawn_blocking(move || {
            let reply =
                remote::execute_here(&root, home, reader, action, active, resident.as_deref())?;
            // Payload precedes owner in the output, including an abandoned await.
            Ok::<_, String>((reply, response))
        })
        .await
        .map_err(|error| format!("content read worker failed: {error}"))??;
        Ok(reply)
    }

    /// None when there is no resident. The inner value is absent for
    /// residents started with legacy settings.
    pub fn resident_network_revision(&self) -> Result<Option<Option<String>>, String> {
        Ok(self.endpoint_file()?.map(|file| file.network_revision))
    }

    fn endpoint_file(&self) -> Result<Option<EndpointFile>, String> {
        endpoint_file_at(self.root())
    }
}

fn endpoint_file_at(root: &std::path::Path) -> Result<Option<EndpointFile>, String> {
    let path = root.join(".khor").join("endpoint.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(msg::cant_read(path.display(), error)),
    };
    let file: EndpointFile = serde_json::from_str(&text).map_err(msg::endpoint_file_garbled)?;
    Ok(pid_alive(file.pid).then_some(file))
}

type EndpointSnapshot = tokio::sync::OnceCell<Option<EndpointFile>>;
type EndpointReads = std::sync::Mutex<
    std::collections::HashMap<std::path::PathBuf, std::sync::Weak<EndpointSnapshot>>,
>;

fn endpoint_reads() -> &'static EndpointReads {
    static READS: std::sync::OnceLock<EndpointReads> = std::sync::OnceLock::new();
    READS.get_or_init(Default::default)
}

async fn endpoint_file_async(root: &std::path::Path) -> Result<Option<EndpointFile>, String> {
    // Concurrent callers of the same publication share only its in-progress
    // physical read. A completed snapshot is never a cache for the next call.
    let by = crate::deadline::earlier(Some(tokio::time::Instant::now() + ipc::DEADLINE_LOCAL));
    let snapshot = {
        let mut pending = endpoint_reads()
            .lock()
            .map_err(|_| "local resident metadata snapshot registry poisoned")?;
        pending.retain(|_, read| read.upgrade().is_some_and(|read| !read.initialized()));
        if let Some(read) = pending.get(root).and_then(std::sync::Weak::upgrade) {
            read
        } else {
            // Match the original single physical read plus eight waiters.
            if pending.len() >= crate::local_metadata::PENDING_READS + 1 {
                return Err("too many pending local resident metadata reads".into());
            }
            let read = std::sync::Arc::new(EndpointSnapshot::new());
            pending.insert(root.to_owned(), std::sync::Arc::downgrade(&read));
            read
        }
    };
    let root = root.to_owned();
    // Each waiter keeps its own deadline. If an initializer is cancelled or
    // expires, another waiter can initialize under its own remaining budget;
    // local_metadata still owns any physical I/O that has already started.
    crate::deadline::wait(
        by,
        snapshot.get_or_try_init(|| {
            crate::local_metadata::read_until(by, move || endpoint_file_at(&root))
        }),
    )
    .await
    .map_err(|_| crate::local_metadata::timed_out())?
    .cloned()
}

#[cfg(all(test, target_os = "linux"))]
#[path = "endpoint_metadata_tests.rs"]
mod endpoint_metadata_tests;

pub(crate) async fn update_on_resident(
    root: &std::path::Path,
    operation: ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let Some(file) = endpoint_file_async(root).await? else {
            return Ok(None);
        };
        // Updates already have a typed legacy operation. Fix this owner for
        // the request and never replay an uncertain installation elsewhere.
        return ipc::call_target_async(file.ipc(), operation, || async { None })
            .await
            .map(Some);
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, operation);
        Ok(None)
    }
}

fn app_resident_pid(root: &std::path::Path) -> Option<u32> {
    endpoint_file_at(root)
        .ok()
        .flatten()
        .filter(|file| file.app && pid_running(file.pid))
        .map(|file| file.pid)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub(crate) fn desktop_resident_registered_at(root: &std::path::Path) -> Result<bool, String> {
    Ok(endpoint_file_at(root)?.is_some() || Node::kept_resident_at(root).is_some())
}

pub(crate) fn resident_pid_at(root: &std::path::Path) -> Option<u32> {
    endpoint_file_at(root)
        .ok()
        .flatten()
        .filter(|file| pid_running(file.pid))
        .map(|file| file.pid)
}

/// A supervised child is ready only after its authenticated request loop answers.
/// The published legacy operation also works when restoring an older inline node.
#[cfg(any(windows, test))]
pub(crate) async fn resident_ready_at(
    root: &std::path::Path,
    child: u32,
    budget: std::time::Duration,
) -> bool {
    let probe = async {
        let Ok(Some(selected)) = endpoint_file_async(root).await else {
            return false;
        };
        if selected.pid != child
            || selected.app
            || selected.ipc_port == 0
            || selected.ipc_cookie.is_empty()
        {
            return false;
        }
        // Fix this exact publication. A refused connection or lost reply never
        // authorizes a refresh onto another node while startup is being decided.
        if !matches!(
            ipc::call_target_async(selected.ipc(), ipc::Op::Hops, || async { None }).await,
            Ok(ipc::Reply::Hops { .. })
        ) {
            return false;
        }
        let Ok(Some(current)) = endpoint_file_async(root).await else {
            return false;
        };
        current.pid == selected.pid
            && current.id == selected.id
            && current.ipc_port == selected.ipc_port
            && current.ipc_cookie == selected.ipc_cookie
            && !current.app
    };
    tokio::time::timeout(budget, probe).await.unwrap_or(false)
}

#[cfg(test)]
#[path = "link/resident_readiness_tests.rs"]
mod resident_readiness_tests;

/// Read the resident's machine-local Web receipt without constructing a node.
pub fn web_endpoint_at(root: &std::path::Path) -> Result<Option<crate::face::WebEndpoint>, String> {
    let Some(file) = endpoint_file_at(root)? else {
        return Ok(None);
    };
    let mut ips = Vec::new();
    for address in file.addrs {
        if let Ok(sock) = address.parse::<std::net::SocketAddr>()
            && !ips.contains(&sock.ip())
        {
            ips.push(sock.ip());
        }
    }
    Ok(Some(crate::face::WebEndpoint {
        status: file.web,
        ips,
    }))
}

pub(crate) fn resident_supports_file_reads(root: &std::path::Path) -> Result<bool, String> {
    Ok(endpoint_file_at(root)?.is_some_and(|file| file.face_read_version >= ipc::FACE_READ_FILES))
}

pub(crate) async fn resident_resolves_recovery_hints(
    root: &std::path::Path,
) -> Result<bool, String> {
    Ok(endpoint_file_async(root)
        .await?
        .is_some_and(|file| file.face_read_version >= ipc::FACE_READ_RECOVERY_HINT))
}

pub(crate) async fn resident_supports_file_reads_async(
    root: &std::path::Path,
) -> Result<bool, String> {
    Ok(endpoint_file_async(root)
        .await?
        .is_some_and(|file| file.face_read_version >= ipc::FACE_READ_FILES))
}

pub(crate) async fn save_on_resident(
    root: &std::path::Path,
    save: crate::files::SaveRequest,
    bytes: &[u8],
) -> Result<Option<ipc::Reply>, crate::files::SaveError> {
    use crate::files::SaveError;
    let supported =
        |file: &EndpointFile| file.file_save_stream && file.ipc_max_version >= ipc::lease::VERSION;
    let Some(file) = endpoint_file_async(root).await?.filter(supported) else {
        return Ok(None);
    };
    if file.ipc_port == 0 {
        return Err(SaveError::Refused(msg::serve_no_handoff_port(file.pid)));
    }
    let reply = ipc::send_file_save_async(file.ipc(), save, bytes, || async move {
        endpoint_file_async(root)
            .await
            .ok()
            .flatten()
            .filter(supported)
            .map(|next| next.ipc())
    })
    .await
    .map_err(|e| SaveError::Unconfirmed(msg::serve_handoff_failed(file.pid, e)))?;
    Ok(Some(reply))
}

/// This transport requires only the previously published local endpoint.
pub(crate) async fn via_serve_at(
    root: &std::path::Path,
    op: ipc::Op,
) -> Option<Result<ipc::Reply, String>> {
    let f = match endpoint_file_async(root).await {
        Ok(Some(f)) => f,
        Ok(None) => return None,
        // Failure to read the local owner's record never authorizes a
        // second endpoint or a replay through a freshly opened node.
        Err(why) => return Some(Err(why)),
    };
    if f.ipc_port == 0 {
        return Some(Err(msg::serve_no_handoff_port(f.pid)));
    }
    Some(
        ipc::call_target_async(f.ipc(), op, || async move {
            let latest = endpoint_file_async(root).await.ok().flatten()?;
            Some(latest.ipc())
        })
        .await
        .map_err(|e| msg::serve_handoff_failed(f.pid, e)),
    )
}

/// A window selects its local endpoint once, before classifying a machine row.
pub(crate) struct MachineCardTarget(EndpointFile);

#[path = "link_attachment.rs"]
mod attachment;
pub use attachment::Target as AttachmentTarget;

/// Selected once for one desktop SSH job and every subsequent progress read.
pub struct DesktopJoinTarget {
    root: std::path::PathBuf,
    file: EndpointFile,
}
impl DesktopJoinTarget {
    pub async fn published(root: &std::path::Path) -> Result<Self, String> {
        let file = endpoint_file_async(root)
            .await?
            .ok_or_else(msg::app_node_stopped)?;
        if !file.face_join {
            return Err("The resident does not support desktop SSH jobs".into());
        }
        if file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(file.pid));
        }
        Ok(Self {
            root: root.to_owned(),
            file,
        })
    }
    pub async fn send(
        &self,
        request: crate::face_join::Request,
    ) -> Result<crate::face_join::Reply, String> {
        let selected = &self.file;
        let same = |file: &EndpointFile| {
            file.face_join
                && file.id == selected.id
                && file.pid == selected.pid
                && file.ipc_cookie == selected.ipc_cookie
        };
        // Never move a job (including a read) to another node generation.
        let current = endpoint_file_async(&self.root)
            .await?
            .ok_or_else(msg::app_node_stopped)?;
        if !same(&current) {
            return Err(msg::app_node_stopped().into());
        }
        let root = self.root.as_path();
        let compatible = &same;
        let reply = ipc::call_target_async(
            self.file.ipc(),
            ipc::Op::FaceJoin { request },
            || async move {
                endpoint_file_async(root)
                    .await
                    .ok()
                    .flatten()
                    .filter(compatible)
                    .map(|file| file.ipc())
            },
        )
        .await
        .map_err(|error| msg::serve_handoff_failed(self.file.pid, error))?;
        match reply {
            ipc::Reply::FaceJoin { value } => Ok(value),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }
}

pub(crate) async fn desktop_join_published(
    root: &std::path::Path,
    request: crate::face_join::Request,
) -> Result<crate::face_join::Reply, String> {
    DesktopJoinTarget::published(root)
        .await?
        .send(request)
        .await
}

pub(crate) async fn migrate_place_pins_on_resident(root: &std::path::Path) -> Result<bool, String> {
    let Some(file) = endpoint_file_async(root)
        .await?
        .filter(|f| f.face_place_pins_migrate)
    else {
        return Ok(false);
    };
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    let same = |next: &EndpointFile| {
        next.face_place_pins_migrate
            && next.id == file.id
            && next.pid == file.pid
            && next.ipc_cookie == file.ipc_cookie
    };
    let compatible = &same;
    let reply = ipc::call_target_async(file.ipc(), ipc::Op::FacePlacePinsMigrate, || async move {
        endpoint_file_async(root)
            .await
            .ok()
            .flatten()
            .filter(compatible)
            .map(|f| f.ipc())
    })
    .await
    .map_err(|error| msg::serve_handoff_failed(file.pid, error))?;
    match reply {
        ipc::Reply::FacePlacePinsMigrationStarted => Ok(true),
        ipc::Reply::Refused { why } => Err(why),
        other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
    }
}

impl MachineCardTarget {
    pub(crate) async fn published(root: &std::path::Path) -> Result<Self, String> {
        let file = endpoint_file_async(root)
            .await?
            .ok_or_else(msg::app_node_stopped)?;
        if file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(file.pid));
        }
        Ok(Self(file))
    }

    pub(crate) fn local_channel(&self) -> Option<&str> {
        self.0.local_terminal_channel.as_deref()
    }

    /// An old endpoint file can outlive its process. Require the selected
    /// owner's authenticated, read-only response before any local fallback.
    pub(crate) async fn confirm_legacy_owner(&self) -> Result<(), String> {
        let reply = ipc::call_target_async(self.0.ipc(), ipc::Op::Hops, || async { None })
            .await
            .map_err(|why| msg::serve_handoff_failed(self.0.pid, why))?;
        match reply {
            ipc::Reply::Hops { .. } => Ok(()),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub(crate) async fn send(
        self,
        root: &std::path::Path,
        op: ipc::Op,
    ) -> Result<ipc::Reply, String> {
        let channel = self.0.local_terminal_channel.clone();
        let same_channel = |next: &EndpointFile| next.local_terminal_channel == channel;
        send_face_to(root, self.0, &same_channel, || op)
            .await
            .map_err(msg::session_open_unconfirmed)
    }
}

pub(crate) async fn face_read_on_resident(
    root: &std::path::Path,
    minimum_version: u8,
    op: ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_read_version >= minimum_version,
        || op,
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_edit_on_resident(
    root: &std::path::Path,
    make_edit: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_session_edits, make_edit).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_device_edit_on_resident(
    root: &std::path::Path,
    make_edit: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_device_edits, make_edit).await
}

pub(crate) async fn face_place_edit_on_resident(
    root: &std::path::Path,
    make_edit: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_place_edits, make_edit).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_account_edit_on_resident(
    root: &std::path::Path,
    make_edit: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    account_on_resident(root, |file| file.face_account_edits, make_edit).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_cli_account_edit_on_resident(
    root: &std::path::Path,
    make_edit: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    account_on_resident(
        root,
        |file| file.face_account_edits && file.face_cli_accounts,
        make_edit,
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_machine_log_on_resident(
    root: &std::path::Path,
    id: &str,
) -> Result<Option<ipc::Reply>, String> {
    fn supported(file: &EndpointFile) -> bool {
        file.face_machine_log_stream && file.ipc_max_version >= ipc::lease::VERSION
    }
    let path = root.to_owned();
    let Some(file) = crate::face_machine_log::metadata(move || endpoint_file_at(&path))
        .await?
        .filter(supported)
    else {
        return Ok(None);
    };
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    // Refused-connect refresh also owns actual disk work and inherits the
    // original absolute request deadline; it never blocks a Tokio worker.
    let path = root.to_owned();
    let reply = ipc::call_target_async(
        file.ipc(),
        ipc::Op::FaceMachineLog { id: id.to_owned() },
        || {
            let path = path.clone();
            async move {
                crate::face_machine_log::metadata(move || endpoint_file_at(&path))
                    .await
                    .ok()
                    .flatten()
                    .filter(supported)
                    .map(|file| file.ipc())
            }
        },
    )
    .await
    .map_err(|e| msg::serve_handoff_failed(file.pid, e))?;
    Ok(Some(reply))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_account_list_on_resident(
    root: &std::path::Path,
) -> Result<Option<ipc::Reply>, String> {
    account_on_resident(
        root,
        |file| file.face_cli_accounts,
        || ipc::Op::FaceAccountList,
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
async fn account_on_resident(
    root: &std::path::Path,
    supported: fn(&EndpointFile) -> bool,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    let path = root.to_owned();
    let Some(file) = crate::face_accounts::metadata(move || endpoint_file_at(&path))
        .await?
        .filter(supported)
    else {
        return Ok(None);
    };
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    let reply = ipc::call_target_async(file.ipc(), operation(), || {
        let path = root.to_owned();
        async move {
            crate::face_accounts::metadata(move || endpoint_file_at(&path))
                .await
                .ok()
                .flatten()
                .filter(supported)
                .map(|f| f.ipc())
        }
    })
    .await
    .map_err(|e| msg::serve_handoff_failed(file.pid, e))?;
    Ok(Some(reply))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_quota_on_resident(
    root: &std::path::Path,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_quota, || ipc::Op::FaceQuotaBoard).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_trust_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_trust, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn journal_report_on_resident(
    root: &std::path::Path,
    minutes: u64,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_journal_report,
        || ipc::Op::FaceJournalReport { minutes },
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_network_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_network, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_import_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_imports, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_drafts_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_session_drafts, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_terminal_on_resident(
    root: &std::path::Path,
    id: crate::SessionId,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_terminal_route,
        || ipc::Op::FaceTerminalRoute { id },
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_chat_on_resident(
    root: &std::path::Path,
    id: crate::SessionId,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_chat_route,
        || ipc::Op::FaceChatRoute { id },
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_control_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_session_control, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_agent_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_agent_open, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_acp_context_on_resident(
    root: &std::path::Path,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(root, |file| file.face_acp_context_open, operation).await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) struct DoctorTarget {
    root: std::path::PathBuf,
    file: EndpointFile,
}
#[cfg(not(any(target_os = "ios", target_os = "android")))]
impl DoctorTarget {
    pub(crate) fn hosts(&self) -> bool {
        self.file.doctor_hosts
    }
    pub(crate) async fn send(&self, operation: ipc::Op) -> Result<ipc::Reply, String> {
        let hosts = self.file.doctor_hosts;
        ipc::call_target_async(self.file.ipc(), operation, || {
            let root = self.root.clone();
            async move {
                crate::doctor::metadata(move || endpoint_file_at(&root))
                    .await
                    .ok()
                    .flatten()
                    .filter(|file| file.face_doctor && file.doctor_hosts == hosts)
                    .map(|file| file.ipc())
            }
        })
        .await
        .map_err(|e| msg::serve_handoff_failed(self.file.pid, e))
    }
}
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn doctor_target(root: &std::path::Path) -> Result<Option<DoctorTarget>, String> {
    let root = root.to_owned();
    crate::doctor::metadata(move || {
        let Some(file) = endpoint_file_at(&root)?.filter(|file| file.face_doctor) else {
            return Ok(None);
        };
        if file.ipc_port == 0 {
            return Err(msg::serve_no_handoff_port(file.pid));
        }
        Ok(Some(DoctorTarget { root, file }))
    })
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_agent_view_on_resident(
    root: &std::path::Path,
    required: bool,
    make: impl FnOnce() -> crate::face_agent::Request,
    exchange_error: impl FnOnce(String) -> String,
) -> Result<Option<ipc::Reply>, String> {
    fn supported(file: &EndpointFile) -> bool {
        file.face_agent_view && file.ipc_max_version >= ipc::lease::VERSION
    }
    let Some(file) = endpoint_file_async(root).await? else {
        if required {
            return Err(msg::app_node_stopped().into());
        }
        return Ok(None);
    };
    if !supported(&file) {
        return Ok(None);
    }
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    send_face_to(root, file, &supported, || ipc::Op::FaceAgent {
        request: make(),
    })
    .await
    .map(Some)
    .map_err(exchange_error)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) fn takeover_target(
    root: &std::path::Path,
    required: bool,
) -> Result<Option<ipc::Target>, String> {
    let Some(file) = endpoint_file_at(root)? else {
        return Ok(None);
    };
    if !file.face_takeover {
        return if required {
            Err(msg::serve_non_answer("takeover capability"))
        } else {
            Ok(None)
        };
    }
    if file.ipc_max_version < ipc::lease::VERSION {
        return Err(msg::serve_non_answer("takeover lease capability"));
    }
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    Ok(Some(file.ipc()))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) fn chat_files_target(root: &std::path::Path) -> Result<Option<ipc::Target>, String> {
    let Some(file) = endpoint_file_at(root)?
        .filter(|file| file.face_chat_files && file.ipc_max_version >= ipc::lease::VERSION)
    else {
        return Ok(None);
    };
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    Ok(Some(file.ipc()))
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_agent_registry_on_resident(
    root: &std::path::Path,
    request: crate::face_agent_registry::Request,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_agent_registry && file.ipc_max_version >= ipc::lease::VERSION,
        || ipc::Op::FaceAgentRegistry { request },
    )
    .await
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) async fn face_places_on_resident(
    root: &std::path::Path,
    request: crate::face_places::Request,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_places_stream && file.ipc_max_version >= ipc::lease::VERSION,
        || ipc::Op::FacePlacesRead { request },
    )
    .await
}

/// `None` means the operation was never sent. A failed exchange returns an
/// error, so clients cannot turn a lost write acknowledgment into a replay.
pub(crate) async fn reset_identity_on_resident(
    root: &std::path::Path,
    typed: &str,
) -> Result<Option<()>, String> {
    let Some(file) = endpoint_file_async(root).await? else {
        return Ok(None);
    };
    if !file.face_identity_reset || file.ipc_max_version < ipc::lease::VERSION {
        return Err(msg::serve_non_answer("identity reset capability"));
    }
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    // Do not refresh or replay a lifecycle control against a successor.
    match ipc::call_target(
        file.ipc(),
        ipc::Op::FaceIdentityReset {
            name: typed.to_owned(),
        },
        || None,
    )
    .await?
    {
        ipc::Reply::FaceIdentityReset => Ok(Some(())),
        ipc::Reply::Refused { why } => Err(why),
        other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
    }
}

// A packaged External read requires its selected root's publication. This
// task-local follows the caller future across await points, without imposing
// that requirement on explicit-root APIs or on unrelated roots.
tokio::task_local! {
    static PUBLISHED_FACE_OWNER_ROOT: std::path::PathBuf;
}

pub(crate) async fn with_published_face_owner<T>(
    root: &std::path::Path,
    work: impl std::future::Future<Output = T>,
) -> T {
    PUBLISHED_FACE_OWNER_ROOT.scope(root.to_owned(), work).await
}

async fn face_on_resident(
    root: &std::path::Path,
    supported: impl Fn(&EndpointFile) -> bool,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<Option<ipc::Reply>, String> {
    let Some(file) = endpoint_file_async(root).await? else {
        if PUBLISHED_FACE_OWNER_ROOT
            .try_with(|selected| selected.as_path() == root)
            .unwrap_or(false)
        {
            return Err(msg::app_node_stopped().into());
        }
        return Ok(None);
    };
    if !supported(&file) {
        return Ok(None);
    }
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    send_face_to(root, file, &supported, operation)
        .await
        .map(Some)
}

pub(crate) async fn face_terminal_action_on_resident(
    root: &std::path::Path,
    action: crate::face_terminal::Action,
) -> Result<Option<ipc::Reply>, String> {
    face_on_resident(
        root,
        |file| file.face_terminal_actions,
        || ipc::Op::FaceTerminalAction { action },
    )
    .await
}

/// The compatibility path is available only after the selected old owner has
/// answered an authenticated read. Keep its identity across a slow constructor.
pub(crate) struct LegacyTerminalOwner(EndpointFile);

pub(crate) async fn legacy_terminal_owner(
    root: &std::path::Path,
) -> Result<LegacyTerminalOwner, String> {
    let target = MachineCardTarget::published(root).await?;
    if target.0.face_terminal_actions {
        return Err("Terminal owner changed; retry the operation".into());
    }
    target.confirm_legacy_owner().await?;
    Ok(LegacyTerminalOwner(target.0))
}

impl LegacyTerminalOwner {
    pub(crate) async fn check(&self, root: &std::path::Path) -> Result<(), String> {
        let current = endpoint_file_async(root)
            .await?
            .ok_or_else(msg::app_node_stopped)?;
        if current.pid != self.0.pid
            || current.ipc_port != self.0.ipc_port
            || current.ipc_cookie != self.0.ipc_cookie
            || current.ipc_max_version != self.0.ipc_max_version
            || current.face_terminal_actions
        {
            return Err("Terminal owner changed; retry the operation".into());
        }
        Ok(())
    }
}

/// A packaged foreground never promotes an absent or incapable publication
/// into a standalone Node. Refresh remains a pre-send connect operation only.
pub(crate) async fn published_face_request(
    root: &std::path::Path,
    request: crate::face_published::Request,
    seat: crate::face_published::CallSeat,
) -> Result<ipc::Reply, String> {
    let kind = request.kind()?;
    let file = endpoint_file_async(root)
        .await?
        .ok_or_else(khor_catalog::msg::app_node_stopped)?;
    if file.ipc_port == 0 {
        return Err(msg::serve_no_handoff_port(file.pid));
    }
    if file.face_published_version >= kind.minimum_version()
        && file.ipc_max_version >= ipc::lease::VERSION
    {
        let bytes = crate::face_published::encode(request, seat).await?;
        let operation = ipc::Op::FacePublished {
            kind,
            bytes: bytes.len() as u64,
        };
        return ipc::call_target_with_body(
            file.ipc(),
            operation,
            Some(&bytes),
            None,
            || async move {
                endpoint_file_async(root)
                    .await
                    .ok()
                    .flatten()
                    .filter(|next| {
                        next.face_published_version >= kind.minimum_version()
                            && next.ipc_max_version >= ipc::lease::VERSION
                    })
                    .map(|next| next.ipc())
            },
        )
        .await
        .map_err(|error| msg::serve_handoff_failed(file.pid, error));
    }
    // Keep current framed operations available to older owners that actually
    // advertise them. Never cold-open after missing support or a large reply.
    let supported = |file: &EndpointFile| match kind.name() {
        "FaceDevices" => file.face_read_version >= ipc::FACE_READ_DEVICES,
        "FaceSessions" => file.face_read_version >= ipc::FACE_READ_SESSIONS,
        "LoadOn" => file.face_read_version >= ipc::FACE_READ_LOAD,
        "FaceJournal" => file.face_read_version >= ipc::FACE_READ_JOURNAL,
        "FaceUsage" => file.face_read_version >= ipc::FACE_READ_USAGE,
        "FaceAgents" => file.face_read_version >= ipc::FACE_READ_AGENTS,
        "FaceChoices" => file.face_read_version >= ipc::FACE_READ_FACE_CHOICES,
        "FaceReachProbe" => file.face_read_version >= ipc::FACE_READ_REACH,
        "FaceFind" | "FaceDayStrips" => file.face_read_version >= ipc::FACE_READ_FIND_DAY,
        "FaceSessionDrafts" | "FaceSessionDraftEdit" => file.face_session_drafts,
        "FaceSessionEdit" => file.face_session_edits,
        "FaceDeviceEdit" => file.face_device_edits,
        "FaceAccountEdit" => file.face_account_edits,
        "FaceNetwork" => file.face_network,
        "FaceTrust" => file.face_trust,
        "Pair" | "SyncNow" => true,
        _ => false,
    };
    if !supported(&file) {
        return Err(msg::serve_non_answer(format_args!(
            "{} capability",
            kind.name()
        )));
    }
    let reply = send_face_to(root, file, &supported, || request.into_op()).await?;
    if matches!(reply, ipc::Reply::FaceReadTooLarge) {
        return Err(msg::serve_non_answer("streamed foreground replies"));
    }
    Ok(reply)
}

async fn send_face_to(
    root: &std::path::Path,
    file: EndpointFile,
    supported: &impl Fn(&EndpointFile) -> bool,
    operation: impl FnOnce() -> ipc::Op,
) -> Result<ipc::Reply, String> {
    ipc::call_target_async(file.ipc(), operation(), || async move {
        endpoint_file_async(root)
            .await
            .ok()
            .flatten()
            .filter(supported)
            .map(|latest| latest.ipc())
    })
    .await
    .map_err(|error| msg::serve_handoff_failed(file.pid, error))
}

pub(crate) async fn content_on_resident(
    root: &std::path::Path,
    action: crate::session_content::remote::Action,
) -> Result<crate::session_content::remote::Reply, String> {
    let file = endpoint_file_async(root)
        .await?
        .ok_or("content resident is not available")?;
    send_content(root, file, action).await
}

pub(crate) async fn content_resident_available(root: &std::path::Path) -> Result<bool, String> {
    Ok(endpoint_file_async(root).await?.is_some())
}

async fn send_content(
    root: &std::path::Path,
    file: EndpointFile,
    action: crate::session_content::remote::Action,
) -> Result<crate::session_content::remote::Reply, String> {
    action.validate()?;
    if file.ipc_port == 0 {
        return Err("content resident has no handoff port".into());
    }
    let reply = ipc::call_target_async(
        file.ipc(),
        ipc::Op::ContentRead {
            action: action.clone(),
        },
        || async move {
            let latest = endpoint_file_async(root).await.ok().flatten()?;
            Some(latest.ipc())
        },
    )
    .await?;
    match reply {
        ipc::Reply::ContentRead { reply } => {
            reply.validate_for(&action)?;
            Ok(reply)
        }
        ipc::Reply::Refused { why } => Err(why),
        _ => Err("resident returned another content reply".into()),
    }
}

/// 16 random bytes as hex — invite tokens, hand-off cookies, session
/// leaves, the web face's key.
///
/// Public because the last of those is minted outside this crate
/// (`khor_web`), and a capability that has to be guessed in 2^128 tries
/// is one fact: a second implementation of it somewhere else is a
/// second chance to get the width wrong. `LEAF_HEX` below has the
/// birthday arithmetic that settled 128.
pub fn fresh_hex() -> Result<String, String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(msg::no_entropy)?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// Hex digits in a session id khor mints for itself. 16 of them = **64
/// bits**.
///
/// # Why 64 and not the 8 digits this used to take
///
/// Session ids are the key of two network-wide tables that carry no
/// machine in the key (`khor_sync::seen`, `khor_sync::pins`), so the
/// whole scheme rests on ids being unique across the network, not just
/// on one machine. That module grades the four kinds of id, and this was
/// the one it graded weak.
///
/// The birthday bound: with `n` ids of `b` bits, a collision arrives with
/// probability about `n² / 2^(b+1)`.
///
/// - at the old **32 bits**: 10⁴ ids → ~1.2%, 10⁵ ids → effectively
///   certain. A few thousand `khor run`s across a handful of machines is
///   an ordinary year, so this was not a distant risk.
/// - at **64 bits**: 10⁶ ids → ~3·10⁻⁸. Far past anything this product
///   will mint.
///
/// 64 is chosen rather than merely sufficient because it is the width
/// `khor_sync::pins` already calls strong for `transfer/` ids, which ride
/// the loro peer id. Putting khor's own mint in the class that document
/// already blessed means the grading table has one answer instead of
/// three, and nobody has to re-derive whether "probably enough" still
/// holds.
///
/// # The typing cost, which is real and is not the deciding factor
///
/// `khor attach <session>` takes the id exactly, so this makes a
/// hand-typed id eight characters longer. Ids are read off `khor
/// sessions` and pasted, and the GUI never types one — and if hand-typing
/// ever becomes the path people actually take, the answer is resolving a
/// unique prefix, not a shorter id. A short id trades a permanent
/// correctness margin for a convenience that a lookup rule gives back for
/// free.
///
/// **Ids already minted are unaffected**: nothing parses or validates the
/// leaf's length, so an old 8-digit id keeps naming its session.
pub(crate) const LEAF_HEX: usize = 16;

/// A fresh session leaf — the part after `<kind>/`.
pub(crate) fn fresh_leaf() -> Result<String, String> {
    Ok(fresh_hex()?.chars().take(LEAF_HEX).collect())
}

/// Owner-only from the first byte: the hand-off cookie in endpoint.json
/// is a capability, and create-then-chmod would leave a readable window.
///
/// Public for the same reason as [`fresh_hex`] — the web face's key is
/// written outside this crate and must land with the same permissions
/// on the same machines, including the shared ones where 0600 is the
/// whole defence against the account next door.
pub fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let _ = fs::remove_file(path);
    let mut opts = fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .map_err(|e| msg::cant_write(path.display(), e))?;
    f.write_all(bytes).map_err(msg::cant_finish_write)
}

/// A machine's round in flight, for a second asker to wait on
/// (`Node::sync_peers`): when it began, and `None` while it runs, its
/// outcome once done.
pub(crate) struct RoundWatch {
    began: std::time::Instant,
    result: tokio::sync::watch::Receiver<Option<Result<RoundOutcome, String>>>,
    /// The last document actually attempted, retained across visits so a
    /// slow early document cannot take every new visit's entire deadline.
    /// Kept in the existing peer round entry, without another peer cache.
    last_document: Option<String>,
}

/// The running half of a round: says how it ended, and says
/// "interrupted" if the one running it stopped waiting first, so a
/// joiner never waits on a round nobody is running.
struct RoundDone(Option<tokio::sync::watch::Sender<Option<Result<RoundOutcome, String>>>>);

impl RoundDone {
    fn finish(&mut self, out: Result<RoundOutcome, String>) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(Some(out));
        }
    }
}

impl Drop for RoundDone {
    fn drop(&mut self) {
        self.finish(Err(msg::round_cancelled().into()));
    }
}

/// Every future to completion, polled together on the caller's task —
/// the visits of one round borrow the node, so they cannot be spawned.
pub(crate) async fn join_all<F: std::future::Future>(futs: Vec<F>) -> Vec<F::Output> {
    let mut futs: Vec<std::pin::Pin<Box<F>>> = futs.into_iter().map(Box::pin).collect();
    let mut out: Vec<Option<F::Output>> = futs.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (f, slot) in futs.iter_mut().zip(out.iter_mut()) {
            if slot.is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(v) => *slot = Some(v),
                    std::task::Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    out.into_iter().flatten().collect()
}

/// The last link reading each home's resident gave, and when — what
/// [`Node::links`] answers with when the resident does not answer in
/// time. Process-wide because the face opens a node per call.
mod last_links {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{LazyLock, Mutex};
    use std::time::Instant;

    type Reading = Vec<(String, khor_core::Link)>;

    static LAST: LazyLock<Mutex<HashMap<PathBuf, (Instant, Reading)>>> =
        LazyLock::new(Default::default);

    pub(super) fn keep(root: &Path, reading: &Reading) {
        if let Ok(mut last) = LAST.lock() {
            last.insert(root.to_path_buf(), (Instant::now(), reading.clone()));
        }
    }

    /// The last reading, its ages moved on by the time since it was
    /// taken: a machine heard 2 s before a reading kept 10 s ago was
    /// heard 12 s ago.
    pub(super) fn recall(root: &Path) -> Option<Reading> {
        let last = LAST.lock().ok()?;
        let (at, reading) = last.get(root)?;
        let since = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        Some(
            reading
                .iter()
                .map(|(id, l)| {
                    (
                        id.clone(),
                        khor_core::Link {
                            hop: l.hop,
                            heard_ms: l.heard_ms.map(|h| h.saturating_add(since)),
                            // A recalled reading's round trip is a number
                            // about a wire that may be gone: not repeated.
                            rtt_ms: None,
                            relay: None,
                            down_ms: l.down_ms.map(|d| d.saturating_add(since)),
                            last_rtt_ms: l.last_rtt_ms.or(l.rtt_ms),
                            since_ms: l.since_ms.map(|s| s.saturating_add(since)),
                            last_hop: l.last_hop,
                            via: l.via.clone(),
                        },
                    )
                })
                .collect(),
        )
    }
}

/// A held wire to one machine, as a caller holds it: the connection, and
/// who and what it is to ([`Node::line_to`]).
pub(crate) struct Line {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) proto: wires::Proto,
    pub(crate) conn: iroh::endpoint::Connection,
}

/// The isolated experiment's file connection. Pending slice futures borrow it,
/// so they are dropped before this closes on completion/error/cancellation.
struct TransferLine(Line);

#[derive(Debug)]
enum PreparationFailure {
    RetryCached(String),
    Stop(String),
}

impl Drop for TransferLine {
    fn drop(&mut self) {
        self.0.conn.close(0u32.into(), b"pull ended");
    }
}

/// What [`Node::ask_early`] came to.
enum Early {
    /// Answered inside the redial's handshake.
    Answered(Response),
    /// The redial itself failed: the far machine was not reached.
    Failed(DialFailure),
    /// Not tried, or tried without an answer: ask as usual.
    NotTaken,
}

/// Why one exchange produced no answer. Only Unreached permits a read
/// retry; independent liveness evidence also protects abandoned requests.
#[derive(Debug)]
pub(crate) enum Miss {
    /// The local operation's total budget ended. Independent liveness
    /// evidence may still retire a truly silent wire via RetireUnheard.
    CallerExpired,
    /// The wire is dead, or the far machine never acknowledged the
    /// request: nothing came back within [`wires::ACK_WITHIN`] of
    /// sending, or nothing for [`wires::SILENT_AFTER`] after that, or the
    /// connection closed under it.
    Unreached(String),
    /// The far machine is alive and acknowledged, and did not finish
    /// within the request's budget ([`Request::budget`]). The wire stays.
    Late(String),
    /// It answered, and the answer could not be read; or the request
    /// could not be written down at all.
    Garbled(String),
}

impl Miss {
    pub(crate) fn words(self) -> String {
        match self {
            Miss::CallerExpired => msg::dial_timed_out().to_string(),
            Miss::Unreached(w) | Miss::Late(w) | Miss::Garbled(w) => w,
        }
    }
}

/// How often an exchange looks at whether its wire has been heard.
const LIVENESS_BEAT: Duration = Duration::from_millis(250);
pub(crate) const RELAY_STREAM_STALL_AFTER: Duration = Duration::from_secs(2);

/// Measure the age of pending packets and ACK progress. The PTO counter
/// depends on when the loss timer fires while reverse traffic is still active.
pub(crate) fn relay_ack_stalled(
    stats: &iroh::endpoint::PathStats,
    now: std::time::Instant,
) -> bool {
    stats
        .unacked_since
        .is_some_and(|at| now.saturating_duration_since(at) >= stats.pto.saturating_mul(3))
        && stats
            .latest_rtt_received
            .is_none_or(|at| now.saturating_duration_since(at) >= RELAY_STREAM_STALL_AFTER)
}

/// Local receipt for one Doc attempt; no wire field or transport retry.
#[derive(Default)]
struct DocAttempt {
    started: bool,
    request_written: bool,
    response_body: Option<usize>,
}

/// **One request and its answer on one connection, watched for life.**
///
/// The far machine's QUIC stack acknowledges what it receives within a
/// round trip, and iroh's keepalive draws an ack every few seconds
/// besides, so a live wire is *heard* (`wires::heard_count`) soon after
/// anything is sent on it and every few seconds after that — whether or
/// not the answer is ready. That is what tells a dead wire from a slow
/// answer without a wire-format change:
///
/// - nothing heard within [`wires::ACK_WITHIN`] of sending, or nothing
///   for [`wires::SILENT_AFTER`] at any point after: **unreached** — a
///   machine that restarted, froze, slept or lost its network;
/// - heard, but no answer within `budget`: **late** — alive and still
///   working, and the wire is fine.
///
/// ⚠️ 墓碑 (2026-10-03, audit/net.md F6): this had no deadline at all. A
/// far machine frozen for 20 s held a `git status` for exactly 20 s, and
/// one restarted under a held wire held every ask until the ipc
/// deadline cancelled it, 29.5 s, three times running.
async fn exchange(
    conn: &iroh::endpoint::Connection,
    who: &str,
    req: &Request,
    budget: Duration,
) -> Result<Response, Miss> {
    crate::deadline::wait(
        crate::deadline::current(),
        exchange_inner(conn, who, req, budget, None, None, None, None),
    )
    .await
    .map_err(|_| Miss::CallerExpired)?
}

fn request_class(req: &Request) -> wires::RequestClass {
    match req {
        Request::ContentRead {
            action:
                crate::session_content::remote::Action::Window { .. }
                | crate::session_content::remote::Action::Record { .. },
        } => wires::RequestClass::Content,
        Request::Ls { .. }
        | Request::SatLs { .. }
        | Request::Open { .. }
        | Request::OpenOnce { .. }
        | Request::OpenAgent { .. }
        | Request::OpenAgentOnce { .. }
        | Request::OpenShellOnce { .. }
        | Request::OpenTerminalOnce { .. }
        | Request::NewShellRun { .. }
        | Request::Reach { .. }
        | Request::DropStop { .. }
        | Request::ContentRead {
            action: crate::session_content::remote::Action::Cancel { .. },
        }
        | Request::Execution {
            action:
                crate::execution::Action::Terminal(crate::terminal_control::Request::Input { .. }),
        } => wires::RequestClass::Interactive,
        _ => wires::RequestClass::Ordinary,
    }
}

fn observed_operation(req: &Request) -> Option<&'static str> {
    match req {
        Request::Ls { .. } | Request::SatLs { .. } => Some("directory"),
        Request::Open { .. } | Request::NewShellRun { .. } => Some("session_open"),
        Request::ContentRead { .. } => Some("session_read"),
        Request::FetchPath { .. } | Request::SatFetchPath { .. } | Request::Fetch { .. } => {
            Some("fetch_path")
        }
        Request::FetchTree { .. } | Request::SatFetchTree { .. } => Some("fetch_tree"),
        Request::DocTransfer { .. } | Request::Versions { .. } => Some("sync"),
        _ => None,
    }
}

fn observed_outcome(response: &Response) -> &'static str {
    match response {
        Response::Refused { why } if why == msg::storage_io_busy() => "storage_busy",
        Response::DocTransfer {
            reply:
                proto::DocTransferReply::Failed {
                    kind: proto::DocTransferFailure::Busy,
                    ..
                }
                | proto::DocTransferReply::State {
                    state:
                        proto::DocTransferState::Failed {
                            kind: proto::DocTransferFailure::Busy,
                            ..
                        },
                    ..
                },
        } => "sync_busy",
        Response::Refused { .. } | Response::InventoryNotAdmitted { .. } => "refused",
        Response::DocTransfer {
            reply: proto::DocTransferReply::Failed { .. },
        } => "sync_failed",
        _ => "reply",
    }
}

/// A tag shared by the two ends of this TLS connection. Hash the
/// purpose-specific exporter and log only a short, non-secret identifier.
pub(crate) fn connection_trace_tag<T: iroh::endpoint::ConnectionState>(
    conn: &iroh::endpoint::Connection<T>,
) -> Option<String> {
    let mut proof = [0u8; 32];
    conn.export_keying_material(&mut proof, b"EXPORTER-khor-workload-diagnostics-v1", b"")
        .ok()?;
    Some(blake3::hash(&proof).to_hex()[..16].to_owned())
}

/// Completed business replies in the existing opt-in lifecycle trace. Never
/// includes a path or payload. An early answer's clock starts at its dial;
/// an ordinary answer's starts at exchange, so those durations stay labelled.
fn observe_workload_reply(
    conn: &iroh::endpoint::Connection,
    req: &Request,
    response: &Response,
    stream: impl std::fmt::Display,
    early: bool,
    elapsed: impl FnOnce() -> Duration,
) {
    let Some(operation) = observed_operation(req) else {
        return;
    };
    let (event, offset, payload_bytes) = match (operation, req, response) {
        ("directory", _, Response::Dir { .. }) => ("list_response_received", None, None),
        (
            _,
            Request::FetchPath { offset, .. } | Request::SatFetchPath { offset, .. },
            Response::PathSlice { bytes, .. },
        ) => ("path_slice_received", Some(*offset), Some(bytes.len())),
        _ => ("request_response_received", None, None),
    };
    khor_net::carry::observe_lifecycle(conn.remote_id(), event, || {
        serde_json::json!({
            "wire": conn.stable_id(), "stream": stream.to_string(), "early": early,
            "connection_tag": connection_trace_tag(conn),
            "alpn": String::from_utf8_lossy(conn.alpn()),
            "operation": operation, "offset": offset, "payload_bytes": payload_bytes,
            "outcome": observed_outcome(response),
            "elapsed_us": elapsed().as_micros(),
            "timing_origin": if early { "early_dial_started" } else { "exchange_started" },
            "measurements": khor_net::path::path_facts(conn),
        })
    });
}

async fn exchange_inner(
    conn: &iroh::endpoint::Connection,
    who: &str,
    req: &Request,
    budget: Duration,
    mut attempt: Option<&mut DocAttempt>,
    owner: Option<&RetireUnheard<'_>>,
    resident: Option<(&iroh::Endpoint, &Node)>,
    mut stalled: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Response, Miss> {
    let frame = proto::encode_request(req).map_err(Miss::Garbled)?;
    if let Some(attempt) = attempt.as_deref_mut() {
        attempt.started = true;
    }
    let sent = tokio::time::Instant::now();
    let stream_opened = std::sync::atomic::AtomicBool::new(false);
    let mut count = wires::heard_count(conn);
    let mut heard: Option<tokio::time::Instant> = None;
    let mut relay_checked = false;
    let mut relay_compared = false;
    let mut stalled_relay_checked = false;
    let mut route_compared = false;
    let relay_send = std::sync::OnceLock::new();
    let written_at = std::sync::OnceLock::<tokio::time::Instant>::new();
    // Foreground operations can ask iroh to repair their current transport.
    // The directory-only second request still requires a `stalled` receiver.
    let watch_foreground_ack = owner.is_some()
        && resident.is_some()
        && matches!(
            crate::journal::by_now(),
            crate::journal::By::Ask | crate::journal::By::Forced
        )
        && matches!(
            req,
            Request::Open { .. }
                | Request::OpenOnce { .. }
                | Request::OpenAgent { .. }
                | Request::OpenAgentOnce { .. }
                | Request::OpenShellOnce { .. }
                | Request::OpenTerminalOnce { .. }
                | Request::NewShellRun { .. }
                | Request::Fetch { .. }
                | Request::FetchPath { .. }
                | Request::FetchTree { .. }
                | Request::SatFetchPath { .. }
                | Request::SatFetchTree { .. }
        )
        && conn.paths().iter().any(|p| p.is_selected() && p.is_relay());
    let acknowledged = (stalled.is_some() || watch_foreground_ack)
        .then(std::sync::Arc::<std::sync::atomic::AtomicBool>::default);
    // When every path was asked whether it is there, and how long the
    // answers get (`wires::ask_every_path`).
    let mut asked: Option<(tokio::time::Instant, Duration)> = None;
    let lost = |e: String| {
        if conn.close_reason().is_some() {
            Miss::Unreached(msg::cant_reach_named(who, e))
        } else {
            Miss::Garbled(e)
        }
    };
    // An owner is present on the primary request. The independent backup
    // reports its own stages so its progress cannot be mistaken for this stream's.
    let mark = |stage| {
        if owner.is_some() {
            directory_timing::mark(stage);
        }
    };
    let work = async {
        mark(DirectoryStage::StreamOpening);
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| Miss::Unreached(msg::cant_reach_named(who, msg::cant_open_stream(e))))?;
        stream_opened.store(true, std::sync::atomic::Ordering::Relaxed);
        mark(DirectoryStage::StreamOpened);
        khor_net::carry::observe_lifecycle(conn.remote_id(), "request_stream_opened", || {
            serde_json::json!({
                "wire": conn.stable_id(), "stream": send.id().to_string(),
                "alpn": String::from_utf8_lossy(conn.alpn()),
                "reading": req.is_reading(), "measurements": khor_net::path::path_facts(conn),
                "operation": observed_operation(req).unwrap_or("other"),
                "exchange_us": sent.elapsed().as_micros(),
            })
        });
        if owner.is_some()
            && let Some(trace) = directory_timing::current()
            && let Some((endpoint, _)) = resident
            && let Some(sample) = directory_timing::RelaySend::begin(trace, endpoint, conn)
        {
            let _ = relay_send.set(sample);
        }
        send.write_all(&frame)
            .await
            .map_err(|e| lost(msg::cant_send(e)))?;
        if let Some(attempt) = attempt.as_deref_mut() {
            attempt.request_written = true;
        }
        send.finish().map_err(|e| lost(msg::cant_close_stream(e)))?;
        mark(DirectoryStage::RequestWritten);
        if let Some(operation) = observed_operation(req) {
            khor_net::carry::observe_lifecycle(conn.remote_id(), "request_dispatched", || {
                serde_json::json!({
                    "wire": conn.stable_id(), "stream": send.id().to_string(),
                    "connection_tag": connection_trace_tag(conn), "operation": operation,
                    "frame_bytes": frame.len(), "elapsed_us": sent.elapsed().as_micros(),
                })
            });
        }
        let reply = recv.read_to_end(MAX_FRAME);
        tokio::pin!(reply);
        let bytes = if let Some(acknowledged) = &acknowledged {
            let _ = written_at.set(tokio::time::Instant::now());
            tokio::select! {
                biased;
                result = &mut reply => result,
                confirmed = send.stopped() => {
                    if confirmed.is_ok() {
                        // FIN acknowledged or explicitly stopped by the peer.
                        acknowledged.store(true, std::sync::atomic::Ordering::Release);
                        mark(DirectoryStage::TransportConfirmed);
                    }
                    reply.await
                }
            }
        } else {
            reply.await
        };
        if let Some(sample) = relay_send.get() {
            sample.observe(conn);
        }
        let bytes = bytes.map_err(|e| lost(msg::no_answer(e)))?;
        let response = match attempt.as_deref_mut() {
            Some(attempt) => proto::answer_doc_observed(&bytes, &mut attempt.response_body),
            None => proto::answer(&bytes),
        }
        .map_err(Miss::Garbled)?;
        mark(DirectoryStage::ResponseReceived);
        observe_workload_reply(conn, req, &response, send.id(), false, || sent.elapsed());
        Ok(response)
    };
    tokio::pin!(work);
    let mut beat = tokio::time::interval(LIVENESS_BEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            out = &mut work => return out,
            _ = beat.tick() => {
                let now = tokio::time::Instant::now();
                if let Some(sample) = relay_send.get() {
                    sample.observe(conn);
                }
                if let Some(acknowledged) = &acknowledged
                    && !acknowledged.load(std::sync::atomic::Ordering::Relaxed)
                    && written_at.get().is_some_and(|at| now.saturating_duration_since(*at) >= RELAY_STREAM_STALL_AFTER)
                    && let Some(path) = conn.paths().iter().find(|p| p.is_selected() && p.is_relay())
                {
                    if let Some(notify) = stalled.take() {
                        let _ = notify.send(());
                    }
                    if !stalled_relay_checked
                        && relay_ack_stalled(&path.stats(), now.into_std())
                        && let Some((endpoint, _)) = resident
                        && let iroh::TransportAddr::Relay(relay) = path.remote_addr()
                    {
                        stalled_relay_checked = endpoint.check_relay_for_stalled_stream(
                            relay.clone(),
                            conn,
                            acknowledged,
                        );
                        if stalled_relay_checked {
                            mark(DirectoryStage::RelayRepairRequested);
                            khor_net::carry::observe_lifecycle(conn.remote_id(), "relay_stream_stall_check", || {
                                serde_json::json!({"wire": conn.stable_id(), "waited_ms": now.duration_since(sent).as_millis()})
                            });
                        }
                    }
                }
                let seen = wires::heard_count(conn);
                if seen != count {
                    count = seen;
                    heard = Some(now);
                    asked = None;
                    if let Some(owner) = owner {
                        owner.wires.heard(&owner.line.id, owner.line.proto, conn);
                    }
                }
                // The road's own patience, read each beat: QUIC refines its
                // round trip as the answers come (`wires::Patience`).
                let patience = wires::Patience::of(conn);
                // A live application request can expose a silently wedged
                // relay TCP flow before the idle 15s heartbeat. Ask the
                // transport's existing health checker; the pending work and
                // QUIC connection stay intact, with no application replay.
                // Any received datagram suppresses this early check: a slow
                // answer after an ACK is not a transport failure.
                let relay_check_after = wires::rtt_of(conn).saturating_mul(3).max(LIVENESS_BEAT);
                if !relay_checked
                    && heard.is_none()
                    && now.duration_since(sent) >= relay_check_after
                    && conn.paths().iter().any(|path| path.is_selected() && path.is_relay())
                    && let Some((endpoint, _)) = resident
                {
                    relay_checked = endpoint.check_relay_connections();
                }
                // Recover the relay socket and compare independent routes while
                // the same stream is waiting. Keep slow peer work separate
                // from delayed or unacknowledged transport packets.
                let waited = now.duration_since(sent);
                if (!relay_compared || !route_compared)
                    && waited >= crate::tunnel::RELAY_DEMAND_AFTER
                    && let Some((endpoint, node)) = resident
                    && let Some(path) = conn.paths().iter().find(|p| p.is_selected())
                {
                    let stats = path.stats();
                    if !relay_compared && let iroh::TransportAddr::Relay(relay) = path.remote_addr() {
                        relay_compared = endpoint.check_relay_for_demand(relay.clone());
                    }
                    // Waiting for the peer to grant a stream may leave
                    // no request packet unacknowledged. The safe read still
                    // needs the normal, measured alternative-path check.
                    let waiting_for_stream = !stream_opened.load(std::sync::atomic::Ordering::Relaxed)
                        && req.is_reading()
                        && request_class(req) == wires::RequestClass::Interactive;
                    if !route_compared
                        && matches!(crate::journal::by_now(), crate::journal::By::Ask | crate::journal::By::Forced)
                        && (waiting_for_stream || stats.unacked_since.is_some_and(|at| {
                            at.elapsed() >= crate::tunnel::RELAY_DEMAND_AFTER
                        }) || (stats.latest_rtt >= crate::tunnel::RELAY_DEMAND_AFTER
                            && stats.latest_rtt_sent.is_some_and(|at| at >= sent.into_std())))
                    {
                        route_compared = true;
                        node.recover_active_path(endpoint, conn, waited);
                    }
                }
                let quiet = match heard {
                    None => now.duration_since(sent) >= patience.ack,
                    Some(at) => now.duration_since(at) >= patience.silent,
                };
                // **Silent on every path, not just the one in use**: each
                // path is asked first, and only if none answers within its
                // grace is the wire dead.
                if quiet && !owner.is_some_and(|owner| owner.probe()) {
                    match asked {
                        None => asked = Some((now, wires::ask_every_path(conn))),
                        Some((at, grace)) if now.duration_since(at) < grace => {}
                        Some(_) => return Err(Miss::Unreached(msg::machine_silent(who))),
                    }
                }
                if now.duration_since(sent) >= budget {
                    return Err(Miss::Late(msg::answer_late(who, budget.as_secs())));
                }
            }
        }
    }
}

/// [`exchange`] on a connection no wire holds (pairing: the far side is
/// not in the table yet), failures in words.
async fn request(
    conn: &iroh::endpoint::Connection,
    who: &str,
    req: &Request,
) -> Result<Response, String> {
    exchange(conn, who, req, req.budget())
        .await
        .map_err(Miss::words)
}

/// A cancelled request ends only its own stream. Long unanswered waits
/// start or join the wire owner's all-path confirmation, whose grace and
/// receive count are independent of the caller's deadline (F7/F8).
struct RetireUnheard<'a> {
    wires: &'a std::sync::Arc<wires::Wires>,
    line: &'a Line,
    count: u64,
    at: std::time::Instant,
    runtime: Option<tokio::runtime::Handle>,
    armed: bool,
}

impl<'a> RetireUnheard<'a> {
    fn new(wires: &'a std::sync::Arc<wires::Wires>, line: &'a Line) -> Self {
        Self {
            wires,
            line,
            count: wires::heard_count(&line.conn),
            at: std::time::Instant::now(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            armed: true,
        }
    }

    fn probe(&self) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| {
            self.wires
                .probe_unheard(&self.line.id, self.line.proto, &self.line.conn, runtime)
        })
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for RetireUnheard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let elapsed = self.at.elapsed();
        let patience = wires::Patience::of(&self.line.conn);
        if elapsed >= patience.ack
            && (wires::heard_count(&self.line.conn) == self.count || elapsed >= patience.silent)
        {
            // With no progress, ACK patience justifies a probe. A longer
            // abandoned wait can have old handshake ACKs, too: validate its
            // current count rather than treating those as indefinite health.
            // Only the wire owner's subsequent all-path proof can retire it.
            self.probe();
        }
    }
}

/// A conversation file's running move, waited out: where it landed, or
/// why it did not.
async fn wait_for(job: &crate::road::Job) -> Result<(u64, Vec<String>), String> {
    loop {
        match job.state() {
            Ok(s) if s.done => return Ok((0, s.dest.lines().map(str::to_owned).collect())),
            Ok(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            Err(why) => return Err(why),
        }
    }
}

/// A dial's failure as the sentence a person reads.
pub(crate) fn unreached_words(name: &str, e: DialFailure) -> String {
    match e {
        DialFailure::CallerExpired => msg::dial_timed_out().to_string(),
        DialFailure::TimedOut => msg::machine_unreachable_timeout(name),
        DialFailure::Refused(why) | DialFailure::Transport(why) | DialFailure::Asleep(why) => {
            msg::cant_reach_named(name, why)
        }
    }
}

impl Node {
    /// **An offered file, landed** (the file road's `Source::Offer`): a
    /// file already received whole is the answer as it is; otherwise its
    /// bytes are pulled by digest into a partial kept under the store
    /// (`road::partial_of`), carried on from when one is there, checked
    /// against the digest, and only then moved into `dir` under its own
    /// name (a taken one suffixed) with a receipt. Answers bytes moved
    /// this run — a resumed pull moves only the missing tail.
    async fn pull_offer(
        &self,
        ep: &iroh::Endpoint,
        home: &DeviceInfo,
        f: &khor_sync::chat::FileRef,
        dir: &std::path::Path,
        mode: crate::road::Mode,
        job: Option<&crate::road::Job>,
    ) -> Result<crate::road::Landed, String> {
        if let Some(r) = crate::road::receipt(self.root(), &f.digest) {
            if r.path.parent() == Some(dir) {
                return Ok(crate::road::Landed {
                    moved: 0,
                    path: r.path,
                    digest: Some(r.digest),
                });
            }
            // The same bytes are here already, elsewhere: copied into the
            // directory asked for, nothing pulled.
            let at = crate::drops::landing(dir, &crate::transfer::safe_name(&f.name))?;
            let dest = at.dest.clone();
            let copied = fs::copy(&r.path, &at.part).and_then(|_| fs::rename(&at.part, &at.dest));
            let _ = fs::remove_file(&at.part);
            copied.map_err(|e| msg::cant_read(r.path.display(), e))?;
            return Ok(crate::road::Landed {
                moved: 0,
                path: dest,
                digest: Some(r.digest),
            });
        }
        let not_digest = || msg::not_a_digest(format_args!("{:?}", f.digest));
        let partial = crate::road::partial_of(self.root(), &f.digest).ok_or_else(not_digest)?;
        let marker = crate::road::marker_of(self.root(), &f.digest).ok_or_else(not_digest)?;
        fs::create_dir_all(crate::road::received_dir(self.root()))
            .map_err(msg::cant_make_files_dir)?;
        fs::write(&marker, format!("{}", std::process::id())).map_err(msg::cant_mark_pulling)?;
        let pulled = self.pull_one(ep, home, &partial, f, job).await;
        let _ = fs::remove_file(&marker);
        let moved = pulled?;
        let at = crate::drops::landing(dir, &crate::transfer::safe_name(&f.name))?;
        let dest = at.dest.clone();
        crate::road::settle(&partial, &at).map_err(msg::cant_rename)?;
        crate::road::record(
            self.root(),
            &crate::road::Receipt {
                digest: f.digest.clone(),
                name: f.name.clone(),
                path: dest.clone(),
                size: f.size.max(0) as u64,
                from: home.id.clone(),
                at_ms: crate::road::now_ms(),
                mode,
            },
        )?;
        if let Some(job) = job {
            job.finish(Ok(dest.display().to_string()));
        }
        Ok(crate::road::Landed {
            moved,
            path: dest,
            digest: Some(f.digest.clone()),
        })
    }

    /// Pulls one payload into `partial`, slice by slice, and answers once
    /// the bytes there match the digest — the caller gives it its name.
    /// A job is told the bytes as they land and stops the pull before its
    /// next slices when cancelled.
    async fn pull_one(
        &self,
        ep: &iroh::Endpoint,
        home: &DeviceInfo,
        partial: &std::path::Path,
        f: &khor_sync::chat::FileRef,
        job: Option<&crate::road::Job>,
    ) -> Result<u64, String> {
        use std::io::{Read, Write};
        // Resume: the final digest must cover the bytes already on disk, so
        // they run through the hasher before any new slice does.
        let mut hasher = blake3::Hasher::new();
        let mut offset = 0u64;
        if let Ok(mut existing) = fs::File::open(partial) {
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = existing.read(&mut buf).map_err(msg::cant_read_partial)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                offset += n as u64;
            }
        }
        let mut out = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(partial)
            .map_err(msg::cant_open_partial)?;
        let expect = f.size.max(0) as u64;
        if let Some(job) = job {
            job.total
                .store(expect, std::sync::atomic::Ordering::Relaxed);
            job.moved
                .store(offset, std::sync::atomic::Ordering::Relaxed);
        }
        let mut moved = 0u64;
        let stopped = async {
            match job {
                Some(job) => job.wait_stopped().await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(stopped);
        // The first slice alone (it is the one that marks the offer
        // started over there), then up to `PULL_AHEAD` asked at once and
        // written in order.
        let mut ahead = 1;
        while offset < expect {
            if job.is_some_and(|j| j.is_stopped()) {
                return Err(crate::road::cancelled());
            }
            let offsets: Vec<u64> = (0..ahead)
                .map(|k| offset + k * proto::SLICE)
                .take_while(|o| *o < expect)
                .collect();
            let fetches: Vec<Request> = offsets
                .iter()
                .map(|&at| Request::Fetch {
                    digest: f.digest.clone(),
                    offset: at,
                })
                .collect();
            let asks = fetches.iter().map(|r| self.ask_on(ep, home, r)).collect();
            // All requests are borrowed by this caller. A conversation stop
            // or sender cut drops only these reads, with no detached worker.
            let responses = tokio::select! {
                biased;
                _ = &mut stopped => return Err(crate::road::cancelled()),
                responses = join_all(asks) => responses,
            };
            for (at, resp) in offsets.iter().zip(responses) {
                if job.is_some_and(|j| j.is_stopped()) {
                    return Err(crate::road::cancelled());
                }
                // A short slice moved the offset: what was asked beyond
                // it is asked again from there.
                if *at != offset {
                    break;
                }
                let (total, bytes) = match resp? {
                    Response::Slice { total, bytes } => (total, bytes),
                    Response::Refused { why } => return Err(why),
                    other => return Err(msg::peer_non_answer(format_args!("{other:?}"))),
                };
                if total != expect {
                    return Err(msg::size_mismatch(total, expect));
                }
                if bytes.is_empty() {
                    return Err(msg::empty_slice().into());
                }
                out.write_all(&bytes).map_err(msg::cant_write_slice)?;
                hasher.update(&bytes);
                offset += bytes.len() as u64;
                moved += bytes.len() as u64;
                if let Some(job) = job {
                    job.moved
                        .store(offset, std::sync::atomic::Ordering::Relaxed);
                }
            }
            ahead = PULL_AHEAD;
        }
        out.sync_all().map_err(msg::cant_sync_disk)?;
        drop(out);
        let got = hasher.finalize().to_hex().to_string();
        if got != f.digest {
            // A mismatch poisons the partial — deleted here, at the only
            // place that knows. Any other failure leaves it: it is the
            // resume point.
            let _ = fs::remove_file(partial);
            return Err(msg::digest_mismatch(
                &got[..8],
                f.digest.chars().take(8).collect::<String>(),
            ));
        }
        Ok(moved)
    }
}

/// Whether that pid is still a live process.
///
/// `libc::kill(pid, 0)` rather than shelling out to `kill -0`: khor
/// compiles everything it needs in (docs/KHOR.md), and `kill` is a
/// program Windows does not have. Signal 0 sends nothing — it only runs
/// the permission and existence checks.
///
/// **`EPERM` counts as alive**, which is where this is deliberately more
/// accurate than the shell was. A process owned by another user exists
/// but refuses the signal; the shell reported that as failure, so khor
/// read "somebody else's process" as "dead" and settled the row on a
/// missing ending. Only `ESRCH` — no such process — is death.
/// Whether a pid is a process that is still **running** — a zombie is
/// not one, and [`pid_alive`] cannot tell the difference.
///
/// A signal probe answers "the pid is taken", and a child that has
/// exited keeps its pid until somebody waits for it. Khor spawns its
/// hosts detached and never waits, so inside the process that spawned
/// one, `kill(pid, 0)` says "alive" forever after it dies — which is how
/// a takeover that politely waits for the old host to go ended up
/// reporting 那边的进程没退 about a process that had exited a
/// millisecond earlier.
///
/// Reaps, when the pid is this process's own child. That is safe here
/// because khor's detached helpers are precisely the ones nobody waits
/// for; a child somebody does wait for (the PTY child, inside its own
/// host) is never asked about from the process holding its handle.
pub(crate) fn pid_running(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let mut status = 0;
        // WNOHANG: 0 = ours and still running, pid = ours and reaped
        // just now, -1 = not ours, and then the signal probe is all
        // there is to go on.
        if unsafe { libc::waitpid(pid as libc::pid_t, &mut status, libc::WNOHANG) }
            == pid as libc::pid_t
        {
            return false;
        }
    }
    pid_alive(pid)
}

pub(crate) fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        if unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        crate::win_process::alive(pid)
    }
}

/// Why [`Node::road_tallies`] has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoadsUnread {
    /// No resident on this machine: nothing here has been dialling.
    NoServe,
    /// A resident that refused the question or did not answer it.
    Unanswered,
}

/// Why a dial did not produce a connection. Kept apart from the sentence
/// a person reads: every caller says who it was trying to reach and what
/// for, and that is the half worth keeping at the call site.
/// A task that is aborted when this is dropped, unless it was taken out.
struct Aborts<T>(Option<tokio::task::JoinHandle<T>>);

impl<T> Drop for Aborts<T> {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
        }
    }
}

#[derive(Clone)]
pub(crate) enum DialFailure {
    /// This caller stopped waiting, before learning the peer's outcome.
    /// Never a shared failed dial, peer-down observation or backoff event.
    CallerExpired,
    TimedOut,
    /// An unavailable transport, distinct from policy or application refusal.
    Transport(String),
    Refused(String),
    /// The far machine refused the connection: it is paused or in the
    /// background (`wires::resting_close`; net-dial B4). Its words are
    /// khor's, not noq's.
    Asleep(String),
}

impl DialFailure {
    /// Keep concrete QUIC transport failures separate from an application,
    /// local-policy or resting refusal. Unknown connect/auth errors stop.
    fn of_connect(e: &iroh::endpoint::ConnectError) -> DialFailure {
        use iroh::endpoint::{ConnectError, ConnectingError};
        let end = match e {
            ConnectError::Connecting {
                source: ConnectingError::ConnectionError { source, .. },
                ..
            } => Some(source),
            ConnectError::Connection { source, .. } => Some(source),
            _ => None,
        };
        DialFailure::of_end(end, e)
    }

    fn of_end(
        end: Option<&iroh::endpoint::ConnectionError>,
        e: &dyn std::fmt::Display,
    ) -> DialFailure {
        if end.is_some_and(wires::resting_close) {
            DialFailure::Asleep(msg::peer_resting().to_owned())
        } else if matches!(
            end,
            None | Some(iroh::endpoint::ConnectionError::ApplicationClosed(_))
                | Some(iroh::endpoint::ConnectionError::LocallyClosed)
        ) {
            DialFailure::Refused(e.to_string())
        } else {
            DialFailure::Transport(e.to_string())
        }
    }

    fn detail(&self) -> Option<&str> {
        match self {
            Self::Transport(why) | Self::Refused(why) | Self::Asleep(why) => Some(why),
            Self::CallerExpired | Self::TimedOut => None,
        }
    }
}

impl Node {
    fn dial_addr(
        &self,
        id: &str,
        direct: &[String],
        relays: &[String],
    ) -> Result<iroh::EndpointAddr, String> {
        endpoint::dial_addr_with_local(
            id,
            direct,
            relays,
            self.relay_plan.policy.as_ref().is_none_or(|p| p.mdns),
        )
        .map_err(|e| e.to_string())
    }

    /// One dial to a machine, **and the retry that finds it again after
    /// it restarts**.
    ///
    /// The direct addresses are a hint that expires: they are whatever
    /// that machine last wrote into the devices table, and a machine
    /// that restarts its serve binds new ports. So after an upgrade —
    /// which restarts serve by definition — every road in the table
    /// leads nowhere, while the relay, reached by identity rather than
    /// by port, still leads home. Handing iroh both spends the whole
    /// budget on the dead ones.
    ///
    /// Measured on turing: after its serve restarted, this end took
    /// upwards of ten minutes to find it again, and `khor sync` — the
    /// obvious cure — cannot help, because **syncing is itself a dial**.
    /// The fresh address lives inside the thing you need the fresh
    /// address to reach.
    ///
    /// **The two roads run side by side, the relay after a head start**
    /// (`RELAY_HEAD_START` carries the two shapes this had before and
    /// what each of them charged to the wrong machine). A machine that
    /// is off fails in exactly `DIAL_TIMEOUT` — the budget this always
    /// had — and a machine on the LAN never touches the relay at all.
    ///
    /// The relay attempt is a *retry* and not the only attempt, because
    /// the direct roads are what make a peer on the same LAN fast.
    async fn dial_with(
        &self,
        ep: &iroh::Endpoint,
        id: &str,
        direct: &[String],
        relays: &[String],
        alpn: &[u8],
        window: DialWindow,
    ) -> Result<iroh::endpoint::Connection, DialFailure> {
        self.dial_with_preparation(ep, id, direct, relays, alpn, window, None)
            .await
    }

    async fn dial_with_preparation(
        &self,
        ep: &iroh::Endpoint,
        id: &str,
        direct: &[String],
        relays: &[String],
        alpn: &[u8],
        window: DialWindow,
        mut preparation: Option<HopPreparation<'_>>,
    ) -> Result<iroh::endpoint::Connection, DialFailure> {
        let by = crate::deadline::earlier(window.by);
        if crate::deadline::expired(by) {
            return Err(DialFailure::CallerExpired);
        }
        // 按机器暂停: not dialled at all, and said so — the sync tick,
        // every verb and every tunnel come through here.
        if crate::pause::peer_on(self.root(), id) {
            return Err(DialFailure::Refused(msg::peer_paused_refusal().to_owned()));
        }
        if self.paused() {
            return Err(DialFailure::Refused(msg::paused_no_dial().to_owned()));
        }
        let bare = |e| DialFailure::Refused(format!("{e}"));
        // 首包时间 starts here, before either road is tried: what a
        // person waits through is the whole dial, head start included.
        let started = std::time::Instant::now();
        let preparing_hop = preparation.is_some();
        let mut roads = tokio::task::JoinSet::new();
        // A road this machine carries itself (round ROAD-2): a candidate
        // beside the direct ones, so it races them from the first packet
        // (`khor_net::carry::RoadOrder` then keeps the owner's order).
        let carried = self.carried_addr(id);
        let already_carried = carried.is_some();
        let ahead = !direct.is_empty() || already_carried;
        // What this dial offered, for the journal (`crate::journal`).
        let mut tried = (0, Vec::new(), false);
        if ahead {
            let mut addr = self.dial_addr(id, direct, relays).map_err(bare)?;
            addr.addrs.extend(carried.clone());
            tried = crate::journal::offered(&addr);
            let (ep, alpn) = (ep.clone(), alpn.to_vec());
            roads.spawn(async move {
                let connected = crate::deadline::wait(by, ep.connect(addr, &alpn)).await;
                (crate::journal::Won::Direct, connected)
            });
        }
        // An installed carrier uses the second existing slot immediately.
        // The ordinary route still races it; neither path type is forced.
        // Without a carrier, keep the identity-only relay attempt as before.
        let relay_attempt = if let Some(carried) = carried {
            let mut addr = self.dial_addr(id, &[], &[]).map_err(bare)?;
            addr.addrs.insert(carried);
            let (ep, alpn) = (ep.clone(), alpn.to_vec());
            roads.spawn(async move {
                let connected =
                    crate::deadline::wait(by, connect_prepared_carrier(&ep, addr, &alpn)).await;
                (crate::journal::Won::Direct, connected)
            })
        } else {
            let addr = self.dial_addr(id, &[], relays).map_err(bare)?;
            if !ahead {
                tried = crate::journal::offered(&addr);
            }
            let (ep, alpn, wait) = (ep.clone(), alpn.to_vec(), ahead);
            roads.spawn(async move {
                if wait
                    && crate::deadline::wait(by, tokio::time::sleep(RELAY_HEAD_START))
                        .await
                        .is_err()
                {
                    return (crate::journal::Won::Relay, Err(crate::deadline::Expired));
                }
                let connected = crate::deadline::wait(by, ep.connect(addr, &alpn)).await;
                (crate::journal::Won::Relay, connected)
            })
        };
        let tunnel = alpn == khor_net::endpoint::TUNNEL_ALPN;
        let origin = crate::journal::by_now();
        let note = |won: Option<crate::journal::Won>,
                    error: Option<String>,
                    asleep: bool,
                    carried: bool| {
            // A failure's backoff is the one its caller is about to count
            // (`Node::line_to_inner`); a pairing dial counts none, nor a
            // middle's for another machine, nor one the far side refused.
            let (failures, retry_s) = match (won, origin) {
                (None, b)
                    if !asleep
                        && !matches!(b, crate::journal::By::Pair | crate::journal::By::Onward) =>
                {
                    let (n, wait) = self.wires.next_backoff(
                        id,
                        if tunnel {
                            wires::Proto::Tunnel
                        } else {
                            wires::Proto::Main
                        },
                    );
                    (n, Some(wait.as_secs()))
                }
                _ => (0, None),
            };
            self.wires.note(
                Some(id),
                crate::journal::What::Dial {
                    by: origin,
                    tunnel,
                    ms: crate::journal::ms(started.elapsed()),
                    direct: tried.0,
                    relays: tried.1.clone(),
                    carried,
                    won,
                    error,
                    failures,
                    retry_s,
                    asleep,
                },
            );
        };

        let deadline = tokio::time::sleep(window.within);
        tokio::pin!(deadline);
        let caller = async {
            match by {
                Some(by) => tokio::time::sleep_until(by).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(caller);
        // First road home wins; a road that fails only counts if every
        // other one does too, so one dead direct address cannot decide
        // the answer while the relay is still walking.
        let mut refused: Option<DialFailure> = None;
        let mut carried_retry = false;
        let mut offered_carried = tried.2;
        loop {
            if crate::deadline::expired(by) {
                return Err(DialFailure::CallerExpired);
            }
            if deadline.is_elapsed() {
                note(
                    None,
                    refused
                        .as_ref()
                        .and_then(DialFailure::detail)
                        .map(crate::journal::scrub),
                    false,
                    offered_carried,
                );
                return Err(match refused {
                    Some(failure @ DialFailure::Refused(_)) => failure,
                    _ => DialFailure::TimedOut,
                });
            }
            // A pending handshake is not yet in iroh's live path registry.
            // Give a newly prepared carrier its own initial route now. An
            // aborted relay task must be joined before its slot is reused.
            if preparing_hop
                && preparation.is_none()
                && !already_carried
                && !carried_retry
                && roads.len() < 2
                && let Some(carried) = self.carried_addr(id)
            {
                carried_retry = true;
                offered_carried = true;
                let mut addr = self.dial_addr(id, &[], &[]).map_err(bare)?;
                addr.addrs.insert(carried);
                let (ep, alpn) = (ep.clone(), alpn.to_vec());
                roads.spawn(async move {
                    let connected =
                        crate::deadline::wait(by, connect_prepared_carrier(&ep, addr, &alpn)).await;
                    (crate::journal::Won::Direct, connected)
                });
            }
            if roads.is_empty() && preparation.is_none() {
                note(
                    None,
                    refused
                        .as_ref()
                        .and_then(DialFailure::detail)
                        .map(crate::journal::scrub),
                    false,
                    offered_carried,
                );
                return Err(refused.unwrap_or(DialFailure::TimedOut));
            }
            tokio::select! {
                biased;
                () = &mut caller => return Err(DialFailure::CallerExpired),
                () = &mut deadline => {
                    note(None, refused.as_ref().and_then(DialFailure::detail).map(crate::journal::scrub), false, offered_carried);
                    return Err(match refused {
                        Some(failure @ DialFailure::Refused(_)) => failure,
                        _ => DialFailure::TimedOut,
                    });
                }
                joined = roads.join_next(), if !roads.is_empty() => match joined {
                    Some(Ok((won, Ok(Ok(conn))))) => {
                        note(Some(won), None, false, offered_carried);
                        crate::roads::replied(&self.roads, id, started.elapsed());
                        crate::roads::watch(&self.roads, id, &conn, self.wires.journal.get().cloned(), &self.carry, &self.wires);
                        return Ok(conn);
                    }
                    // **Refused is the far machine's own answer** (net-dial
                    // B4): whichever road carried it, the machine is there
                    // and resting, and the other road would hear the same.
                    Some(Ok((_, Err(_)))) => return Err(DialFailure::CallerExpired),
                    Some(Ok((_, Ok(Err(e))))) => match DialFailure::of_connect(&e) {
                        DialFailure::Asleep(why) => {
                            note(None, Some(why.clone()), true, offered_carried);
                            return Err(DialFailure::Asleep(why));
                        }
                        failure => {
                            // Another road failing in transport cannot erase an
                            // explicit refusal already learned from the peer.
                            if !matches!(&refused, Some(DialFailure::Refused(_)))
                                || matches!(&failure, DialFailure::Refused(_))
                            {
                                refused = Some(failure);
                            }
                        },
                    },
                    Some(Err(_)) => {}
                    None => {}
                },
                () = async {
                    match preparation.as_mut() {
                        Some(preparing) => preparing.as_mut().await,
                        None => std::future::pending::<()>().await,
                    }
                }, if preparation.is_some() => {
                    preparation = None;
                    offered_carried |= self.carried_addr(id).is_some();
                    if !already_carried
                        && !carried_retry
                        && self.carried_addr(id).is_some()
                        && roads.len() >= 2
                    {
                        relay_attempt.abort();
                    }
                },
            }
        }
    }

    /// `dial_with`, using this node's own relays — what every verb wants.
    async fn dial(
        &self,
        ep: &iroh::Endpoint,
        id: &str,
        direct: &[String],
        alpn: &[u8],
        by: Option<tokio::time::Instant>,
        most: Duration,
    ) -> Result<iroh::endpoint::Connection, DialFailure> {
        self.dial_preparing(ep, id, direct, alpn, by, most, None)
            .await
    }

    async fn dial_preparing(
        &self,
        ep: &iroh::Endpoint,
        id: &str,
        direct: &[String],
        alpn: &[u8],
        by: Option<tokio::time::Instant>,
        most: Duration,
        preparation: Option<HopPreparation<'_>>,
    ) -> Result<iroh::endpoint::Connection, DialFailure> {
        // A machine last seen behind a slow road is given that road's time
        // to answer a handshake (`wires::Patience`); one never measured, or
        // a fast one, the budget dials always had — and never past the
        // caller's own deadline, when it has one.
        // A machine its relay just said left, and that has not been heard
        // from since: a short dial — long enough for one that came straight
        // back on a new connection, not the full wait on one that is gone.
        let mut within =
            dial_within(self.wires.last_rtt(id), self.wires.gone_lately(id), by).min(most);
        // No relay to go out by (C7): only a road this machine has can
        // answer — a direct one, or the hop asked for before the dial.
        // A short dial, not the full wait on relays it cannot reach.
        if self.no_relay() {
            within = within.min(NO_RELAY_DIAL);
        }
        // This machine's own home among the relays tried (net-f): two
        // machines homed on the same public relay meet there even while
        // each one's row still names only its own list.
        self.dial_with_preparation(
            ep,
            id,
            direct,
            &self.published_relays(ep),
            alpn,
            DialWindow { within, by },
            preparation,
        )
        .await
    }
}

#[cfg(test)]
mod dial_budget {
    use super::*;

    mod admission;
    mod cached_quotas;
    mod initial_custom;
    mod peer_contact;
    mod probe;
    mod pull_window_wire;
    mod relay_no_ack;
    mod wire;

    async fn fixture() -> (tempfile::TempDir, Node, DeviceInfo, iroh::Endpoint) {
        fixture_for(iroh::SecretKey::generate().public().to_string()).await
    }

    async fn fixture_for(peer_id: String) -> (tempfile::TempDir, Node, DeviceInfo, iroh::Endpoint) {
        fixture_on_relay(peer_id, "http://127.0.0.1:9").await
    }

    async fn fixture_on_relay(
        peer_id: String,
        relay: &str,
    ) -> (tempfile::TempDir, Node, DeviceInfo, iroh::Endpoint) {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".khor")).unwrap();
        std::fs::write(
            root.path().join(".khor/relays.json"),
            serde_json::json!({"relays":[{"url":relay}],"only_mine":true}).to_string(),
        )
        .unwrap();
        let node = Node::open_hosting(root.path().to_path_buf(), "budget", false).unwrap();
        {
            let loaded = node.devices_loaded().unwrap();
            loaded.doc.upsert(&peer_id, "peer", &[]).unwrap();
            let mut store = loaded.store;
            store.flush(&loaded.doc).unwrap();
        }
        let peer = node
            .devices()
            .unwrap()
            .into_iter()
            .find(|d| d.id == peer_id)
            .unwrap();
        // Minimal has no discovery or public relay. Bind before starting the
        // caller's clock, so first-touch Mac network setup is outside its budget.
        let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();
        (root, node, peer, ep)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_app_directory_uses_its_resident_while_node_open_is_busy() {
        let (root, node, _, _) = fixture().await;
        let dir = root.path().join("directory");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("receipt"), b"present").unwrap();
        let dir = dir.to_str().unwrap();
        assert!(Node::ls_in_app(root.path(), "", dir).await.is_none());

        let serving = tokio::spawn(node.serve_resumable());
        let _serving = Aborts(Some(serving));
        tokio::time::timeout(Duration::from_secs(6), async {
            while door(root.path()).is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("resumable resident starts");
        let _held = crate::doc_transfer_state::RootPermit::acquire(root.path()).unwrap();
        assert!(Node::try_open(root.path().to_path_buf()).is_err());

        let (_, entries, _) = tokio::time::timeout(Duration::from_secs(3), async {
            Node::ls_in_app(root.path(), "", dir)
                .await
                .unwrap()
                .unwrap()
        })
        .await
        .expect("the listing does not wait for another open permit");
        assert!(entries.iter().any(|entry| entry.name == "receipt"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_an_accepted_early_answer_stops_only_its_stream() {
        observe_accepted_answer_stop(None, false, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_accepted_early_answer_keeps_the_callers_deadline() {
        observe_accepted_answer_stop(Some(Duration::from_secs(1)), false, false).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_a_long_healthy_accepted_answer_keeps_its_wire() {
        observe_accepted_answer_stop(None, false, true).await;
    }

    async fn observe_accepted_answer_stop(
        budget: Option<Duration>,
        blackhole: bool,
        long_wait: bool,
    ) {
        #[cfg(not(target_os = "linux"))]
        assert!(!blackhole);
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        let long_read = blackhole || long_wait;
        let server = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let (_root, node, mut peer, ep) = fixture_for(server.id().to_string()).await;
        peer.addrs = server
            .addr()
            .addrs
            .iter()
            .filter_map(|addr| match addr {
                iroh::TransportAddr::Ip(addr) => Some(addr.to_string()),
                _ => None,
            })
            .collect();
        assert!(!peer.addrs.is_empty());
        let node = Arc::new(node);
        let requests = Arc::new(AtomicUsize::new(0));
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (stopped, stop_seen) = tokio::sync::oneshot::channel();
        let mut serving = Aborts(Some(tokio::spawn({
            let endpoint = server.clone();
            let requests = requests.clone();
            async move {
                let answer = proto::encode(&Response::SessionRows { rows: vec![] }).unwrap();
                // A real first handshake populates the client's resumption cache.
                let warm = endpoint
                    .accept()
                    .await
                    .unwrap()
                    .accept()
                    .unwrap()
                    .await
                    .unwrap();
                let (mut send, mut recv) = warm.accept_bi().await.unwrap();
                let bytes = recv.read_to_end(MAX_FRAME).await.unwrap();
                assert!(matches!(
                    proto::question(&bytes).unwrap(),
                    Request::Sessions
                ));
                requests.fetch_add(1, Ordering::SeqCst);
                send.write_all(&answer).await.unwrap();
                send.finish().unwrap();
                warm.closed().await;

                let incoming = endpoint.accept().await.unwrap();
                let resumed = incoming.accept().unwrap().into_0rtt();
                let (delayed, mut recv) = resumed.accept_bi().await.unwrap();
                let was_early = recv.is_0rtt();
                let bytes = recv.read_to_end(MAX_FRAME).await.unwrap();
                assert!(matches!(
                    (long_read, proto::question(&bytes).unwrap()),
                    (false, Request::Sessions) | (true, Request::FetchPath { offset: 0, .. })
                ));
                requests.fetch_add(1, Ordering::SeqCst);
                let remote = resumed.handshake_completed().await.unwrap();
                entered.send((was_early, remote.weak_handle())).unwrap();
                tokio::join!(
                    async {
                        // STOP_SENDING is evidence of stream cancellation; a
                        // closed connection cannot satisfy this observation.
                        let _ = stopped.send(matches!(delayed.stopped().await, Ok(Some(_))));
                    },
                    async {
                        let (mut send, mut recv) = resumed.accept_bi().await.unwrap();
                        let bytes = recv.read_to_end(MAX_FRAME).await.unwrap();
                        assert!(matches!(
                            proto::question(&bytes).unwrap(),
                            Request::Sessions
                        ));
                        requests.fetch_add(1, Ordering::SeqCst);
                        send.write_all(&answer).await.unwrap();
                        send.finish().unwrap();
                    }
                );
                // Keep the shared wire alive until the test has observed its reply.
                resumed.closed().await;
            }
        })));
        let warm = tokio::time::timeout(Duration::from_secs(5), ep.connect(server.addr(), ALPN))
            .await
            .unwrap()
            .unwrap();
        let (mut send, mut recv) = warm.open_bi().await.unwrap();
        send.write_all(&proto::encode(&Request::Sessions).unwrap())
            .await
            .unwrap();
        send.finish().unwrap();
        let bytes = tokio::time::timeout(Duration::from_secs(5), recv.read_to_end(MAX_FRAME))
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            proto::answer(&bytes).unwrap(),
            Response::SessionRows { .. }
        ));
        warm.close(0u32.into(), b"resumption cache primed");

        let by = budget.map(|budget| std::time::Instant::now() + budget);
        let (freeze, freeze_requested) = tokio::sync::oneshot::channel::<()>();
        let (frozen, freeze_seen) = tokio::sync::oneshot::channel::<()>();
        let mut asking = Aborts(Some(tokio::spawn({
            let node = node.clone();
            let endpoint = ep.clone();
            let peer = peer.clone();
            async move {
                let request = if long_read {
                    Request::FetchPath {
                        path: "/fixture-read-only".to_owned(),
                        offset: 0,
                    }
                } else {
                    Request::Sessions
                };
                assert!(request.rides_early());
                let asking = node.ask_early(&endpoint, &peer, &request, by);
                tokio::pin!(asking);
                tokio::select! {
                    biased;
                    _ = freeze_requested => {
                        frozen.send(()).unwrap();
                        std::future::pending::<Early>().await
                    }
                    out = &mut asking => out,
                }
            }
        })));
        let (was_early, remote) = tokio::time::timeout(Duration::from_secs(5), ready)
            .await
            .unwrap()
            .unwrap();
        // Noq computes is_0rtt when this server task accepts the stream,
        // so a fast handshake can clear it before the application runs.
        eprintln!("server accepted stream while handshaking: {was_early}");
        let shared = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(conn) = node.wires.live(&peer.id, wires::Proto::Main) {
                    break conn;
                }
                assert!(
                    !asking.0.as_ref().unwrap().is_finished(),
                    "early answer did not wait after adoption"
                );
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(!asking.0.as_ref().unwrap().is_finished());
        // Only Accepted with an outstanding answer waits after adoption;
        // the fresh-handshake and Rejected paths return NotTaken. Observe
        // the real task past a scheduler turn before testing its owner.
        assert!(
            tokio::time::timeout(Duration::from_millis(20), asking.0.as_mut().unwrap())
                .await
                .is_err(),
            "fixture must reach Accepted with an outstanding answer"
        );
        assert!(by.is_none_or(|by| std::time::Instant::now() < by));
        #[cfg(target_os = "linux")]
        if blackhole {
            freeze.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(1), freeze_seen)
                .await
                .unwrap()
                .unwrap();
            wire::observe_accepted_blackhole(
                &node,
                &peer,
                &shared,
                &remote.upgrade().unwrap(),
                &mut asking,
                &requests,
            )
            .await;
            ep.close().await;
            server.close().await;
            let task = serving.0.take().unwrap();
            task.abort();
            let _ = task.await;
            return;
        }
        #[cfg(not(target_os = "linux"))]
        drop(remote);
        if long_wait {
            tokio::time::sleep(Duration::from_secs(16)).await;
            assert!(!asking.0.as_ref().unwrap().is_finished());
            assert_eq!(requests.load(Ordering::SeqCst), 2);
        }
        let grace = long_wait.then(|| wires::ask_every_path(&shared));
        let mut task = asking.0.take().unwrap();
        let ended = match by {
            Some(by) => {
                let observed = tokio::time::timeout_at(
                    tokio::time::Instant::from_std(by) + Duration::from_millis(500),
                    &mut task,
                )
                .await;
                let ended = matches!(&observed, Ok(Ok(Early::Failed(DialFailure::CallerExpired))));
                if observed.is_err() {
                    task.abort();
                    let _ = task.await;
                }
                ended
            }
            None => {
                task.abort();
                assert!(matches!(task.await, Err(error) if error.is_cancelled()));
                true
            }
        };
        let stream_stopped = matches!(
            tokio::time::timeout(Duration::from_millis(500), stop_seen).await,
            Ok(Ok(true))
        );
        if let Some(grace) = grace {
            tokio::time::sleep(grace + Duration::from_millis(500)).await;
            assert_eq!(
                node.wires
                    .live(&peer.id, wires::Proto::Main)
                    .map(|c| c.stable_id()),
                Some(shared.stable_id())
            );
            let counts = node.wires.counts.snapshot();
            assert_eq!(counts.retired_unanswered, 0);
            assert_eq!(counts.retired_network, 0);
            assert_eq!(counts.retired_silent, 0);
            assert_eq!(counts.retired_closed, 0);
        }
        let control = tokio::time::timeout(
            Duration::from_secs(5),
            node.ask_on(&ep, &peer, &Request::Sessions),
        )
        .await;
        let held_id = node
            .wires
            .live(&peer.id, wires::Proto::Main)
            .map(|conn| conn.stable_id());
        ep.close().await;
        server.close().await;
        let task = serving.0.take().unwrap();
        task.abort();
        let _ = task.await;

        assert!(
            matches!(control, Ok(Ok(Response::SessionRows { .. }))),
            "another request must still use the healthy wire"
        );
        assert_eq!(held_id, Some(shared.stable_id()));
        assert_eq!(
            requests.load(Ordering::SeqCst),
            3,
            "warmup, cancelled read and independent control only"
        );
        assert_eq!(node.wires.counts.snapshot().dial_failed, 0);
        drop((freeze, freeze_seen));
        assert!(ended, "accepted early answer ignored the caller's deadline");
        assert!(
            stream_stopped,
            "accepted early answer outlived its cancelled caller"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_call_deadline_bounds_waiting_for_another_dial_without_blaming_the_peer() {
        let (_root, node, peer, ep) = fixture().await;
        let lock = node.wires.dial_lock(&peer.id, wires::Proto::Main);
        let held = lock.lock().await;
        let by = std::time::Instant::now() + Duration::from_millis(40);
        let answer = tokio::time::timeout(
            Duration::from_millis(500),
            node.line_to_by(&ep, &peer, wires::Proto::Main, Some(by)),
        )
        .await;
        ep.close().await;

        assert!(
            answer.is_ok(),
            "waiting for the dial lock outlived the caller"
        );
        assert!(
            matches!(answer.unwrap(), Err(DialFailure::CallerExpired)),
            "caller expiry is distinct from a failed peer dial"
        );
        assert!(
            held.is_none(),
            "the active dial's shared result is untouched"
        );
        assert_eq!(node.wires.counts.snapshot().dial_failed, 0);
        assert_eq!(node.wires.link(&peer.id).down, None);
        assert_eq!(node.wires.backing_off(&peer.id), None);
        drop(held);
        let expired = node
            .line_to_by(&ep, &peer, wires::Proto::Main, Some(by))
            .await;
        assert!(matches!(expired, Err(DialFailure::CallerExpired)));
        assert_eq!(node.wires.counts.snapshot().dialed, 0);
        assert_eq!(node.wires.counts.snapshot().dial_failed, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_early_call_deadline_bounds_waiting_for_another_dial() {
        let (_root, node, peer, ep) = fixture().await;
        let lock = node.wires.dial_lock(&peer.id, wires::Proto::Main);
        let held = lock.lock().await;
        let by = std::time::Instant::now() + Duration::from_millis(40);
        let answer = tokio::time::timeout(
            Duration::from_millis(500),
            node.ask_early(&ep, &peer, &Request::Sessions, Some(by)),
        )
        .await;
        ep.close().await;

        assert!(
            answer.is_ok(),
            "early-data lock admission outlived the caller"
        );
        assert!(matches!(
            answer.unwrap(),
            Early::Failed(DialFailure::CallerExpired)
        ));
        assert!(held.is_none());
        assert_eq!(node.wires.counts.snapshot().dial_failed, 0);
        assert_eq!(node.wires.link(&peer.id).down, None);
        assert_eq!(node.wires.backing_off(&peer.id), None);
        drop(held);
        assert!(matches!(
            node.ask_early(&ep, &peer, &Request::Sessions, Some(by))
                .await,
            Early::Failed(DialFailure::CallerExpired)
        ));
        assert_eq!(node.wires.counts.snapshot().dialed, 0);
        assert_eq!(node.wires.counts.snapshot().dial_failed, 0);
    }

    /// **A dial never outlasts QUIC's own idle timeout** (net-dial B5): a
    /// machine once measured slow — 2.6 s on a relay, turing 2026-10-20 —
    /// was given 12 × that, capped at 60 s, so QUIC's 30 s 「timed out」
    /// ended every dial to it before khor's own deadline could.
    #[test]
    fn a_slow_round_trip_once_measured_does_not_outlast_quic() {
        let quic_idle = Duration::from_secs(30);
        assert!(dial_within(Duration::from_millis(2600), false, None) < quic_idle);
        assert_eq!(
            dial_within(Duration::ZERO, false, None),
            DIAL_TIMEOUT,
            "nothing measured: the budget dials always had"
        );
        assert_eq!(
            dial_within(Duration::from_millis(1500), false, None),
            Duration::from_secs(18),
            "a slow road that answers gets its twelve"
        );
        assert_eq!(
            dial_within(Duration::from_millis(100), true, None),
            Duration::from_secs(3),
            "its relay said it left: short"
        );
        let by = tokio::time::Instant::now() + Duration::from_secs(2);
        assert!(
            dial_within(Duration::from_secs(1), false, Some(by)) <= Duration::from_secs(2),
            "inside the caller's deadline"
        );
    }

    async fn observe_scoped_ask(budget: Duration, advance: Duration) -> (bool, u64) {
        let (_root, node, peer, ep) = fixture().await;
        let node = std::sync::Arc::new(node);
        let lock = node.wires.dial_lock(&peer.id, wires::Proto::Main);
        let held = lock.lock().await;
        tokio::time::pause();
        let by = tokio::time::Instant::now() + budget;
        let (entered, ready) = tokio::sync::oneshot::channel();
        let requester = node.clone();
        let endpoint = ep.clone();
        let mut ask = tokio::spawn(crate::deadline::scope(by, async move {
            let _ = entered.send(());
            requester.ask_on(&endpoint, &peer, &Request::Sessions).await
        }));
        ready.await.unwrap();
        tokio::time::advance(advance).await;
        // Let a ready caller finish; otherwise advance only this small
        // observation allowance, rather than auto-advancing to its full budget.
        let observed = tokio::time::timeout(Duration::from_millis(5), &mut ask).await;
        let finished = observed.is_ok();
        let returned_error = matches!(observed, Ok(Ok(Err(_))));
        if !finished {
            ask.abort();
            let _ = ask.await;
        }
        tokio::time::resume();
        ep.close().await;
        assert!(!finished || returned_error);
        assert!(held.is_none());
        (finished, node.wires.counts.snapshot().dial_failed)
    }

    #[tokio::test]
    async fn a_scoped_operation_deadline_reaches_the_actual_ask() {
        let (finished, failed) =
            observe_scoped_ask(Duration::from_millis(40), Duration::from_millis(50)).await;
        assert!(finished, "ask_on ignored the operation's remaining budget");
        assert_eq!(failed, 0);
    }

    #[tokio::test]
    async fn a_long_scoped_operation_keeps_its_budget_past_twenty_eight_seconds() {
        let (finished, failed) =
            observe_scoped_ask(Duration::from_secs(300), Duration::from_secs(29)).await;
        assert!(
            !finished,
            "ask_on replaced the long operation's budget with a fresh 28 seconds"
        );
        assert_eq!(failed, 0);
    }
}

#[cfg(test)]
mod deafness {
    //! The DeafWatch alone: pure verdicts on an injected clock — no
    //! sockets, no sleeping. The end-to-end half of 批23's verdict is
    //! clinical — the fix was deployed onto a serve that was actually
    //! deaf at the time (2026-08-20, Mac).

    use super::*;
    use std::time::Instant;

    fn all_dead() -> Vec<(String, Result<String, String>)> {
        vec![
            ("a".into(), Err("dial timed out".into())),
            ("b".into(), Err("refused".into())),
        ]
    }

    #[test]
    fn deafness_is_concluded_by_elapsed_time_and_not_before() {
        let mut w = DeafWatch::new();
        let t0 = Instant::now();
        assert!(
            !w.observe_at(&all_dead(), t0),
            "the first failing round starts the clock"
        );
        assert!(
            !w.observe_at(&all_dead(), t0 + DEAF_AFTER - Duration::from_secs(1)),
            "one second short of the budget is not deafness"
        );
        assert!(
            w.observe_at(&all_dead(), t0 + DEAF_AFTER),
            "the budget spent in silence is"
        );
    }

    /// Round NET-11: tries at new ears, once the hearing test says they
    /// are needed, come 4, 8, 16 and then every 30 minutes — never every
    /// DEAF_AFTER.
    #[test]
    fn tries_at_new_ears_back_off_to_half_an_hour() {
        let min = |m: u64| Duration::from_secs(m * 60);
        assert_eq!(
            [1, 2, 3, 4, 5, 40].map(super::deaf_wait),
            [min(4), min(8), min(16), min(30), min(30), min(30)]
        );
    }

    #[test]
    fn one_answer_resets_the_clock() {
        let mut w = DeafWatch::new();
        let t0 = Instant::now();
        assert!(!w.observe_at(&all_dead(), t0));
        let mut mixed = all_dead();
        mixed.push(("c".into(), Ok("synced".into())));
        assert!(
            !w.observe_at(&mixed, t0 + DEAF_AFTER * 2),
            "an answered round is not deafness, however late it lands"
        );
        let t1 = t0 + DEAF_AFTER * 3;
        assert!(
            !w.observe_at(&all_dead(), t1),
            "the clock must restart after the answer"
        );
        assert!(!w.observe_at(&all_dead(), t1 + DEAF_AFTER - Duration::from_secs(1)));
        assert!(w.observe_at(&all_dead(), t1 + DEAF_AFTER));
    }

    #[test]
    fn few_but_slow_rounds_still_read_as_deafness() {
        // Rounds are not SYNC_EVERY apart when everyone is down: each
        // visit waits out its dial budget, so two rounds can span many
        // minutes. The verdict follows the wall clock, not the round
        // count — the retired 24-round rule measured eight minutes.
        let mut w = DeafWatch::new();
        let t0 = Instant::now();
        assert!(!w.observe_at(&all_dead(), t0));
        assert!(
            w.observe_at(&all_dead(), t0 + DEAF_AFTER * 4),
            "the second round already lands past the budget"
        );
    }

    #[test]
    fn roadless_devices_and_empty_meshes_never_read_as_deafness() {
        let mut w = DeafWatch::new();
        let roadless: Vec<(String, Result<String, String>)> =
            vec![("ghost".into(), Err(msg::no_roads_reported().into()))];
        let t0 = Instant::now();
        for i in 0..48u32 {
            let now = t0 + DEAF_AFTER * i;
            assert!(
                !w.observe_at(&roadless, now),
                "a device with no roads cannot count"
            );
            assert!(!w.observe_at(&[], now), "a mesh of one has nobody to miss");
        }
    }
}

#[cfg(test)]
mod rows_by_change {
    //! `SessionRowsSince` alone (round NET-6): what a change carries and
    //! that the rebuild is the whole, byte for byte.

    use super::*;
    use khor_core::{DeviceId, Session, SessionId, State};

    fn row(id: &str, command: &str) -> Session {
        Session {
            observation: None,
            can_control: false,
            activity: Vec::new(),
            id: SessionId(id.into()),
            kind: khor_core::Kind(khor_core::kind::SHELL.into()),
            title: id.into(),
            home: DeviceId([1; 32]),
            state: Some(khor_core::StateStamp {
                state: State::Busy,
                at: khor_core::Millis(1),
            }),
            unread: 0,
            place: None,
            mux: false,
            doing: Some(khor_core::Doing {
                command: Some(command.into()),
                running: true,
                ..Default::default()
            }),
            dead: false,
            unbacked: false,
            category: None,
            last: None,
            via: None,
            term: true,
        }
    }

    /// A busy session's next command is one row on the wire, not six;
    /// the rebuild is the whole answer, digest for digest.
    #[test]
    fn a_busy_rows_next_command_carries_that_row_alone() {
        let was: Vec<Session> = (0..6)
            .map(|k| row(&format!("shell/{k}"), "sleep 3600"))
            .collect();
        let mut now = was.clone();
        now[5] = row("shell/5", "make test --shard 2");
        let (order, changed) = rows_since(&was, &now).unwrap();
        assert_eq!(changed.len(), 1, "only the busy row");
        assert!(order.is_empty(), "and no order: it is the one held");
        let whole = proto::encode(&Response::SessionRows { rows: now.clone() }).unwrap();
        let since = proto::encode(&Response::SessionRowsSince {
            order: order.clone(),
            rows: changed.clone(),
            full: serde_bytes::ByteBuf::from(reading_digest(&whole)),
        })
        .unwrap();
        assert!(
            since.len() * 2 < whole.len(),
            "the change {} B against the whole {} B",
            since.len(),
            whole.len()
        );

        // On a desk of 109 rows (the term lane's), the change is still one
        // row's size: the ids are not on it.
        let many: Vec<Session> = (0..109)
            .map(|k| row(&format!("shell/{k:016x}"), "sleep 3600"))
            .collect();
        let mut busy = many.clone();
        busy[108] = row("shell/000000000000006c", "make test --shard 3");
        let (many_order, many_changed) = rows_since(&many, &busy).unwrap();
        let many_since = proto::encode(&Response::SessionRowsSince {
            order: many_order.clone(),
            rows: many_changed.clone(),
            full: serde_bytes::ByteBuf::from(vec![0; 16]),
        })
        .unwrap();
        assert!(
            many_since.len() < 600,
            "one busy row among 109 is {} B on the wire",
            many_since.len()
        );
        assert_eq!(
            rows_rebuilt(&many, &many_order, many_changed).unwrap(),
            busy
        );
        let rebuilt = rows_rebuilt(&was, &order, changed).unwrap();
        let again = proto::encode(&Response::SessionRows { rows: rebuilt }).unwrap();
        assert_eq!(reading_digest(&again), reading_digest(&whole));
    }

    /// A row gone and a row new, in a new order; a repeated id is no change.
    #[test]
    fn rows_that_come_go_and_move_rebuild_in_order() {
        let was = vec![row("a", "x"), row("b", "y"), row("c", "z")];
        let now = vec![row("c", "z"), row("d", "w"), row("a", "x")];
        let (order, changed) = rows_since(&was, &now).unwrap();
        assert_eq!(
            changed.iter().map(|r| r.id.0.as_str()).collect::<Vec<_>>(),
            ["d"]
        );
        assert_eq!(rows_rebuilt(&was, &order, changed).unwrap(), now);
        assert!(rows_since(&was, &[row("a", "x"), row("a", "y")]).is_none());
        assert!(
            rows_since(&was, &[]).is_none(),
            "every row gone is sent whole"
        );
        assert!(
            rows_rebuilt(&was, &["e".to_owned()], vec![]).is_none(),
            "an id in neither"
        );
    }
}

#[cfg(test)]
mod handoff_recovery {
    use super::handoff_replacement;
    use std::io::{Error, ErrorKind};

    #[tokio::test]
    async fn a_refused_foreground_listener_gets_a_new_accepting_port() {
        let old = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let old_port = old.local_addr().unwrap().port();
        // Inject the result of the resumed listener's loopback probe. No
        // raw-fd close is needed, which could close an unrelated test's fd.
        let fresh = handoff_replacement(Err(Error::from(ErrorKind::ConnectionRefused)))
            .await
            .unwrap()
            .expect("a refused listener must be repaired");
        let new_addr = fresh.local_addr().unwrap();
        assert_ne!(new_addr.port(), old_port);
        let connected = tokio::net::TcpStream::connect(new_addr).await.unwrap();
        let accepted = fresh.accept().await.unwrap();
        drop((connected, accepted));
    }

    #[tokio::test]
    async fn healthy_or_unproven_listeners_are_never_discarded() {
        assert!(handoff_replacement(Ok(())).await.unwrap().is_none());
        for kind in [
            ErrorKind::TimedOut,
            ErrorKind::PermissionDenied,
            ErrorKind::Interrupted,
        ] {
            let error = handoff_replacement(Err(Error::from(kind)))
                .await
                .unwrap_err();
            assert_eq!(error.kind(), kind);
        }
    }
}

#[cfg(test)]
mod current_inventory {
    use super::*;

    #[test]
    fn a_general_refusal_remains_an_error_with_its_reason() {
        let why = "invalid document inventory";
        let error = versions_answer(Response::Refused { why: why.into() }).unwrap_err();
        assert_eq!(error, why);
    }

    #[test]
    fn only_an_inventory_answer_supplies_document_versions() {
        let sent = Response::Versions {
            docs: vec![(
                "pins".into(),
                DocumentInventory::Version {
                    version: b"current-vector".to_vec().into(),
                },
            )],
            readings: vec![("sessions".into(), serde_bytes::ByteBuf::from(vec![1, 2, 3]))],
        };
        let decoded = proto::decode(&proto::encode(&sent).unwrap()).unwrap();
        let (docs, readings) = versions_answer(decoded).unwrap();
        assert_eq!(
            docs,
            [(
                "pins".into(),
                DocumentInventory::Version {
                    version: b"current-vector".to_vec().into()
                }
            )]
        );
        assert_eq!(readings[0].1.as_ref(), [1, 2, 3]);
        assert!(
            versions_answer(Response::Vouched {
                reply: proto::VouchReply {
                    operation: [0; 32],
                    phase: proto::VouchPhase::Vouched
                }
            })
            .is_err()
        );
    }

    #[test]
    fn inventory_failure_crosses_the_wire_with_its_document_and_reason() {
        let sent = Response::Versions {
            docs: vec![(
                "accounts".into(),
                DocumentInventory::Failed {
                    why: "cannot read accounts".into(),
                },
            )],
            readings: Vec::new(),
        };
        let decoded = proto::decode(&proto::encode(&sent).unwrap()).unwrap();
        let (docs, _) = versions_answer(decoded).unwrap();
        assert_eq!(
            docs,
            [(
                "accounts".into(),
                DocumentInventory::Failed {
                    why: "cannot read accounts".into()
                }
            )]
        );
    }

    #[test]
    fn admission_failure_has_a_distinct_wire_response() {
        let sent = Response::InventoryNotAdmitted {
            why: "caller is outside the roster".into(),
        };
        let decoded = proto::decode(&proto::encode(&sent).unwrap()).unwrap();
        assert!(
            matches!(&decoded, Response::InventoryNotAdmitted { why } if why == "caller is outside the roster")
        );
        assert_eq!(
            versions_answer(decoded).unwrap_err(),
            "caller is outside the roster"
        );
    }

    #[test]
    fn separated_epochs_cannot_describe_a_round_as_up_to_date() {
        let mut progress = SyncProgress::default();
        progress.apart.push("devices".into());
        let description = progress.finish().unwrap().description();
        assert_eq!(description, msg::sync_partly_apart(0, "devices"));
        assert_ne!(description, msg::nothing_to_move());
    }

    #[test]
    fn pending_and_mixed_rounds_describe_the_actual_remaining_documents() {
        let mut progress = SyncProgress::default();
        progress.pending.push("devices".into());
        assert_eq!(
            progress.finish().unwrap().description(),
            msg::sync_partly_pending(0, "devices")
        );
        let mut progress = SyncProgress::default();
        progress.moved = 123;
        progress.pending.push("devices".into());
        progress.apart.push("titles".into());
        assert_eq!(
            progress.finish().unwrap().description(),
            msg::sync_partly_pending_and_apart(123, "devices", "titles")
        );
        let mut progress = SyncProgress::default();
        progress.pending.push("devices".into());
        progress.fail("pins failed".into());
        assert_eq!(progress.finish().err().as_deref(), Some("pins failed"));
    }

    #[test]
    fn independent_failures_keep_the_first_reason() {
        let mut progress = SyncProgress::default();
        progress.fail("devices failed".into());
        progress.moved += 12;
        progress.fail("titles failed".into());
        assert_eq!(progress.finish().err().as_deref(), Some("devices failed"));
    }
}

impl Node {
    pub(crate) async fn installation_for_owner(
        self: std::sync::Arc<Self>,
        machine: String,
    ) -> Result<crate::updates::InstallationInfo, String> {
        self.require_serving()?;
        let ep = self
            .current_ears()
            .ok_or_else(|| msg::reach_needs_serve().to_owned())?;
        let node = self.clone();
        crate::face_updates::run(
            self,
            "machine installation inspection timed out",
            Box::pin(async move { node.installation_with(&ep, &machine).await }),
        )
        .await
    }

    pub(crate) async fn upgrade_for_owner(
        self: std::sync::Arc<Self>,
        machine: String,
        request: crate::updates::UpgradeRequest,
    ) -> Result<crate::updates::UpgradeOutcome, String> {
        self.require_serving()?;
        let ep = self
            .current_ears()
            .ok_or_else(|| msg::reach_needs_serve().to_owned())?;
        let node = self.clone();
        crate::face_updates::run(
            self,
            "machine update timed out; check its installed version before retrying",
            Box::pin(async move { node.upgrade_with(&ep, &machine, request).await }),
        )
        .await
    }

    pub async fn installation_on(
        &self,
        machine: &str,
    ) -> Result<crate::updates::InstallationInfo, String> {
        if self.update_target(machine)?.is_none() {
            return crate::updates::installation_info().await;
        }
        if let Some(ep) = self.current_ears() {
            return self.installation_with(&ep, machine).await;
        }
        match self
            .via_serve(ipc::Op::InspectMachineInstallation {
                machine: machine.into(),
            })
            .await
        {
            Some(Ok(ipc::Reply::MachineInstallation { installation })) => Ok(installation),
            Some(Ok(ipc::Reply::Refused { why })) | Some(Err(why)) => Err(why),
            Some(Ok(_)) => Err("resident returned an unexpected installation reply".into()),
            None => Err("start Khor on this machine before inspecting another machine".into()),
        }
    }

    async fn installation_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
    ) -> Result<crate::updates::InstallationInfo, String> {
        let Some(target) = self.update_target(machine)? else {
            return crate::updates::installation_info().await;
        };
        let connection = self.dial_update(ep, &target).await?;
        tokio::time::timeout(
            ipc::DEADLINE_TRANSFER,
            crate::update_wire::describe(&connection),
        )
        .await
        .map_err(|_| "machine installation inspection timed out".to_owned())?
    }

    async fn dial_update(
        &self,
        ep: &iroh::Endpoint,
        target: &DeviceInfo,
    ) -> Result<iroh::endpoint::Connection, String> {
        self.dial(
            ep,
            &target.id,
            &target.addrs,
            endpoint::UPDATE_ALPN,
            crate::deadline::current(),
            DIAL_TIMEOUT,
        )
        .await
        .map_err(|e| unreached_words(&target.shown(), e))
    }

    pub async fn upgrade_on(
        &self,
        machine: &str,
        request: crate::updates::UpgradeRequest,
    ) -> Result<crate::updates::UpgradeOutcome, String> {
        if self.update_target(machine)?.is_none() {
            return crate::updates::upgrade_local(request, crate::updates::update_trust()?, |_| {})
                .await;
        }
        if let Some(ep) = self.current_ears() {
            return self.upgrade_with(&ep, machine, request).await;
        }
        match self
            .via_serve(ipc::Op::UpgradeMachine {
                machine: machine.into(),
                request,
            })
            .await
        {
            Some(Ok(ipc::Reply::MachineUpgraded { outcome })) => Ok(outcome),
            Some(Ok(ipc::Reply::Refused { why })) | Some(Err(why)) => Err(why),
            Some(Ok(_)) => Err("resident returned an unexpected update reply".into()),
            None => Err("start Khor on this machine before updating another machine".into()),
        }
    }

    async fn upgrade_with(
        &self,
        ep: &iroh::Endpoint,
        machine: &str,
        request: crate::updates::UpgradeRequest,
    ) -> Result<crate::updates::UpgradeOutcome, String> {
        let Some(target) = self.update_target(machine)? else {
            return crate::updates::upgrade_local(request, crate::updates::update_trust()?, |_| {})
                .await;
        };
        let connection = self.dial_update(ep, &target).await?;
        tokio::time::timeout(
            ipc::DEADLINE_TRANSFER,
            crate::update_wire::upgrade(
                &connection,
                request,
                &self.root().join(".khor/update-transfers"),
            ),
        )
        .await
        .map_err(|_| {
            "machine update timed out; check its installed version before retrying".to_owned()
        })?
    }

    fn update_target(&self, machine: &str) -> Result<Option<DeviceInfo>, String> {
        if machine.is_empty() || machine == self.device_str() {
            return Ok(None);
        }
        if let Some(target) = self.devices()?.into_iter().find(|row| row.id == machine) {
            return Ok(Some(target));
        }
        let (channel, home) = self.resolve(machine)?;
        if home == self.device() {
            return Ok(None);
        }
        self.devices_loaded()?
            .doc
            .by_name(&channel)
            .map(Some)
            .ok_or_else(|| "machine left the paired device table".into())
    }

    async fn serve_updates(
        self: std::sync::Arc<Self>,
        connection: iroh::endpoint::Connection,
    ) -> Result<(), String> {
        let remote = connection.remote_id().to_string();
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        while let Ok((send, recv)) = connection.accept_bi().await {
            let paired = !self.paused()
                && !crate::pause::peer_on(self.root(), &remote)
                && matches!(self.link_admission(&remote).await, Ok(Ok(())));
            let permit = permits
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| e.to_string())?;
            let node = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let _ = tokio::time::timeout(
                    ipc::DEADLINE_TRANSFER,
                    crate::face_updates::serve(node, send, recv, paired),
                )
                .await;
            });
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "link_storage_isolation_tests.rs"]
mod storage_isolation_tests;

#[cfg(test)]
#[test]
fn recovery_peer_reuses_a_validated_snapshot_and_refreshes_published_changes() {
    let root = crate::testdir::TempTree::fresh("recovery-peer-snapshot");
    let node = Node::open_as(root.path(), "recovery-peer-test").unwrap();
    let dir = khor_sync::devices::devices_dir(&root.path());
    node.recovery_peer(node.device()).unwrap();
    let reads = khor_sync::store::reads_of(&dir);
    for _ in 0..3 {
        node.recovery_peer(node.device()).unwrap();
    }
    assert_eq!(khor_sync::store::reads_of(&dir), reads);

    let loaded = khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(
        &dir,
        node.peer.wrapping_add(1),
    )
    .unwrap();
    loaded
        .doc
        .set_label(node.device_str(), "published label")
        .unwrap();
    let mut store = loaded.store;
    store.flush(&loaded.doc).unwrap();
    assert_eq!(
        node.recovery_peer(node.device()).unwrap().label.as_deref(),
        Some("published label")
    );
}
