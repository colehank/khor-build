use super::*;
use khor_sync::pins::{PinDoc, pins_dir};
use khor_sync::transfer::CHUNK_BYTES;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};
static SEQUENCE: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-doc-state-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn context(&self, label: &str, identity: u8) -> Context {
        let root = self.0.join(label);
        fs::create_dir_all(root.join(".khor")).unwrap();
        Context {
            root,
            writer: identity as u64 + 90000,
            local: [identity; 32],
            device_reader: Default::default(),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn state<T>(context: &Context, run: impl FnOnce(&mut State) -> T) -> T {
    let mut state = State::open(context).unwrap();
    run(&mut state)
}
fn write(context: &Context, session: &str) {
    let mut loaded =
        khor_sync::store::load_pile::<PinDoc>(&pins_dir(&context.root), context.writer).unwrap();
    loaded.doc.set(session, true).unwrap();
    loaded.store.flush(&loaded.doc).unwrap();
}
fn first(source: &Context, receiver: &Context) -> DocChunk {
    let have = receiver.version("pins").unwrap();
    state(source, |s| {
        s.offer(source, receiver.local, "pins", &have)
            .unwrap()
            .unwrap()
    })
}
fn receive(receiver: &Context, source: &Context, chunk: &DocChunk) -> DocProof {
    state(receiver, |s| {
        match s.receive(receiver, source.local, chunk, true).unwrap() {
            DocTransferState::Complete { proof } => proof,
            other => panic!("expected complete small real Loro import: {other:?}"),
        }
    })
}

fn writer_pens(dir: &std::path::Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".pen-"))
        .count()
}

fn transfer_metadata(context: &Context) -> Option<Vec<u8>> {
    match fs::read(context.root.join(".khor/doc-transfer-state/registry")) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("private transfer metadata: {error}"),
    }
}

#[test]
fn an_up_to_date_offer_does_not_publish_transfer_metadata() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let source = fixture.context("no-new-bytes", 81);
    let receiver = fixture.context("current-peer", 82);
    write(&source, "already-on-peer");
    let have = source.version("pins").unwrap();
    // Initialize the existing reader, lock and blob directories first. This
    // check concerns durable transfer publications, not directory setup.
    state(&source, |_| ());
    let before = transfer_metadata(&source);
    let answer = state(&source, |s| {
        let reply = s.offer(&source, receiver.local, "pins", &have).unwrap();
        assert!(s.pending_docs(receiver.local).unwrap().is_empty());
        reply
    });
    assert!(
        answer.is_none(),
        "the peer already includes this exact Loro version"
    );
    let after = source.version("pins").unwrap();
    assert_eq!(after.epoch, have.epoch);
    assert_eq!(after.version, have.version);
    assert_eq!(
        transfer_metadata(&source),
        before,
        "no transfer body or receipt exists: an up-to-date answer must not create and remove durable Preparing records"
    );
    eprintln!(
        "NOOP_OFFER actual_loro=true no_transfer_metadata_publication=true no_pending_body=true"
    );
}

#[test]
fn an_existing_outbound_plan_survives_an_up_to_date_peer_claim() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let source = fixture.context("fixed-offer", 83);
    let receiver = fixture.context("claiming-peer", 84);
    write(&source, "first-target");
    let initial = first(&source, &receiver);
    let before = transfer_metadata(&source).expect("a real outbound plan is durable");
    write(&source, "after-frozen-target");
    let latest = source.version("pins").unwrap();
    let repeated = state(&source, |s| {
        s.offer(&source, receiver.local, "pins", &latest)
            .unwrap()
            .expect("the existing immutable outbound plan takes precedence")
    });
    assert_eq!(repeated.manifest, initial.manifest);
    assert_eq!(repeated.bytes, initial.bytes);
    assert_eq!(transfer_metadata(&source).unwrap(), before);
    eprintln!(
        "NOOP_OFFER_CONTROL actual_loro=true existing_plan_preserved=true fixed_body_replayed=true"
    );
}

