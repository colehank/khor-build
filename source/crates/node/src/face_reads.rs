//! Read models shared by the resident and the compatibility path for older nodes.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use khor_core::{Link, Road, WatchedDir, avatar::Avatar};
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, watch};
use ts_rs::TS;

use crate::{
    AvatarStyle, DeviceInfo, FaceShape, Node, PRESETS, Variant, list::Arrange,
    vitals::local::Reading,
};

const READ_SLOTS: usize = 4;
static READS: Semaphore = Semaphore::const_new(READ_SLOTS);
static JOURNAL_WAITING: Semaphore = Semaphore::const_new(8);
static SESSION_UPDATES: Semaphore = Semaphore::const_new(16);
// Reconcile state that can be written by a host or older CLI process.
const SESSION_RECONCILE: Duration = Duration::from_secs(2);
const SESSION_BATCH_WINDOW: Duration = Duration::from_millis(8);

#[cfg(test)]
#[path = "face_reads_journal_tests.rs"]
mod journal_owner_tests;

#[cfg(test)]
#[path = "face_reads_face_choices_tests.rs"]
mod face_choices_owner_tests;

#[cfg(test)]
#[path = "face_reads_usage_agents_tests.rs"]
mod usage_agents_owner_tests;

#[cfg(test)]
#[path = "face_reads_reach_tests.rs"]
mod reach_owner_tests;

#[cfg(test)]
#[path = "face_reads_find_day_tests.rs"]
mod find_day_owner_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_reads_runtime_tests.rs"]
pub(crate) mod metadata_runtime_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_reads_session_runtime_tests.rs"]
mod session_runtime_tests;

/// The original global-search rows, in the owning Node's matching and sort order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct FindHit {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub note: Option<String>,
}

/// Words, unwatched minutes and observed absence retain distinct wire shapes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DayMark {
    Word(String),
    Unwatched,
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DayRun {
    pub mark: DayMark,
    #[ts(type = "number")]
    pub cells: u32,
}

pub async fn find_on_resident(root: &Path, word: &str) -> Result<Option<Vec<FindHit>>, String> {
    if word.len() > crate::proto::MAX_FRAME - 512 {
        return Err("find query exceeds the request size limit".into());
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_FIND_DAY,
        crate::ipc::Op::FaceFind {
            word: word.to_owned(),
        },
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceFind { rows }) => return Ok(Some(rows)),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err("find rows exceed the response size limit".into());
        }
        Some(_) => return Err("resident returned another find reply".into()),
        None => {}
    }
    let _ = root;
    Ok(None)
}

/// Require a publication for this External read's root. A selected older
/// endpoint keeps its original capability fallback; explicit-root callers
/// outside this scope keep their cold path.
pub async fn with_published_owner<T>(
    root: &Path,
    read: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    crate::link::with_published_face_owner(root, read).await
}

pub async fn find(root: &Path, word: &str) -> Result<Vec<FindHit>, String> {
    if let Some(rows) = find_on_resident(root, word).await? {
        return Ok(rows);
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    legacy_find(node, word.to_owned()).await
}

fn find_rows(node: &Node, word: &str) -> Result<Vec<FindHit>, String> {
    // Node::find includes its original sessions/roster-upgrade behavior,
    // page-kind tabs, catalog labels and ranking. Do not reproduce it here.
    Ok(node
        .find(word)?
        .into_iter()
        .map(|hit| FindHit {
            kind: hit.kind,
            id: hit.id,
            label: hit.label,
            note: hit.note,
        })
        .collect())
}

pub async fn resident_find(node: Arc<Node>, word: String) -> Result<Vec<FindHit>, String> {
    node_query(node, Some(crate::ipc::DEADLINE_LOCAL), move |node| {
        find_rows(node, &word)
    })
    .await
}

pub async fn legacy_find(node: Arc<Node>, word: String) -> Result<Vec<FindHit>, String> {
    bounded_query_until(crate::deadline::earlier(None), move || {
        find_rows(&node, &word)
    })
    .await
}

pub async fn day_strips(root: &Path, cells: u32) -> Result<BTreeMap<String, Vec<DayRun>>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_FIND_DAY,
        crate::ipc::Op::FaceDayStrips { cells },
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceDayStrips { rows }) => return Ok(rows),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err("day strips exceed the response size limit".into());
        }
        Some(_) => return Err("resident returned another day strips reply".into()),
        None => {}
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    bounded_query_until(crate::deadline::earlier(None), move || {
        day_rows(&node, cells)
    })
    .await
}

fn day_rows(node: &Node, cells: u32) -> Result<BTreeMap<String, Vec<DayRun>>, String> {
    // Keep the original local/peer history, last-observed cutoff, rank,
    // resolution clamp and roster upgrade. This is not the sessions poll.
    Ok(node
        .day_strips(cells as usize)?
        .into_iter()
        .map(|(id, runs)| {
            (
                id,
                runs.into_iter()
                    .map(|run| DayRun {
                        mark: match run.cell {
                            khor_core::DayCell::Word(word) => DayMark::Word(word.key().to_owned()),
                            khor_core::DayCell::Unwatched => DayMark::Unwatched,
                            khor_core::DayCell::Absent => DayMark::Absent,
                        },
                        cells: run.cells,
                    })
                    .collect(),
            )
        })
        .collect())
}

