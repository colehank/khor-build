//! **What this machine writes about its own roads** (round NET-12, the
//! 我的 khor dial): for each other machine, how this one reaches it —
//! direct, by which relay, or not at all — and the round trip, kept in
//! the device table so every machine can draw the pairs it is not part
//! of.
//!
//! # The whole point is what it does not write
//!
//! A road read every beat and written every beat would be a block every
//! five seconds that every machine copies forever. The rules (the owner,
//! 2026-10-06, 「这会累积数据吗」):
//!
//! - **A change of kind is written once it has held [`SETTLE`]**: a
//!   direct/relay flap inside that window writes nothing. A machine that
//!   falls unreachable writes `none` once.
//! - **`none` is unreachable, not idle** (round NET-13): the resident's
//!   last attempt to reach that machine failed and nothing was heard
//!   since (`Link::down_ms`). A wire that closed idle — nothing asked of
//!   it for a while — writes nothing at all, and a change it interrupted
//!   starts settling again from the next live reading.
//! - **The first round-trip sample is written when it is measured.**
//!   Later readings are written only when the value moved by more than a
//!   quarter of the last written value (38 → 41 no, 38 → 50 yes), and
//!   by at least [`MS_LEAST`], and then at most once per [`MS_FLOOR`] for
//!   that machine.
//! - **A machine never written is written `none` only after
//!   [`FIRST_NONE`]**: just paired or just started, it has no wire yet.
//! - **What is already there is not written again**: the book starts from
//!   this machine's own row as the table holds it.
//!
//! The numbers in the table are for the *other* pairs. A face draws this
//! machine's own roads from its live wires (`Link::rtt_ms`), never from
//! its own row read back.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use khor_core::{Leg, LegKind, Road, RoadKind};

/// How long a new kind of road must hold before it is written.
pub(crate) const SETTLE: Duration = Duration::from_secs(12);

/// The least time between two round-trip writes for one machine.
pub(crate) const MS_FLOOR: Duration = Duration::from_secs(10 * 60);

/// The least a round trip must move, besides a quarter: on a LAN, 1 →
/// 2 ms is a hundred per cent and nothing at all (measured on the
/// four-machine mesh, `tests/roads_cost.rs`).
pub(crate) const MS_LEAST: u16 = 5;

/// How long a road never written must stay `none` before `none` is
/// written for it: a machine just paired, or just started, has no wire
/// for the first round or two, and that is not a machine unreachable.
pub(crate) const FIRST_NONE: Duration = Duration::from_secs(120);

/// What a beat reads off the wire to one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    pub road: RoadKind,
    pub relay: Option<String>,
    pub ms: Option<u16>,
    /// Which leg broke, on a sponsor's `none` to its satellite (round
    /// ROAD-1): part of the kind, so a jump that comes back and a target
    /// that goes down is a change.
    pub broken: Option<Leg>,
    /// The middle of a peer hop (round ROAD-3): `road` and `relay` are
    /// then the first leg's, to it. Part of the kind, as `broken` is.
    pub via: Option<String>,
}

#[derive(Debug, Clone)]
struct Written {
    road: RoadKind,
    relay: Option<String>,
    ms: Option<u16>,
    broken: Option<Leg>,
    via: Option<String>,
    /// When `ms` was last written. A value found in the table at start
    /// counts as written then, so a restart does not rewrite every round
    /// trip at once.
    ms_at: Instant,
}

/// The book: what is in the table, and what is waiting to settle.
#[derive(Debug, Default)]
pub(crate) struct RoadBook {
    written: HashMap<String, Written>,
    waiting: HashMap<
        String,
        (
            RoadKind,
            Option<String>,
            Option<Leg>,
            Option<String>,
            Instant,
        ),
    >,
    started: bool,
    /// What ssh's words said broke on each satellite's last failed
    /// sample (`satellite::broken`), by satellite id; cleared by a sample
    /// that came back.
    /// ssh's own words beside it (`satellite::words`, round join-e).
    sat_broken: HashMap<String, (Option<crate::satellite::Broken>, Option<String>)>,
}