#[test]
fn device_version_reads_reuse_a_strict_snapshot_without_borrowing_another_pen() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("device-version", 81);
    let _node = crate::Node::open_as(context.root.clone(), "version-owner").unwrap();
    let before = context.version("devices").unwrap();
    let dir = khor_sync::devices::devices_dir(&context.root);
    let held =
        khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(&dir, context.writer).unwrap();
    let pens = writer_pens(&dir);
    assert!(pens > 0, "the real writer must own a pen");
    let next = context.clone().version("devices").unwrap();
    assert_eq!(next.epoch, before.epoch);
    assert_eq!(next.version, held.doc.version());
    assert_eq!(
        writer_pens(&dir),
        pens,
        "a read-only device version must not create another writer pen"
    );
}

#[test]
fn device_version_snapshot_refreshes_after_another_writer_publishes() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("device-version-refresh", 82);
    let node = crate::Node::open_as(context.root.clone(), "version-owner").unwrap();
    let before = context.version("devices").unwrap();
    let dir = khor_sync::devices::devices_dir(&context.root);
    let mut writer =
        khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(&dir, context.writer).unwrap();
    writer
        .doc
        .set_label(node.device_str(), "published after the read")
        .unwrap();
    writer.store.flush(&writer.doc).unwrap();
    let next = context.clone().version("devices").unwrap();
    assert_eq!(next.epoch, writer.store.epoch());
    assert_eq!(next.version, writer.doc.version());
    assert_ne!(
        next.version, before.version,
        "an external publication invalidates the cached version"
    );
}

#[test]
fn device_version_reads_keep_empty_epoch_and_broken_block_recovery() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("device-version-recovery", 83);
    let empty = context.version("devices").unwrap();
    assert_eq!(empty.epoch, khor_sync::store::EPOCH);
    assert!(empty.version.is_empty());
    let _node = crate::Node::open_as(context.root.clone(), "version-owner").unwrap();
    let before = context.version("devices").unwrap();
    let dir = khor_sync::devices::devices_dir(&context.root);
    let _held =
        khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(&dir, context.writer).unwrap();
    let pens = writer_pens(&dir);
    let broken = dir.join("u-fffffffffffffffe-00000000.loro");
    fs::write(&broken, b"broken immutable block").unwrap();
    let recovered = context.version("devices").unwrap();
    assert_eq!(recovered.epoch, before.epoch);
    assert_eq!(recovered.version, before.version);
    assert!(
        writer_pens(&dir) > pens,
        "an incomplete strict snapshot keeps the original mutable recovery"
    );
    assert_eq!(fs::read(broken).unwrap(), b"broken immutable block");
}

#[test]
fn metadata_contention_is_busy_and_releasing_each_real_lock_allows_reopen() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("locks", 71);
    let held = State::open(&context).unwrap();
    let error = State::open(&context).err().expect("local gate is held");
    assert_eq!(error.kind, crate::proto::DocTransferFailure::Busy);
    drop(held);

    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(context.root.join(".khor/doc-transfer-state/gate"))
        .unwrap();
    file.try_lock().unwrap();
    let error = State::open(&context).err().expect("file gate is held");
    assert_eq!(error.kind, crate::proto::DocTransferFailure::Busy);
    drop(file);
    drop(State::open(&context).unwrap());
}

#[test]
fn invalid_metadata_and_opaque_diagnostics_remain_storage_failures() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("storage", 72);
    drop(State::open(&context).unwrap());
    let gate = context.root.join(".khor/doc-transfer-state/gate");
    fs::write(&gate, b"preserve invalid metadata").unwrap();
    let error = State::open(&context).err().expect("invalid gate bytes");
    assert_eq!(error.kind, crate::proto::DocTransferFailure::Storage);
    assert_eq!(fs::read(&gate).unwrap(), b"preserve invalid metadata");
    fs::write(&gate, []).unwrap();
    drop(State::open(&context).unwrap());

    let diagnostic = "document transfer state busy".to_owned();
    let error = Error::from(diagnostic.clone());
    assert_eq!(error.kind, crate::proto::DocTransferFailure::Storage);
    assert_eq!(error.why, diagnostic);
}

