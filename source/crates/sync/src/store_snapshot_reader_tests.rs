//! Real immutable Loro blocks, with a blocked import to expose competing reads.
use super::{Doc, EPOCH, MergeReport, SnapshotReader};
use crate::pins::PinDoc;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc, Barrier, Condvar, LazyLock, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    held: bool,
    imports: usize,
}
#[derive(Default)]
struct Probe {
    state: Mutex<State>,
    changed: Condvar,
}
impl Probe {
    fn hold(&self) {
        self.state.lock().unwrap().held = true;
    }
    fn release(&self) {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).held = false;
        self.changed.notify_all();
    }
    fn importing(&self) {
        let mut state = self.state.lock().unwrap();
        state.imports += 1;
        self.changed.notify_all();
        while state.held {
            state = self.changed.wait(state).unwrap();
        }
    }
    fn wait_for_import(&self) {
        let by = Instant::now() + Duration::from_secs(5);
        let mut state = self.state.lock().unwrap();
        while state.imports == 0 {
            let left = by.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the real first block import did not start");
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
    }
    fn imports(&self) -> usize {
        self.state.lock().unwrap().imports
    }
}
struct Release(Arc<Probe>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}
static NEXT: AtomicU64 = AtomicU64::new(0x534e_4150_0000);
static PROBES: LazyLock<Mutex<BTreeMap<u64, Weak<Probe>>>> = LazyLock::new(Default::default);

struct ObservedDoc {
    inner: PinDoc,
    probe: Arc<Probe>,
}
impl Doc for ObservedDoc {
    fn open(peer: u64) -> Result<Self, String> {
        let probe = PROBES
            .lock()
            .unwrap()
            .get(&peer)
            .and_then(Weak::upgrade)
            .ok_or("missing test import observer")?;
        Ok(Self {
            inner: PinDoc::new(peer)?,
            probe,
        })
    }
    fn peer_id(&self) -> u64 {
        self.inner.peer_id()
    }
    fn version(&self) -> loro::VersionVector {
        self.inner.version()
    }
    fn changes_since(&self, version: &loro::VersionVector) -> Result<Vec<u8>, String> {
        self.inner.changes_since(version)
    }
    fn snapshot(&self) -> Result<Vec<u8>, String> {
        self.inner.snapshot()
    }
    fn merge_report(&self, bytes: &[u8]) -> Result<MergeReport, String> {
        self.probe.importing();
        self.inner.merge_report(bytes)
    }
    fn items(&self) -> usize {
        self.inner.items()
    }
}

struct Fixture {
    dir: PathBuf,
    peer: u64,
    probe: Arc<Probe>,
    writer: PinDoc,
}
impl Fixture {
    fn new(tag: &str) -> Self {
        let peer = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = crate::testutil::tmpdir(&format!("snapshot-reader-{tag}-{peer}"));
        fs::create_dir_all(&dir).unwrap();
        let writer = PinDoc::new(0x8001).unwrap();
        writer.set("seed", true).unwrap();
        fs::write(
            dir.join("u-0000000000008001-00000000.loro"),
            writer.snapshot().unwrap(),
        )
        .unwrap();
        fs::write(dir.join(".epoch"), EPOCH.to_string()).unwrap();
        let probe = Arc::new(Probe::default());
        PROBES.lock().unwrap().insert(peer, Arc::downgrade(&probe));
        Self {
            dir,
            peer,
            probe,
            writer,
        }
    }
    fn files(&self) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
        fs::read_dir(&self.dir)
            .unwrap()
            .map(|row| {
                let row = row.unwrap();
                (row.file_name(), fs::read(row.path()).unwrap())
            })
            .collect()
    }
    fn append(&self) {
        let base = self.writer.version();
        self.writer.set("next", true).unwrap();
        fs::write(
            self.dir.join("u-0000000000008001-00000001.loro"),
            self.writer.changes_since(&base).unwrap(),
        )
        .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.probe.release();
        PROBES
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.peer);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn simultaneous_cold_reads_share_one_real_import_and_one_immutable_document() {
    let fixture = Fixture::new("cold");
    let before = fixture.files();
    let reader = SnapshotReader::<ObservedDoc>::default();
    fixture.probe.hold();
    let ready = Barrier::new(9);
    std::thread::scope(|scope| {
        let release = Release(fixture.probe.clone());
        let first = scope.spawn(|| reader.read_with_epoch(&fixture.dir, fixture.peer));
        fixture.probe.wait_for_import();
        let others: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    ready.wait();
                    reader.read_with_epoch(&fixture.dir, fixture.peer)
                })
            })
            .collect();
        ready.wait();
        // This only gives already-started readers time to attempt their read;
        // correctness is checked by physical import count and returned Arcs.
        std::thread::sleep(Duration::from_millis(250));
        drop(release);
        let first = first.join().unwrap().unwrap();
        let replies: Vec<_> = others
            .into_iter()
            .map(|thread| thread.join().unwrap().unwrap())
            .collect();
        assert_eq!(
            fixture.probe.imports(),
            1,
            "one immutable block must be physically imported only once"
        );
        assert_eq!(first.0, EPOCH);
        assert!(first.1.inner.pinned("seed"));
        assert!(
            replies
                .iter()
                .all(|(epoch, doc)| *epoch == EPOCH && Arc::ptr_eq(&first.1, doc))
        );
    });
    assert_eq!(
        fixture.files(),
        before,
        "readers must not create a pen, ledger, or other file"
    );
    eprintln!(
        "SNAPSHOT_FILL simultaneous_readers=9 real_loro_imports=1 immutable_arc_shared=true disk_bytes_unchanged=true"
    );
}