impl RoadBook {
    /// Starts from what the table holds for this machine, once.
    pub(crate) fn start_from(&mut self, held: &[Road], now: Instant) {
        if self.started {
            return;
        }
        self.started = true;
        for r in held {
            self.written.insert(
                r.to.clone(),
                Written {
                    road: r.road,
                    relay: r.relay.clone(),
                    ms: r.ms,
                    broken: r.broken.clone(),
                    via: r.via.clone(),
                    ms_at: now,
                },
            );
        }
    }

    /// One beat's reading of the road to `to`; the road to publish when
    /// it is due. Publication is recorded only after the table is saved.
    fn propose(&mut self, to: &str, seen: Seen, now: Instant) -> Option<Road> {
        let road = |s: &Seen| Road {
            broken: s.broken.clone(),
            via: s.via.clone(),
            ..Road::own(to, s.road, s.relay.clone(), s.ms)
        };
        let Some(w) = self.written.get(to) else {
            // Never written: the first reading that holds is the first
            // write, by the same settling rule — but `none` only once it
            // has held [`FIRST_NONE`].
            let hold = if seen.road == RoadKind::None {
                FIRST_NONE
            } else {
                SETTLE
            };
            return self.settle(to, &seen, now, hold).then(|| road(&seen));
        };
        if w.road != seen.road
            || w.relay != seen.relay
            || w.broken != seen.broken
            || w.via != seen.via
        {
            return self.settle(to, &seen, now, SETTLE).then(|| road(&seen));
        }
        self.waiting.remove(to);
        let moved = match (w.ms, seen.ms) {
            (Some(was), Some(now_ms)) => {
                let by = was.abs_diff(now_ms);
                u32::from(by) * 4 > u32::from(was) && by >= MS_LEAST
            }
            (None, Some(_)) => true,
            _ => false,
        };
        if moved && (w.ms.is_none() || now.duration_since(w.ms_at) >= MS_FLOOR) {
            return Some(road(&seen));
        }
        None
    }

    /// A satellite's sample came back (`None`) or failed, with what
    /// ssh's words said broke and the words themselves (`Some(reading)`).
    pub(crate) fn sampled(
        &mut self,
        sat: &str,
        failed: Option<(Option<crate::satellite::Broken>, Option<String>)>,
    ) {
        match failed {
            None => self.sat_broken.remove(sat),
            Some(b) => self.sat_broken.insert(sat.to_owned(), b),
        };
    }

    /// No live wire to `to` and nothing failed: no road to write, and a
    /// change that was settling starts over from the next reading.
    pub(crate) fn idle(&mut self, to: &str) {
        self.waiting.remove(to);
    }

    /// Whether `seen`'s kind has now held for `hold`.
    fn settle(&mut self, to: &str, seen: &Seen, now: Instant, hold: Duration) -> bool {
        match self.waiting.get(to) {
            Some((road, relay, broken, via, since))
                if *road == seen.road
                    && *relay == seen.relay
                    && *broken == seen.broken
                    && *via == seen.via =>
            {
                now.duration_since(*since) >= hold
            }
            _ => {
                self.waiting.insert(
                    to.to_owned(),
                    (
                        seen.road,
                        seen.relay.clone(),
                        seen.broken.clone(),
                        seen.via.clone(),
                        now,
                    ),
                );
                false
            }
        }
    }

    fn published(&mut self, road: &Road, now: Instant) {
        self.waiting.remove(&road.to);
        self.written.insert(
            road.to.clone(),
            Written {
                road: road.road,
                relay: road.relay.clone(),
                ms: road.ms,
                broken: road.broken.clone(),
                via: road.via.clone(),
                ms_at: now,
            },
        );
    }
}

/// Roads written into the table by this process — what the cost probe
/// counts (`tests/roads_cost.rs`).
static WRITTEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn roads_written() -> u64 {
    WRITTEN.load(std::sync::atomic::Ordering::Relaxed)
}

