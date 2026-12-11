//! The GUI's data layer: the same khor-node calls the CLI makes, shaped
//! into rows the frontend can render. Two skins share this module — the
//! tauri commands (apps/gui/src-tauri) and the dev bridge (`bridge`
//! bin) — so what the browser verifies is what the app ships. The LAN
//! listener a phone opens will be the third; [`api`] is the table it
//! will dispatch through, moved out of the bridge ahead of it (批⑦).
//!
//! No judgment lives here: words, ordering, unread all come from the
//! node. The GUI must not re-derive any of it (docs/UX.md 状态呈现).

pub mod acs;
pub mod add;
pub mod agents;
pub mod api;
mod attachments;
pub mod chat;
pub mod client;
pub mod code;
pub mod command_queue;
mod connection;
pub mod console;
pub mod console_complete;
pub mod file_handoff;
pub mod files;
pub mod git;
pub mod history_export;
pub mod import;
pub use attachments::{AttachmentKind, attachment_begin, attachment_counts};
pub mod launch;
pub mod miss;
pub mod qr;
pub mod recents;
pub mod rejoin;
pub mod resource_preview;
pub mod subscriptions;
pub mod tabs;
mod takeover_owner;
pub mod term;
pub mod updates;
pub mod web;
pub mod workspaces;

use std::path::Path;

pub use khor_core::QuotaAnswer;
use khor_core::map::{self, Seat};
use khor_node::face_accounts::{self, AccountEdit};
use khor_node::face_edits::{self, DeviceEdit, SessionEdit};
use khor_node::face_network::{self, Action as NetworkAction};
pub use khor_node::face_reads::{RowEnding, SessionRow, SourceTag};
use khor_node::{Avatar, Node, SessionId, Usage, Vitals};
use serde::Serialize;
use ts_rs::TS;

/// A machine's watched directories and how old that answer is — the
/// two axes `VitalsReading` keeps apart, for the rows of `Request::Watched`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct WatchedReading {
    pub rows: Vec<khor_core::WatchedDir>,
    #[ts(type = "number")]
    pub age_ms: u64,
}

/// The relay screen's whole answer: what this machine uses, and which
/// part of it the user put there.
///
/// **Two lists rather than one, and the split is the point.** `in_use`
/// is what the machine binds with — the built-in tier, `KHOR_RELAY`, and
/// the user's own, merged. `mine` is the only part a control can remove.
/// A screen given just `in_use` shows rows whose delete button has to be
/// greyed out with no explanation; a screen given just `mine` is empty
/// on a fresh machine and says nothing about the relay the connection is
/// actually standing on.
pub use khor_node::face_network::RelayChoices;

/// 直连占比 on the 网络 page (docs/CONNECT.md 度量与验收): of the dials
/// the resident made lately that settled on a road, how many went
/// direct — every far machine together.
///
/// **The two numbers, not the percentage**: the screen writes the share
/// and how many dials it is out of, and 「100%」 of one dial is not the
/// same reading as 100% of twenty.
#[derive(Debug, Clone, Serialize, TS)]
pub struct RoadShare {
    pub direct: u32,
    pub settled: u32,
    /// Why there is no reading, when there is none: `"no-serve"` (no
    /// resident here, so nothing has been dialling) or `"unanswered"`
    /// (a resident that did not answer the question). `None` when the
    /// resident answered — `settled` may still be 0 then, meaning it
    /// has not dialled anybody since it started.
    pub unread: Option<String>,
}

/// **This machine's connections**, for the 网络 page's 连接 group (round
/// NET-2): `khor_core::ConnectionsView` with names on the machines.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Connections {
    pub home_relay: Option<String>,
    pub home_connected: bool,
    pub home_error: Option<String>,
    /// 首选中继, or `None` for the nearest.
    pub preferred_relay: Option<String>,
    pub relays: Vec<RelayRow>,
    pub peers: Vec<PeerRow>,
    /// Why there is nothing to show: `"no-serve"` or `"unanswered"`.
    pub unread: Option<String>,
}

/// One relay and its measured round trip.
#[derive(Debug, Clone, Serialize, TS)]
pub struct RelayRow {
    pub url: String,
    #[ts(type = "number | null")]
    pub rtt_ms: Option<u64>,
}

/// One machine's connection, named.
#[derive(Debug, Clone, Serialize, TS)]
pub struct PeerRow {
    pub id: String,
    pub shown: String,
    /// `khor_core::Hop`'s key.
    pub hop: String,
    #[ts(type = "number | null")]
    pub heard_ms: Option<u64>,
    #[ts(type = "number | null")]
    pub rtt_ms: Option<u64>,
    pub last_failure: Option<String>,
    #[ts(type = "number | null")]
    pub failure_ago_ms: Option<u64>,
    #[ts(type = "number")]
    pub failed: u64,
    #[ts(type = "number")]
    pub unanswered: u64,
}

/// **Every machine's try at one address** (round ROAD-1, 全网谁够得着):
/// `khor_core::ReachView` with names on the machines and the key shown
/// as OpenSSH prints it.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ReachReport {
    pub host: String,
    pub port: u16,
    /// This machine first, then the table's order; satellites left out.
    pub rows: Vec<ReachRow>,
    /// The entrance's device id: the lowest ms among the reached, this
    /// machine on a tie.
    pub entrance: Option<String>,
    /// Two machines' known_hosts hold different keys for the name: it
    /// means a different machine from each.
    pub disagree: bool,
    /// The shown name of the machine in the table whose id is that host
    /// key (a satellite), when one is.
    pub known_as: Option<String>,
}

/// One machine's try.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ReachRow {
    pub id: String,
    pub shown: String,
    pub here: bool,
    pub outcome: khor_core::ReachOutcome,
    /// The TCP connect, whole ms.
    #[ts(type = "number | null")]
    pub ms: Option<u32>,
    /// The address its resolver gave and it tried.
    pub addr: Option<String>,
    /// The server's first line (`SSH-2.0-OpenSSH_9.6`).
    pub banner: Option<String>,
    /// `SHA256:<base64>`, as that machine's known_hosts holds it.
    pub host_key: Option<String>,
    /// Words for a failure, in this machine's language.
    pub why: Option<String>,
}

/// **The ProxyCommand through a khor machine** (round ROAD-1, 经由):
/// the ssh config line and the one-off ssh command, to show with a copy
/// button. khor never writes the user's ssh config.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ProxyLine {
    /// `ProxyCommand '<khor>' pipe --via '<machine>' %h %p`
    pub config_line: String,
    /// `ssh -o 'ProxyCommand=…' [-p port] '<host>'`
    pub command: String,
}

/// **One line of the connection journal** (`khor_node::journal`, NET-STABLE
/// 第一步): what this machine's resident saw on its way to another one,
/// in this language's words.
#[derive(Debug, Clone, Serialize, TS)]
pub struct JournalLine {
    #[ts(type = "number")]
    pub at: u64,
    /// `HH:MM:SS`, local.
    pub when: String,
    /// The far machine's name, or 本机 for this machine's own events.
    pub machine: String,
    pub text: String,
    /// Something going wrong: a failed dial, a wire retired, the home
    /// relay down.
    pub trouble: bool,
}

/// The journal of one machine by id, this machine's own events
/// interleaved, over the last `minutes`; read off the files, so it
/// answers with no resident.
pub async fn journal(root: &Path, machine: &str, minutes: u64) -> Result<Vec<JournalLine>, String> {
    khor_node::face_reads::journal(root, machine, minutes)
        .await
        .map(journal_rows)
}

fn journal_rows(rows: Vec<khor_node::journal::Line>) -> Vec<JournalLine> {
    rows.into_iter()
        .map(|l| JournalLine {
            at: l.at,
            when: l.when,
            machine: l.machine,
            text: l.text,
            trouble: l.trouble,
        })
        .collect()
}

/// 报告: every machine's last `minutes` frozen into one file under this
/// home (`Node::journal_report`); answers its path.
pub async fn journal_report(root: &Path, minutes: u64) -> Result<String, String> {
    khor_node::face_journal_report::write(root, minutes).await
}

/// [`ProxyLine`] for `host:port` through `machine`; `port` `None` is 22.
pub fn proxy_line(machine: &str, host: &str, port: Option<u16>) -> ProxyLine {
    let (config_line, command) =
        khor_node::pipe::proxy_line(machine, host, khor_node::reach::port_or_ssh(port));
    ProxyLine {
        config_line,
        command,
    }
}

/// Every machine's try at `host:port` (`Node::reach_probe`); `port`
/// `None` is ssh's 22. With no resident it binds an endpoint of its own
/// and still asks everyone; an error is a probe that could not run at
/// all (no address given, the resident's hand-off failed).
pub async fn reach_probe(
    root: &Path,
    host: String,
    port: Option<u16>,
) -> Result<ReachReport, String> {
    reach_probe_with(root, None, host, port).await
}

pub(crate) async fn reach_probe_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
    host: String,
    port: Option<u16>,
) -> Result<ReachReport, String> {
    let port = khor_node::reach::port_or_ssh(port);
    let mode = khor_node::face_reach::NamesAt::BeforeBestEffort;
    let probe = if let Some(node) = node {
        khor_node::face_live::reach(node, host, port, mode).await?
    } else {
        match khor_node::face_reach::on_resident(root, &host, port, mode).await? {
            Some(probe) => probe,
            None => {
                let node = std::sync::Arc::new(open_async(root).await?);
                khor_node::face_reach::legacy(node, &host, port, mode).await?
            }
        }
    };
    Ok(reach_report(probe))
}

pub(crate) fn reach_report(probe: khor_node::face_reach::View) -> ReachReport {
    let devices = probe.names;
    let local = probe.local;
    let shown = |id: &str| {
        devices
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.shown().to_owned())
            .unwrap_or_else(|| id.chars().take(8).collect())
    };
    let view = probe.view;
    let known_as = view
        .rows
        .iter()
        .filter_map(|(_, s)| s.host_key.as_deref())
        .find_map(|k| {
            devices
                .iter()
                .find(|d| d.id == k)
                .map(|d| d.shown().to_owned())
        });
    ReachReport {
        rows: view
            .rows
            .iter()
            .map(|(id, s)| ReachRow {
                shown: shown(id),
                here: id == &local,
                id: id.clone(),
                outcome: s.outcome,
                ms: s.ms,
                addr: s.addr.clone(),
                banner: s.banner.clone(),
                host_key: s.host_key.as_deref().map(khor_node::reach::shown_key),
                why: s.why.clone(),
            })
            .collect(),
        host: view.host,
        port: view.port,
        entrance: view.entrance,
        disagree: view.disagree,
        known_as,
    }
}

/// A face is on screen, or stopped being (`Node::face_is_here`): the
/// resident's pump beats every 5 s while one is and every 30 s while none
/// is, and gives a face that arrives a round at once (round NET-6). With
/// no resident there is nobody to tell, and that is not an error.
pub async fn face_here(root: &Path, visible: bool) -> Result<(), String> {
    face_here_with(root, None, visible).await
}

pub(crate) async fn face_here_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
    visible: bool,
) -> Result<(), String> {
    match node {
        Some(node) => {
            node.require_serving()?;
            let _ = khor_node::face_live::face_here(node, visible).await;
        }
        None => {
            let _ = khor_node::NodeClient::new(root).face_is_here(visible).await;
        }
    }
    Ok(())
}

/// A machine's page was opened (`Node::visit`): the resident has a round
/// with it now, past its backoff (NET-STABLE 第二步). With no resident
/// there is nobody to tell, and that is not an error.
pub async fn visit(root: &Path, machine: &str) -> Result<(), String> {
    visit_with(root, None, machine).await
}

pub(crate) async fn visit_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
    machine: &str,
) -> Result<(), String> {
    match node {
        Some(node) => {
            node.require_serving()?;
            let _ = khor_node::face_live::visit(node, machine.to_owned()).await;
        }
        None => {
            let _ = khor_node::NodeClient::new(root).visit(machine).await;
        }
    }
    Ok(())
}

