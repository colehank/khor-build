//! Actual receipt publication, not a mock journal or altered flush policy.
use super::*;
use khor_sync::pins::{PinDoc, pins_dir};
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-notification-publication-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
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
        if std::thread::panicking() {
            eprintln!(
                "retained notification publication fixture: {}",
                self.0.display()
            );
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn registry(context: &Context) -> PathBuf {
    context.root.join(".khor/doc-transfer-state/registry")
}
fn receipt(source: &Context, receiver: &Context) -> DocProof {
    let mut loaded =
        khor_sync::store::load_pile::<PinDoc>(&pins_dir(&source.root), source.writer).unwrap();
    loaded.doc.set("real-notification-pin", true).unwrap();
    loaded.store.flush(&loaded.doc).unwrap();
    drop(loaded);
    let have = receiver.version("pins").unwrap();
    let chunk = State::open(source)
        .unwrap()
        .offer(source, receiver.local, "pins", &have)
        .unwrap()
        .unwrap();
    match State::open(receiver)
        .unwrap()
        .receive(receiver, source.local, &chunk, true)
        .unwrap()
    {
        DocTransferState::Complete { proof } => proof,
        other => panic!("real small Loro import must complete: {other:?}"),
    }
}
fn pending(state: &State, id: &str) -> bool {
    state.records.incoming.iter().any(|row| {
        matches!(row,
        Incoming::Complete { proof, notify: true, .. } if proof.manifest.id().unwrap() == id)
    })
}

#[test]
fn a_retired_notification_id_does_not_create_transfer_metadata() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let context = fixture.context("already-retired", 91);
    let mut state = State::open(&context).unwrap();
    assert!(!registry(&context).exists());
    state.mark_notified("already-retired-receipt").unwrap();
    assert!(
        !registry(&context).exists(),
        "an absent receipt has no notification transition to publish"
    );
    eprintln!(
        "NOTIFICATION_RETIRED actual_metadata_owner=true absent_receipt_no_new_registry=true"
    );
}

#[test]
fn a_repeated_notification_keeps_the_published_generation() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let source = fixture.context("source", 92);
    let receiver = fixture.context("receiver", 93);
    let proof = receipt(&source, &receiver);
    let id = proof.manifest.id().unwrap();
    let before = fs::read(registry(&receiver)).unwrap();
    {
        let mut state = State::open(&receiver).unwrap();
        assert!(pending(&state, &id));
        state.mark_notified(&id).unwrap();
        assert!(!pending(&state, &id));
    }
    let published = fs::read(registry(&receiver)).unwrap();
    assert_ne!(
        published, before,
        "the first notification still publishes its real transition"
    );
    {
        let mut state = State::open(&receiver).unwrap();
        assert!(!pending(&state, &id));
        state.mark_notified(&id).unwrap();
        assert_eq!(
            fs::read(registry(&receiver)).unwrap(),
            published,
            "repeated notification must retain the exact durable generation"
        );
        state.mark_notified("another-retired-receipt").unwrap();
        assert_eq!(fs::read(registry(&receiver)).unwrap(), published);
        assert_eq!(
            state.pending_proofs(source.local, 64)[0]
                .acknowledgement()
                .unwrap(),
            proof.acknowledgement().unwrap()
        );
    }
    eprintln!(
        "NOTIFICATION_REPEAT actual_loro_receipt=true first_transition_published=true same_bytes_and_generation_after_reopen=true exact_proof_retained=true"
    );
}

#[test]
fn failed_notification_publication_is_not_confirmed_by_same_owner_retry() {
    let _serial = super::io::TEST_SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fixture = Fixture::new();
    let source = fixture.context("source", 94);
    let receiver = fixture.context("receiver", 95);
    let proof = receipt(&source, &receiver);
    let id = proof.manifest.id().unwrap();
    let before = fs::read(registry(&receiver)).unwrap();
    let next = registry(&receiver).with_file_name("registry.next");
    {
        let mut state = State::open(&receiver).unwrap();
        assert!(pending(&state, &id));
        // Force the existing real create_new publication to fail, without
        // replacing the journal implementation or touching another owner.
        fs::write(&next, b"owned-unpublished-notification-fault").unwrap();
        assert!(state.mark_notified(&id).is_err());
        assert_eq!(fs::read(registry(&receiver)).unwrap(), before);
        assert_eq!(
            fs::read(&next).unwrap(),
            b"owned-unpublished-notification-fault"
        );
        fs::remove_file(&next).unwrap();
        state.mark_notified(&id).unwrap();
        assert_ne!(
            fs::read(registry(&receiver)).unwrap(),
            before,
            "same-owner retry must actually publish before returning success"
        );
    }
    let state = State::open(&receiver).unwrap();
    assert!(!pending(&state, &id));
    assert_eq!(
        state.pending_proofs(source.local, 64)[0]
            .acknowledgement()
            .unwrap(),
        proof.acknowledgement().unwrap()
    );
    eprintln!(
        "NOTIFICATION_RETRY actual_create_new_failure=true failed_write_not_confirmed=true same_owner_retry_physically_published=true reopened_flag_and_proof_match=true"
    );
}