pub async fn resident_day_strips(
    node: Arc<Node>,
    cells: u32,
) -> Result<BTreeMap<String, Vec<DayRun>>, String> {
    node_query(node, Some(crate::ipc::DEADLINE_LOCAL), move |node| {
        day_rows(node, cells)
    })
    .await
}

/// The view consumed by the desktop and Web device lists. It travels over
/// local IPC without the installation, identity or SSH configuration.
#[derive(Debug, Serialize, Deserialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub shown: String,
    pub label: Option<String>,
    pub here: bool,
    pub paused: bool,
    pub face: Option<Avatar>,
    pub pinned: bool,
    pub link: Option<Link>,
    pub sponsor: Option<String>,
    pub ssh_jump: Option<String>,
    pub watch: Vec<String>,
    pub watched: Option<(Vec<WatchedDir>, u64)>,
    pub receive_dir: Option<String>,
    pub receive_at: Option<String>,
    pub receive_for: Option<String>,
    pub receive_why: Option<String>,
    pub hosts: bool,
    pub vitals: Option<Reading>,
    pub roads: Vec<Road>,
}

pub async fn devices(root: &Path) -> Result<Vec<DeviceView>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_DEVICES,
        crate::ipc::Op::FaceDevices,
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceDevices { rows }) => return Ok(rows),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        None | Some(crate::ipc::Reply::FaceReadTooLarge) => {}
        Some(_) => return Err("resident returned another device list reply".into()),
    }
    // Older residents still supply live roads through Hops. This path also
    // serves root-only callers and the development bridge with no resident.
    let node = Node::open_async(root.to_path_buf()).await?;
    let links = node.links().await.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        let all = node.devices()?;
        Ok(device_rows(&node, all, links))
    })
    .await
    .map_err(|error| error.to_string())?
}

pub async fn resident_devices(node: Arc<Node>) -> Result<Vec<DeviceView>, String> {
    node_query(node, None, move |node| {
        let all = display_devices(node)?;
        let links = node.links_of_devices(
            all.iter()
                .filter(|device| device.id != node.device_str())
                .map(|device| device.id.clone()),
        );
        Ok(device_rows(node, all, links))
    })
    .await
}

/// Preserve offline / old-owner reading, but never initialize another Node
/// after an advertised owner's failed, refused or malformed reply.
pub async fn journal(
    root: &Path,
    machine: &str,
    minutes: u64,
) -> Result<Vec<crate::journal::Line>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    if machine.len() <= crate::proto::MAX_FRAME - 512 {
        match crate::link::face_read_on_resident(
            root,
            crate::ipc::FACE_READ_JOURNAL,
            crate::ipc::Op::FaceJournal {
                machine: machine.to_owned(),
                minutes,
            },
        )
        .await?
        {
            Some(crate::ipc::Reply::FaceJournal { rows }) => return Ok(rows),
            Some(crate::ipc::Reply::Refused { why }) => return Err(why),
            None | Some(crate::ipc::Reply::FaceReadTooLarge) => {}
            Some(_) => return Err("resident returned another journal reply".into()),
        }
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    resident_journal(node, machine.to_owned(), minutes).await
}

/// The existing formatter, device-name mapping and journal flush stay with
/// their Node. A lost reader retains its physical disk admission until EOF.
pub async fn resident_journal(
    node: Arc<Node>,
    machine: String,
    minutes: u64,
) -> Result<Vec<crate::journal::Line>, String> {
    node_query(node, Some(crate::ipc::DEADLINE_LOCAL), move |node| {
        Ok(node.journal(Some(&machine), minutes))
    })
    .await
}

/// The owner retains the existing complete history, model rows, unreadable
/// count and its own civil day. An advertised owner is never replaced by
/// another Node after a failed or oversized response.
pub async fn usage(root: &Path) -> Result<khor_core::Usage, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_USAGE,
        crate::ipc::Op::FaceUsage,
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceUsage { view }) => return Ok(view),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err("usage history exceeds the response size limit".into());
        }
        Some(_) => return Err("resident returned another usage reply".into()),
        None => {}
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    bounded_query_until(crate::deadline::earlier(None), move || {
        node.usage_everywhere()
    })
    .await
}

pub async fn resident_usage(node: Arc<Node>) -> Result<khor_core::Usage, String> {
    node_query(
        node,
        Some(crate::ipc::DEADLINE_LOCAL),
        Node::usage_everywhere,
    )
    .await
}

/// A launch label produced by the owning Node, after its shipped ACP
/// defaults and this person's overrides have been merged and sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentView {
    pub name: String,
    pub command: String,
}

pub async fn agents(root: &Path) -> Result<Vec<AgentView>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_AGENTS,
        crate::ipc::Op::FaceAgents,
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceAgents { rows }) => return Ok(rows),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err("agent list exceeds the response size limit".into());
        }
        Some(_) => return Err("resident returned another agent list reply".into()),
        None => {}
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    bounded_query_until(crate::deadline::earlier(None), move || agent_views(&node)).await
}

pub async fn resident_agents(node: Arc<Node>) -> Result<Vec<AgentView>, String> {
    node_query(node, Some(crate::ipc::DEADLINE_LOCAL), agent_views).await
}

fn agent_views(node: &Node) -> Result<Vec<AgentView>, String> {
    Ok(node
        .agents()?
        .into_iter()
        .map(|(name, spec)| AgentView {
            name,
            command: spec.typed(),
        })
        .collect())
}