/// **立即重试** (NOTICE-BRIEF): a session reconnecting to `machine` is
/// tried at once — every rejoin's wait cut short ([`rejoin::kick`]) and
/// the machine dialled past its backoff ([`visit`], a person's act).
pub async fn rejoin_now(root: &Path, machine: &str) -> Result<(), String> {
    rejoin_now_with(root, None, machine).await
}

pub(crate) async fn rejoin_now_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
    machine: &str,
) -> Result<(), String> {
    if let Some(node) = &node {
        node.require_serving()?;
    }
    rejoin::kick();
    visit_with(root, node, machine).await
}

/// The connections, read off the resident (`Node::connections`).
pub async fn connections(root: &Path) -> Result<Connections, String> {
    connections_with(root, None).await
}

pub(crate) async fn connections_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
) -> Result<Connections, String> {
    let client = khor_node::NodeClient::new(root);
    let view = match &node {
        Some(node) => {
            node.require_serving()?;
            Ok(khor_node::face_live::connections(node.clone()).await?)
        }
        None => client.connections().await,
    };
    let v = match view {
        Ok(view) => view,
        Err(why) => {
            return Ok(connections_unread(
                why,
                client.configured_preferred_relay().await?,
            ));
        }
    };
    let devices = match node {
        Some(node) => khor_node::face_reads::resident_devices(node).await,
        None => khor_node::face_reads::devices(root).await,
    };
    let names: std::collections::HashMap<String, String> = devices
        .unwrap_or_default()
        .into_iter()
        .map(|device| (device.id, device.shown))
        .collect();
    Ok(connections_view(v, names))
}

pub(crate) fn connections_unread(
    why: khor_node::link::RoadsUnread,
    preferred_relay: Option<String>,
) -> Connections {
    Connections {
        home_relay: None,
        home_connected: false,
        home_error: None,
        preferred_relay,
        relays: Vec::new(),
        peers: Vec::new(),
        unread: Some(
            match why {
                khor_node::link::RoadsUnread::NoServe => "no-serve",
                khor_node::link::RoadsUnread::Unanswered => "unanswered",
            }
            .to_owned(),
        ),
    }
}

pub(crate) fn connections_view(
    v: khor_core::ConnectionsView,
    names: std::collections::HashMap<String, String>,
) -> Connections {
    Connections {
        home_relay: v.home_relay,
        home_connected: v.home_connected,
        home_error: v.home_error,
        preferred_relay: v.preferred_relay,
        relays: v
            .relays
            .into_iter()
            .map(|r| RelayRow {
                url: r.url,
                rtt_ms: r.rtt_ms,
            })
            .collect(),
        peers: v
            .peers
            .into_iter()
            .map(|p| PeerRow {
                shown: names
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_else(|| p.id.chars().take(8).collect()),
                id: p.id,
                hop: p.hop.key().to_owned(),
                heard_ms: p.heard_ms,
                rtt_ms: p.rtt_ms,
                last_failure: p.last_failure,
                failure_ago_ms: p.failure_ago_ms,
                failed: p.failed,
                unanswered: p.unanswered,
            })
            .collect(),
        unread: None,
    }
}

/// 首选中继: the relay to home on when reachable, or `None` for the
/// nearest. Takes effect on the resident's next bind.
pub async fn set_preferred_relay(root: &Path, url: Option<String>) -> Result<(), String> {
    face_network::request(root, NetworkAction::Preferred { url })
        .await?
        .into_changed()
}

/// One relay a write wants kept or added.
///
/// `token` is the key typed for **this** relay, and only the relay
/// being added carries one: `None` keeps whatever key is already stored
/// for that url (`Node::set_relays`).
pub use khor_node::face_network::RelayWant;

#[derive(Debug, Clone, Serialize, TS)]
pub struct DeviceRow {
    pub id: String,
    /// **The channel, not the name on the glass.** What the network
    /// files this machine under: the segment in `chat/<name>`, and the
    /// key `seen` and `pins` use for that window. Settled once per
    /// store (`Node::open_as`) and never edited, so a rename cannot
    /// strand a directory or a watermark.
    ///
    /// Anything a person reads comes from [`DeviceRow::shown`]. The
    /// split is deliberate and the failure directions are not
    /// symmetric: a screen that reaches for `name` by mistake shows the
    /// name khor used before renaming existed, while a key built from
    /// `shown` would move the moment somebody renamed the machine.
    pub name: String,
    /// The name to paint — the rename when there is one, else `name`.
    /// Resolved here rather than on the glass, so four screens cannot
    /// make four decisions (`DeviceInfo::shown`).
    pub shown: String,
    /// The rename itself, or `None` when nobody has renamed this
    /// machine. Only the editor needs it: it must open on what the
    /// person typed, and show an empty box on a machine wearing its own
    /// name rather than offering that name as something to edit.
    pub label: Option<String>,
    pub me: bool,
    /// Paused, **as this machine decided it**: on this machine's own row,
    /// `khor pause` (docs/MORE.md 暂停); on another machine's row, this
    /// machine has stopped talking to that one (SHELL.md 第五轮 第 3 条,
    /// `khor pause <机器>`). What another machine decided about its own
    /// talking is not a thing this one can know; what it sees is the
    /// road going quiet, which `hop` already says. Read off the files
    /// like `khor devices` reads them, so the rail, the card and the
    /// terminal are one answer.
    pub paused: bool,
    /// This machine's face, in **its own** reported palette. See
    /// `khor_node::Node::face_of`.
    pub face: Option<Avatar>,
    /// Pinned, network-wide. Same rule as `SessionRow::pinned`: a mark to
    /// paint, never an ordering to redo.
    pub pinned: bool,
    /// What that machine is doing, and how long ago it said so. `None`
    /// when it has never been reached — see [`VitalsReading`].
    pub vitals: Option<VitalsReading>,
    /// Which road this machine is using to reach that one right now
    /// (`khor_core::Hop`), as its key — the word is looked up at paint
    /// time like every other.
    ///
    /// **Rides the row rather than arriving on its own**, so the whole
    /// table describes one instant: asked per machine it would be one
    /// reading per round trip, and two rows would be two moments.
    ///
    /// `None` for this machine, and that is the type doing the work: a
    /// machine does not reach itself over the network, so there is no
    /// reading rather than an unreadable one. Carried as a word every
    /// face had to remember to hide, the first face that forgot would
    /// print 说不出 on the row for the computer it is running on.
    pub hop: Option<String>,
    /// How long since that machine was last heard on this one's wire to
    /// it, in ms (`khor_core::Link::heard_ms`) — liveness, on its own
    /// axis beside `hop`. A connected machine is heard every few seconds
    /// by keepalive alone, so this only says something once it stops;
    /// faces show it beside 未连接 as 「上次 N 分钟前」. `None` when it
    /// was never heard since the resident started, and for this machine.
    #[ts(type = "number | null")]
    pub heard_ms: Option<u64>,
    /// **The row's latency** (round NET-8, UX-15): the live wire's round
    /// trip in whole milliseconds, QUIC's own smoothed estimate
    /// (`khor_core::Link::rtt_ms`). `None` without a live wire — the row
    /// then says 无法获取 beside `heard_ms` — and for this machine, whose
    /// word is 本机.
    #[ts(type = "number | null")]
    pub rtt_ms: Option<u32>,
    /// **How long ago the attempt that failed was, while that machine is
    /// unreachable** (round NET-13, `khor_core::Link::down_ms`). `hop`
    /// `quiet` alone is idle — no live wire, nothing known to be wrong,
    /// and the next open dials it fine; only with this set is the
    /// machine unreachable, the row dimmed and 「无法获取」 said. `None`
    /// otherwise, from an older resident, and for this machine.
    #[ts(type = "number | null")]
    pub down_ms: Option<u64>,
    /// The last round trip measured to that machine, kept after its wire
    /// goes (`khor_core::Link::last_rtt_ms`): what an idle machine is
    /// drawn by, at half ink. `None` when never measured since the
    /// resident started, and for this machine.
    #[ts(type = "number | null")]
    pub last_rtt_ms: Option<u32>,
    /// **How long since the road `last_hop` says settled**, in ms (UX-48,
    /// `khor_core::Link::since_ms`): the row's bottom-right under the
    /// road word — the live wire's road, or with none live the road it last
    /// used. `None` when no wire to it ever settled since the resident
    /// started, and for this machine.
    #[ts(type = "number | null")]
    pub since_ms: Option<u64>,
    /// **The road the last settled wire was on**, live or gone, as its
    /// `[hop]` key (`direct` / `relay`, `khor_core::Link::last_hop`): what
    /// an idle machine's row says in place of "offline" (UX-48). `None` when no
    /// wire to it ever settled, from an older resident, and for this
    /// machine.
    pub last_hop: Option<String>,
    /// **Which relay, when `hop` is 中继** (round NET-8 addendum, UX-16's
    /// map): its host, and port when not the scheme's own
    /// (`relay.khor.cloud`, `101.200.80.77:3340`). `None` on a direct
    /// wire, without a live one, and for this machine.
    pub relay: Option<String>,
    /// **The machine in the middle, by name, when `hop` is `forwarded`**
    /// (the peer hop, NET-DIRECT; `khor_core::Link::via`): the row says
    /// 「通过 <via>」 and the machine page draws its two legs. `None`
    /// otherwise, from an older resident, and for this machine.
    pub via: Option<String>,
    /// The machine this satellite speaks through, by name (附属机器批)
    /// — `None` for every ordinary machine. Where `hop` answers "which
    /// road", this answers "whose road": a satellite has none of its
    /// own, so faces print 「通过 <sponsor>」 in the road's place.
    pub sponsor: Option<String>,
    /// An SSH 主机's jump host, as its row keeps it (`ssh_jump`, round
    /// join-a): the machine page draws it as the road's middle stop.
    /// `None` for a direct ssh road and for every khor 主机.
    pub ssh_jump: Option<String>,
    /// The directories this machine is asked to keep an eye on — the
    /// setting, as kept on its row in the device table (2026-09-06
    /// 关注目录). What the editor on the card starts from.
    pub watch: Vec<String>,
    /// What the machine last said about them, with its own age — a
    /// record apart from `vitals` because the two requests fail apart
    /// (`Node::cache_peer_watched`). `None` when it never answered: an
    /// older khor refuses the op, and no rows is not the same fact as
    /// no directories.
    pub watched: Option<WatchedReading>,
    /// Where files sent to it should land, as set on its row — `None`
    /// for the default (STORE-BRIEF phase 1). What 存储's location row
    /// shows and changes.
    pub receive_dir: Option<String>,
    /// Where they land now, absolute, as the machine itself resolved the
    /// setting — `None` from a khor that predates it. What 存储 lists.
    pub receive_at: Option<String>,
    /// The setting `receive_at` answers, as the machine last resolved it
    /// in full — `None` for the default. A `receive_dir` that differs is
    /// one the machine has not seen yet, and 存储 says so.
    pub receive_for: Option<String>,
    /// Why the setting fell back to the default, in the machine's own
    /// sentence; `None` when it took.
    pub receive_why: Option<String>,
    /// Where this machine sits when the network is drawn as a mandala
    /// (`khor_core::map`).
    ///
    /// **Derived here rather than by whoever paints it**, the same rule
    /// the face follows: a picture two ends work out separately is two
    /// pictures. It rides the row because a seat *is* a property of the
    /// placed machine — and because the seat of one depends on the whole
    /// set, which is a thing only the code building the whole set knows.
    pub seat: Seat,
    /// Whether this machine can host a session — `false` for a phone
    /// (docs/IOS.md 第二步). **The one fact every entry that needs a
    /// hosting machine reads**: new session there, VS Code there, the
    /// process table, the hooks; and on this machine's own row, the acts
    /// that need a computer under the face (a second window, an opener,
    /// a downloads folder). Said by the machine itself in the device
    /// table (`khor_sync::devices`' `hosts`), so it is the same answer on
    /// every machine looking; a machine that never said is a computer.
    pub hosts: bool,
    /// **Every road this machine reports** (round NET-12, the 我的 khor
    /// dial and its matrix): to whom, direct / by which relay / none, and
    /// the round trip. On this machine's own row they are its live wires,
    /// first-hand, as `rtt_ms` is; on another's, what that machine last
    /// wrote into the table — which moves only when a road changed kind
    /// and held, or its round trip moved by a quarter (`roadbook`). Empty
    /// for an older peer, which writes none: the face says 未知.
    pub roads: Vec<khor_node::Road>,
}