#[test]
fn checked_import_receipt_survives_reopen_and_both_sides_clean_exact_stages() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let a = fixture.context("a", 11);
    let b = fixture.context("b", 12);
    write(&a, "tui/receipt");
    write(&b, "tui/local-concurrent");
    let chunk = first(&a, &b);
    let proof = receive(&b, &a, &chunk);
    assert_eq!(proof.kind, DocProofKind::Applied);
    state(&b, |s| {
        assert!(
            matches!(s.status(&b,a.local,&chunk.manifest).unwrap(),DocTransferState::Complete{proof:again} if again==proof)
        )
    });
    let target = chunk.manifest.descriptor().unwrap().target;
    assert!(b.version("pins").unwrap().version.includes_vv(&target));
    {
        let loaded = khor_sync::store::load_pile::<PinDoc>(&pins_dir(&b.root), b.writer).unwrap();
        assert!(loaded.doc.pinned("tui/receipt"));
        assert!(loaded.doc.pinned("tui/local-concurrent"));
    }
    let ack = state(&a, |s| s.accept(&a, b.local, &proof, false).unwrap());
    state(&a, |s| {
        assert!(s.blobs.retained_manifests().unwrap().is_empty())
    });
    state(&b, |s| {
        assert_eq!(s.blobs.retained_manifests().unwrap().len(), 1)
    });
    let result = state(&b, |s| s.acknowledge(a.local, &ack).unwrap());
    state(&a, |s| s.acknowledged(&a, b.local, &result).unwrap());
    state(&a, |s| assert!(s.records.outgoing.is_empty()));
    state(&b, |s| {
        assert!(s.records.incoming.is_empty());
        assert!(s.blobs.retained_manifests().unwrap().is_empty());
        assert_eq!(
            s.receive(&b, a.local, &chunk, false).unwrap(),
            DocTransferState::Missing
        );
        assert!(
            s.records.incoming.is_empty(),
            "late Write must not recreate a receipt/stage"
        );
    });
}

#[test]
fn an_offered_target_stays_fixed_after_late_local_ops_and_owner_reopen() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let a = fixture.context("a", 21);
    let b = fixture.context("b", 22);
    {
        let mut loaded =
            khor_sync::store::load_pile::<PinDoc>(&pins_dir(&a.root), a.writer).unwrap();
        for i in 0u64..6000 {
            loaded
                .doc
                .set(
                    &format!("tui/{i}/{}", blake3::hash(&i.to_be_bytes()).to_hex()),
                    true,
                )
                .unwrap();
        }
        loaded.store.flush(&loaded.doc).unwrap();
    }
    let offered = first(&a, &b);
    assert!(offered.manifest.total_bytes > CHUNK_BYTES as u64);
    let fixed = offered.manifest.descriptor().unwrap().target;
    write(&a, "tui/late-after-plan");
    assert_ne!(a.version("pins").unwrap().version, fixed);
    let reopened = first(&a, &b);
    assert_eq!(
        reopened, offered,
        "same body/manifest/target survives state and core owner drop"
    );
    state(&a, |s| {
        let tail = s
            .read_outgoing(&a, b.local, &offered.manifest, CHUNK_BYTES as u64)
            .unwrap();
        assert_eq!(tail.manifest, offered.manifest);
        assert!(!tail.bytes.is_empty());
    });
    assert!(
        !b.version("pins").unwrap().version.includes_vv(&fixed),
        "reading a spool is not Doc Applied"
    );
}