/// One option on the variant or shape axis, already painted.
///
/// The face is **this machine's real face under that option**, derived by
/// `khor_node::Node::face_under` — the same function and the same seed
/// every row's face goes through. Letting the frontend build previews
/// would put a second painter in the one place a second painter costs
/// most: a preview is all the evidence anybody has before pressing.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FaceChoice {
    /// The stable key (`Variant::key`, `FaceShape::key`). The word beside
    /// it is looked up in the catalog at paint time, never carried here.
    pub key: String,
    pub face: Avatar,
}

/// A factory palette, painted, and the five slots it would set.
///
/// It carries its colors because **a palette only ever reaches the
/// library as five colors** (`Node::restyle`). Pressing a factory button
/// and dragging one well then travel the same path, so there is no
/// second way for a palette to arrive that could behave differently.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PaletteChoice {
    /// The palette's `id` (`khor_core::avatar::PRESETS`).
    pub key: String,
    pub colors: Vec<String>,
    pub face: Avatar,
}

/// What this machine is wearing, and every option painted as it would
/// look on it.
///
/// **One call, not one per option**, and each option's face derived with
/// the *other two axes left where they are* — so a swatch is literally
/// "what you get if you press this" rather than a face assembled out of
/// factory defaults that nobody would ever see.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FaceChoices {
    /// The face as it stands — the same picture the rail and this
    /// machine's own device row are painting.
    pub face: Avatar,
    /// The five slots as they stand, `#rrggbb`.
    pub colors: Vec<String>,
    /// Which factory palette those five are, when they are one. `None`
    /// once a slot has been changed by hand, and then **no** palette is
    /// marked: a nearest match would light a button nobody pressed, and
    /// pressing that lit button would then look like a control that does
    /// nothing (docs/UX.md 做了但没变化).
    pub preset: Option<String>,
    pub variant: String,
    pub shape: String,
    pub palettes: Vec<PaletteChoice>,
    pub variants: Vec<FaceChoice>,
    pub shapes: Vec<FaceChoice>,
}

/// The complete preview uses its target machine's original identity seed and
/// persisted style; every option keeps the other two axes unchanged.
pub async fn face_choices(root: &Path, machine: &str) -> Result<FaceChoices, String> {
    // A request too large to frame cannot authorize another local identity.
    if machine.len() > crate::proto::MAX_FRAME - 512 {
        return Err("face choice target exceeds the request size limit".into());
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_FACE_CHOICES,
        crate::ipc::Op::FaceChoices {
            machine: machine.to_owned(),
        },
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceChoices { view }) => return Ok(view),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err("face choices exceed the response size limit".into());
        }
        Some(_) => return Err("resident returned another face choice reply".into()),
        None => {}
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    let machine = machine.to_owned();
    bounded_query_until(crate::deadline::earlier(None), move || {
        face_choices_from_node(&node, &machine)
    })
    .await
}

pub async fn resident_face_choices(
    node: Arc<Node>,
    machine: String,
) -> Result<FaceChoices, String> {
    node_query(node, Some(crate::ipc::DEADLINE_LOCAL), move |node| {
        face_choices_from_node(node, &machine)
    })
    .await
}