/// A machine's reading plus its age — the two axes docs/SESSION.md keeps
/// apart, here for a machine instead of a session.
///
/// **The age is not decoration and it is not optional.** A number with no
/// age is read as the present, so a machine that has been off since
/// yesterday would show yesterday's CPU as if it were now. This
/// machine's reading has an age too since 2026-09-25 (docs/SHELL.md
/// 第十六轮): it is the background sampler's last round, a few seconds
/// old at most, and no longer taken to answer the call.
///
/// The row carries `None` when the machine has never answered at all.
/// That is a third state on purpose: "not asked yet" and "asked an hour
/// ago" send a person to look at different things.
#[derive(Debug, Clone, Serialize, TS)]
pub struct VitalsReading {
    pub vitals: Vitals,
    #[ts(type = "number")]
    pub age_ms: u64,
    /// The strain words for memory, disk and video memory, minted here
    /// so the screen paints a judgment instead of making one (the
    /// thresholds and their reasons live on `khor_core::Fill::strain`).
    /// CPU and GPU utilisation carry no
    /// word on purpose: a pinned core is a machine doing its job, a full
    /// disk is a machine about to stop doing it.
    pub mem_strain: Option<khor_core::Strain>,
    pub disk_strain: Option<khor_core::Strain>,
    /// Video memory is a `Fill` like the other two — it has a "full" to
    /// be near — and it was the one the gauges whispered about while it
    /// screamed (仪表环出声批's causing case: a 90% VRAM ring wearing the
    /// same grey as a 2% CPU). Minted from the same `Fill::strain`, so
    /// the thresholds stay one fact in one place.
    pub vram_strain: Option<khor_core::Strain>,
    /// One word per volume, index-parallel with `vitals.volumes` —
    /// minted here like the three above, from the same `Fill::strain`,
    /// so the per-volume rows the card grew on 2026-09-02 paint the
    /// same judgment the single disk ring always did.
    pub volume_strains: Vec<Option<khor_core::Strain>>,
    /// Mount points whose numbers did not come in time this round — the
    /// row keeps its last numbers, or has none yet and is not drawn.
    /// Only ever filled for this machine (`khor_node::vitals::local`);
    /// a peer's reading crosses the wire without it.
    pub stale: Vec<String>,
}

impl VitalsReading {
    fn of(vitals: Vitals, age_ms: u64) -> VitalsReading {
        VitalsReading {
            stale: Vec::new(),
            mem_strain: vitals.mem.strain(),
            disk_strain: vitals.disk.and_then(|d| d.strain()),
            vram_strain: vitals
                .gpu
                .as_ref()
                .and_then(|g| g.mem)
                .and_then(|m| m.strain()),
            volume_strains: vitals.volumes.iter().map(|v| v.fill.strain()).collect(),
            vitals,
            age_ms,
        }
    }
}

#[cfg(test)]
mod vitals_reading_tests {
    use super::*;
    use khor_core::{Fill, Strain};

    /// Memory strained, disk fine, VRAM tight — pairwise asymmetric on
    /// purpose. A symmetric fixture would stay green with two
    /// assignments swapped, and a swap is the one mistake this
    /// constructor has room for. The words differ too (Critical vs
    /// Tight), so mem↔vram swapped also goes red.
    #[test]
    fn each_strain_word_comes_from_its_own_fill() {
        let v = Vitals {
            cpu_pct: 99.0, // pinned CPU carries no word, also on purpose
            cores: 8,
            mem: Fill {
                used: 96,
                total: 100,
            },
            disk: Some(Fill {
                used: 50,
                total: 100,
            }),
            gpu: Some(khor_core::Gpu {
                util_pct: 99.0, // pinned GPU carries no word either
                cards: 1,
                mem: Some(Fill {
                    used: 91,
                    total: 100,
                }),
            }),
            version: None,
            gpus: vec![],
            volumes: vec![
                khor_core::Volume {
                    mount: "/".to_owned(),
                    fill: Fill {
                        used: 96,
                        total: 100,
                    },
                },
                khor_core::Volume {
                    mount: "/data".to_owned(),
                    fill: Fill {
                        used: 50,
                        total: 100,
                    },
                },
            ],
            uptime_s: 0,
            model: None,
            system: None,
        };
        let r = VitalsReading::of(v, 0);
        assert_eq!(r.mem_strain, Some(Strain::Critical));
        assert_eq!(r.disk_strain, None, "a half-full disk says nothing");
        assert_eq!(
            r.vram_strain,
            Some(Strain::Tight),
            "a 91% VRAM is worth a glance"
        );
        assert_eq!(
            r.volume_strains,
            vec![Some(Strain::Critical), None],
            "each volume wears its own word, in its own seat"
        );
    }

    /// No GPU, no vram word — the absent card must not read as anything.
    #[test]
    fn a_machine_without_a_gpu_says_nothing_about_vram() {
        let v = Vitals {
            cpu_pct: 1.0,
            cores: 8,
            mem: Fill {
                used: 10,
                total: 100,
            },
            disk: None,
            gpu: None,
            version: None,
            gpus: vec![],
            volumes: vec![],
            uptime_s: 0,
            model: None,
            system: None,
        };
        let r = VitalsReading::of(v, 0);
        assert_eq!(r.vram_strain, None);
        assert!(r.volume_strains.is_empty(), "no volumes, no words");
    }
}

pub use khor_node::face_reads::{FaceChoice, FaceChoices, PaletteChoice};

fn open(root: &Path) -> Result<Node, String> {
    Node::open(root.to_path_buf())
}

async fn open_async(root: &Path) -> Result<Node, String> {
    Node::open_async(root.to_path_buf()).await
}

/// Everything the editor paints, **for whichever machine is open in
/// it**. The order of each axis is the library's (`PRESETS` is ordered
/// by provenance, `ALL` by the order a chooser should offer them); this
/// layer picks none of it.
///
/// `machine` is a device id, and **empty means this one** — the shape
/// `files::launch` already uses for 「which machine」 in this crate. Every
/// swatch is painted under *that* machine's seed (`face_under_for`),
/// because a preview drawn with this machine's seed would show somebody
/// a set of faces none of which is the face they are about to give.
pub async fn face_choices(root: &Path, machine: &str) -> Result<FaceChoices, String> {
    khor_node::face_reads::face_choices(root, machine).await
}

/// Changes what this machine wears — the call `khor face` makes. One
/// function behind the verb and behind every control, so the two faces
/// cannot come to mean different things by the same words.
/// `machine` is a device id and **empty is this one**, `face_choices`'
/// rule. The node resolves and refuses; nothing here decides anything.
pub async fn restyle(
    root: &Path,
    machine: &str,
    colors: Option<Vec<String>>,
    variant: Option<String>,
    shape: Option<String>,
) -> Result<(), String> {
    face_network::request(
        root,
        NetworkAction::Restyle {
            machine: machine.to_owned(),
            colors,
            variant,
            shape,
        },
    )
    .await?
    .into_changed()
}

/// Direct list query for tools that already use the in-process node.
pub fn list_sessions(root: &Path, by: &str) -> Result<Vec<SessionRow>, String> {
    let mode = khor_node::face_reads::session_arrangement(by)?;
    khor_node::face_reads::session_rows(&open(root)?, mode)
}

pub async fn list_sessions_on(root: &Path, by: &str) -> Result<Vec<SessionRow>, String> {
    let mode = khor_node::face_reads::session_arrangement(by)?;
    khor_node::face_reads::sessions(root, mode).await
}

/// One hit from the global search (`Node::find`, docs/SHELL.md 第十轮).
/// Renamed for TS and nothing more — the matching and the order are the
/// node's, so ⌘K and `khor find` cannot come to disagree.
pub use khor_node::face_reads::FindHit;

/// The whole list for one word, in the owning Node's original order.
pub async fn find(root: &Path, word: &str) -> Result<Vec<FindHit>, String> {
    khor_node::face_reads::find(root, word).await
}

pub use khor_node::face_quota::AccountRing;

/// Every registered account's ring, including the original adoption/provider work.
pub async fn quota_board(root: &Path) -> Result<Vec<AccountRing>, String> {
    khor_node::face_quota::board(root).await
}

/// 登记 (`Node::register_account`): the provider and kind words are
/// parsed here so the face and the CLI refuse an unknown one with the
/// same sentence. Answers the new account's id.
///
/// **`kind` is a word rather than a bool** for the reason it is a word
/// everywhere else: 「订阅 / 计费」 is an axis that will hold a third
/// value before it holds none, and a `bool` named `sub` would have to
/// be replaced rather than extended — while spelling it out costs one
/// `parse` that already refuses by name.
pub async fn register_account(
    root: &Path,
    name: &str,
    provider: &str,
    kind: &str,
    base_url: Option<&str>,
    key: &str,
    budget: Option<f64>,
) -> Result<String, String> {
    let edit = account_registration(name, provider, kind, base_url, key, budget)?;
    face_accounts::edit(root, edit).await?.into_id()
}

pub(crate) fn account_registration(
    name: &str,
    provider: &str,
    kind: &str,
    base_url: Option<&str>,
    key: &str,
    budget: Option<f64>,
) -> Result<AccountEdit, String> {
    let provider = khor_node::Provider::parse(provider)
        .ok_or_else(|| khor_catalog::msg::no_such_provider(provider))?;
    let kind =
        khor_node::AccountKind::parse(kind).ok_or_else(|| khor_catalog::msg::no_such_kind(kind))?;
    Ok(AccountEdit::Register {
        name: name.to_owned(),
        provider,
        kind,
        base_url: base_url.map(str::to_owned),
        key: key.to_owned(),
        budget,
    })
}

pub async fn remove_account(root: &Path, id: &str) -> Result<(), String> {
    face_accounts::edit(root, AccountEdit::Remove { id: id.to_owned() })
        .await?
        .into_changed()
}

/// The pin remains replicated; the existing node owns its write and event.
pub async fn pin_account(root: &Path, id: &str, on: bool) -> Result<(), String> {
    face_accounts::edit(
        root,
        AccountEdit::Pin {
            id: id.to_owned(),
            on,
        },
    )
    .await?
    .into_changed()
}

/// Only the name changes; the existing reading is retained by Node::rename_account.
pub async fn rename_account(root: &Path, id: &str, name: &str) -> Result<(), String> {
    face_accounts::edit(
        root,
        AccountEdit::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
        },
    )
    .await?
    .into_changed()
}

/// An absent key still leaves the home machine's stored credential unchanged.
pub async fn update_account(
    root: &Path,
    id: &str,
    name: &str,
    base_url: Option<&str>,
    key: Option<&str>,
    budget: Option<f64>,
    unit: Option<&str>,
) -> Result<(), String> {
    face_accounts::edit(
        root,
        AccountEdit::Update {
            id: id.to_owned(),
            name: name.to_owned(),
            base_url: base_url.map(str::to_owned),
            key: key.map(str::to_owned),
            budget,
            unit: unit.map(str::to_owned),
        },
    )
    .await?
    .into_changed()
}