#[test]
fn a_waiting_cache_hit_rechecks_publication_instead_of_returning_its_old_fingerprint() {
    let fixture = Fixture::new("waited-publication");
    let reader = SnapshotReader::<ObservedDoc>::default();
    let previous = reader.read(&fixture.dir, fixture.peer).unwrap();
    std::thread::scope(|scope| {
        // Hold only this reader's cache, just as a slow previous fill does.
        let kept = reader.0.lock().unwrap();
        let (started, ready) = std::sync::mpsc::channel();
        let target = &reader;
        let fixture_ref = &fixture;
        let waiter = scope.spawn(move || {
            started.send(()).unwrap();
            target.read_with_epoch(&fixture_ref.dir, fixture_ref.peer)
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(250));
        fixture.append();
        let before_read = fixture.files();
        drop(kept);
        let (epoch, fresh) = waiter.join().unwrap().unwrap();
        assert_eq!(epoch, EPOCH);
        assert!(
            fresh.inner.pinned("next"),
            "a publication made while waiting must be revalidated"
        );
        assert!(!Arc::ptr_eq(&previous, &fresh));
        assert!(
            !previous.inner.pinned("next"),
            "a held immutable snapshot must not be mutated"
        );
        assert_eq!(fixture.files(), before_read);
    });
    eprintln!(
        "SNAPSHOT_WAIT publication_rechecked_after_wait=true original_snapshot_immutable=true no_disk_mutation=true"
    );
}

#[test]
fn a_fill_invalidated_during_import_is_rejected_and_a_later_read_gets_the_complete_document() {
    let fixture = Fixture::new("moving");
    let reader = SnapshotReader::<ObservedDoc>::default();
    fixture.probe.hold();
    std::thread::scope(|scope| {
        let release = Release(fixture.probe.clone());
        let first = scope.spawn(|| reader.read_with_epoch(&fixture.dir, fixture.peer));
        fixture.probe.wait_for_import();
        fixture.append();
        drop(release);
        assert!(
            first.join().unwrap().is_err(),
            "a moving fingerprint must never become a cached success"
        );
    });
    let before = fixture.files();
    let (_, fresh) = reader.read_with_epoch(&fixture.dir, fixture.peer).unwrap();
    assert!(fresh.inner.pinned("seed") && fresh.inner.pinned("next"));
    assert_eq!(fixture.files(), before);
}

#[test]
fn an_incomplete_import_never_replaces_a_held_complete_snapshot_or_repairs_the_pile() {
    let fixture = Fixture::new("pending");
    let reader = SnapshotReader::<ObservedDoc>::default();
    let previous = reader.read(&fixture.dir, fixture.peer).unwrap();
    let original = fixture.files();
    fixture.writer.set("missing-dependency", true).unwrap();
    let missing = fixture.writer.version();
    fixture.writer.set("pending", true).unwrap();
    let pending = fixture.dir.join("u-0000000000008001-00000001.loro");
    fs::write(&pending, fixture.writer.changes_since(&missing).unwrap()).unwrap();
    let incomplete = fixture.files();
    assert!(reader.read(&fixture.dir, fixture.peer).is_err());
    assert_eq!(
        fixture.files(),
        incomplete,
        "failed read must not repair, reseed, or acknowledge pending data"
    );
    assert!(previous.inner.pinned("seed") && !previous.inner.pinned("pending"));
    fs::remove_file(pending).unwrap();
    let complete = reader.read(&fixture.dir, fixture.peer).unwrap();
    assert!(Arc::ptr_eq(&previous, &complete));
    assert_eq!(fixture.files(), original);
}

#[test]
fn a_slow_fill_does_not_serialize_an_independent_reader_or_create_global_state() {
    let first = Fixture::new("independent-first");
    let other = Fixture::new("independent-other");
    let reader = SnapshotReader::<ObservedDoc>::default();
    let independent = SnapshotReader::<ObservedDoc>::default();
    first.probe.hold();
    std::thread::scope(|scope| {
        let release = Release(first.probe.clone());
        let slow = scope.spawn(|| reader.read(&first.dir, first.peer));
        first.probe.wait_for_import();
        let (send, receive) = std::sync::mpsc::channel();
        let independent_ref = &independent;
        let other_ref = &other;
        let fast = scope.spawn(move || {
            send.send(independent_ref.read_with_epoch(&other_ref.dir, other_ref.peer))
                .unwrap()
        });
        let (epoch, doc) = receive
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(epoch, EPOCH);
        assert!(doc.inner.pinned("seed"));
        assert_eq!(first.probe.imports(), 1);
        drop(release);
        slow.join().unwrap().unwrap();
        fast.join().unwrap();
    });
}

#[test]
fn a_new_epoch_invalidates_the_cache_even_when_all_block_bytes_are_unchanged() {
    let fixture = Fixture::new("epoch");
    let reader = SnapshotReader::<ObservedDoc>::default();
    let (epoch, previous) = reader.read_with_epoch(&fixture.dir, fixture.peer).unwrap();
    assert_eq!(epoch, EPOCH);
    fs::write(fixture.dir.join(".epoch"), (EPOCH + 1).to_string()).unwrap();
    let before = fixture.files();
    let (epoch, fresh) = reader.read_with_epoch(&fixture.dir, fixture.peer).unwrap();
    assert_eq!(epoch, EPOCH + 1);
    assert!(!Arc::ptr_eq(&previous, &fresh));
    assert_eq!(previous.version(), fresh.version());
    assert_eq!(fixture.files(), before);
}