impl crate::Node {
    /// **One beat of the book** (the resident's tick): every wire read,
    /// what is due written in one flush. A satellite has no road of its
    /// own (its sponsor speaks for it) and is left out.
    pub(crate) fn note_roads(&self) {
        // A slow flush may overlap the next tick. Let the next free tick
        // sample again so an older proposal cannot overwrite a newer one.
        let Ok(_publication) = self.road_publication.try_lock() else {
            return;
        };
        let Ok(all) = self.devices() else { return };
        let me = self.device_str().to_owned();
        let now = Instant::now();
        let mut due = Vec::new();
        {
            let mut book = self.roadbook.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(mine) = all.iter().find(|d| d.id == me) {
                book.start_from(&roads_in(mine), now);
            }
            // **A sponsor's road to each of its satellites** (round ROAD-1):
            // its ssh, up while the last sample is fresh. Never sampled
            // yet is no reading, as an idle wire is.
            for d in all
                .iter()
                .filter(|d| d.sponsor.as_deref() == Some(me.as_str()))
            {
                match self.satellite_road_in(&book, &d.id) {
                    Some(r) => {
                        let seen = Seen {
                            road: r.road,
                            relay: None,
                            ms: None,
                            broken: r.broken,
                            via: None,
                        };
                        if let Some(w) = book.propose(&d.id, seen, now) {
                            due.push(w);
                        }
                    }
                    None => book.idle(&d.id),
                }
            }
            for d in all.iter().filter(|d| d.id != me && d.sponsor.is_none()) {
                let mut r = self.wires.link(&d.id);
                // Through a middle (the peer hop, round ROAD-3): the road
                // is the first leg's, to the middle, with `via`.
                let via = match d.id.parse().ok().and_then(|p| self.carry.last_carrier(&p)) {
                    Some(khor_net::carry::Carrier::Hop { via })
                        if r.road == Some(khor_net::path::PathKind::Carried) =>
                    {
                        let first = self.wires.link(&via.to_string());
                        r.road = first
                            .road
                            .filter(|k| *k != khor_net::path::PathKind::Carried);
                        r.relay = first.relay;
                        Some(via.to_string())
                    }
                    _ => None,
                };
                let road = match r.road {
                    Some(khor_net::path::PathKind::Direct) => RoadKind::Direct,
                    Some(khor_net::path::PathKind::Relay) => RoadKind::Relay,
                    // This machine's own ssh session to it (khor inside
                    // ssh, round ROAD-2).
                    Some(khor_net::path::PathKind::Carried)
                        if self.carried_hop(&d.id) == khor_core::Hop::Ssh =>
                    {
                        RoadKind::Ssh
                    }
                    _ if r.down.is_some() => RoadKind::None,
                    _ => {
                        book.idle(&d.id);
                        continue;
                    }
                };
                let seen = Seen {
                    road,
                    broken: None,
                    via,
                    relay: if road == RoadKind::Relay {
                        r.relay
                    } else {
                        None
                    },
                    ms: if road == RoadKind::None {
                        None
                    } else {
                        r.rtt
                            .map(|t| t.as_micros().div_ceil(1000).min(u128::from(u16::MAX)) as u16)
                    },
                };
                if let Some(w) = book.propose(&d.id, seen, now) {
                    due.push(w);
                }
            }
        }
        if due.is_empty() {
            return;
        }
        let Ok(loaded) = self.devices_loaded() else {
            return;
        };
        let mut wrote = 0;
        due.retain(
            |road| match loaded.doc.set_road(&me, &road.to, &to_json(road)) {
                Ok(changed) => {
                    wrote += u64::from(changed);
                    true
                }
                Err(_) => false,
            },
        );
        if due.is_empty() {
            return;
        }
        let mut store = loaded.store;
        if store.flush(&loaded.doc).is_err() {
            return;
        }
        drop(store);
        let now = Instant::now();
        let mut book = self.roadbook.lock().unwrap_or_else(|p| p.into_inner());
        for road in due {
            book.published(&road, now);
        }
        WRITTEN.fetch_add(wrote, std::sync::atomic::Ordering::Relaxed);
    }

    /// This sponsor's road to satellite `sat`: `ssh` while its last
    /// sample is younger than [`SAT_FRESH`], `none` once older — with
    /// the leg that broke, as ssh's words on the last failed sample read
    /// (`satellite::broken`), with ssh's words (`satellite::words`);
    /// `None` before the first sample.
    pub fn satellite_road(&self, sat: &str) -> Option<Road> {
        let book = self.roadbook.lock().unwrap_or_else(|p| p.into_inner());
        self.satellite_road_in(&book, sat)
    }