/// What a machine is busy with — its process top and CPU day
/// (`khor_node::Node::load_on`; a name, or empty for this one). An
/// older khor over there is a refusal with its own sentence, which the
/// card prints where the table would be.
pub async fn load(
    root: &Path,
    machine: &str,
    top: u32,
    by: khor_core::TopBy,
    desc: bool,
) -> Result<khor_core::Load, String> {
    if let Some(load) = khor_node::NodeClient::new(root)
        .load_on_resident(machine, top, by, desc)
        .await?
    {
        return Ok(load);
    }
    open_async(root)
        .await?
        .load_on(machine, top, by, desc)
        .await
}

/// One cell of a day strip, in the shape the frontend can paint.
///
/// **Three cases and three TS shapes, on purpose.** The words are one
/// namespace and the two nothings are outside it: an externally tagged
/// enum lands in TypeScript as `{ word: string } | "unwatched" |
/// "absent"`, so `var(--state-${…})` cannot be reached for a nothing.
/// Spelled as one string in one namespace, `--state-unwatched` would
/// resolve to nothing and paint transparent — silently folding 不知道
/// into 没有这一行, which is the exact collapse `khor_core::DayCell`
/// exists to prevent, re-introduced in CSS.
pub use khor_node::face_reads::{DayMark, DayRun};

/// Each row's last 24 hours, keyed by session id
/// (`khor_node::day`).
///
/// **Its own call on its own beat, not a field on [`SessionRow`].** The
/// row list is polled every two seconds; a day of cells hung on it would
/// be a log riding a heartbeat. Nothing here judges: `cells` is a pixel
/// count the screen measured, and every merge down to it happened in the
/// node (`khor_core::DayCell::rank`).
pub async fn day_strips(
    root: &Path,
    cells: u32,
) -> Result<std::collections::BTreeMap<String, Vec<DayRun>>, String> {
    khor_node::face_reads::day_strips(root, cells).await
}

/// Read the device view from the resident, then lay it out for the face.
pub async fn list_devices(root: &Path) -> Result<Vec<DeviceRow>, String> {
    Ok(device_rows(khor_node::face_reads::devices(root).await?))
}

fn device_rows(devices: Vec<khor_node::face_reads::DeviceView>) -> Vec<DeviceRow> {
    let mut ring = map::ring(devices.iter().filter(|device| !device.here).count()).into_iter();
    devices
        .into_iter()
        .map(|device| {
            let link = device.link;
            DeviceRow {
                ssh_jump: device.ssh_jump,
                sponsor: device.sponsor,
                seat: if device.here {
                    map::CENTRE
                } else {
                    ring.next().unwrap_or(map::CENTRE)
                },
                me: device.here,
                paused: device.paused,
                hop: link.as_ref().map(|route| route.hop.key().to_owned()),
                heard_ms: link.as_ref().and_then(|route| route.heard_ms),
                rtt_ms: link.as_ref().and_then(|route| route.rtt_ms),
                down_ms: link.as_ref().and_then(|route| route.down_ms),
                last_rtt_ms: link.as_ref().and_then(|route| route.last_rtt_ms),
                since_ms: link.as_ref().and_then(|route| route.since_ms),
                last_hop: link
                    .as_ref()
                    .and_then(|route| route.last_hop)
                    .map(|hop| hop.key().to_owned()),
                relay: link.as_ref().and_then(|route| route.relay.clone()),
                via: link.and_then(|route| route.via),
                roads: device.roads,
                face: device.face,
                pinned: device.pinned,
                vitals: device.vitals.map(|reading| {
                    let mut view = VitalsReading::of(reading.vitals, reading.age_ms);
                    view.stale = reading.stale;
                    view
                }),
                watched: device
                    .watched
                    .map(|(rows, age_ms)| WatchedReading { rows, age_ms }),
                shown: device.shown,
                hosts: device.hosts,
                watch: device.watch,
                receive_dir: device.receive_dir,
                receive_at: device.receive_at,
                receive_for: device.receive_for,
                receive_why: device.receive_why,
                label: device.label,
                id: device.id,
                name: device.name,
            }
        })
        .collect()
}

/// What every machine in the network has spent, by day and by vendor —
/// the call `khor usage` makes, with no window applied.
///
/// **No window, unlike the verb.** A terminal prints once and scrolls
/// away, so `khor usage` takes a number of days; a screen scrolls, so the
/// answer arrives whole and how far back somebody looks is how far they
/// scroll. Same node call either way; what differs is what a face can do
/// with it.
pub async fn usage(root: &Path) -> Result<Usage, String> {
    khor_node::face_reads::usage(root).await
}

/// What this machine's Claude subscription has left.
///
/// **Never fails.** Every way this can go wrong is something the person
/// might act on — no login, an expired token, a cooldown with a stated
/// wait — so a reason travels as data beside the reading rather than as
/// an error that a screen would have to turn back into words. A panel
/// that just stayed empty during a ten-minute cooldown would be
/// indistinguishable from one that is broken.
///
/// **No `root` argument, unlike its neighbours here.** This is not a
/// fact about a khor installation; it is a fact about an *account*, read
/// through the login Claude Code already stored on this machine. The
/// same account seen from two machines is one quota, not two.
pub async fn quota() -> QuotaAnswer {
    match khor_node::quota::read().await {
        Ok(quota) => QuotaAnswer {
            quota: Some(quota),
            trouble: None,
        },
        Err(trouble) => QuotaAnswer {
            quota: None,
            trouble: Some(trouble),
        },
    }
}

/// Pins or unpins a session — the call `khor pin <session>` makes. One
/// function behind the verb and the button, so the two cannot drift.
pub async fn pin_session(root: &Path, id: &str, on: bool) -> Result<(), String> {
    face_edits::session(root, SessionId(id.to_owned()), SessionEdit::Pin(on)).await
}

/// Pins or unpins a machine — the call `khor pin -m <machine>` makes.
pub async fn pin_device(root: &Path, machine: &str, on: bool) -> Result<(), String> {
    face_edits::device(
        root,
        DeviceEdit::Pin {
            machine: machine.to_owned(),
            on,
        },
    )
    .await?
    .into_changed()
}

/// Sets a machine's watch list — the call `khor watch <machine> …`
/// makes, from the card's editor. The refusals (a relative path, a
/// `..`, a duplicate) are the node's and come back as its sentence;
/// answers the list as kept, which the editor repaints from.
pub async fn set_watch(
    root: &Path,
    machine: &str,
    paths: &[String],
) -> Result<Vec<String>, String> {
    face_edits::device(
        root,
        DeviceEdit::Watch {
            machine: machine.to_owned(),
            paths: paths.to_vec(),
        },
    )
    .await?
    .into_paths()
}

/// Sets where files sent to a machine land (存储's location row); empty
/// takes it back to the default. The refusal is the node's sentence;
/// answers the setting as kept.
pub async fn set_receive_dir(root: &Path, machine: &str, dir: &str) -> Result<String, String> {
    face_edits::device(
        root,
        DeviceEdit::ReceiveDir {
            machine: machine.to_owned(),
            dir: dir.to_owned(),
        },
    )
    .await?
    .into_text()
}

/// Shows a machine the door — the call `khor forget <machine>` makes,
/// from the machine row's menu. The judgment is `Node::forget_device`'s
/// (a network-wide tombstone, and this machine refusing to forget
/// itself); this answers the name of the machine that left.
pub async fn forget_device(root: &Path, machine: &str) -> Result<String, String> {
    face_edits::device(
        root,
        DeviceEdit::Forget {
            machine: machine.to_owned(),
        },
    )
    .await?
    .into_text()
}

// Every known machine's face, keyed the way the device table keys
// machines. The judgment behind each one — its own reported palette,
// seeded by its id — belongs to the node; this only indexes them.
// A plain comment, not a doc comment: it belongs to the tombstone
// below, and as `///` it would document the next function instead.
/* ⚠️ **Tombstone: `faces_by_id` is gone, 2026-09-11.** It read the
device table to derive a face per machine, which is still what
happens — inline in `list_sessions`, its only caller, beside the two
other things derived from that same reading. As its own function it
held a hidden `Node::devices` call, and a caller who already had the
table had no way to say so. A helper that re-reads what the caller
just read is a helper that costs more than it saves. */

pub async fn seen(root: &Path, id: &str, at_ms: Option<i64>) -> Result<(), String> {
    face_edits::session(root, SessionId(id.to_owned()), SessionEdit::Seen(at_ms)).await
}

pub use khor_node::SeenMessage;

pub async fn seen_snapshot(
    root: &Path,
    id: &str,
    messages: Vec<SeenMessage>,
) -> Result<(), String> {
    face_edits::session(
        root,
        SessionId(id.to_owned()),
        SessionEdit::SeenSnapshot(messages),
    )
    .await
}

/// Names a session, for everyone; an empty title takes the name back so
/// the row falls back to its derived title (`Node::rename_session`).
/// One function behind the double-click and any future verb, so the two
/// cannot drift.
pub async fn rename_session(root: &Path, id: &str, title: &str) -> Result<(), String> {
    face_edits::session(
        root,
        SessionId(id.to_owned()),
        SessionEdit::Rename(title.to_owned()),
    )
    .await
}

/// Renames a machine for everyone; an empty name takes the rename back
/// so the row wears the name the machine reports about itself again.
/// Answers the name the row now shows.
///
/// One function behind the double-click and any future verb — the same
/// rule `rename_session` keeps, and the reason the two gestures cannot
/// come to mean different things.
pub async fn rename_machine(root: &Path, id: &str, name: &str) -> Result<String, String> {
    face_edits::device(
        root,
        DeviceEdit::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
        },
    )
    .await?
    .into_text()
}

pub use khor_node::face_network::NetworkSettings;

pub async fn network_settings(root: &Path) -> Result<NetworkSettings, String> {
    face_network::request(root, NetworkAction::Settings)
        .await?
        .into_settings()
}

pub async fn set_network_policy(
    root: &Path,
    policy: serde_json::Value,
) -> Result<NetworkSettings, String> {
    let policy = network_policy(policy)?;
    face_network::request(root, NetworkAction::Policy { policy })
        .await?
        .into_settings()
}

pub(crate) fn network_policy(
    policy: serde_json::Value,
) -> Result<khor_node::NetworkPolicy, String> {
    serde_json::from_value(policy)
        .map_err(|_| khor_catalog::msg::bad_network_configuration().to_owned())
}

pub async fn import_network_profile(
    root: &Path,
    input: String,
    key: Option<String>,
) -> Result<NetworkSettings, String> {
    face_network::request(root, NetworkAction::Import { input, key })
        .await?
        .into_settings()
}

pub async fn refresh_network_profile(root: &Path) -> Result<NetworkSettings, String> {
    face_network::request(root, NetworkAction::Refresh)
        .await?
        .into_settings()
}

/// This machine's relays, both halves (see [`RelayChoices`]).
pub async fn relays(root: &Path) -> Result<RelayChoices, String> {
    face_network::request(root, NetworkAction::Relays)
        .await?
        .into_relays()
}

/// 直连占比, from the resident's own memory of its dials
/// (`Node::road_tallies`).
pub async fn road_share(root: &Path) -> Result<RoadShare, String> {
    road_share_with(root, None).await
}

pub(crate) async fn road_share_with(
    root: &Path,
    node: Option<std::sync::Arc<Node>>,
) -> Result<RoadShare, String> {
    let tallies = match node {
        Some(node) => {
            node.require_serving()?;
            khor_node::face_live::roads(node)
                .await
                .map_err(|_| khor_node::link::RoadsUnread::Unanswered)
        }
        None => open_async(root).await?.road_tallies().await,
    };
    Ok(road_share_result(tallies))
}

pub(crate) async fn road_share_resident(root: &Path) -> Result<RoadShare, String> {
    Ok(road_share_result(
        khor_node::NodeClient::new(root).road_tallies().await,
    ))
}