#[test]
fn a_recreated_equivalent_receipt_reconfirms_old_ack_without_deleting_new_ids() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let a = fixture.context("a", 31);
    let b = fixture.context("b", 32);
    write(&a, "tui/old");
    let old = first(&a, &b);
    let proof = receive(&b, &a, &old);
    let ack = state(&a, |s| s.accept(&a, b.local, &proof, false).unwrap());
    // Receiver cleans, but the Released reply is lost. Sender keeps NeedAck.
    state(&b, |s| {
        s.acknowledge(a.local, &ack).unwrap();
    });
    let equivalent = receive(&b, &a, &old);
    assert_eq!(equivalent.kind, DocProofKind::AlreadyHaveEquivalent);
    let reconfirm = state(&b, |s| s.acknowledge(a.local, &ack).unwrap());
    assert!(matches!(&reconfirm,DocAckResult::Reconfirm{proof} if proof==&equivalent));
    state(&a, |s| s.acknowledged(&a, b.local, &reconfirm).unwrap());
    let new_ack = state(&a, |s| {
        s.pending_acknowledgements(b.local, 1)
            .unwrap()
            .pop()
            .unwrap()
    });
    let released = state(&b, |s| s.acknowledge(a.local, &new_ack).unwrap());
    state(&a, |s| s.acknowledged(&a, b.local, &released).unwrap());
    write(&a, "tui/new-generation");
    let new = first(&a, &b);
    assert_ne!(new.manifest, old.manifest);
    receive(&b, &a, &new);
    state(&b, |s| {
        assert!(matches!(
            s.acknowledge(a.local, &ack).unwrap(),
            DocAckResult::Absent { .. }
        ));
        assert!(
            s.blobs
                .retained_manifests()
                .unwrap()
                .iter()
                .any(|m| DocManifest::from(m) == new.manifest)
        );
    });
    // A duplicate Confirm after sender GC only reissues this exact old ACK.
    state(&a, |s| {
        s.accept(&a, b.local, &equivalent, true).unwrap();
        assert!(
            s.records
                .outgoing
                .iter()
                .any(|r| r.manifest() == &new.manifest)
        );
    });
    // The Work that sent old can receive its Complete after another pump's
    // exact Confirm/ACK already removed it. Generic unknown proofs still fail.
    let late_ack = state(&a, |s| {
        assert!(s.accept(&a, b.local, &equivalent, false).is_err());
        assert!(
            s.accept_sent(&a, b.local, &new.manifest, &equivalent)
                .is_err()
        );
        assert!(
            !s.records
                .outgoing
                .iter()
                .any(|r| r.manifest() == &old.manifest)
        );
        let late_ack = s
            .accept_sent(&a, b.local, &old.manifest, &equivalent)
            .unwrap();
        assert_eq!(
            s.accept_sent(&a, b.local, &old.manifest, &equivalent)
                .unwrap(),
            late_ack
        );
        assert!(
            s.records
                .outgoing
                .iter()
                .any(|r| matches!(r, Outgoing::NeedAck(p) if p == &equivalent))
        );
        assert!(
            s.records
                .outgoing
                .iter()
                .any(|r| matches!(r, Outgoing::Ready(m) if m == &new.manifest))
        );
        assert!(
            s.blobs
                .open_existing(&old.manifest.core().unwrap())
                .unwrap()
                .is_none()
        );
        assert!(
            s.blobs
                .open_existing(&new.manifest.core().unwrap())
                .unwrap()
                .is_some()
        );
        late_ack
    });
    let absent = state(&b, |s| s.acknowledge(a.local, &late_ack).unwrap());
    assert!(matches!(&absent, DocAckResult::Absent { .. }));
    state(&a, |s| {
        s.acknowledged(&a, b.local, &absent).unwrap();
        assert!(
            !s.records
                .outgoing
                .iter()
                .any(|r| r.manifest() == &old.manifest)
        );
        assert!(
            s.records
                .outgoing
                .iter()
                .any(|r| matches!(r, Outgoing::Ready(m) if m == &new.manifest))
        );
        assert!(
            s.blobs
                .open_existing(&old.manifest.core().unwrap())
                .unwrap()
                .is_none()
        );
        assert!(
            s.blobs
                .open_existing(&new.manifest.core().unwrap())
                .unwrap()
                .is_some()
        );
    });
}

#[test]
fn wrong_authenticated_direction_is_rejected_before_staging_or_doc_mutation() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let a = fixture.context("a", 41);
    let b = fixture.context("b", 42);
    write(&a, "tui/binding");
    let chunk = first(&a, &b);
    let before = b.version("pins").unwrap();
    state(&b, |s| {
        assert!(s.receive(&b, [99; 32], &chunk, true).is_err());
        let mut wrong = chunk.clone();
        wrong.manifest.recipient = [98; 32];
        assert!(s.receive(&b, a.local, &wrong, true).is_err());
        assert!(s.records.incoming.is_empty());
        assert!(s.blobs.retained_manifests().unwrap().is_empty());
    });
    assert_eq!(b.version("pins").unwrap(), before);
}