    fn satellite_road_in(&self, book: &RoadBook, sat: &str) -> Option<Road> {
        let (_, age_ms) = self.vitals_of(sat)?;
        if Duration::from_millis(age_ms) < SAT_FRESH {
            return Some(Road::own(sat, RoadKind::Ssh, None, None));
        }
        let me = Some(self.device_str().to_owned());
        let them = Some(sat.to_owned());
        use crate::satellite::Broken;
        let (broke, said) = book.sat_broken.get(sat).cloned().unwrap_or_default();
        let leg = match broke {
            Some(Broken::ToJump) => Leg {
                from: me,
                to: None,
                leg: LegKind::ToJump,
                said,
            },
            Some(Broken::JumpToTarget) => Leg {
                from: None,
                to: them,
                leg: LegKind::JumpToTarget,
                said,
            },
            Some(Broken::PasswordOnly) => Leg {
                from: me,
                to: them,
                leg: LegKind::Auth,
                said,
            },
            None => Leg {
                from: me,
                to: them,
                leg: LegKind::Ssh,
                said,
            },
        };
        Some(Road {
            broken: Some(leg),
            ..Road::own(sat, RoadKind::None, None, None)
        })
    }

    /// **This machine's roads to its own satellites**, read live (the
    /// sampler's age), as [`Self::satellite_road`] says them.
    pub fn my_satellite_roads(&self) -> Vec<Road> {
        self.my_satellite_roads_in(&self.devices().unwrap_or_default())
    }

    pub(crate) fn my_satellite_roads_in(&self, all: &[crate::DeviceInfo]) -> Vec<Road> {
        let me = self.device_str();
        all.iter()
            .filter(|d| d.sponsor.as_deref() == Some(me))
            .filter_map(|d| self.satellite_road(&d.id))
            .collect()
    }

    /// **`x`'s roads with its roads to satellites added** (round ROAD-1):
    /// `x_roads` are `x`'s own (live for this machine, the table's for
    /// another); a satellite sponsored by another machine is reached
    /// through that sponsor ([`through_sponsors`]).
    ///
    /// **A carried member the same way, through its carrier** (round
    /// ROAD-4), when `x` has no road of its own to it: the carrier's
    /// second leg is its `ssh` register, so a screen that reads only the
    /// table says 「通过 <carrier>」 where it said 未连.
    pub fn with_satellite_roads(&self, x: &str, x_roads: Vec<Road>) -> Vec<Road> {
        self.with_satellite_roads_in(x, x_roads, &self.devices().unwrap_or_default())
    }

    pub(crate) fn with_satellite_roads_in(
        &self,
        x: &str,
        x_roads: Vec<Road>,
        all: &[crate::DeviceInfo],
    ) -> Vec<Road> {
        let me = self.device_str();
        let middles: Vec<(String, String)> = all
            .iter()
            .filter_map(|d| Some((d.id.clone(), in_the_middle(d)?.to_owned())))
            .collect();
        through_sponsors(x, x_roads, &middles, |middle, s| {
            if middle == me && all.iter().any(|d| d.id == s && d.sponsor.is_some()) {
                return self.satellite_road(s);
            }
            all.iter()
                .find(|d| d.id == middle)
                .and_then(|d| roads_in(d).into_iter().find(|r| r.to == s))
        })
    }

    /// The roads `d` reports, as the table holds them (round NET-12): for
    /// another machine's row. This machine's own roads are its live
    /// wires (`Node::links`), never this.
    pub fn roads_of(&self, d: &khor_sync::devices::DeviceInfo) -> Vec<Road> {
        roads_in(d)
    }
}

/// How old a satellite's last sample may be and its ssh still count as
/// up: two and a half of the sampler's rounds, so one slow round is not
/// a broken road.
pub const SAT_FRESH: Duration =
    Duration::from_millis(crate::satellite::SAMPLE_EVERY.as_millis() as u64 * 5 / 2);

/// The machine in the middle of every road to `d` from the others: a
/// satellite's sponsor, or a carried member's carrier (round ROAD-4).
pub fn in_the_middle(d: &khor_sync::devices::DeviceInfo) -> Option<&str> {
    d.sponsor
        .as_deref()
        .or_else(|| d.carrier.as_deref().filter(|c| *c != d.id))
}