fn road_share_result(
    tallies: Result<Vec<(String, khor_core::RoadTally)>, khor_node::link::RoadsUnread>,
) -> RoadShare {
    match tallies {
        Ok(tallies) => RoadShare {
            direct: tallies.iter().map(|(_, t)| t.direct).sum(),
            settled: tallies.iter().map(|(_, t)| t.direct + t.relay).sum(),
            unread: None,
        },
        Err(why) => RoadShare {
            direct: 0,
            settled: 0,
            unread: Some(
                match why {
                    khor_node::link::RoadsUnread::NoServe => "no-serve",
                    khor_node::link::RoadsUnread::Unanswered => "unanswered",
                }
                .to_owned(),
            ),
        },
    }
}

/// Replaces the user's own relays and answers with both halves again,
/// so the screen paints what the node says rather than what it just
/// sent — the same rule the face settings screen runs on.
///
/// ⚠️ `in_use` here is what the **next** node will bind with. A running
/// `khor serve` and every connection already standing keep the list they
/// opened with; the screen has to say so, because nothing else will.
pub async fn set_relays(
    root: &Path,
    wants: &[RelayWant],
    only_mine: bool,
) -> Result<RelayChoices, String> {
    face_network::request(
        root,
        NetworkAction::SetRelays {
            wants: wants.to_vec(),
            only_mine,
        },
    )
    .await?
    .into_relays()
}

pub async fn close_session(root: &Path, id: &str) -> Result<(), String> {
    khor_node::face_control::close(root, &SessionId(id.to_owned())).await
}

/// Post literal GUI text and explicitly selected file offers. Slash
/// submissions use the command executor; @ is reserved for agents.
pub async fn post(root: &Path, typed: &str, files: &[String]) -> Result<String, String> {
    post_in(root, None, typed, files).await
}

pub(crate) async fn post_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    typed: &str,
    files: &[String],
) -> Result<String, String> {
    let files: Vec<std::path::PathBuf> = files.iter().map(std::path::PathBuf::from).collect();
    match node {
        Some(node) => node.note(typed, &files).await,
        None => khor_node::face_control::note(root, typed, &files).await,
    }
}

/// What this installation of khor is, for the identity card's foot
/// (docs/MORE.md 头像) and for 设置's 关于 section.
///
/// **The version is this binary's, never a claim about the network.**
/// A device row carries no version (`khor_sync::devices::DeviceInfo`),
/// and inventing one here would put a number on every machine's card
/// that nothing ever measured. What another machine is running is a
/// question `khor doctor` asks over the wire, not a field on a table.
///
/// `root` is the store this face is talking to — the answer to
/// 「这一份 khor 住在哪儿」, which on a machine with two homes
/// (`KHOR_HOME`) is the only way to tell them apart.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct About {
    pub version: String,
    pub root: String,
    /// Whether this machine is paused (docs/MORE.md 暂停). It rides on
    /// `About` rather than a call of its own for the reason the store
    /// size does — it is read the same way, off one file with no node
    /// opened — and that is also why a card can show it on a machine
    /// whose store will not open.
    pub paused: bool,
    /// How much of the disk the store is using — 设置's 存储 section
    /// (docs/MORE.md). It rides here rather than on a call of its own
    /// because it is the same kind of fact as `root` and is read the
    /// same way: a walk of `.khor/` with no node opened
    /// (`doctor::store_bytes`, which 诊断 already does).
    pub store_bytes: u64,
    /// Which of khor's interfaces are up on this machine — the desktop
    /// app, the web face (docs/MORE.md 头像页: 本机开着哪几张脸).
    ///
    /// **Here rather than in a call of its own**, `paused`'s reason:
    /// it is read the same way, off two files and a loopback port with
    /// no node opened, by the one page that asks for `About` at all.
    /// The CLI's equivalent is `khor faces`, which prints this same
    /// list from the same function.
    pub faces: Vec<FaceRow>,
}

/// One of khor's interfaces on this machine, as the identity card draws
/// it (docs/MORE.md 头像页).
///
/// **The word is looked up here, not in TS** — `DoctorRow`'s judgment:
/// the catalog has one entry per key (`khor_node::face::face_name`), and
/// a second match on the same keys over there would be one rename away
/// from a card with a row labelled `web`.
///
/// `said` is the whole right-hand side already assembled — 运行中 with
/// the port when there is one, 未运行 when there is not. Assembling it
/// on this side is what keeps a port from ever being printed beside
/// 未运行.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct FaceRow {
    pub key: String,
    pub name: String,
    pub up: bool,
    pub said: String,
}

/// Neither half opens a node: the version is a compile-time constant and
/// the root is read off the environment. **That is what makes this
/// callable from a machine whose store refuses to open** — which is the
/// one moment a person most needs to be told which store that is.
pub fn about(root: &Path) -> About {
    About {
        version: khor_node::VERSION.to_owned(),
        root: root.display().to_string(),
        paused: khor_node::pause::is_on(root),
        store_bytes: khor_node::doctor::store_bytes(root),
        faces: khor_node::face::faces(root)
            .into_iter()
            .map(|f| FaceRow {
                name: khor_node::face::face_name(&f.key).to_owned(),
                said: match (&f.at, f.up) {
                    (Some(at), true) => format!(
                        "{} · {}",
                        khor_catalog::cli::face_up(),
                        khor_catalog::cli::face_at(at)
                    ),
                    (_, true) => khor_catalog::cli::face_up().to_owned(),
                    _ => khor_catalog::cli::face_down().to_owned(),
                },
                key: f.key,
                up: f.up,
            })
            .collect(),
    }
}

/// One value a setting takes, with the word for it.
///
/// **The word is looked up here, not in TS** — the same judgment
/// `DoctorRow` makes: the catalog has one entry per value
/// (`khor_catalog::config`), and a second match on the same keys over
/// there would be one restyle away from a page with a button labelled
/// `files-click`.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ConfigChoice {
    pub value: String,
    pub label: String,
}

/// One row of 设置 (docs/MORE.md), as the pages draw it.
///
/// `section` is the node's (`khor_node::config::section`) so the two
/// pages group these rows the way the table says rather than by a
/// grouping written a second time in TS.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ConfigRow {
    pub name: String,
    pub label: String,
    pub section: String,
    pub section_label: String,
    /// Which 「…」 page draws this row's section — `settings` or
    /// `security` (`khor_node::config::Section::page`). It rides on the
    /// row so neither page keeps a list of the sections it owns.
    pub page: String,
    pub value: String,
    pub choices: Vec<ConfigChoice>,
    /// The sentence under the row's name — **what the setting does**
    /// (components/SettingsGroup: 「note 写会发生什么」) — when the
    /// catalog has one (`<key>-note`, 2026-10-02). Most keys have none.
    pub note: Option<String>,
}

fn config_row(k: &khor_node::config::Key, value: &str) -> ConfigRow {
    ConfigRow {
        name: k.name.to_owned(),
        label: khor_catalog::config::word(k.name).to_owned(),
        section: k.section.to_owned(),
        section_label: khor_catalog::config::word(k.section).to_owned(),
        // A key whose section is not on the node's list would be drawn
        // by nobody, which is what the empty string says here — and
        // `khor_node`'s own gate refuses that table, so it cannot ship.
        page: khor_node::config::section(k.section)
            .map(|s| s.page)
            .unwrap_or_default()
            .to_owned(),
        value: value.to_owned(),
        choices: k
            .values
            .iter()
            .map(|v| ConfigChoice {
                value: (*v).to_owned(),
                label: khor_catalog::config::word(v).to_owned(),
            })
            .collect(),
        note: {
            // `word` echoes a name it does not know, so an echo is
            // 「this key has no note」 — `khor-node`'s gate holds the
            // other direction (a note's stem is a key).
            let name = format!("{}-note", k.name);
            let said = khor_catalog::config::word(&name);
            (said != name).then(|| said.to_owned())
        },
    }
}

/// Every setting and what it is set to. **No node is opened**: the
/// preferences file is read straight off the store, so a face can ask
/// this before it has drawn anything — which is what lets the theme be
/// stamped before the first paint (批 D2).
pub fn config_rows(root: &Path) -> Vec<ConfigRow> {
    khor_node::config::list(root)
        .into_iter()
        .map(|(k, v)| config_row(k, v))
        .collect()
}

/// Sets one setting and answers **the whole list again**.
///
/// The whole list rather than the one row, for `set_lock`'s reason one
/// step further: a page that patched its own copy would be holding an
/// answer nobody checked, and these rows are what two different pages
/// draw from.
pub fn set_config(root: &Path, name: &str, value: &str) -> Result<Vec<ConfigRow>, String> {
    khor_node::config::set(root, name, value)?;
    // **语言 takes effect without a restart** (docs/MORE.md 语言). Every
    // binary resolves this once at startup, which is right for a CLI
    // that lives for one command and wrong for an app somebody is
    // standing in front of: the rows this very call is about to answer
    // with would still be in the old language. The face re-stamps its
    // own side from the same key (`src/lang.ts`).
    if name == "lang" {
        khor_node::config::apply_lang(root);
    }
    Ok(config_rows(root))
}

/// One row of 诊断 (docs/MORE.md), as the page draws it.
///
/// **Not `khor_node::doctor::Check` itself**, and the reason is where
/// the words are: the node answers a key and a sentence, and the page
/// also needs the check's *name* — which is a catalog lookup the node
/// already owns (`doctor::name`). Doing it here means the two faces read
/// one answer; doing it in TS would be a second match on the same keys,
/// one restyle away from a page with a row called `launcher`.
///
/// `state` travels as its wire spelling (`ok` / `warn` / `fail` /
/// `unmeasured`) rather than as a boolean pair — 未量 is a state of its
/// own and must not be paintable as ok.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct DoctorRow {
    pub key: String,
    pub name: String,
    pub state: String,
    pub said: String,
    /// Which of `khor_node::doctor::GROUPS` this row is filed under, and
    /// the word for it — the pair `ConfigRow` carries for a section, for
    /// the same reason: the page folds the healthy rows under three
    /// headings, and neither the key nor the word is its to decide.
    pub group: String,
    pub group_label: String,
    /// The key to hand back to `doctor_fix`, when khor can mend this.
    pub fix: Option<String>,
}

/// **A line a terminal noted about itself** (items 18 A and 33): on
/// stderr, the device console, and in the notes `khor doctor`'s
/// `terminal` row reads (`khor_node::doctor::note_face`). A store that
/// cannot be written loses the note, never the terminal.
pub fn face_note(root: &Path, line: &str) {
    eprintln!("face: {}", line.chars().take(400).collect::<String>());
    let _ = khor_node::doctor::note_face(root, line);
}

/// The whole checklist. Each check under its own timeout, concurrently —
/// see `khor_node::doctor`.
pub async fn doctor(root: &Path) -> Result<Vec<DoctorRow>, String> {
    doctor_with(root, None).await
}

pub async fn doctor_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
) -> Result<Vec<DoctorRow>, String> {
    Ok(doctor_rows(
        khor_node::face_doctor::checklist(root, node).await?,
    ))
}

pub(crate) fn doctor_rows(checks: Vec<khor_node::doctor::Check>) -> Vec<DoctorRow> {
    checks
        .into_iter()
        .map(|c| DoctorRow {
            name: khor_node::doctor::name(&c.key).to_owned(),
            key: c.key,
            state: c.state.key().to_owned(),
            said: c.said,
            group_label: khor_node::doctor::group_name(&c.group).to_owned(),
            group: c.group,
            fix: c.fix,
        })
        .collect()
}

/// Runs one check's remedy and answers what it did, in words. Refused by
/// name for a key with no remedy — a button that reported success at
/// doing nothing is the shape where somebody believes a thing was
/// mended.
pub async fn doctor_fix(root: &Path, key: &str) -> Result<String, String> {
    doctor_fix_with(root, None, key).await
}

pub async fn doctor_fix_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    key: &str,
) -> Result<String, String> {
    khor_node::face_doctor::fix(root, node, key).await
}