fn face_choices_from_node(n: &Node, machine: &str) -> Result<FaceChoices, String> {
    let device = if machine.is_empty() {
        n.device_str().to_owned()
    } else {
        machine.to_owned()
    };
    let now = n.checked_avatar_style_of(&device)?.unwrap_or_default();
    // An id with no seed has no face to paint, and a chooser drawing the
    // factory default for it would be inviting somebody to restyle a
    // machine khor cannot render.
    let paint = |st: &AvatarStyle| {
        n.face_under_for(&device, st)
            .ok_or_else(|| khor_catalog::msg::no_such_machine(machine, String::new()))
    };
    Ok(FaceChoices {
        face: paint(&now)?,
        colors: now.palette.colors().to_vec(),
        preset: now.palette.preset_id().map(str::to_owned),
        variant: now.variant.key().to_owned(),
        shape: now.shape.key().to_owned(),
        palettes: PRESETS
            .iter()
            .map(|p| {
                Ok(PaletteChoice {
                    key: p.id.to_owned(),
                    colors: p.colors.iter().map(|c| c.to_string()).collect(),
                    face: paint(&AvatarStyle {
                        palette: p.palette(),
                        ..now.clone()
                    })?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        variants: Variant::ALL
            .iter()
            .map(|v| {
                Ok(FaceChoice {
                    key: v.key().to_owned(),
                    face: paint(&AvatarStyle {
                        variant: *v,
                        ..now.clone()
                    })?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        shapes: FaceShape::ALL
            .iter()
            .map(|sh| {
                Ok(FaceChoice {
                    key: sh.key().to_owned(),
                    face: paint(&AvatarStyle {
                        shape: *sh,
                        ..now.clone()
                    })?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
    })
}

// Share the original four physical seats and eight waiting positions. The
// actual serving Node owns admitted I/O even when its reader or runtime ends.
// Explicit cold callers keep using their calling runtime and original budget.
pub(crate) async fn node_query<T: Send + 'static>(
    node: Arc<Node>,
    budget: Option<Duration>,
    read: impl FnOnce(&Node) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let by = crate::deadline::earlier(budget.map(|budget| tokio::time::Instant::now() + budget));
    let runtime = node.resident_runtime.get().cloned();
    if runtime.is_some() {
        node.require_serving()?;
    }
    let busy = || khor_catalog::msg::storage_io_busy().to_owned();
    let waiting = JOURNAL_WAITING.try_acquire().map_err(|_| busy())?;
    let permit = crate::deadline::wait(by, READS.acquire())
        .await
        .map_err(|_| busy())?
        .map_err(|error| error.to_string())?;
    drop(waiting);
    let physical_owner = if runtime.is_some() {
        node.require_serving()?;
        Some(crate::khor_agent::runtime::enter_observer_for(
            node.root(),
            &node.agent_generation,
        )?)
    } else {
        None
    };
    let owned = runtime.is_some();
    let runtime = runtime.unwrap_or_else(tokio::runtime::Handle::current);
    let (send, receive) = tokio::sync::oneshot::channel();
    runtime.spawn_blocking(move || {
        let _permit = permit;
        let _physical_owner = physical_owner;
        // A dropped reader must not start a queued scan after it returns.
        if send.is_closed() || by.is_some_and(|by| tokio::time::Instant::now() >= by) {
            return;
        }
        let result = if owned {
            node.require_serving().and_then(|()| read(&node))
        } else {
            read(&node)
        };
        let _ = send.send(result);
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| busy())?
        .map_err(|error| error.to_string())?
}

// Standalone and old-capability readers keep their previous cold-scan wait,
// while still respecting an outer caller's absolute deadline, if supplied.
pub(crate) async fn bounded_query_until<T: Send + 'static>(
    by: Option<tokio::time::Instant>,
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let busy = || khor_catalog::msg::storage_io_busy().to_owned();
    let waiting = JOURNAL_WAITING.try_acquire().map_err(|_| busy())?;
    let permit = crate::deadline::wait(by, READS.acquire())
        .await
        .map_err(|_| busy())?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    let read = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    });
    crate::deadline::wait(by, read)
        .await
        .map_err(|_| busy())?
        .map_err(|e| e.to_string())?
}

fn display_devices(node: &Node) -> Result<Vec<DeviceInfo>, String> {
    let dir = khor_sync::devices::devices_dir(node.root());
    node.device_reader
        .read(&dir, node.peer)
        .map(|doc| doc.all())
        // Keep the existing recovery for incomplete or damaged piles.
        .or_else(|_| node.devices())
}

pub(crate) async fn collect_on_worker<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    collect_on_runtime(&tokio::runtime::Handle::current(), read).await
}

pub(crate) async fn collect_on_runtime<T: Send + 'static>(
    runtime: &tokio::runtime::Handle,
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let permit = READS.acquire().await.map_err(|error| error.to_string())?;
    runtime
        .spawn_blocking(move || {
            // An abandoned IPC request leaves the permit with its running disk work.
            let _permit = permit;
            read()
        })
        .await
        .map_err(|error| error.to_string())?
}

fn device_rows(node: &Node, all: Vec<DeviceInfo>, links: Vec<(String, Link)>) -> Vec<DeviceView> {
    let here = node.device_str();
    let mut mine = node.local_vitals();
    let names: HashMap<_, _> = all
        .iter()
        .map(|device| (device.id.clone(), device.name.clone()))
        .collect();
    let network_name = |device: &str| {
        names
            .get(device)
            .cloned()
            .unwrap_or_else(|| device.to_owned())
    };
    let mut own_roads = crate::roadbook::own_roads(&links);
    own_roads.extend(node.my_satellite_roads_in(&all));
    let roads: Vec<_> = all
        .iter()
        .map(|device| {
            let roads = if device.id == here {
                std::mem::take(&mut own_roads)
            } else {
                node.roads_of(device)
            };
            node.with_satellite_roads_in(&device.id, roads, &all)
        })
        .collect();
    let mut links: HashMap<_, _> = links.into_iter().collect();
    all.into_iter()
        .zip(roads)
        .map(|(device, roads)| {
            let is_here = device.id == here;
            let mut link = (!is_here).then(|| links.remove(&device.id)).flatten();
            if let Some(link) = &mut link {
                link.via = link.via.as_deref().map(network_name);
            }
            let vitals = if is_here {
                mine.take()
            } else {
                node.vitals_of(&device.id).map(|(vitals, age_ms)| Reading {
                    vitals,
                    age_ms,
                    stale: Vec::new(),
                })
            };
            let watched = if is_here {
                node.watched_here(&device.watch)
            } else {
                node.watched_of(&device.id)
            };
            DeviceView {
                here: is_here,
                paused: if is_here {
                    crate::pause::is_on(node.root())
                } else {
                    crate::pause::peer_on(node.root(), &device.id)
                },
                face: node.face_of(&device),
                pinned: device.pinned,
                link,
                sponsor: device.sponsor.as_deref().map(network_name),
                roads,
                vitals,
                watched,
                shown: device.shown().to_owned(),
                hosts: if is_here { node.hosts() } else { device.hosts },
                ssh_jump: device.ssh_jump,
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

/// One list row. `word` is the state *key* (`busy`…); the frontend looks
/// the display word up in the catalog at the last moment (docs/UX.md 文案).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SessionRow {
    /// Order generated by the shared attention policy, before grouping.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attention_order: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub draft: Option<String>,
    pub activity: Vec<khor_core::activity::ActivityEvent>,
    pub id: String,
    pub kind: String,
    pub title: String,
    pub word: Option<String>,
    /// Machine holding the canonical observation record, distinct from content home.
    pub observation_owner: Option<String>,
    /// Bounded canonical read selector; independent of metadata ownership.
    pub content_locator: Option<String>,
    pub can_control: bool,
    /// ms; `number` on the TS side — serde_json sends a number, and
    /// 2^53 outlives every timestamp and unread count in question.
    #[ts(type = "number")]
    pub at_ms: u64,
    #[ts(type = "number")]
    pub unread: u64,
    /// Present on reported rows: the offline axis, never a seventh word.
    pub source: Option<SourceTag>,
    /// Pinned somewhere in the network (`khor_sync::pins`). The frontend
    /// paints a mark from this and **does not sort by it** — the rows
    /// arrive in the order the node decided.
    pub pinned: bool,
    /// On the list because it was imported (docs/SHELL.md 第八轮): 删除
    /// takes it off the list and nothing else.
    pub imported: bool,
    /// Old news the default view folds into a tail count
    /// (`crate::SessionView::stale` — dead, looked at, and dead
    /// past the one threshold). The frontend folds, it never judges:
    /// the row still arrives, search still reads it, nothing is
    /// deleted.
    pub stale: bool,
    /// The word has outlived its believability
    /// (`crate::SessionView::quiet`, 词的保鲜期批): grey the row
    /// and note how long the silence is — the word itself stands
    /// untouched, and the note's duration is the row's own `at_ms`
    /// read against now.
    pub quiet: bool,
    /// Whose session this is (`khor_core::Session::category`): `claude`,
    /// `codex`, `khor`, `shell`. `None` when nobody could place it, and
    /// the frontend must render that as its own group rather than
    /// picking a neighbour — **never inferred from the title here or
    /// there** (that is the whole reason it travels on the row).
    pub category: Option<String>,
    /// The group this row landed in, as `crate::list` keys them
    /// (`pin`, `cat:…`, `dev:…`, `state:…`, or empty when the mode does
    /// not group). The frontend starts a heading where this changes
    /// between neighbouring rows — **it never works out the grouping
    /// itself**, and the prefix tells it whether the rest is a word to
    /// look up or a name to print.
    pub group: String,
    /// The face of the machine this session lives on — derived here,
    /// never in the frontend (`khor_core::avatar`). `None` only when the
    /// home device is not in this table at all, and then the row draws a
    /// blank, **not an invented face**: a made-up face gets believed,
    /// and it is not that machine's.
    pub face: Option<Avatar>,
    /// This machine hosts the session's terminal (`Node::is_hosted`) — so
    /// a terminal can attach and paint it (docs/handoff 终端画屏). False
    /// for a discovered session, a `khor run`, or a remote one; those keep
    /// the transcript or the facts, not a live screen.
    pub hosted: bool,
    /// A terminal can be had here: hosted already, or something the
    /// attach bridge can stand a host up for on first open — a local
    /// discovered tmux session, or an agent sitting inside one (the
    /// row's own `Session::term`, via `Node::attach_tmux`). What the
    /// detail routes its terminal faces on — `hosted` alone would leave
    /// every one of those on the facts pane.
    pub attachable: bool,
    /// The execution has ended on its authoritative home, including remote rows.
    pub dead: bool,
    /// The row's preview line (`khor_core::Session::last`): the newest
    /// message, transcript utterance or terminal line — the kind judged
    /// it, this only paints it.
    pub last: Option<String>,
    /// What the session's shell is doing (`khor_core::Session::doing`,
    /// roadmap 2.1): the command running or last run, its status, the
    /// directory and title. The row's second line and the tab's name are
    /// made from it; the face only words it.
    pub doing: Option<khor_core::Doing>,
    /// The network exit this session borrows (device hex), when it does
    /// (docs/NET.md 借网 via 记号). No producer yet — lands with `--via`.
    pub via: Option<String>,
    /// The exit machine's face, looked up like `face` — the 行尾右下
    /// mini avatar. `None` with `via` set draws a blank, not an invented
    /// face (Avatar.tsx's rule).
    pub via_face: Option<Avatar>,
    /// Which machine this session lives on, by the name people call it.
    ///
    /// **Not the same fact as `source`.** `source` is the offline axis:
    /// it is set only on rows another device reported, so the rows that
    /// live here carry none — which is right for "how old is this
    /// report" and wrong for "which machine is this on". Filtering by
    /// machine needs the second question answered for *every* row,
    /// including this machine's own, or the axis is missing exactly the
    /// machine people reach for first and reads as broken.
    ///
    /// The device table's name, falling back to the id's hex — the same
    /// pair `list::place_of` builds for the device arrangement, so one
    /// machine is named the same in a chip and in a group heading.
    ///
    /// Derived here rather than in the frontend for the reason `face`
    /// is: the id→name table is the node's, and a screen that resolved
    /// it itself would be a second copy that can disagree.
    pub home: String,
    /// The session's recorded directory, absolute and unfolded. Birthplace
    /// is a fallback, not a live location: the GUI's `sessionCwd` prefers
    /// `doing.cwd`, just as the node's location grouping does. Keep this
    /// field unchanged so restoring an old default workspace can still
    /// distinguish it from a manually chosen directory.
    pub place: Option<String>,
    /// The session's process sits in a tmux session on its home
    /// machine (`khor_core::Session::mux`). **What the detail routes its
    /// default face on**, ahead of the kind: a conversation khor hosts
    /// that the person has also resumed in their own tmux is one `gui`
    /// row, and the terminal is where they are.
    pub mux: bool,
    /// Cached local ending details. Remote rows use `dead` to open the reader,
    /// which asks their execution home for the authoritative ending and output.
    pub ended: Option<RowEnding>,
    /// Stable authoritative execution device hex. Missing authority remains
    /// read-only; the human-facing home label is never an action route.
    pub execution_home: Option<String>,
}

/// [`SessionRow::ended`].
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RowEnding {
    /// The exit its host recorded. `None`: the host was killed before
    /// its child ended, so nothing was recorded (宿主被结束).
    pub exit: Option<i32>,
}

impl From<crate::live::Ending> for RowEnding {
    fn from(e: crate::live::Ending) -> Self {
        match e {
            crate::live::Ending::Exit(code) => RowEnding { exit: Some(code) },
            crate::live::Ending::HostGone => RowEnding { exit: None },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SourceTag {
    pub device: String,
    #[ts(type = "number")]
    pub age_ms: u64,
}

/// Parse the shared arrangement keys used by the CLI and the faces.
pub fn session_arrangement(by: &str) -> Result<crate::list::Arrange, String> {
    use crate::list::Arrange;
    Arrange::from_key(by).ok_or_else(|| {
        let all: Vec<&str> = Arrange::ALL.iter().map(|a| a.key()).collect();
        khor_catalog::msg::not_a_way_to_arrange(by, all.join(khor_catalog::cli::name_separator()))
    })
}

pub async fn sessions(root: &Path, mode: crate::list::Arrange) -> Result<Vec<SessionRow>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_read_on_resident(
        root,
        crate::ipc::FACE_READ_SESSIONS,
        crate::ipc::Op::FaceSessions { mode },
    )
    .await?
    {
        Some(crate::ipc::Reply::FaceSessions { rows }) => return Ok(rows),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        None | Some(crate::ipc::Reply::FaceReadTooLarge) => {}
        Some(_) => return Err("resident returned another session list reply".into()),
    }
    let root = root.to_path_buf();
    collect_on_worker(move || session_rows(&Node::open(root)?, mode)).await
}

type SessionSnapshot = Arc<Vec<SessionRow>>;
type SessionReadBatch = watch::Sender<Option<Result<SessionSnapshot, String>>>;

/// Only reads that have yet to start are joinable. Every arrangement can
/// have one waiting batch, and the shared worker budget bounds scans.
#[derive(Default)]
pub(crate) struct SessionReads {
    pending: Mutex<Vec<(Arrange, Arc<SessionReadBatch>)>>,
}

// Created before spawn, so even an unpolled task canceled with its runtime
// wakes its readers and leaves no stale joinable entry behind.
struct SessionBatchCompletion {
    reads: Arc<SessionReads>,
    batch: Arc<SessionReadBatch>,
}
impl Drop for SessionBatchCompletion {
    fn drop(&mut self) {
        self.reads.remove(&self.batch);
        self.batch.send_if_modified(|reply| {
            if reply.is_none() {
                *reply = Some(Err("resident session read stopped".to_owned()));
                true
            } else {
                false
            }
        });
    }
}

impl SessionReads {
    async fn read(
        self: &Arc<Self>,
        mode: Arrange,
        scan: impl FnOnce() -> Result<Vec<SessionRow>, String> + Send + 'static,
    ) -> Result<SessionSnapshot, String> {
        self.read_on(&tokio::runtime::Handle::current(), mode, scan)
            .await
    }

    async fn read_on(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        mode: Arrange,
        scan: impl FnOnce() -> Result<Vec<SessionRow>, String> + Send + 'static,
    ) -> Result<SessionSnapshot, String> {
        let (mut answer, start) = {
            let mut pending = self.pending.lock().unwrap();
            if let Some((_, batch)) = pending.iter().find(|(arrange, _)| *arrange == mode) {
                drop(scan);
                (batch.subscribe(), None)
            } else {
                let (batch, answer) = watch::channel(None);
                let batch = Arc::new(batch);
                pending.push((mode, batch.clone()));
                (answer, Some((batch, scan)))
            }
        };
        if let Some((batch, scan)) = start {
            // Spawn outside the pending lock: an ended runtime may discard
            // this task immediately, running the completion guard's Drop.
            let completion = SessionBatchCompletion {
                reads: self.clone(),
                batch: batch.clone(),
            };
            let work = self.clone().run_batch(batch, scan);
            runtime.spawn(async move {
                let _completion = completion;
                work.await;
            });
        }
        let reply = answer
            .wait_for(Option::is_some)
            .await
            .map_err(|_| "resident session read stopped".to_owned())?;
        reply.as_ref().expect("batch has completed").clone()
    }

    async fn run_batch(
        self: Arc<Self>,
        batch: Arc<SessionReadBatch>,
        scan: impl FnOnce() -> Result<Vec<SessionRow>, String> + Send + 'static,
    ) {
        let reads = self.clone();
        let current = batch.clone();
        let work = async move {
            tokio::time::sleep(SESSION_BATCH_WINDOW).await;
            collect_on_worker(move || {
                // Close admission before opening any storage. A request made
                // after a committed edit cannot join an already-running scan.
                reads.remove(&current);
                if current.receiver_count() == 0 {
                    return Ok(None);
                }
                scan().map(|rows| Some(Arc::new(rows)))
            })
            .await
        };
        tokio::pin!(work);
        let result = loop {
            tokio::select! {
                biased;
                () = batch.closed() => {
                    if self.discard_abandoned(&batch) {
                        return;
                    }
                }
                result = &mut work => break result,
            }
        };
        // Handle failure before the blocking worker starts as well.
        self.remove(&batch);
        let reply = match result {
            Ok(Some(rows)) => Ok(rows),
            Err(error) => Err(error),
            Ok(None) => return,
        };
        batch.send_replace(Some(reply));
    }

    fn discard_abandoned(&self, batch: &Arc<SessionReadBatch>) -> bool {
        let mut pending = self.pending.lock().unwrap();
        // Another face could join between the last receiver leaving and
        // the worker taking this lock.
        if batch.receiver_count() != 0 {
            return false;
        }
        pending.retain(|(_, queued)| !Arc::ptr_eq(queued, batch));
        true
    }

    fn remove(&self, batch: &Arc<SessionReadBatch>) {
        self.pending
            .lock()
            .unwrap()
            .retain(|(_, queued)| !Arc::ptr_eq(queued, batch));
    }
}

pub async fn resident_sessions(
    node: Arc<Node>,
    mode: Arrange,
) -> Result<Arc<Vec<SessionRow>>, String> {
    session_query(node, mode, move |node| session_rows(node, mode)).await
}

async fn session_query(
    node: Arc<Node>,
    mode: Arrange,
    scan: impl FnOnce(&Node) -> Result<Vec<SessionRow>, String> + Send + 'static,
) -> Result<SessionSnapshot, String> {
    let reads = node.session_reads.get_or_init(Arc::default).clone();
    if let Some(runtime) = node.resident_runtime.get().cloned() {
        node.require_serving()?;
        let call =
            crate::khor_agent::runtime::enter_observer_for(node.root(), &node.agent_generation)?;
        return reads
            .read_on(&runtime, mode, move || {
                // The chosen owner and generation follow the real scan, even
                // if every window waiter or its calling runtime goes away.
                let _physical_owner = call;
                node.require_serving()?;
                scan(&node)
            })
            .await;
    }
    // Preserve explicit cold readers without claiming a serving generation.
    reads.read(mode, move || scan(&node)).await
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct SessionUpdate {
    pub cursor: String,
    pub rows: Vec<SessionRow>,
}

/// Return no update channel when the resident lacks the capability or cannot
/// admit the read. The face can still use the regular snapshot entry point.
pub async fn sessions_next(
    root: &Path,
    mode: crate::list::Arrange,
    after: Option<String>,
) -> Result<Option<SessionUpdate>, String> {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    {
        let _ = (root, mode, after);
        Ok(None)
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        use crate::ipc::{FACE_READ_SESSION_UPDATES, Op, Reply};
        match crate::link::face_read_on_resident(
            root,
            FACE_READ_SESSION_UPDATES,
            Op::FaceSessionsNext { mode, after },
        )
        .await?
        {
            Some(Reply::FaceSessionsNext { update }) => Ok(update),
            Some(Reply::Refused { why }) => Err(why),
            None | Some(Reply::FaceReadTooLarge) => Ok(None),
            Some(_) => Err("resident returned another session list reply".into()),
        }
    }
}

pub async fn resident_sessions_next(
    node: Arc<Node>,
    mode: crate::list::Arrange,
    after: Option<String>,
) -> Result<Option<SessionUpdate>, String> {
    if node.resident_runtime.get().is_some() {
        node.require_serving()?;
    }
    let Ok(_permit) = SESSION_UPDATES.try_acquire() else {
        return Ok(None);
    };
    let mut changes = node.session_revision.subscribe();
    let cursor = |revision| format!("{:016x}:{revision:016x}", node.peer);
    let initial = cursor(*changes.borrow_and_update());
    if after.as_deref() == Some(initial.as_str()) {
        let _ = tokio::time::timeout(SESSION_RECONCILE, changes.changed()).await;
    }
    // A change during the read belongs to the next reply, even if this
    // snapshot happened to see it too. The watch retains just one revision.
    let cursor = cursor(*changes.borrow());
    let rows = Arc::unwrap_or_clone(resident_sessions(node, mode).await?);
    Ok(Some(SessionUpdate { cursor, rows }))
}

/// Compute the list from one node and its current device table.
pub fn session_rows(n: &Node, mode: crate::list::Arrange) -> Result<Vec<SessionRow>, String> {
    // Faces, names and cached report membership come from the same device
    // snapshot, even if another process publishes a change during this read.
    let devices = display_devices(n)?;
    let faces: HashMap<String, Avatar> = devices
        .iter()
        .filter_map(|d| n.face_of(d).map(|f| (d.id.clone(), f)))
        .collect();
    let machines: BTreeMap<String, String> = devices.into_iter().map(|d| (d.id, d.name)).collect();
    Ok(n.sessions_arranged_from_devices(mode, &machines)?
        .into_iter()
        .map(|a| {
            let (v, group) = (a.view, a.group);
            let state_known = v.session.state_known();
            let at_ms = v.session.activity_at().map_or(0, |at| at.0);
            let hosted = n.is_hosted(&v.session.id);
            // The row itself says whether its home can stand a terminal
            // up (`Session::term` — hosted, a discovered tmux session,
            // or an agent sitting inside one), and that answer **travels
            // with the row**: a session on another machine is reached,
            // not hosted here (`Node::reach` binds a local port onto its
            // host, and `term_open` connects to that like any address).
            //
            // A locality gate used to sit here, from when the terminal
            // could not travel. It outlived the reason for it, and what
            // it produced was a row that opened onto the bare facts pane
            // — which reads, correctly, as "clicking this does nothing".
            let attachable = !v.session.dead && (hosted || v.session.term);
            // Only a dead row of this machine's is asked: its registry
            // dir is here.
            let ended = (v.session.dead && v.source.is_none())
                .then(|| n.ending(&v.session.id))
                .flatten()
                .map(RowEnding::from);
            SessionRow {
                attention_order: Some(a.attention_order),
                draft: a.draft,
                dead: v.session.dead,
                execution_home: Some(v.session.home.hex()),
                content_locator: crate::session_content::ContentLocator::of(&v.session)
                    .and_then(|locator| locator.encode())
                    .ok(),
                observation_owner: v
                    .session
                    .observation
                    .as_ref()
                    .map(|record| record.owner.hex()),
                can_control: v.session.can_control,
                ended,
                attachable,
                home: machines
                    .get(&v.session.home.hex())
                    .cloned()
                    .unwrap_or_else(|| v.session.home.hex()),
                // **A khor-wide row wears no machine's face** (the
                // broadcast, `crate::wide`): it is every machine's,
                // and the machine that derived it is only where it was
                // read. A blank draws, with the kind's mark on it.
                face: if v.session.id.0.starts_with(crate::wide::WIDE) {
                    None
                } else {
                    faces.get(&v.session.home.hex()).cloned()
                },
                hosted,
                via_face: v.session.via.as_ref().and_then(|d| faces.get(d).cloned()),
                last: v.session.last,
                activity: v.session.activity,
                doing: v.session.doing,
                via: v.session.via,
                id: v.session.id.0,
                kind: v.session.kind.0,
                title: v.session.title,
                word: v
                    .session
                    .state
                    .filter(|_| state_known)
                    .map(|stamp| stamp.state.key().to_owned()),
                at_ms,
                unread: v.session.unread,
                source: v
                    .source
                    .map(|(device, age_ms)| SourceTag { device, age_ms }),
                pinned: v.pinned,
                stale: v.stale,
                quiet: v.quiet,
                imported: v.imported,
                category: v.session.category,
                place: v.session.place,
                mux: v.session.mux,
                group,
            }
        })
        .collect())
}

#[cfg(test)]
mod session_batch_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[tokio::test]
    async fn concurrent_reads_share_one_snapshot_per_arrangement() {
        let reads = Arc::new(SessionReads::default());
        let scans = Arc::new(AtomicUsize::new(0));
        let scan = || {
            let scans = scans.clone();
            move || {
                scans.fetch_add(1, Ordering::Relaxed);
                Ok(Vec::new())
            }
        };
        let (first, second, different) = tokio::join!(
            reads.read(Arrange::Recent, scan()),
            reads.read(Arrange::Recent, scan()),
            reads.read(Arrange::Device, scan()),
        );
        let (first, second, different) = (first.unwrap(), second.unwrap(), different.unwrap());
        assert!(Arc::ptr_eq(&first, &second));
        assert!(!Arc::ptr_eq(&first, &different));
        assert_eq!(scans.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn a_later_request_cannot_join_a_scan_that_has_started() {
        let reads = Arc::new(SessionReads::default());
        let earlier = reads.clone();
        let (started, running) = tokio::sync::oneshot::channel();
        let (release, hold) = mpsc::channel();
        let first = tokio::spawn(async move {
            earlier
                .read(Arrange::Recent, move || {
                    started.send(()).unwrap();
                    hold.recv_timeout(Duration::from_secs(3)).unwrap();
                    Ok(Vec::new())
                })
                .await
        });
        running.await.unwrap();
        let second = reads.read(Arrange::Recent, || Ok(Vec::new())).await;
        release.send(()).unwrap();
        assert!(!Arc::ptr_eq(
            &first.await.unwrap().unwrap(),
            &second.unwrap()
        ));
    }

    #[tokio::test]
    async fn an_abandoned_batch_leaves_the_queue_while_workers_are_busy() {
        let _busy = READS.acquire_many(READ_SLOTS as u32).await.unwrap();
        let reads = Arc::new(SessionReads::default());
        let scans = Arc::new(AtomicUsize::new(0));
        let count = scans.clone();
        let mut request = Box::pin(reads.read(Arrange::Recent, move || {
            count.fetch_add(1, Ordering::Relaxed);
            Ok(Vec::new())
        }));
        assert!(futures::poll!(&mut request).is_pending());
        let batch = Arc::downgrade(&reads.pending.lock().unwrap()[0].1);
        drop(request);

        tokio::time::timeout(Duration::from_secs(3), async {
            while batch.strong_count() > 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(scans.load(Ordering::Relaxed), 0);
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "face_reads_live_runtime_tests.rs"]
mod live_runtime_tests;