/// **Roads to satellites through their sponsors**, added to `x`'s own —
/// and to carried members through their carriers ([`in_the_middle`]).
/// For each `s` whose middle `p` is not `x`: the first leg is `x`'s road
/// to `p`, the second `p`'s ssh road to `s` (`second`). A road is written
/// only when both legs are known, or one is known broken: a leg nobody
/// has a reading for is no word, as an idle wire is. A road `x` has of
/// its own wins, and `x` has none to itself.
pub fn through_sponsors(
    x: &str,
    mut x_roads: Vec<Road>,
    sats: &[(String, String)],
    second: impl Fn(&str, &str) -> Option<Road>,
) -> Vec<Road> {
    for (s, p) in sats {
        if p == x || s == x || x_roads.iter().any(|r| &r.to == s) {
            continue;
        }
        let first = x_roads.iter().find(|r| &r.to == p).cloned();
        let second = second(p, s);
        let broken = |leg: Leg| Road {
            via: Some(p.clone()),
            broken: Some(leg),
            ..Road::own(s, RoadKind::None, None, None)
        };
        let road = match (first, second) {
            (Some(f), _) if f.road == RoadKind::None => broken(Leg {
                from: Some(x.to_owned()),
                to: Some(p.clone()),
                leg: LegKind::ToSponsor,
                said: None,
            }),
            // The sponsor's own reading of its ssh says which leg; a
            // sponsor that wrote none says only that its ssh broke.
            (_, Some(r)) if r.road == RoadKind::None => broken(r.broken.unwrap_or(Leg {
                from: Some(p.clone()),
                to: Some(s.clone()),
                leg: LegKind::Ssh,
                said: None,
            })),
            (Some(f), Some(r)) if r.road == RoadKind::Ssh => Road {
                to: s.clone(),
                via: Some(p.clone()),
                ..f
            },
            _ => continue,
        };
        x_roads.push(road);
    }
    x_roads
}

/// **This machine's own roads, from its live wires** (`Node::links`), as
/// the table would hold them: what the CLI and the app draw for this
/// machine's row. An idle wire is no road; `none` is unreachable (round
/// NET-13). Its own ssh session to a member it carries is `ssh` (round
/// ROAD-2); a wire through a middle is the first leg's road, to the
/// middle, with `via` (round ROAD-3).
pub fn own_roads(links: &[(String, khor_core::Link)]) -> Vec<Road> {
    use khor_core::Hop;
    links
        .iter()
        .filter_map(|(to, l)| {
            let (hop, relay, via) = match (l.hop, &l.via) {
                (Hop::Forwarded, Some(v)) => {
                    let (_, first) = links.iter().find(|(id, _)| id == v)?;
                    (first.hop, first.relay.clone(), Some(v.clone()))
                }
                _ => (l.hop, l.relay.clone(), None),
            };
            let road = match (hop, l.down_ms) {
                (Hop::Direct, _) => RoadKind::Direct,
                (Hop::Relay, _) => RoadKind::Relay,
                (Hop::Ssh, _) if via.is_none() => RoadKind::Ssh,
                (_, Some(_)) => RoadKind::None,
                _ => return None,
            };
            let ms = l.rtt_ms.map(|m| m.min(u32::from(u16::MAX)) as u16);
            Some(Road {
                via,
                ..Road::own(
                    to.clone(),
                    road,
                    if road == RoadKind::Relay { relay } else { None },
                    if road == RoadKind::None { None } else { ms },
                )
            })
        })
        .collect()
}

fn roads_in(d: &khor_sync::devices::DeviceInfo) -> Vec<Road> {
    d.roads
        .iter()
        .filter_map(|(to, json)| from_json(to, json))
        .collect()
}

/// A road as its register holds it (`khor_sync::devices`' `F_ROAD`):
/// the object without `to`, which is the key.
pub(crate) fn to_json(r: &Road) -> String {
    serde_json::json!({ "road": r.road, "relay": r.relay, "ms": r.ms, "via": r.via, "broken": r.broken }).to_string()
}