/// 安全 (docs/MORE.md), as the page and the lock screen read it.
///
/// **The Argon2id hash is not on it** — a screen has no use for one, and
/// a value that crosses a wire is a value that ends up in a log.
/// `timeouts` rides along so the page's ladder is the node's rather than
/// a second copy of it (`khor_node::lock::TIMEOUTS`).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LockFacts {
    pub on: bool,
    pub has_pin: bool,
    pub timeout_min: u32,
    pub timeouts: Vec<u32>,
    /// The PIN floor, so the box can refuse before a round trip and say
    /// the same number the node would (`khor_node::lock::PIN_MIN`).
    pub pin_min: u32,
    /// Whether this machine has the system's own unlock behind the
    /// lock screen's second button (Touch ID / the login password,
    /// `system_unlock`). **A Mac's alone**: the command asks
    /// LocalAuthentication there and answers `false` everywhere else, so
    /// on a phone the button was drawn and did nothing when pressed
    /// (docs/IOS.md 第二步) — and so on a Linux or Windows desktop, the
    /// same lie one platform over. Read here because the lock screen is
    /// drawn before anything else is known, and this answer is one the
    /// face already has at that point.
    pub system_door: bool,
}

fn lock_facts(state: khor_node::lock::LockState) -> LockFacts {
    LockFacts {
        on: state.on,
        has_pin: state.has_pin,
        timeout_min: state.timeout_min,
        timeouts: khor_node::lock::TIMEOUTS.to_vec(),
        pin_min: khor_node::lock::PIN_MIN as u32,
        system_door: cfg!(target_os = "macos"),
    }
}

/// How this machine's faces are set to lock. **No node is opened**: the
/// lock file is read straight off the store, so a face can ask this
/// before it has drawn anything at all.
pub fn lock_state(root: &Path) -> LockFacts {
    lock_facts(khor_node::lock::state(root))
}

/// Turns the lock on or off. Refused by name with no PIN set.
pub fn set_lock(root: &Path, on: bool) -> Result<LockFacts, String> {
    khor_node::lock::set_on(root, on).map(lock_facts)
}

/// Sets the PIN, or clears it when handed an empty one — which turns
/// the lock off in the same move.
pub fn set_lock_pin(root: &Path, pin: &str) -> Result<LockFacts, String> {
    khor_node::lock::set_pin(root, pin).map(lock_facts)
}

pub fn set_lock_timeout(root: &Path, minutes: u32) -> Result<LockFacts, String> {
    khor_node::lock::set_timeout(root, minutes).map(lock_facts)
}

/// Whether this is the PIN. **`false` is not an error**: a wrong PIN is
/// an ordinary event the lock screen says 「不对」 to, and only khor
/// being unable to read its own record is a refusal.
pub fn unlock(root: &Path, pin: &str) -> Result<bool, String> {
    khor_node::lock::check_pin(root, pin)
}

/// The web face's key as it is on disk, or `None` on a machine that has
/// never raised a face. Shown masked; the page reveals it on a press.
pub fn web_key(root: &Path) -> Result<Option<String>, String> {
    khor_node::face::web_key_read(root)
}

/// A new key, replacing whatever was there — the same call `khor web
/// --new` makes. Every link printed before it stops working, which is
/// the whole point of the verb.
pub fn rotate_web_key(root: &Path) -> Result<String, String> {
    khor_node::face::web_key_rotate(root)
}

/// 重置身份: throws this machine's key away. The machine's own name is
/// the confirmation and the node is what checks it — a dialog with its
/// own rule would be a second rule about one irreversible act.
pub fn reset_identity(root: &Path, name_typed: &str) -> Result<(), String> {
    open(root)?.reset_identity_cold(name_typed)
}

/// A freshly minted ticket, and how long it is good for.
///
/// **The window travels with the ticket instead of being written into
/// the screen that shows it.** A dialog holding its own `15` would be a
/// second copy of a number only `khor_node::link::INVITE_WINDOW_MS`
/// enforces, and the day that constant moves the app would go on
/// promising the old one — a sentence nobody can catch by reading either
/// file alone, since neither would be wrong on its own.
///
/// Minutes, because that is the unit the words for it use
/// (`invite-window` on this side, `invite-expired` on the refusal), and
/// the conversion happens once in the library.
#[derive(Debug, Clone, Serialize, TS)]
pub struct Ticket {
    pub token: String,
    pub minutes: u32,
    /// **The same token as a QR code** (2026-09-30, the owner: 「邀请
    /// 设备显示两个内容：现在的 token，和一个二维码」). Encoded from
    /// `token` right here, so the picture and the string cannot be two
    /// different invites. `None` only when the token is too long for any
    /// QR version — the string is still the whole invite then.
    pub qr: Option<qr::Qr>,
}

/// 接管 (批C): the chat face becomes the session's one body — the node
/// ends the terminal side and resumes the conversation (`Node::takeover`).
pub fn takeover(root: &Path, id: &str) -> Result<(), String> {
    open(root)?.takeover(&SessionId(id.to_owned()))
}

/// 接管 the other way: a conversation khor holds moves into a terminal
/// (`Node::takeover_term`). Same row, same conversation — the form is
/// what changes hands.
pub fn takeover_term(root: &Path, id: &str) -> Result<(), String> {
    open(root)?.takeover_term(&SessionId(id.to_owned()))
}

/// Preserve an explicitly supplied Node, including its intentional cold form.
pub async fn takeover_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    id: &str,
    terminal: bool,
) -> Result<(), String> {
    takeover_owner::on(root, node, id, terminal).await
}

/// One registered ACP agent, for the wizard's 智能体 list (批⑥).
///
/// The command is spelled the way the person typed it rather than as
/// the launch JSON it is stored in: this is a label under a name, and
/// reading the JSON back would be reading an implementation.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct AgentRow {
    pub name: String,
    pub command: String,
}

/// Shipped ACP defaults and this person's registrations, merged and sorted
/// by their owning Node. Explicit registrations retain their original priority.
pub async fn agents(root: &Path) -> Result<Vec<AgentRow>, String> {
    Ok(agent_rows(khor_node::face_reads::agents(root).await?))
}

fn agent_rows(rows: Vec<khor_node::face_reads::AgentView>) -> Vec<AgentRow> {
    rows.into_iter()
        .map(|row| AgentRow {
            name: row.name,
            command: row.command,
        })
        .collect()
}

/// The wizard's door: a fresh agent session where it pointed, **on the
/// machine it named** (`machine` empty or this machine's own name is
/// here). The judgment — which agent, which form, which directory,
/// which title — lives in [`khor_node::Node::start_session`] and runs on
/// the machine that will host the session: here directly, or over
/// there through [`khor_node::Node::open_agent_on`], which carries the
/// four answers and lets that machine resolve them against its own
/// registrations and paths. Answers the new row's id, which every face
/// will call it by wherever it was born.
///
/// The same create token returns the original session when its receipt exists.
pub async fn open_session(
    root: &Path,
    dir: &str,
    title: &str,
    form: &str,
    agent: &str,
    machine: &str,
    token: Option<&str>,
) -> Result<String, String> {
    khor_node::face_control::open_agent(
        root,
        machine,
        khor_node::face_control::AgentStart {
            dir: dir.to_owned(),
            title: title.to_owned(),
            form: form.to_owned(),
            agent: agent.to_owned(),
        },
        token,
    )
    .await
    .map(|id| id.0)
}

pub use khor_node::face_machine_log::{ChatFileRow, ChatMsgRow, ChatTarget, MachineLog};

pub use khor_node::khor_agent::KhorAgentAccount;

pub use khor_node::face_agent::KhorAgentView;

pub async fn khor_agent(
    root: &Path,
    machine: &str,
    action: &str,
    payload: &serde_json::Value,
) -> Result<KhorAgentView, String> {
    khor_agent_in(root, None, machine, action, payload).await
}

pub(crate) use khor_node::face_agent::on as khor_agent_in;

/// The original complete readout, using the existing owner when available.
pub async fn machine_log(root: &Path, id: &str) -> Result<MachineLog, String> {
    machine_log_in(root, None, id).await
}

pub async fn machine_log_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    id: &str,
) -> Result<MachineLog, String> {
    khor_node::face_machine_log::read(root, node, id).await
}

/// The directory on the receiving machine a raw upload names
/// (`into=`), empty for its receive location.
pub fn into_arg(query: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == "into")
        .and_then(|(_, v)| percent_decode(v))
        .unwrap_or_default()
}

/// The most bytes one browser upload may carry: 1 GiB.
///
/// One constant, one place — the LAN listener and the dev bridge both
/// enforce it, and two copies is how a file gets refused on one face
/// and taken on the other. The number: the upload crosses one LAN hop
/// and streams to disk (never through memory whole), so the cap is not
/// protecting RAM — it bounds how much disk a single unauthenticated-
/// by-mistake or fat-fingered POST can commit, while staying above a
/// phone video, the largest thing this pipe is for. Bigger things have
/// `khor send` with a real path on the machine that has them.
pub const UPLOAD_CAP_BYTES: u64 = 1 << 30;

/// Streams one uploaded file to the sender's own staging area and
/// answers the staged path, refusing past [`UPLOAD_CAP_BYTES`] with the
/// catalog's sentence.
///
/// The staged file is **the offer's source, not a temporary**: `send`
/// records its path and serves the far side's fetch from it (the chat
/// document carries only the summary — payload bytes exist nowhere else
/// on the sending machine), so it must outlive the transfer the way a
/// CLI send's real path does. What must NOT survive is a failed upload
/// or a failed send — the caller deletes the staged file on any error
/// after this returns, and this function deletes it on its own errors,
/// so no orphan marks a send that never happened.
///
/// The name lands under the same whitelist the receiving side applies
/// (`transfer::safe_name` is not exported; the cleaning here mirrors
/// it): the browser hands over whatever it likes, and a name is not a
/// path.
pub fn save_upload(
    root: &Path,
    name: &str,
    body: &mut dyn std::io::Read,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    let clean: String = name
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | '\0'))
        .collect();
    let clean = clean.trim_start_matches('.');
    let clean = if clean.is_empty() { "file" } else { clean };
    let dir = root.join(".khor").join("uploads");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Epoch-ms plus pid in the name: two uploads of one file must not
    // overwrite each other while the first is still being fetched.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("{stamp}-{}-{clean}", std::process::id()));
    let mut f = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    let mut taken: u64 = 0;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(e.to_string());
            }
        };
        taken += n as u64;
        if taken > UPLOAD_CAP_BYTES {
            let _ = std::fs::remove_file(&path);
            return Err(khor_catalog::msg::upload_too_big(UPLOAD_CAP_BYTES >> 20));
        }
        if let Err(e) = f.write_all(&buf[..n]) {
            let _ = std::fs::remove_file(&path);
            return Err(e.to_string());
        }
    }
    Ok(path)
}

/// The upload route's two arguments off its query string,
/// percent-decoded — a file name is user text and arrives encoded.
/// Both required: an upload with no machine has nowhere to go, one
/// with no name would invent one. Here rather than in each server so
/// the web face and the dev bridge parse one contract.
/// A file for an agent conversation's query (`/chat_put?id=…&name=…`,
/// round CHAT): the conversation and the file's name, the body being the
/// bytes. `None` where either is missing.
/// `percent_decode`, for the app's headers (`chat_put`).
pub fn percent_decoded(v: &str) -> Option<String> {
    percent_decode(v)
}

pub fn chat_put_args(query: &str) -> Option<(String, String, String)> {
    let mut id = None;
    let mut lease = None;
    let mut name = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        match k {
            "id" => id = Some(percent_decode(v)?),
            "lease" => lease = Some(percent_decode(v)?),
            "name" => name = Some(percent_decode(v)?),
            _ => {}
        }
    }
    match (id, lease, name) {
        (Some(id), Some(lease), Some(name))
            if !id.is_empty() && !lease.is_empty() && !name.is_empty() =>
        {
            Some((id, lease, name))
        }
        _ => None,
    }
}

/// A picked file's query (`/term_drop_stage?name=…`, item 60 part 3):
/// its name, the body being the bytes. `None` without one.
pub fn drop_stage_args(query: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == "name")
        .and_then(|(_, v)| percent_decode(v))
        .filter(|n| !n.is_empty())
}

/// A directory upload's token and child path, percent-decoded.
pub fn drop_stage_into_args(query: &str) -> Option<(String, String)> {
    let arg = |name: &str| {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| percent_decode(v))
            .filter(|v| !v.is_empty())
    };
    Some((arg("folder")?, arg("path")?))
}

/// The upload route's file name; absent names are never invented.
pub fn upload_args(query: &str) -> Option<String> {
    drop_stage_args(query)
}

/// Minimal percent-decoding (RFC 3986): enough for what
/// `encodeURIComponent` produces, refusing malformed escapes rather
/// than guessing at them. No crate — a dozen lines is not a dependency.
fn percent_decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'%' => {
                let hi = char::from(bytes.next()?).to_digit(16)?;
                let lo = char::from(bytes.next()?).to_digit(16)?;
                out.push((hi * 16 + lo) as u8);
            }
            b'+' => out.push(b' '),
            other => out.push(other),
        }
    }
    String::from_utf8(out).ok()
}

/// One browser upload for the broadcast's composer, staged: the bytes
/// streamed to this machine's staging area under the cap, the staged
/// path answered — the shared body behind the web face's and the dev
/// bridge's upload routes. The composer posts that path with its
/// message ([`post`]); the staged file is the offer's source from then
/// on. A refused post keeps it: the draft and its files stay for the
/// next try (a draft abandoned leaves its staged copy under
/// `.khor/uploads`).
pub fn stage_upload(
    root: &Path,
    name: &str,
    body: &mut dyn std::io::Read,
) -> Result<String, String> {
    save_upload(root, name, body).map(|p| p.display().to_string())
}

/// A conversation file sent again after it failed or was cancelled —
/// `khor retry`, through the same node call (docs/KHOR.md equivalence).
/// Takes the message id the chip carries; the transfer session id is
/// spelled here because it is the node's address scheme, not the
/// screen's. Answers where the files landed.
pub async fn retry_transfer(root: &Path, msg: &str) -> Result<Vec<String>, String> {
    retry_transfer_in(root, None, msg).await
}

pub(crate) async fn retry_transfer_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    msg: &str,
) -> Result<Vec<String>, String> {
    let id = khor_node::transfer::TransferKind::session_id(msg);
    let (_, landed) = match node {
        Some(node) => node.take(&id).await?,
        None => khor_node::face_control::take(root, &id).await?,
    };
    Ok(landed)
}

/// A conversation file's move cancelled, on its receiver: nothing
/// partial stays (the chip's ×).
pub async fn stop_transfer(root: &Path, msg: &str) -> Result<(), String> {
    stop_transfer_in(root, None, msg).await
}

pub(crate) async fn stop_transfer_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    msg: &str,
) -> Result<(), String> {
    let id = khor_node::transfer::TransferKind::session_id(msg);
    match node {
        Some(node) => node.stop_take(&id).await,
        None => khor_node::face_control::stop_take(root, &id).await,
    }
}

/// The machine card's 在这台开终端 — the GUI face of `open` / `open
/// --on` (docs/KHOR.md: the faces are equivalent because they are one
/// call, and these are those calls). **The fork is on the row, not on
/// the person**: `attach` set the precedent — 行在哪台机器上就接哪台,
/// 不用说 — so this machine's own row opens locally, the CLI's bare
/// `open`, and any other routes over, its `open --on`. The command is
/// left empty going over so the far machine's own shell answers, the
/// CLI's judgment verbatim; locally the shell is resolved here exactly
/// as the CLI resolves it. The size is a placeholder the terminal pane
/// corrects on attach (`term_resize`), because no tty exists here to
/// measure.
///
/// **The wizard's shell kind arrives here too** (2026-09-06: 新建会话
/// 分 留言/智能体/shell 三档): `title` and `cwd` are its two answers,
/// both optional — an empty title is named after the shell, an empty
/// directory is the home, which is what the bare verb always did. `~`
/// is spelled out here for this machine and by the far side for that
/// one (`Request::Open`'s handler), the same rule `start_session` keeps
/// for agents: a path is expanded on the disk it names. An empty
/// `machine` is this one, `open_session`'s reading of the same blank.
///
/// `size` is the terminal the face will show it in, when it knows: the
/// shell's first prompt is written for that width before any face has
/// attached, and zsh's prompt mark (`PROMPT_SP`: the reverse-video `%`
/// plus a line of spaces, erased by the prompt only when it fits) wraps
/// into a line of its own in a narrower face — the `%` above a fresh
/// shell's first prompt on the phone. `None` is the 80×24 of every
/// terminal that has not been told.
pub async fn open_term_on(
    root: &Path,
    machine: &str,
    title: &str,
    cwd: &str,
    size: Option<(u16, u16)>,
    token: Option<&str>,
) -> Result<String, String> {
    Box::pin(open_term_on_in(
        root, None, machine, title, cwd, size, token,
    ))
    .await
}

fn terminal_size(size: Option<(u16, u16)>) -> (u16, u16) {
    size.map(|(c, r)| (c.clamp(20, 500), r.clamp(5, 200)))
        .unwrap_or((80, 24))
}

pub(crate) async fn open_term_on_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    machine: &str,
    title: &str,
    cwd: &str,
    size: Option<(u16, u16)>,
    token: Option<&str>,
) -> Result<String, String> {
    let size = terminal_size(size);
    let opened;
    let n: &Node = match node {
        Some(node) => node,
        None => {
            if let Some(id) = khor_node::face_control::open_legacy_remote_on_resident(
                root, machine, title, cwd, size, token,
            )
            .await?
            {
                return Ok(id.0);
            }
            opened = open_async(root).await?;
            &opened
        }
    };
    if machine.is_empty() || machine == n.name() {
        return khor_node::face_control::open_local_machine_terminal(n, title, cwd, size)
            .map(|id| id.0);
    }
    let title = if title.trim().is_empty() {
        "shell"
    } else {
        title.trim()
    };
    let id = n
        .open_on(
            machine,
            khor_node::kind::SHELL,
            title,
            cwd.trim(),
            &[],
            size,
            token,
        )
        .await?;
    Ok(id.0)
}

/// A new shell with literal initial input; reconnect and retry cannot send it twice.
pub async fn open_shell(
    root: &Path,
    machine: &str,
    cwd: &str,
    command: &str,
    title: &str,
    size: Option<(u16, u16)>,
    token: &str,
    shell: Option<khor_node::shell_start::WindowsShell>,
) -> Result<String, String> {
    let start = shell_start(cwd, command, title, size, token, shell);
    Ok(khor_node::face_control::open_shell(root, machine, start)
        .await?
        .0)
}

pub(crate) fn shell_start(
    cwd: &str,
    command: &str,
    title: &str,
    size: Option<(u16, u16)>,
    token: &str,
    shell: Option<khor_node::shell_start::WindowsShell>,
) -> khor_node::shell_start::ShellStart {
    let size = size.unwrap_or((80, 24));
    khor_node::shell_start::ShellStart {
        argv: None,
        shell,
        token: token.into(),
        title: title.into(),
        cwd: cwd.into(),
        command: command.into(),
        cols: size.0,
        rows: size.1,
        headless: false,
    }
}

/// Issues a one-time pairing ticket. It carries the live endpoint's
/// addresses, so it needs a resident serve — and both skins embed one
/// (the bridge and the app each start `serve` on their own thread), so
/// the GUI can issue a real ticket without a terminal.
pub async fn invite(root: &Path) -> Result<Ticket, String> {
    invite_with(root, None).await
}

pub(crate) async fn trust_answer(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    action: khor_node::face_trust::Action,
) -> Result<khor_node::face_trust::Answer, String> {
    use khor_node::face_trust;
    match node {
        Some(node) => face_trust::resident(node.clone(), action).await,
        None => match face_trust::on_resident(root, &action).await? {
            Some(answer) => Ok(answer),
            None => {
                face_trust::resident(std::sync::Arc::new(open_async(root).await?), action).await
            }
        },
    }
}

pub(crate) async fn invite_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
) -> Result<Ticket, String> {
    use khor_node::face_trust::{self, Action, Answer};
    let Answer::Invitation { ticket: token } = trust_answer(root, node, Action::Invite).await?
    else {
        return Err(face_trust::unconfirmed(""));
    };
    Ok(Ticket {
        qr: qr::encode(&token),
        token,
        minutes: khor_node::link::invite_window_minutes(),
    })
}

/// Joins with someone's ticket. Async because `Node::pair` dials — and
/// because a resident serve holds this key's one endpoint, the call
/// usually hands off to it over loopback rather than dialing here.
pub async fn pair(root: &Path, ticket: &str) -> Result<String, String> {
    match khor_node::NodeClient::new(root)
        .pair_on_resident(ticket)
        .await?
    {
        Some(name) => Ok(name),
        None => open_async(root).await?.pair(ticket).await,
    }
}

/// One machine's answer to a sync round (`khor sync`): whether it was
/// reached, and the node's own sentence either way.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SyncOutcome {
    /// The machine, by the name on the glass.
    pub machine: String,
    pub ok: bool,
    /// What was exchanged, or why it could not be.
    pub said: String,
}

/// **A sync round with every machine, now** (`khor sync`) — what pulling
/// a list down asks for (the redesign, 2026-10-02). Through the resident
/// serve when there is one (`Node::sync_now`), so the round is the one
/// the serve would have run on its own beat, only sooner. Async for
/// `pair`'s reason: it dials, and a machine that is away costs a dial's
/// timeout.
pub async fn sync_now(root: &Path) -> Result<Vec<SyncOutcome>, String> {
    let outcomes = match khor_node::NodeClient::new(root)
        .sync_now_on_resident()
        .await?
    {
        Some(outcomes) => outcomes,
        None => open_async(root).await?.sync_now().await?,
    };
    Ok(sync_outcomes(outcomes))
}

pub(crate) fn sync_outcomes(outcomes: Vec<(String, Result<String, String>)>) -> Vec<SyncOutcome> {
    outcomes
        .into_iter()
        .map(|(machine, verdict)| match verdict {
            Ok(said) => SyncOutcome {
                machine,
                ok: true,
                said,
            },
            Err(said) => SyncOutcome {
                machine,
                ok: false,
                said,
            },
        })
        .collect()
}

/// One machine waiting for the root holder (`khor pending`) — the node's
/// [`khor_node::PendingRow`], minted here for [`LeaveOutcome`]'s reason:
/// what crosses to a face is this crate's own type.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct PendingRow {
    pub id: String,
    /// The name on the glass.
    pub name: String,
    /// `device`, `satellite` or `leave` — the face picks the word.
    pub kind: String,
}

/// What the devices list shows above its rows (docs/CONNECT.md 根不在场):
/// who waits, and **whether this machine can do anything about it** —
/// the holder gets a button per row, everyone else a sentence saying
/// where the button is. One answer, so the two cannot disagree.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Waiting {
    pub holds: bool,
    pub rows: Vec<PendingRow>,
}

/// Who waits for the root holder, and whether this machine is it.
pub async fn waiting(root: &Path) -> Result<Waiting, String> {
    waiting_with(root, None).await
}

pub(crate) async fn waiting_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
) -> Result<Waiting, String> {
    use khor_node::face_trust::{self, Action, Answer};
    let Answer::Waiting { holds, rows } = trust_answer(root, node, Action::Waiting).await? else {
        return Err(face_trust::unconfirmed(""));
    };
    Ok(Waiting {
        holds,
        rows: rows
            .into_iter()
            .map(|r| PendingRow {
                id: r.id,
                name: r.name,
                kind: r.kind,
            })
            .collect(),
    })
}