/// A register back into a road; `None` for one this build cannot read.
pub(crate) fn from_json(to: &str, json: &str) -> Option<Road> {
    let mut v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.as_object_mut()?
        .insert("to".into(), serde_json::Value::String(to.to_owned()));
    serde_json::from_value(v).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(road: RoadKind, ms: Option<u16>) -> Seen {
        Seen {
            road,
            relay: None,
            ms,
            broken: None,
            via: None,
        }
    }

    #[test]
    fn a_settled_road_is_due_again_while_publication_has_not_succeeded() {
        let start = Instant::now();
        let mut book = RoadBook::default();
        book.start_from(&[], start);
        let direct = seen(RoadKind::Direct, Some(20));
        assert!(book.propose("peer", direct.clone(), start).is_none());
        let first = start + SETTLE;
        let road = book.propose("peer", direct.clone(), first).unwrap();
        let retry = first + Duration::from_secs(1);
        assert_eq!(
            book.propose("peer", direct.clone(), retry),
            Some(road.clone())
        );
        book.published(&road, retry);
        assert!(
            book.propose("peer", direct, retry + Duration::from_secs(1))
                .is_none()
        );
    }

    #[test]
    fn the_first_rtt_is_published_before_the_update_floor() {
        let start = Instant::now();
        let mut book = RoadBook::default();
        book.start_from(&[Road::own("peer", RoadKind::Direct, None, None)], start);
        let first = start + Duration::from_secs(1);
        let road = book
            .propose("peer", seen(RoadKind::Direct, Some(20)), first)
            .unwrap();
        assert_eq!(road.ms, Some(20));
        book.published(&road, first);
        assert!(
            book.propose(
                "peer",
                seen(RoadKind::Direct, Some(50)),
                first + Duration::from_secs(1),
            )
            .is_none()
        );
    }

    impl RoadBook {
        fn note(&mut self, to: &str, seen: Seen, now: Instant) -> Option<Road> {
            let road = self.propose(to, seen, now)?;
            self.published(&road, now);
            Some(road)
        }
    }

    /// A flap inside the settling window writes nothing; a kind that
    /// holds is written once.
    #[test]
    fn a_kind_is_written_once_it_has_held() {
        let t0 = Instant::now();
        let mut b = RoadBook::default();
        b.start_from(&[Road::own("a", RoadKind::Direct, None, Some(20))], t0);
        let s = |n: u64| t0 + Duration::from_secs(n);
        assert_eq!(b.note("a", seen(RoadKind::Relay, Some(90)), s(1)), None);
        assert_eq!(
            b.note("a", seen(RoadKind::Direct, Some(20)), s(5)),
            None,
            "flapped back: nothing"
        );
        assert_eq!(b.note("a", seen(RoadKind::Relay, Some(90)), s(6)), None);
        assert_eq!(
            b.note("a", seen(RoadKind::Relay, Some(90)), s(12)),
            None,
            "held 6 s"
        );
        let w = b
            .note("a", seen(RoadKind::Relay, Some(90)), s(18))
            .expect("held 12 s: written");
        assert_eq!((w.road, w.ms), (RoadKind::Relay, Some(90)));
        assert_eq!(
            b.note("a", seen(RoadKind::Relay, Some(90)), s(40)),
            None,
            "once"
        );
        // Unreachable: `none` once.
        assert_eq!(b.note("a", seen(RoadKind::None, None), s(41)), None);
        assert!(b.note("a", seen(RoadKind::None, None), s(53)).is_some());
        assert_eq!(b.note("a", seen(RoadKind::None, None), s(600)), None);
    }

    /// The round trip moves the table only by more than a quarter, and at
    /// most once in ten minutes.
    #[test]
    fn a_round_trip_is_written_by_a_quarter_at_most_every_ten_minutes() {
        let t0 = Instant::now();
        let mut b = RoadBook::default();
        b.start_from(&[Road::own("a", RoadKind::Direct, None, Some(38))], t0);
        let m = |n: u64| t0 + Duration::from_secs(n * 60);
        assert_eq!(
            b.note("a", seen(RoadKind::Direct, Some(50)), m(5)),
            None,
            "38 -> 50 inside the floor: no"
        );
        assert_eq!(
            b.note("a", seen(RoadKind::Direct, Some(41)), m(11)),
            None,
            "38 -> 41: no"
        );
        let w = b
            .note("a", seen(RoadKind::Direct, Some(50)), m(11))
            .expect("38 -> 50 after it: yes");
        assert_eq!(w.ms, Some(50));
        assert_eq!(
            b.note("a", seen(RoadKind::Direct, Some(200)), m(15)),
            None,
            "the floor again"
        );
        assert!(
            b.note("a", seen(RoadKind::Direct, Some(200)), m(22))
                .is_some()
        );
    }

    /// A machine never written is not written `none` for the round or
    /// two before its first wire; and a LAN's 1 → 2 ms moves nothing.
    #[test]
    fn a_new_machine_is_not_written_unreachable_and_a_lan_does_not_jitter() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut b = RoadBook::default();
        b.start_from(&[], t0);
        assert_eq!(b.note("new", seen(RoadKind::None, None), s(0)), None);
        assert_eq!(
            b.note("new", seen(RoadKind::None, None), s(30)),
            None,
            "30 s without a wire: not yet"
        );
        assert!(
            b.note("new", seen(RoadKind::Direct, Some(1)), s(31))
                .is_none()
        );
        assert!(
            b.note("new", seen(RoadKind::Direct, Some(1)), s(43))
                .is_some(),
            "its first road"
        );
        assert_eq!(
            b.note("new", seen(RoadKind::Direct, Some(2)), s(43 + 3600)),
            None,
            "1 -> 2 ms: nothing"
        );
        let mut lone = RoadBook::default();
        lone.start_from(&[], t0);
        lone.note("gone", seen(RoadKind::None, None), s(0));
        assert!(
            lone.note("gone", seen(RoadKind::None, None), s(120))
                .is_some(),
            "none, once it held two minutes"
        );
    }

    /// An idle wire is no road (round NET-13): the beat notes nothing for
    /// it, and a change it interrupted settles again from scratch.
    #[test]
    fn idle_writes_nothing_and_restarts_a_settling_change() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut b = RoadBook::default();
        b.start_from(&[Road::own("a", RoadKind::Direct, None, Some(20))], t0);
        assert_eq!(b.note("a", seen(RoadKind::Relay, Some(90)), s(1)), None);
        // The wire closes idle for a minute: nothing is noted, so nothing
        // can be written — and the relay reading 60 s ago held nothing.
        b.idle("a");
        assert_eq!(
            b.note("a", seen(RoadKind::Relay, Some(90)), s(61)),
            None,
            "settles from the new reading"
        );
        assert!(
            b.note("a", seen(RoadKind::Relay, Some(90)), s(73))
                .is_some(),
            "and is written once it held"
        );
    }

    /// This machine's row: a hop is drawn as its first leg with the
    /// middle named; its own ssh to a member it carries is `ssh`.
    #[test]
    fn a_hop_is_drawn_as_its_first_leg_through_the_middle() {
        use khor_core::{Hop, Link};
        let link = |hop, via: Option<&str>| Link {
            hop,
            heard_ms: Some(1),
            rtt_ms: Some(7),
            relay: Some("r.example".into()),
            down_ms: None,
            last_rtt_ms: None,
            since_ms: None,
            last_hop: None,
            via: via.map(str::to_owned),
        };
        let links = vec![
            ("b".to_owned(), link(Hop::Relay, None)),
            ("y".to_owned(), link(Hop::Forwarded, Some("b"))),
            ("m".to_owned(), link(Hop::Ssh, None)),
            ("q".to_owned(), link(Hop::Idle, None)),
        ];
        let roads = own_roads(&links);
        let y = roads.iter().find(|r| r.to == "y").expect("the hop's road");
        assert_eq!(
            (y.road, y.via.as_deref(), y.relay.as_deref(), y.ms),
            (RoadKind::Relay, Some("b"), Some("r.example"), Some(7))
        );
        assert_eq!(
            roads.iter().find(|r| r.to == "m").map(|r| r.road),
            Some(RoadKind::Ssh)
        );
        assert!(roads.iter().all(|r| r.to != "q"), "idle is no road");
    }

    #[test]
    fn a_register_reads_back_as_the_road_it_was() {
        let r = Road::own(
            "ab",
            RoadKind::Relay,
            Some("relay.khor.cloud".into()),
            Some(180),
        );
        assert_eq!(from_json("ab", &to_json(&r)), Some(r));
        let ssh = Road::own("ab", RoadKind::Ssh, None, None);
        assert_eq!(
            from_json("ab", &to_json(&ssh)),
            Some(ssh),
            "a sponsor's road to its satellite"
        );
        let auth = Road {
            broken: Some(Leg {
                from: Some("p".into()),
                to: Some("ab".into()),
                leg: LegKind::Auth,
                said: None,
            }),
            ..Road::own("ab", RoadKind::None, None, None)
        };
        assert_eq!(
            from_json("ab", &to_json(&auth)),
            Some(auth),
            "the leg that broke rides the register"
        );
        let hop = Road {
            via: Some("m".into()),
            ..Road::own("ab", RoadKind::Direct, None, Some(4))
        };
        assert_eq!(
            from_json("ab", &to_json(&hop)),
            Some(hop),
            "a peer hop's middle rides it too"
        );
        assert_eq!(
            from_json("ab", "{\"road\":\"sideways\"}"),
            None,
            "a kind this build does not know"
        );
    }

    /// A satellite is reached through its sponsor: both legs up is the
    /// first leg's road with `via`; either leg down names that leg; a
    /// leg nobody has read is no road at all.
    #[test]
    fn a_satellite_is_reached_through_its_sponsor_and_a_break_names_its_leg() {
        let sats = vec![("s".to_owned(), "p".to_owned())];
        let up = |_: &str, _: &str| Some(Road::own("s", RoadKind::Ssh, None, None));
        let down = |_: &str, _: &str| Some(Road::own("s", RoadKind::None, None, None));
        let unread = |_: &str, _: &str| None;
        let to_p = |k| vec![Road::own("p", k, None, Some(9))];

        let r = through_sponsors("x", to_p(RoadKind::Relay), &sats, up);
        let s = r
            .iter()
            .find(|r| r.to == "s")
            .expect("a road to the satellite");
        assert_eq!(
            (s.road, s.via.as_deref(), s.ms, &s.broken),
            (RoadKind::Relay, Some("p"), Some(9), &None)
        );

        let r = through_sponsors("x", to_p(RoadKind::None), &sats, up);
        let s = r.iter().find(|r| r.to == "s").unwrap();
        assert_eq!(s.road, RoadKind::None);
        assert_eq!(
            s.broken,
            Some(Leg {
                from: Some("x".into()),
                to: Some("p".into()),
                leg: LegKind::ToSponsor,
                said: None
            })
        );

        let r = through_sponsors("x", to_p(RoadKind::Direct), &sats, down);
        let s = r.iter().find(|r| r.to == "s").unwrap();
        assert_eq!(
            s.broken,
            Some(Leg {
                from: Some("p".into()),
                to: Some("s".into()),
                leg: LegKind::Ssh,
                said: None
            })
        );
        // The sponsor's own reading names a jump's leg, whose far end is
        // no device.
        let jump = Leg {
            from: Some("p".into()),
            to: None,
            leg: LegKind::ToJump,
            said: None,
        };
        let at_jump = |_: &str, _: &str| {
            Some(Road {
                broken: Some(jump.clone()),
                ..Road::own("s", RoadKind::None, None, None)
            })
        };
        let r = through_sponsors("x", to_p(RoadKind::Direct), &sats, at_jump);
        assert_eq!(r.iter().find(|r| r.to == "s").unwrap().broken, Some(jump));

        assert!(
            through_sponsors("x", to_p(RoadKind::Direct), &sats, unread)
                .iter()
                .all(|r| r.to != "s")
        );
        assert!(
            through_sponsors("x", vec![], &sats, up)
                .iter()
                .all(|r| r.to != "s"),
            "no road to the sponsor read"
        );
        assert!(
            through_sponsors("p", vec![], &sats, up).is_empty(),
            "the sponsor's own road is its ssh, not this"
        );
        assert!(
            through_sponsors("s", to_p(RoadKind::Direct), &sats, up)
                .iter()
                .all(|r| r.to != "s"),
            "no road to itself: a carried member's own row reads its roads, not one through its carrier"
        );
    }
}