/// Sign and push through the existing identity owner, then read its new view.
pub async fn approve(root: &Path, machine: &str) -> Result<Waiting, String> {
    approve_with(root, None, machine).await
}

pub(crate) async fn approve_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    machine: &str,
) -> Result<Waiting, String> {
    use khor_node::face_trust::{self, Action, Answer};
    let action = Action::Approve {
        machine: machine.to_owned(),
    };
    // Standalone keeps one Node for both phases, just as before this migration.
    let legacy;
    let (answer, owner) = match node {
        Some(node) => (
            face_trust::resident(node.clone(), action).await?,
            Some(node),
        ),
        None => match face_trust::on_resident(root, &action).await? {
            Some(answer) => (answer, None),
            None => {
                legacy = std::sync::Arc::new(open_async(root).await?);
                (
                    face_trust::resident(legacy.clone(), action).await?,
                    Some(&legacy),
                )
            }
        },
    };
    if !matches!(answer, Answer::Approved { .. }) {
        return Err(face_trust::unconfirmed(""));
    }
    // Approval has already persisted; a failed subsequent view must not be
    // interpreted as a refusal before signing, or retried as another approval.
    waiting_with(root, owner)
        .await
        .map_err(face_trust::unconfirmed)
}

/// The root's 24 words, for 「…」 → 安全 after the person pressed
/// 「显示…」. **App-only** (`tests/command_tables.rs` has why).
///
/// **On demand only** (2026-10-01, the owner: 「根钥匙是不是只在共享的时候
/// 出现更友好」). The app used to ask at first start whether a root born
/// here had had its words seen (`root_unshown`) and mark them seen when
/// the prompt closed (`root_words_seen`); nothing opens on its own now, so
/// both questions went. Showing still clears the node's mark.
pub async fn root_words(root: &Path) -> Result<String, String> {
    root_words_with(root, None).await
}

pub(crate) async fn root_words_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
) -> Result<String, String> {
    use khor_node::face_trust::{self, Action, Answer};
    match trust_answer(root, node, Action::RootWords { confirmation: None }).await? {
        Answer::Words { words } => Ok(words),
        _ => Err(face_trust::unconfirmed("")),
    }
}

/// How a leave ended, per machine that was in the table (docs/MORE.md
/// 离开). The node's [`khor_node::link::Left`], minted here for the
/// same reason [`LockFacts`] is minted here: what crosses to a face is
/// this crate's own type, so the node is free to carry more.
///
/// **Two lists rather than a count**, which is the node's judgment and
/// not this file's: a machine in `untold` is one somebody has to go and
/// run `khor forget` on, and a number names none of them.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LeaveOutcome {
    pub told: Vec<String>,
    pub untold: Vec<String>,
}

/// This machine leaves the network — the call `khor leave <本机>` makes,
/// from the identity card.
///
/// **The name is passed through, not checked here.** `Node::leave` is
/// what refuses a name that is not this machine's, and a second rule on
/// this side would be the drift `lock::reset_identity` names: two rules
/// about one irreversible act, and the one nobody runs is the one that
/// rots. The page still disables its button on an empty box, which is
/// about the button being live, not about the act.
pub async fn leave(root: &Path, name_typed: &str) -> Result<LeaveOutcome, String> {
    leave_with(root, None, name_typed).await
}

pub(crate) async fn leave_with(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    name_typed: &str,
) -> Result<LeaveOutcome, String> {
    use khor_node::face_trust::{self, Action, Answer};
    let Answer::Left { left, .. } = trust_answer(
        root,
        node,
        Action::Leave {
            name_typed: name_typed.to_owned(),
        },
    )
    .await?
    else {
        return Err(face_trust::unconfirmed(""));
    };
    Ok(LeaveOutcome {
        told: left.told,
        untold: left.untold,
    })
}

/// Pauses or resumes this machine (docs/MORE.md 暂停) — the call
/// `khor pause` and `khor resume` make.
///
/// **Refusing the state it is already in is the node's rule**, not a
/// thing this side re-decides: a card that greyed the control out would
/// be the second rule `lock::reset_identity` warns about, and the face
/// wants the sentence anyway to say what happened.
pub fn set_paused(root: &Path, on: bool) -> Result<(), String> {
    khor_node::pause::set_on(root, on)
}

/// Pauses or resumes talking to one machine, by name (SHELL.md 第五轮
/// 第 3 条) — the row menu's 暂停 / 恢复, the call `khor pause <机器>`
/// makes. This machine's own name is [`set_paused`]. Answers the
/// sentence the face shows.
pub async fn set_machine_paused(root: &Path, machine: &str, on: bool) -> Result<String, String> {
    face_edits::device(
        root,
        DeviceEdit::Pause {
            machine: machine.to_owned(),
            on,
        },
    )
    .await?
    .into_text()
}

#[cfg(test)]
mod wizard_agent_tests {
    use super::*;

    /// The wizard's door went async on 2026-09-02 (在哪台批 — it can
    /// dial another machine now) and these tests never followed: they
    /// sat red, unrun, until the 机器页 batch tripped over them. The
    /// runtime is built the way every blocking door in this file
    /// builds one.
    fn wait<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    /// A scratch tree that **takes itself away however the test leaves**
    /// (`crates/node/src/tests.rs::Scratch` has the whole reasoning: a
    /// cleanup written at the end of a test is skipped by the assertion
    /// that fails, so a red run leaks a directory every time it is red).
    /// A copy per file, which is this repo's convention for test helpers —
    /// it costs no dev-dependency.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn root(tag: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("khor-wizard-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    /// **The 智能体 answer is an open position, and it refuses by name.**
    ///
    /// The refusal used to be `wizard_unknown_agent` — a programmer's
    /// error, because the wizard could only send one of two words. Now
    /// anything can arrive, so it is a lookup, and the sentence has to
    /// be the registry's: naming what *is* registered is what turns a
    /// typo into a one-step fix instead of a second command.
    ///
    /// It is the same call the CLI makes (`Node::agent_or_refuse`) —
    /// asserted here rather than trusted, because "the faces are
    /// equivalent" is a claim about a shared function, and a copy would
    /// satisfy every other assertion in this file.
    #[test]
    fn a_name_nobody_registered_is_refused_the_way_the_command_line_refuses_it() {
        let r = root("unknown");
        let n = khor_node::Node::open(r.to_path_buf()).unwrap();
        n.register_agent("zed", &["some-acp-agent".to_owned()])
            .unwrap();

        let why = wait(open_session(&r, "~", "", "chat", "zedd", "", None))
            .expect_err("no such registration");
        assert_eq!(
            why,
            n.agent_or_refuse("zedd").unwrap_err(),
            "the wizard refuses in the registry's own words, not its own"
        );
        assert!(
            why.contains("zed"),
            "and the refusal names what is registered: {why}"
        );
    }

    #[test]
    fn registered_agents_refuse_terminal_but_accept_the_scheduler_form() {
        let r = root("forms");
        let n = khor_node::Node::open(r.to_path_buf()).unwrap();
        let missing_command = r.join("missing-agent");
        assert!(!missing_command.exists());
        n.register_agent("zed", &[missing_command.display().to_string()])
            .unwrap();

        let term =
            wait(open_session(&r, "~", "", "term", "zed", "", None)).expect_err("no terminal form");
        assert_eq!(term, khor_catalog::msg::wizard_registered_no_terminal());

        let missing_directory = r.join("missing-directory");
        let directory = missing_directory.to_str().unwrap();
        let why = wait(open_session(&r, directory, "", "agent", "zed", "", None))
            .expect_err("the scheduler directory does not exist");
        assert_eq!(why, khor_catalog::msg::no_such_dir(directory));

        // A valid directory reaches the registered launch path. The absolute,
        // absent command makes the result independent of the machine's PATH.
        let spec = n.agent_or_refuse("zed").unwrap();
        let expected =
            khor_node::Node::agent_launch(&spec).expect_err("no installed fixture command");
        let sched = wait(open_session(
            &r,
            r.to_str().unwrap(),
            "",
            "agent",
            "zed",
            "",
            None,
        ))
        .expect_err("the registered scheduler command is absent");
        assert_eq!(sched, expected);
    }

    /// khor's own two keep every form they had. The control for the
    /// pair above: a rule that refused `term` for everything would pass
    /// both of them.
    #[test]
    fn the_two_khor_ships_keep_the_forms_they_had() {
        let r = root("builtin");
        let _n = khor_node::Node::open(r.to_path_buf()).unwrap();
        // Refused for what it *is*, not for the form — codex is
        // chat-only and claude is not, which is the pre-批⑥ shape and
        // must survive the open position.
        assert_eq!(
            wait(open_session(&r, "~", "", "term", "codex", "", None))
                .expect_err("codex has no terminal form"),
            khor_catalog::msg::wizard_codex_chat_only()
        );
        // claude's `term` is not refused on the agent axis at all: it
        // gets as far as the directory, which is the next question.
        let claude_term = wait(open_session(
            &r,
            "/nonexistent/khor-no-such-dir",
            "",
            "term",
            "claude",
            "",
            None,
        ))
        .expect_err("that directory does not exist");
        assert_eq!(
            claude_term,
            khor_catalog::msg::no_such_dir("/nonexistent/khor-no-such-dir"),
            "claude+term is refused by the directory, never by the form"
        );
    }
}

/// Actual vendor configuration on one explicitly selected computer.
#[derive(Debug, Clone, Serialize, TS)]
pub struct RecognitionEntry {
    pub agent: String,
    pub state: String,
    pub managed: bool,
    pub path: String,
    pub error: Option<String>,
}
pub async fn agent_recognition(
    root: &Path,
    machine: &str,
    action: &str,
    agent: Option<&str>,
) -> Result<Vec<RecognitionEntry>, String> {
    agent_recognition_in(root, None, machine, action, agent).await
}

pub(crate) async fn agent_recognition_in(
    root: &Path,
    node: Option<&std::sync::Arc<Node>>,
    machine: &str,
    action: &str,
    agent: Option<&str>,
) -> Result<Vec<RecognitionEntry>, String> {
    let action = recognition_action(action, agent)?;
    let report = match node {
        Some(node) => node.recognition_resident(machine, action).await?,
        None => khor_node::recognition::on(root, machine, action).await?,
    };
    Ok(recognition_rows(report))
}

pub(crate) fn recognition_action(
    action: &str,
    agent: Option<&str>,
) -> Result<khor_node::recognition::Action, String> {
    use khor_node::recognition::{Action, Agent};
    let selected = || match agent {
        Some("claude") => Ok(Agent::Claude),
        Some("codex") => Ok(Agent::Codex),
        _ => Err("unknown recognition agent".to_owned()),
    };
    let action = match action {
        "read" => Action::Read,
        "enable" => Action::Enable(selected()?),
        "disable" => Action::Disable(selected()?),
        _ => return Err("unknown recognition action".into()),
    };
    Ok(action)
}

pub(crate) fn recognition_rows(report: khor_node::recognition::Report) -> Vec<RecognitionEntry> {
    use khor_node::recognition::Agent;
    report
        .entries
        .into_iter()
        .map(|e| RecognitionEntry {
            agent: match e.agent {
                Agent::Claude => "claude",
                Agent::Codex => "codex",
            }
            .into(),
            state: e.state,
            managed: e.managed,
            path: e.path,
            error: e.error,
        })
        .collect()
}

/// Local durable editor snapshots ride the network decision documents.
pub use khor_node::DraftRevision;
pub async fn session_drafts(root: &Path) -> Result<Vec<DraftRevision>, String> {
    khor_node::session_drafts::list(root).await
}
pub async fn edit_session_draft(
    root: &Path,
    revision: DraftRevision,
    parents: Vec<String>,
) -> Result<Vec<DraftRevision>, String> {
    khor_node::session_drafts::edit(root, revision, parents).await
}
