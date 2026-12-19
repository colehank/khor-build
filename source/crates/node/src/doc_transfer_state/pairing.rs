//! Pair/Vouch ownership in the same bounded journal and blob quota as Doc.
//! No ticket secret or root private key is persisted here.
use super::{Context, DocChunk, DocManifest, Error, Records as AllRecords, State, io};
use crate::{
    proto::{DocAckResult, DocAcknowledgement, DocProof, PairHeader, PairPhase, VouchPhase},
    trust::PairTrust,
};
use khor_sync::{
    doc_transfer::{Descriptor, DocumentVersion},
    transfer::{CHUNK_BYTES, MAX_BLOB_BYTES, Progress},
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) type Id = [u8; 32];
const DOMAIN: &[u8] = b"khor-trust-roster-v1\0";
pub(crate) const CALLER_ROSTER: u8 = 0;
pub(crate) const ISSUER_ROSTER: u8 = 1;
pub(crate) const LOCAL_SETTLEMENT: u8 = 2;
pub(crate) const VOUCH_ROSTER: u8 = 3;
const MAX_CLAIMS: usize = 16;
const MAX_ROW: usize = 192 * 1024;

pub(crate) fn matches_fixed_devices_base(
    descriptor: &Descriptor,
    expected: &DocumentVersion,
) -> bool {
    descriptor.document == "devices"
        && descriptor.epoch == expected.epoch
        && descriptor.base == expected.version
}

pub(crate) fn token_hash(token: &str) -> Result<Id, Error> {
    if token.is_empty() || token.len() > 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(khor_catalog::msg::bad_invite().into());
    }
    let mut hash = blake3::Hasher::new();
    hash.update(b"khor-pair-ticket-v1\0");
    hash.update(token.as_bytes());
    Ok(*hash.finalize().as_bytes())
}
pub(crate) fn claim_id(issuer: Id, caller: Id, token: Id, nonce: Id) -> Id {
    let mut hash = blake3::Hasher::new();
    hash.update(b"khor-pair-claim-v1\0");
    for bytes in [issuer, caller, token, nonce] {
        hash.update(&bytes);
    }
    *hash.finalize().as_bytes()
}
pub(crate) fn binding(operation: Id, role: u8) -> Vec<u8> {
    let mut bytes = Vec::from(DOMAIN);
    bytes.push(role);
    bytes.extend_from_slice(&operation);
    bytes
}
pub(crate) fn roster_manifest(
    operation: Id,
    role: u8,
    source: Id,
    recipient: Id,
    bytes: &[u8],
) -> Result<DocManifest, Error> {
    let manifest = DocManifest {
        source,
        recipient,
        binding: binding(operation, role).into(),
        total_bytes: bytes.len() as u64,
        digest: *blake3::hash(bytes).as_bytes(),
    };
    manifest.blob_core()?;
    Ok(manifest)
}
pub(crate) fn vouch_manifest(
    source: Id,
    recipient: Id,
    bytes: &[u8],
) -> Result<DocManifest, Error> {
    // The operation is the resulting manifest id; no circular id-in-binding.
    roster_manifest([0; 32], VOUCH_ROSTER, source, recipient, bytes)
}
pub(crate) fn blob_id(manifest: &DocManifest) -> Result<Id, Error> {
    let core = manifest.blob_core()?.id().map_err(Error::from_std)?;
    let mut hash = blake3::Hasher::new();
    hash.update(b"khor-vouch-operation-v1\0");
    hash.update(&manifest.source);
    hash.update(&manifest.recipient);
    hash.update(core.to_string().as_bytes());
    Ok(*hash.finalize().as_bytes())
}
pub(crate) fn authorize_blob(
    manifest: &DocManifest,
    operation: Id,
    role: u8,
    source: Id,
    recipient: Id,
) -> Result<(), Error> {
    manifest.blob_core()?;
    if manifest.source != source
        || manifest.recipient != recipient
        || manifest.binding.as_ref() != binding(operation, role).as_slice()
    {
        return Err("trust roster purpose, identity or operation mismatch".into());
    }
    Ok(())
}
pub(crate) fn validate_header(header: &PairHeader) -> Result<(), Error> {
    validate_scalars(&header.name, &header.addrs, 0)?;
    DocumentVersion::decode(&header.devices_have).map_err(Error::from_std)?;
    Ok(())
}
pub(crate) fn validate_scalars(name: &str, addrs: &[String], other: usize) -> Result<(), Error> {
    if name.len() > 256
        || addrs.len() > 64
        || addrs.iter().any(|s| s.len() > 256)
        || rmp_serde::to_vec(&(name, addrs))
            .map_err(Error::from_std)?
            .len()
            + other
            > 16 * 1024
    {
        return Err("pairing header exceeds its scalar budget".into());
    }
    Ok(())
}
pub(crate) fn validate_chunk(chunk: &DocChunk) -> Result<(), Error> {
    chunk.manifest.blob_core()?;
    let end = chunk
        .offset
        .checked_add(chunk.bytes.len() as u64)
        .ok_or("trust chunk overflow")?;
    if chunk.bytes.len() > CHUNK_BYTES
        || chunk.offset % CHUNK_BYTES as u64 != 0
        || end > chunk.manifest.total_bytes
        || (end != chunk.manifest.total_bytes && chunk.bytes.len() != CHUNK_BYTES)
    {
        return Err("noncanonical trust roster chunk".into());
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Claim {
    pub id: Id,
    pub caller: Id,
    pub nonce: Id,
    pub token_hash: Id,
    pub minted_ms: i64,
    pub header: PairHeader,
    pub name: String,
    pub phase: PairPhase,
    pub anchor: Option<Id>,
    pub roster_out: Option<DocManifest>,
    pub roster_released: bool,
    pub devices_have: serde_bytes::ByteBuf,
    pub devices_out: Option<String>,
    pub devices_in: Option<String>,
    pub devices_offer_decided: bool,
    pub completed_ms: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Local {
    pub id: Id,
    pub issuer: Id,
    pub nonce: Id,
    pub token_hash: Id,
    pub header: PairHeader,
    pub initial_anchor: Option<Id>,
    pub initial_epoch: u32,
    pub phase: PairPhase,
    pub anchor: Option<Id>,
    pub peer_name: String,
    pub peer_have: serde_bytes::ByteBuf,
    pub peer_roster: Option<DocManifest>,
    pub roster_released: bool,
    pub trust_accepted: bool,
    pub devices_out: Option<String>,
    pub devices_in: Option<String>,
    pub devices_offer_decided: bool,
    pub completed_ms: Option<u64>,
}
/// A fixed signed desired roster is staged before this intent is saved. The
/// target VV is published before flush, so recovery never replays row hints
/// after that exact mutation has reached disk.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Settlement {
    pub id: Id,
    pub remote: Id,
    pub dialed: bool,
    pub before_anchor: Option<Id>,
    pub before_roster: Option<Id>,
    pub before_key: Option<Id>,
    pub desired_anchor: Option<Id>,
    pub desired_roster: Option<DocManifest>,
    pub epoch: u32,
    pub target: Option<serde_bytes::ByteBuf>,
    pub ready: bool,
    pub finished: bool,
    pub remote_name: String,
    pub remote_addrs: Vec<String>,
    pub row_before: Option<(String, Vec<String>)>,
    pub input_roster: Option<DocManifest>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Vouch {
    pub id: Id,
    pub remote: Id,
    pub anchor: Id,
    pub name: String,
    pub addrs: Vec<String>,
    pub manifest: DocManifest,
    pub phase: VouchPhase,
    pub target: Option<serde_bytes::ByteBuf>,
    pub completed_ms: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct VouchOut {
    pub manifest: DocManifest,
    pub name: String,
    pub addrs: Vec<String>,
    pub certificate: serde_bytes::ByteBuf,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub(crate) struct Records {
    pub claims: Vec<Claim>,
    pub local: Vec<Local>,
    pub settlements: Vec<Settlement>,
    pub vouches: Vec<Vouch>,
    pub vouch_out: Vec<VouchOut>,
}
impl Records {
    pub(super) fn is_empty(&self) -> bool {
        self.claims.is_empty()
            && self.local.is_empty()
            && self.settlements.is_empty()
            && self.vouches.is_empty()
            && self.vouch_out.is_empty()
    }
    pub(super) fn references(&self, manifest: &DocManifest) -> bool {
        self.claims.iter().any(|c| {
            c.header.roster.as_ref() == Some(manifest) || c.roster_out.as_ref() == Some(manifest)
        }) || self.local.iter().any(|c| {
            c.header.roster.as_ref() == Some(manifest) || c.peer_roster.as_ref() == Some(manifest)
        }) || self.settlements.iter().any(|s| {
            s.desired_roster.as_ref() == Some(manifest) || s.input_roster.as_ref() == Some(manifest)
        }) || self.vouches.iter().any(|v| &v.manifest == manifest)
            || self.vouch_out.iter().any(|row| &row.manifest == manifest)
    }
    pub(super) fn validate(&self, local: Id) -> Result<(), Error> {
        if self.claims.len() + self.local.len() > MAX_CLAIMS
            || self.settlements.len() > MAX_CLAIMS
            || self.vouches.len() > MAX_CLAIMS
            || self.vouch_out.len() > MAX_CLAIMS
        {
            return Err(Error {
                kind: crate::proto::DocTransferFailure::ResourceLimit,
                why: "pairing metadata quota exceeded".into(),
            });
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut tokens = std::collections::BTreeSet::new();
        for row in &self.claims {
            validate_header(&row.header)?;
            if row.caller == local
                || row.id != claim_id(local, row.caller, row.token_hash, row.nonce)
                || !ids.insert(row.id)
                || !tokens.insert(row.token_hash)
            {
                return Err("invalid or duplicate pairing claim".into());
            }
            if let Some(m) = &row.header.roster {
                authorize_blob(m, row.id, CALLER_ROSTER, row.caller, local)?;
            }
            if let Some(m) = &row.roster_out {
                authorize_blob(m, row.id, ISSUER_ROSTER, local, row.caller)?;
            }
            if row.phase != PairPhase::Receiving {
                DocumentVersion::decode(&row.devices_have).map_err(Error::from_std)?;
            }
            if row.completed_ms.is_some() != (row.phase == PairPhase::BootstrapComplete) {
                return Err("invalid pairing completion phase".into());
            }
            row_size(row)?;
        }
        for row in &self.local {
            validate_header(&row.header)?;
            if row.issuer == local
                || row.id != claim_id(row.issuer, local, row.token_hash, row.nonce)
                || !ids.insert(row.id)
            {
                return Err("invalid or duplicate local pair intent".into());
            }
            if let Some(m) = &row.header.roster {
                authorize_blob(m, row.id, CALLER_ROSTER, local, row.issuer)?;
            }
            if let Some(m) = &row.peer_roster {
                authorize_blob(m, row.id, ISSUER_ROSTER, row.issuer, local)?;
            }
            if !row.peer_have.is_empty() {
                DocumentVersion::decode(&row.peer_have).map_err(Error::from_std)?;
            }
            if row.completed_ms.is_some() != (row.phase == PairPhase::BootstrapComplete) {
                return Err("invalid local pairing completion phase".into());
            }
            row_size(row)?;
        }
        let mut plans = std::collections::BTreeSet::new();
        for row in &self.settlements {
            let owner = if row.dialed {
                self.local
                    .iter()
                    .find(|c| c.id == row.id)
                    .map(|c| (c.issuer, c.peer_roster.as_ref()))
            } else {
                self.claims
                    .iter()
                    .find(|c| c.id == row.id)
                    .map(|c| (c.caller, c.header.roster.as_ref()))
            };
            if owner != Some((row.remote, row.input_roster.as_ref())) || !plans.insert(row.id) {
                return Err("unowned or duplicate settlement intent".into());
            }
            if row.finished && (!row.ready || row.target.is_none()) {
                return Err("unfinished settlement marked complete".into());
            }
            if let Some(m) = &row.desired_roster {
                authorize_blob(
                    m,
                    row.id,
                    if row.dialed {
                        LOCAL_SETTLEMENT
                    } else {
                        ISSUER_ROSTER
                    },
                    local,
                    row.remote,
                )?;
            }
            if let Some(target) = &row.target {
                DocumentVersion::decode(target).map_err(Error::from_std)?;
            }
            row_size(row)?;
        }
        let mut vouches = std::collections::BTreeSet::new();
        for row in &self.vouches {
            authorize_blob(&row.manifest, [0; 32], VOUCH_ROSTER, row.remote, local)?;
            if blob_id(&row.manifest)? != row.id || !vouches.insert(row.id) {
                return Err("invalid Vouch operation".into());
            }
            validate_scalars(&row.name, &row.addrs, 0)?;
            if let Some(target) = &row.target {
                DocumentVersion::decode(target).map_err(Error::from_std)?;
            }
            row_size(row)?;
        }
        let mut peers = std::collections::BTreeSet::new();
        for row in &self.vouch_out {
            authorize_blob(
                &row.manifest,
                [0; 32],
                VOUCH_ROSTER,
                local,
                row.manifest.recipient,
            )?;
            validate_scalars(&row.name, &row.addrs, row.certificate.len())?;
            if row.certificate.len() > 1024 || !peers.insert(row.manifest.recipient) {
                return Err("invalid or duplicate Vouch sender plan".into());
            }
            row_size(row)?;
        }
        Ok(())
    }
}
fn row_size(row: &impl Serialize) -> Result<(), Error> {
    if rmp_serde::to_vec(row).map_err(Error::from_std)?.len() > MAX_ROW {
        return Err(Error {
            kind: crate::proto::DocTransferFailure::ResourceLimit,
            why: "pairing record exceeds 192 KiB".into(),
        });
    }
    Ok(())
}
pub(crate) fn needs_recovery(root: &Path, local: Id) -> Result<bool, Error> {
    let directory = root.join(".khor/doc-transfer-state");
    let io::BootstrapView::Images(images) = io::bootstrap_view(&directory)? else {
        return Ok(true);
    };
    for bytes in images {
        super::validate_records(&bytes, local)?;
        let rows: AllRecords = rmp_serde::from_slice(&bytes).map_err(Error::from_std)?;
        if rows
            .pairing
            .settlements
            .iter()
            .any(|s| s.ready && !s.finished)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A stable, fully validated settled image is sufficient for a read lease.
/// This never performs recovery; an in-flight/Ready publication returns None.
#[cfg(test)]
fn settled_reader_stamp(root: &Path, local: Id) -> Result<Option<Id>, Error> {
    settled_reader_stamp_inner(root, local, None, |_| {})
}

/// The caller keeps the original request/deadline and authority admission.
/// Retry only a proven publication move, never stable pending/Ready/corruption.
/// The retry validates a fresh complete image; it cannot return prior rows.
pub(crate) fn settled_reader_stamp_guarded(
    root: &Path,
    local: Id,
    unchanged_authority: impl Fn() -> Result<bool, String>,
) -> Result<Option<Id>, Error> {
    settled_reader_stamp_inner(root, local, Some(&unchanged_authority), |_| {})
}

fn settled_reader_stamp_inner(
    root: &Path,
    local: Id,
    guard: Option<&dyn Fn() -> Result<bool, String>>,
    mut after_view: impl FnMut(usize),
) -> Result<Option<Id>, Error> {
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Mutex, OnceLock},
    };
    type Key = (PathBuf, Id, io::ReaderDirectoryObject);
    static SETTLED: OnceLock<Mutex<HashMap<Key, Id>>> = OnceLock::new();
    let cache = SETTLED.get_or_init(Default::default);
    let directory = root.join(".khor/doc-transfer-state");
    let object = io::reader_directory_object(&directory)?;
    let mut before = io::reader_stamp(&directory)?;
    if before.is_none() && guard.is_none() {
        return Ok(None);
    }
    let key = (root.to_path_buf(), local, object);
    let mut resample: Option<crate::read_trace::Span> = None;
    for attempt in 0..=1 {
        if attempt != 0 {
            if !guard.expect("resample requires authority")()?
                || io::reader_directory_object(&directory)? != object
            {
                return Ok(None);
            }
            // The first after-selector proves that publication moved; it is
            // not the start of this fresh validation interval. Another image
            // may have finished before we got here. Capture its own selector
            // and validate its complete bytes exactly once, with a matching
            // after-selector and authority check below.
            before = io::reader_stamp(&directory)?;
        } else if let Some(selector) = before {
            let cached =
                cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) == Some(&selector);
            if cached && io::reader_directory_object(&directory)? == object {
                return Ok(Some(*blake3::hash(b"settled reader trust").as_bytes()));
            }
        }
        let complete = match io::bootstrap_view(&directory)? {
            io::BootstrapView::Images(images) => {
                for bytes in images {
                    super::validate_records(&bytes, local)?;
                    let rows: AllRecords =
                        rmp_serde::from_slice(&bytes).map_err(Error::from_std)?;
                    if rows
                        .pairing
                        .settlements
                        .iter()
                        .any(|s| s.ready && !s.finished)
                    {
                        return Ok(None);
                    }
                }
                true
            }
            io::BootstrapView::Recover => false,
        };
        after_view(attempt);
        let after = io::reader_stamp(&directory)?;
        if io::reader_directory_object(&directory)? != object {
            return Ok(None);
        }
        if complete && before.is_some() && after == before {
            if attempt != 0 && !guard.expect("resample requires authority")()? {
                return Ok(None);
            }
            let mut settled = cache.lock().unwrap_or_else(|e| e.into_inner());
            if settled.len() >= 64 && !settled.contains_key(&key) {
                settled.clear();
            }
            settled.insert(key, before.expect("validated selector"));
            if let Some(span) = resample.as_mut() {
                span.outcome("ok");
            }
            return Ok(Some(*blake3::hash(b"settled reader trust").as_bytes()));
        }
        if attempt == 0 && after.is_some() && after != before {
            if let Some(guard) = guard {
                if guard()? {
                    let mut span = crate::read_trace::Span::new("reader_stamp_resample");
                    span.outcome("rejected");
                    resample = Some(span);
                    continue;
                }
                return Ok(None);
            }
        }
        // All observed images were complete and contained no pending Ready
        // settlement. A moving ordinary publication rejects this result, but
        // does not prove that identity or authorization changed. Keep the
        // owning reader usable for a later, fully validated query. Ambiguous,
        // corrupt, Ready and replaced-directory cases still return None above.
        if complete {
            if let Some(guard) = guard {
                if guard()? {
                    return Err(Error::busy());
                }
            }
        }
        return Ok(None);
    }
    unreachable!()
}
pub(crate) fn root_fence(root: &Path) -> Result<io::RootGate, Error> {
    io::root_gate(root)
}

impl State {
    pub(crate) fn abort_local_pair(&mut self, id: Id) -> Result<(), Error> {
        let row = self.pair_local(id).ok_or("unknown local pair intent")?;
        if row.phase != PairPhase::Receiving || self.pair_settlement(id).is_some_and(|s| s.ready) {
            return Err("committed local pairing cannot be rolled back".into());
        }
        for m in [
            row.header.roster,
            row.peer_roster,
            self.pair_settlement(id).and_then(|s| s.desired_roster),
        ]
        .into_iter()
        .flatten()
        {
            self.release_roster_blob(&m)?;
        }
        self.records.pairing.local.retain(|c| c.id != id);
        self.records.pairing.settlements.retain(|c| c.id != id);
        self.save()
    }
    pub(crate) fn abort_pair(&mut self, id: Id) -> Result<(), Error> {
        if self.pair_settlement(id).is_some_and(|s| s.ready) {
            return Err("admitted pairing cannot be rolled back".into());
        }
        let row = self.pair_claim(id).ok_or("unknown pairing claim")?;
        if row.phase != PairPhase::Receiving {
            return Err("admitted pairing cannot be rolled back".into());
        }
        if let Some(m) = row.header.roster {
            self.release_roster_blob(&m)?;
        }
        if let Some(m) = self.pair_settlement(id).and_then(|s| s.desired_roster) {
            self.release_roster_blob(&m)?;
        }
        self.records.pairing.settlements.retain(|s| s.id != id);
        self.records.pairing.claims.retain(|s| s.id != id);
        self.save()
    }
    /// Completed replays outlive both the ticket and a day of lost replies.
    /// Unfinished intents are never expired. Only exact referenced bodies go.
    pub(crate) fn expired_pair_ids(&self, now: u64) -> Vec<Id> {
        self.records
            .pairing
            .claims
            .iter()
            .filter(|c| {
                c.completed_ms
                    .is_some_and(|t| now.saturating_sub(t) > 24 * 60 * 60 * 1000)
                    && (now as i128 - c.minted_ms as i128) > crate::link::INVITE_WINDOW_MS as i128
            })
            .map(|c| c.id)
            .chain(
                self.records
                    .pairing
                    .local
                    .iter()
                    .filter(|c| {
                        c.completed_ms
                            .is_some_and(|t| now.saturating_sub(t) > 24 * 60 * 60 * 1000)
                    })
                    .map(|c| c.id),
            )
            .collect()
    }
    pub(crate) fn collect_pairing(&mut self, now: u64) -> Result<(), Error> {
        let old = self.expired_pair_ids(now);
        for id in old {
            let manifests: Vec<_> = self
                .pair_claim(id)
                .into_iter()
                .flat_map(|c| [c.header.roster, c.roster_out])
                .flatten()
                .chain(
                    self.pair_local(id)
                        .into_iter()
                        .flat_map(|c| [c.header.roster, c.peer_roster])
                        .flatten(),
                )
                .chain(self.pair_settlement(id).and_then(|s| s.desired_roster))
                .collect();
            for m in manifests {
                self.release_roster_blob(&m)?;
            }
            self.records.pairing.claims.retain(|c| c.id != id);
            self.records.pairing.local.retain(|c| c.id != id);
            self.records.pairing.settlements.retain(|c| c.id != id);
            self.save()?;
        }
        let retired: Vec<_> = self
            .records
            .pairing
            .vouches
            .iter()
            .filter(|v| {
                v.completed_ms
                    .is_some_and(|t| now.saturating_sub(t) > 24 * 60 * 60 * 1000)
            })
            .cloned()
            .collect();
        for row in retired {
            self.release_roster_blob(&row.manifest)?;
            self.records.pairing.vouches.retain(|v| v.id != row.id);
            self.save()?;
        }
        Ok(())
    }
    pub(crate) fn finish_vouch(&mut self, id: Id) -> Result<(), Error> {
        let row = self.vouch(id).ok_or("unknown Vouch operation")?;
        if row.phase != VouchPhase::Vouched {
            return Err("Vouch is not durably admitted".into());
        }
        self.release_roster_blob(&row.manifest)?;
        // Retain the small receipt for duplicate Finish after a lost reply.
        Ok(())
    }
    pub(crate) fn pair_claim(&self, id: Id) -> Option<Claim> {
        self.records
            .pairing
            .claims
            .iter()
            .find(|c| c.id == id)
            .cloned()
    }
    pub(crate) fn pair_local(&self, id: Id) -> Option<Local> {
        self.records
            .pairing
            .local
            .iter()
            .find(|c| c.id == id)
            .cloned()
    }
    pub(crate) fn local_for_ticket(&self, issuer: Id, token: Id) -> Option<Local> {
        self.records
            .pairing
            .local
            .iter()
            .find(|c| c.issuer == issuer && c.token_hash == token)
            .cloned()
    }
    pub(crate) fn claim_for_ticket(&self, token: Id) -> Option<Claim> {
        self.records
            .pairing
            .claims
            .iter()
            .find(|c| c.token_hash == token)
            .cloned()
    }
    pub(crate) fn save_claim(&mut self, row: Claim) -> Result<(), Error> {
        self.records.pairing.claims.retain(|c| c.id != row.id);
        self.records.pairing.claims.push(row);
        self.save()
    }
    pub(crate) fn save_local(&mut self, row: Local) -> Result<(), Error> {
        self.records.pairing.local.retain(|c| c.id != row.id);
        self.records.pairing.local.push(row);
        self.save()
    }
    pub(crate) fn pair_settlement(&self, id: Id) -> Option<Settlement> {
        self.records
            .pairing
            .settlements
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }
    pub(crate) fn save_settlement(&mut self, row: Settlement) -> Result<(), Error> {
        self.records.pairing.settlements.retain(|s| s.id != row.id);
        self.records.pairing.settlements.push(row);
        self.save()
    }
    pub(crate) fn unfinished_settlements(&self) -> Vec<Settlement> {
        self.records
            .pairing
            .settlements
            .iter()
            .filter(|s| s.ready && !s.finished)
            .cloned()
            .collect()
    }
    pub(crate) fn remove_unready_settlement(&mut self, id: Id) -> Result<(), Error> {
        if self.pair_settlement(id).is_some_and(|s| s.ready) {
            return Err("cannot discard a committed settlement intent".into());
        }
        self.records.pairing.settlements.retain(|s| s.id != id);
        self.save()
    }
    pub(crate) fn vouch(&self, id: Id) -> Option<Vouch> {
        self.records
            .pairing
            .vouches
            .iter()
            .find(|v| v.id == id)
            .cloned()
    }
    pub(crate) fn save_vouch(&mut self, row: Vouch) -> Result<(), Error> {
        self.records.pairing.vouches.retain(|v| v.id != row.id);
        self.records.pairing.vouches.push(row);
        self.save()
    }
    pub(crate) fn vouch_sender(&self, remote: Id) -> Option<VouchOut> {
        self.records
            .pairing
            .vouch_out
            .iter()
            .find(|row| row.manifest.recipient == remote)
            .cloned()
    }
    pub(crate) fn prepare_vouch_blob(&mut self, row: VouchOut, bytes: &[u8]) -> Result<(), Error> {
        if self.vouch_sender(row.manifest.recipient).is_some() {
            return Err("a fixed Vouch sender plan already exists".into());
        }
        let manifest = row.manifest.clone();
        self.records.pairing.vouch_out.push(row);
        self.save()?;
        self.prepare_roster_blob(&manifest, bytes)
    }
    pub(crate) fn finish_vouch_blob(&mut self, manifest: &DocManifest) -> Result<(), Error> {
        self.blobs
            .cancel(&manifest.blob_core()?)
            .map_err(Error::from_std)?;
        self.records
            .pairing
            .vouch_out
            .retain(|row| &row.manifest != manifest);
        self.save()
    }
    pub(crate) fn prepare_roster_blob(
        &mut self,
        manifest: &DocManifest,
        bytes: &[u8],
    ) -> Result<(), Error> {
        if !self.records.pairing.references(manifest)
            || bytes.len() as u64 != manifest.total_bytes
            || blake3::hash(bytes).as_bytes() != &manifest.digest
        {
            return Err("unowned or changed roster preparation".into());
        }
        let mut sink = self
            .blobs
            .receive(manifest.blob_core()?)
            .map_err(Error::from_std)?;
        for (index, chunk) in bytes.chunks(CHUNK_BYTES).enumerate() {
            sink.append((index * CHUNK_BYTES) as u64, chunk)
                .map_err(Error::from_std)?;
        }
        if !matches!(
            sink.progress().map_err(Error::from_std)?,
            Progress::VerifiedComplete { .. }
        ) {
            return Err("unverified roster spool".into());
        }
        Ok(())
    }
    pub(crate) fn receive_roster_blob(
        &mut self,
        chunk: &DocChunk,
        create: bool,
    ) -> Result<VouchPhase, Error> {
        validate_chunk(chunk)?;
        if !self.records.pairing.references(&chunk.manifest) {
            return Err("unknown roster transfer".into());
        }
        let mut sink = if create {
            self.blobs
                .receive(chunk.manifest.blob_core()?)
                .map_err(Error::from_std)?
        } else {
            self.blobs
                .open_existing(&chunk.manifest.blob_core()?)
                .map_err(Error::from_std)?
                .ok_or("missing roster stage; resume its first header")?
        };
        Ok(
            match sink
                .append(chunk.offset, &chunk.bytes)
                .map_err(Error::from_std)?
            {
                Progress::Stored { next_offset } => VouchPhase::Stored { next_offset },
                Progress::VerifiedComplete { .. } => VouchPhase::VerifiedBlob,
            },
        )
    }
    pub(crate) fn roster_offset(&self, manifest: &DocManifest) -> Result<u64, Error> {
        if !self.records.pairing.references(manifest) {
            return Err("unknown roster transfer".into());
        }
        Ok(self
            .blobs
            .open_existing(&manifest.blob_core()?)
            .map_err(Error::from_std)?
            .map_or(0, |s| s.next_offset()))
    }
    pub(crate) fn roster_progress(
        &self,
        manifest: &DocManifest,
    ) -> Result<Option<Progress>, Error> {
        self.blobs
            .open_existing(&manifest.blob_core()?)
            .map_err(Error::from_std)?
            .map(|sink| sink.progress().map_err(Error::from_std))
            .transpose()
    }
    pub(crate) fn read_roster_blob(
        &self,
        manifest: &DocManifest,
        offset: u64,
    ) -> Result<DocChunk, Error> {
        if !self.records.pairing.references(manifest) || offset % CHUNK_BYTES as u64 != 0 {
            return Err("unknown or unaligned roster read".into());
        }
        let mut sink = self
            .blobs
            .open_existing(&manifest.blob_core()?)
            .map_err(Error::from_std)?
            .ok_or("missing roster spool")?;
        let remaining = manifest
            .total_bytes
            .checked_sub(offset)
            .ok_or("roster read beyond end")?;
        let mut bytes = vec![0; remaining.min(CHUNK_BYTES as u64) as usize];
        let read = sink
            .read_verified(offset, &mut bytes)
            .map_err(Error::from_std)?;
        bytes.truncate(read);
        drop(sink);
        Ok(DocChunk {
            manifest: manifest.clone(),
            offset,
            bytes: bytes.into(),
        })
    }
    pub(crate) fn load_roster_blob(&self, manifest: &DocManifest) -> Result<Vec<u8>, Error> {
        if manifest.total_bytes > MAX_BLOB_BYTES || !self.records.pairing.references(manifest) {
            return Err("invalid roster body".into());
        }
        let mut sink = self
            .blobs
            .open_existing(&manifest.blob_core()?)
            .map_err(Error::from_std)?
            .ok_or("missing complete roster")?;
        if !matches!(
            sink.progress().map_err(Error::from_std)?,
            Progress::VerifiedComplete { .. }
        ) {
            return Err("roster still pending".into());
        }
        let mut body = Vec::with_capacity(manifest.total_bytes as usize);
        let mut buffer = vec![0; CHUNK_BYTES];
        while (body.len() as u64) < manifest.total_bytes {
            let read = sink
                .read_verified(body.len() as u64, &mut buffer)
                .map_err(Error::from_std)?;
            if read == 0 {
                return Err("incomplete verified roster read".into());
            }
            body.extend_from_slice(&buffer[..read]);
        }
        Ok(body)
    }
    pub(crate) fn release_roster_blob(&mut self, manifest: &DocManifest) -> Result<(), Error> {
        self.blobs
            .cancel(&manifest.blob_core()?)
            .map_err(Error::from_std)?;
        Ok(())
    }
    fn pair_document_ids(
        &self,
        remote: Id,
        operation: Id,
    ) -> Result<(Option<String>, Option<String>), Error> {
        if let Some(row) = self.pair_claim(operation) {
            if row.caller != remote {
                return Err("pairing document owner mismatch".into());
            }
            Ok((row.devices_in, row.devices_out))
        } else if let Some(row) = self.pair_local(operation) {
            if row.issuer != remote {
                return Err("pairing document owner mismatch".into());
            }
            Ok((row.devices_in, row.devices_out))
        } else {
            Err("unknown pairing document operation".into())
        }
    }
    fn pair_document_matches(
        manifest: &DocManifest,
        expected: Option<&str>,
        source: Id,
        recipient: Id,
    ) -> Result<bool, Error> {
        if expected != Some(manifest.id()?.as_str()) {
            return Ok(false);
        }
        super::authorize(manifest, source, recipient)?;
        if manifest.descriptor()?.document != "devices" {
            return Err("document is outside this pairing grant".into());
        }
        Ok(true)
    }
    pub(crate) fn pair_document_proofs(
        &self,
        remote: Id,
        operation: Id,
        limit: usize,
    ) -> Result<Vec<DocProof>, Error> {
        let (incoming, _) = self.pair_document_ids(remote, operation)?;
        let mut proofs = Vec::new();
        for row in &self.records.incoming {
            if proofs.len() == limit {
                break;
            }
            if let super::Incoming::Complete { proof, .. } = row
                && Self::pair_document_matches(
                    &proof.manifest,
                    incoming.as_deref(),
                    remote,
                    self.local,
                )?
            {
                proofs.push(proof.clone());
            }
        }
        Ok(proofs)
    }
    pub(crate) fn pair_document_acknowledgements(
        &self,
        remote: Id,
        operation: Id,
        limit: usize,
    ) -> Result<Vec<DocAcknowledgement>, Error> {
        let (_, outgoing) = self.pair_document_ids(remote, operation)?;
        let mut acknowledgements = Vec::new();
        for row in &self.records.outgoing {
            if acknowledgements.len() == limit {
                break;
            }
            if let super::Outgoing::NeedAck(proof) = row
                && Self::pair_document_matches(
                    &proof.manifest,
                    outgoing.as_deref(),
                    self.local,
                    remote,
                )?
            {
                acknowledgements.push(proof.acknowledgement()?);
            }
        }
        Ok(acknowledgements)
    }
    pub(crate) fn pair_receipt_answers(
        &mut self,
        context: &Context,
        remote: Id,
        operation: Id,
        acknowledgements: &[DocAcknowledgement],
        results: &[DocAckResult],
    ) -> Result<(), Error> {
        let (incoming, outgoing) = self.pair_document_ids(remote, operation)?;
        // Check the entire correlated reply before changing any receipt.
        for ack in acknowledgements {
            if !Self::pair_document_matches(&ack.manifest, incoming.as_deref(), remote, self.local)?
            {
                return Err("receipt is outside this pairing grant".into());
            }
        }
        for result in results {
            let manifest = match result {
                DocAckResult::Reconfirm { proof } => &proof.manifest,
                DocAckResult::Released { acknowledgement }
                | DocAckResult::Absent { acknowledgement } => &acknowledgement.manifest,
            };
            if !Self::pair_document_matches(manifest, outgoing.as_deref(), self.local, remote)? {
                return Err("receipt result is outside this pairing grant".into());
            }
        }
        for ack in acknowledgements {
            self.acknowledge(remote, ack)?;
        }
        for result in results {
            self.acknowledged(context, remote, result)?;
        }
        Ok(())
    }
    pub(crate) fn pair_documents_pending(&self, remote: Id, operation: Id) -> Result<bool, Error> {
        let (incoming, outgoing) = self.pair_document_ids(remote, operation)?;
        for row in &self.records.incoming {
            if Self::pair_document_matches(row.manifest(), incoming.as_deref(), remote, self.local)?
            {
                return Ok(true);
            }
        }
        for row in &self.records.outgoing {
            if Self::pair_document_matches(row.manifest(), outgoing.as_deref(), self.local, remote)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn pair_offer(
        &mut self,
        context: &Context,
        remote: Id,
        operation: Id,
        have: &DocumentVersion,
    ) -> Result<Option<DocChunk>, Error> {
        let (decided, key) = if let Some(c) = self.pair_claim(operation) {
            (c.devices_offer_decided, c.devices_out)
        } else {
            let c = self
                .pair_local(operation)
                .ok_or("unknown local pair offer")?;
            (c.devices_offer_decided, c.devices_out)
        };
        if decided {
            let manifest = key.as_ref().and_then(|id| {
                self.records.outgoing.iter().find_map(|r| match r {
                    super::Outgoing::Ready(m) if m.id().is_ok_and(|key| &key == id) => {
                        Some(m.clone())
                    }
                    _ => None,
                })
            });
            return manifest
                .map(|m| self.read_outgoing(context, remote, &m, 0))
                .transpose();
        }
        // Bootstrap must preserve the existing complete history snapshot, whose
        // size can be much smaller than a full Updates history. This is the
        // same canonical DocTransfer encoding/checked-import path.
        let chunk = self.offer_encoded(
            context,
            remote,
            "devices",
            have,
            khor_sync::doc_transfer::Encoding::Snapshot,
        )?;
        let key = chunk.as_ref().map(|c| c.manifest.id()).transpose()?;
        if let Some(mut c) = self.pair_claim(operation) {
            c.devices_offer_decided = true;
            c.devices_out = key;
            self.save_claim(c)?;
        } else {
            let mut c = self
                .pair_local(operation)
                .ok_or("unknown local pair offer")?;
            c.devices_offer_decided = true;
            c.devices_out = key;
            self.save_local(c)?;
        }
        Ok(chunk)
    }
    pub(crate) fn pair_receive(
        &mut self,
        context: &Context,
        remote: Id,
        operation: Id,
        chunk: &DocChunk,
        first: bool,
    ) -> Result<super::DocTransferState, Error> {
        let key = chunk.manifest.id()?;
        let expected = if let Some(c) = self.pair_claim(operation) {
            c.devices_have
        } else {
            self.pair_local(operation)
                .ok_or("unknown local pair receive")?
                .header
                .devices_have
        };
        let expected = DocumentVersion::decode(&expected).map_err(Error::from_std)?;
        let descriptor = chunk.manifest.descriptor()?;
        if !matches_fixed_devices_base(&descriptor, &expected) {
            return Err("pairing incoming base or epoch changed".into());
        }
        if let Some(mut c) = self.pair_claim(operation) {
            if c.devices_in.as_ref().is_some_and(|old| old != &key) {
                return Err("pairing incoming target changed".into());
            }
            c.devices_in = Some(key);
            self.save_claim(c)?;
        } else {
            let mut c = self
                .pair_local(operation)
                .ok_or("unknown local pair receive")?;
            if c.devices_in.as_ref().is_some_and(|old| old != &key) {
                return Err("pairing incoming target changed".into());
            }
            c.devices_in = Some(key);
            self.save_local(c)?;
        }
        self.receive(context, remote, chunk, first)
    }
    pub(crate) fn recover_pairing(
        &mut self,
        node: &PairTrust,
        context: &Context,
    ) -> Result<(), Error> {
        for settlement in self.unfinished_settlements() {
            node.apply_pair_settlement(context, self, settlement.id)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::Write,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(current: &AllRecords, pending: &AllRecords) -> Self {
            let root = std::env::temp_dir().join(format!(
                "khor-bootstrap-view-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(root.join(".khor")).unwrap();
            let fixture = Self(root);
            let directory = fixture.directory();
            let _gate = io::gate(&directory).unwrap();
            let (mut journal, _) = io::Journal::load(&directory, |_| Ok(())).unwrap();
            journal.save(&rmp_serde::to_vec(current).unwrap()).unwrap();
            let previous = fs::read(directory.join("registry")).unwrap();
            journal.save(&rmp_serde::to_vec(pending).unwrap()).unwrap();
            fs::rename(directory.join("registry"), directory.join("registry.next")).unwrap();
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .open(directory.join("registry"))
                .unwrap()
                .write_all(&previous)
                .unwrap();
            fixture
        }
        fn directory(&self) -> PathBuf {
            self.0.join(".khor/doc-transfer-state")
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn settlement(ready: bool, finished: bool) -> AllRecords {
        let local = [42; 32];
        let remote = [43; 32];
        let nonce = [44; 32];
        let token_hash = [45; 32];
        let id = claim_id(local, remote, token_hash, nonce);
        let version = DocumentVersion {
            epoch: 1,
            version: Default::default(),
        }
        .encode()
        .unwrap();
        let mut records = AllRecords::default();
        records.pairing.claims.push(Claim {
            id,
            caller: remote,
            nonce,
            token_hash,
            minted_ms: 0,
            header: PairHeader {
                name: "peer".into(),
                addrs: vec![],
                devices_have: version.clone().into(),
                roster: None,
            },
            name: "peer".into(),
            phase: PairPhase::Receiving,
            anchor: None,
            roster_out: None,
            roster_released: false,
            devices_have: vec![].into(),
            devices_out: None,
            devices_in: None,
            devices_offer_decided: false,
            completed_ms: None,
        });
        records.pairing.settlements.push(Settlement {
            id,
            remote,
            dialed: false,
            before_anchor: None,
            before_roster: None,
            before_key: None,
            desired_anchor: None,
            desired_roster: None,
            epoch: 1,
            target: finished.then(|| version.into()),
            ready,
            finished,
            remote_name: "peer".into(),
            remote_addrs: vec![],
            row_before: None,
            input_roster: None,
        });
        super::super::validate_records(&rmp_serde::to_vec(&records).unwrap(), local).unwrap();
        records
    }
    #[test]
    fn ordinary_metadata_publication_keeps_settled_read_authority() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new(&AllRecords::default(), &settlement(false, false));
        let directory = fixture.directory();
        let next = fs::read(directory.join("registry.next")).unwrap();
        fs::remove_file(directory.join("registry.next")).unwrap();
        let before = settled_reader_stamp(&fixture.0, [42; 32]).unwrap().unwrap();
        fs::write(directory.join("registry.next"), next).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                directory.join("registry.next"),
                fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        fs::rename(directory.join("registry.next"), directory.join("registry")).unwrap();
        assert_eq!(
            settled_reader_stamp(&fixture.0, [42; 32]).unwrap(),
            Some(before)
        );
    }

    fn publish_records(fixture: &Fixture, records: &AllRecords) {
        let directory = fixture.directory();
        let _gate = io::gate(&directory).unwrap();
        let (mut journal, _) = io::Journal::load(&directory, |_| Ok(())).unwrap();
        journal.save(&rmp_serde::to_vec(records).unwrap()).unwrap();
    }

    fn publish_settled(fixture: &Fixture) {
        publish_records(fixture, &AllRecords::default());
    }

    fn uncached_settled_fixture() -> Fixture {
        let fixture = Fixture::new(&AllRecords::default(), &AllRecords::default());
        fs::remove_file(fixture.directory().join("registry.next")).unwrap();
        settled_reader_stamp(&fixture.0, [42; 32]).unwrap().unwrap();
        publish_settled(&fixture);
        fixture
    }

    #[test]
    fn reader_stamp_resample_validates_one_fresh_publication_without_writer_ownership() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = uncached_settled_fixture();
        let mut views = 0;
        let calls = std::cell::Cell::new(0);
        let guard = || {
            calls.set(calls.get() + 1);
            Ok(true)
        };
        let result = settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&guard), |attempt| {
            views += 1;
            if attempt == 0 {
                publish_settled(&fixture);
            }
        })
        .unwrap();
        assert!(result.is_some());
        assert_eq!(views, 2);
        assert_eq!(calls.get(), 3); // after the move, before and after fresh validation
        assert!(!fixture.directory().join("registry.next").exists());
    }

    #[test]
    fn reader_stamp_resample_can_validate_a_publication_that_finishes_during_the_view() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new(&AllRecords::default(), &AllRecords::default());
        assert!(io::reader_stamp(&fixture.directory()).unwrap().is_none());
        let mut views = 0;
        let result =
            settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&|| Ok(true)), |attempt| {
                views += 1;
                if attempt == 0 {
                    publish_settled(&fixture);
                }
            })
            .unwrap();
        assert!(result.is_some());
        assert_eq!(views, 2);
    }

    #[test]
    fn reader_stamp_resample_captures_a_completed_publication_at_fresh_view_start() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = uncached_settled_fixture();
        let calls = std::cell::Cell::new(0);
        let fresh_selector = std::cell::Cell::new(None);
        let guard = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                // Another ordinary publication completes after the first
                // after-selector, but before the fresh view has begun. This
                // is not a move *during* that second validation interval.
                publish_settled(&fixture);
                fresh_selector.set(io::reader_stamp(&fixture.directory()).unwrap());
            }
            Ok(true)
        };
        let mut views = 0;
        let result = settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&guard), |attempt| {
            views += 1;
            if attempt == 0 {
                publish_settled(&fixture);
            } else {
                assert_eq!(
                    io::reader_stamp(&fixture.directory()).unwrap(),
                    fresh_selector.get()
                );
            }
        })
        .unwrap();
        assert!(
            result.is_some(),
            "validate the fresh complete image, not the first after-selector"
        );
        assert_eq!(views, 2, "exactly one fresh validation, no retry loop");
        assert_eq!(
            calls.get(),
            3,
            "authority also rechecked after fresh validation"
        );
    }

    #[test]
    fn reader_stamp_resample_validates_and_preserves_an_unsafe_fresh_boundary_image() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for case in 0..3 {
            let fixture = uncached_settled_fixture();
            let directory = fixture.directory();
            let calls = std::cell::Cell::new(0);
            let published = std::cell::RefCell::new(None);
            let guard = || {
                calls.set(calls.get() + 1);
                if calls.get() == 2 {
                    let rows = if case == 0 {
                        settlement(true, false)
                    } else {
                        AllRecords::default()
                    };
                    publish_records(&fixture, &rows);
                    if case == 1 {
                        // A partial next image must remain available for the
                        // owner's recovery, never be consumed by this reader.
                        fs::copy(directory.join("registry"), directory.join("registry.next"))
                            .unwrap();
                        fs::write(directory.join("registry.next"), b"partial").unwrap();
                    } else if case == 2 {
                        let path = directory.join("registry");
                        let mut bytes = fs::read(&path).unwrap();
                        *bytes.last_mut().unwrap() ^= 1;
                        fs::write(path, bytes).unwrap();
                    }
                    *published.borrow_mut() = Some((
                        fs::read(directory.join("registry")).unwrap(),
                        fs::read(directory.join("registry.next")).ok(),
                    ));
                }
                Ok(true)
            };
            let mut views = 0;
            let result =
                settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&guard), |attempt| {
                    views += 1;
                    if attempt == 0 {
                        publish_settled(&fixture);
                    }
                });
            if case == 2 {
                assert!(
                    result.is_err(),
                    "fresh corruption must actually be validated"
                );
            } else {
                assert!(result.unwrap().is_none());
            }
            assert!(views <= 2);
            assert_eq!(calls.get(), 2, "unsafe image cannot reach final admission");
            assert_eq!(
                published.into_inner().unwrap(),
                (
                    fs::read(directory.join("registry")).unwrap(),
                    fs::read(directory.join("registry.next")).ok()
                ),
                "validation cannot recover or rewrite either image"
            );
        }
    }

    #[test]
    fn reader_stamp_resample_rejects_directory_replacement_at_the_fresh_boundary() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = uncached_settled_fixture();
        let replacement = Fixture::new(&AllRecords::default(), &AllRecords::default());
        fs::remove_file(replacement.directory().join("registry.next")).unwrap();
        let calls = std::cell::Cell::new(0);
        let guard = || {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                let directory = fixture.directory();
                fs::rename(&directory, directory.with_file_name("retired-transfer")).unwrap();
                fs::rename(replacement.directory(), &directory).unwrap();
            }
            Ok(true)
        };
        let mut views = 0;
        assert!(
            settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&guard), |attempt| {
                views += 1;
                if attempt == 0 {
                    publish_settled(&fixture);
                }
            })
            .unwrap()
            .is_none()
        );
        assert_eq!(views, 1, "no bytes from the new directory may be admitted");
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn reader_stamp_resample_requires_guard_and_rejects_a_second_move() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for case in 0..4 {
            let fixture = uncached_settled_fixture();
            let calls = std::cell::Cell::new(0);
            let guard = || {
                calls.set(calls.get() + 1);
                if case == 3 {
                    Err("read-generation-changed".to_owned())
                } else {
                    Ok(case != 1)
                }
            };
            let mut views = 0;
            let result = settled_reader_stamp_inner(
                &fixture.0,
                [42; 32],
                if case == 0 { None } else { Some(&guard) },
                |_| {
                    views += 1;
                    publish_settled(&fixture);
                },
            );
            if case == 2 {
                assert_eq!(
                    result.unwrap_err().kind,
                    crate::proto::DocTransferFailure::Busy
                );
            } else if case == 3 {
                assert!(result.is_err());
            } else {
                assert!(result.unwrap().is_none());
            }
            assert_eq!(views, if case == 2 { 2 } else { 1 });
            assert_eq!(
                calls.get(),
                if case == 0 {
                    0
                } else if case == 2 {
                    3
                } else {
                    1
                }
            );
        }
    }

    #[test]
    fn reader_stamp_resample_rechecks_authority_after_fresh_validation() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for revoke_at in [2, 3] {
            let fixture = uncached_settled_fixture();
            let calls = std::cell::Cell::new(0);
            let guard = || {
                calls.set(calls.get() + 1);
                Ok(calls.get() < revoke_at)
            };
            let mut views = 0;
            assert!(
                settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&guard), |attempt| {
                    views += 1;
                    if attempt == 0 {
                        publish_settled(&fixture);
                    }
                })
                .unwrap()
                .is_none()
            );
            assert_eq!(calls.get(), revoke_at);
            assert_eq!(views, revoke_at - 1);
        }
    }

    #[test]
    fn reader_stamp_resample_never_accepts_stable_pending_ready_or_corruption() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for case in 0..3 {
            let rows = if case == 1 {
                settlement(true, false)
            } else {
                AllRecords::default()
            };
            let fixture = Fixture::new(&rows, &rows);
            let directory = fixture.directory();
            if case != 0 {
                fs::remove_file(directory.join("registry.next")).unwrap();
            }
            if case == 2 {
                let path = directory.join("registry");
                let mut bytes = fs::read(&path).unwrap();
                *bytes.last_mut().unwrap() ^= 1;
                fs::write(path, bytes).unwrap();
            }
            let current = fs::read(directory.join("registry")).unwrap();
            let next = fs::read(directory.join("registry.next")).ok();
            let calls = std::cell::Cell::new(0);
            let guard = || {
                calls.set(calls.get() + 1);
                Ok(true)
            };
            let result = settled_reader_stamp_guarded(&fixture.0, [42; 32], &guard);
            if case == 0 {
                assert_eq!(
                    result.unwrap_err().kind,
                    crate::proto::DocTransferFailure::Busy
                );
            } else if case == 2 {
                assert!(result.is_err());
            } else {
                assert!(result.unwrap().is_none());
            }
            assert_eq!(calls.get(), usize::from(case == 0));
            assert_eq!(fs::read(directory.join("registry")).unwrap(), current);
            assert_eq!(fs::read(directory.join("registry.next")).ok(), next);
        }
    }

    #[test]
    fn reader_stamp_resample_cannot_follow_a_replaced_transfer_directory() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = uncached_settled_fixture();
        let replacement = Fixture::new(&AllRecords::default(), &AllRecords::default());
        fs::remove_file(replacement.directory().join("registry.next")).unwrap();
        let mut views = 0;
        let result = settled_reader_stamp_inner(&fixture.0, [42; 32], Some(&|| Ok(true)), |_| {
            views += 1;
            let directory = fixture.directory();
            fs::rename(&directory, directory.with_file_name("retired-transfer")).unwrap();
            fs::rename(replacement.directory(), &directory).unwrap();
        })
        .unwrap();
        assert!(result.is_none());
        assert_eq!(views, 1);
    }

    #[test]
    fn reader_generation_rejects_pending_ready_and_corrupt_images_without_recovery() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (records, reusable) in [
            (AllRecords::default(), true),
            (settlement(false, false), true),
            (settlement(true, false), false),
            (settlement(true, true), true),
        ] {
            let fixture = Fixture::new(&records, &records);
            let directory = fixture.directory();
            let current = fs::read(directory.join("registry")).unwrap();
            let next = fs::read(directory.join("registry.next")).unwrap();
            assert!(
                settled_reader_stamp(&fixture.0, [42; 32])
                    .unwrap()
                    .is_none()
            );
            assert_eq!(fs::read(directory.join("registry.next")).unwrap(), next);
            fs::remove_file(directory.join("registry.next")).unwrap();
            assert_eq!(
                settled_reader_stamp(&fixture.0, [42; 32])
                    .unwrap()
                    .is_some(),
                reusable
            );
            assert_eq!(fs::read(directory.join("registry")).unwrap(), current);
            if reusable {
                // A new inode retaining the header must not inherit validation
                // of its old body. The checksum failure remains visible.
                let mut corrupt = current;
                *corrupt.last_mut().unwrap() ^= 1;
                let replacement = directory.join("registry.next");
                fs::write(&replacement, &corrupt).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600)).unwrap();
                }
                fs::rename(&replacement, directory.join("registry")).unwrap();
                assert!(settled_reader_stamp(&fixture.0, [42; 32]).is_err());
                assert_eq!(fs::read(directory.join("registry")).unwrap(), corrupt);
            }
        }
    }

    #[test]
    fn bootstrap_checks_ready_in_both_images_without_publishing_ordinary_receipts() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (current, pending, expected) in [
            (AllRecords::default(), AllRecords::default(), false),
            (AllRecords::default(), settlement(false, false), false),
            (AllRecords::default(), settlement(true, false), true),
            (settlement(true, false), AllRecords::default(), true),
            (settlement(true, false), settlement(true, true), true),
            (settlement(true, true), settlement(true, true), false),
        ] {
            let fixture = Fixture::new(&current, &pending);
            let directory = fixture.directory();
            let before = fs::read(directory.join("registry")).unwrap();
            let next = fs::read(directory.join("registry.next")).unwrap();
            let _root = root_fence(&fixture.0).unwrap();
            assert_eq!(needs_recovery(&fixture.0, [42; 32]).unwrap(), expected);
            assert_eq!(fs::read(directory.join("registry")).unwrap(), before);
            assert_eq!(fs::read(directory.join("registry.next")).unwrap(), next);
        }
    }
    #[test]
    fn bootstrap_never_bypasses_incomplete_corrupt_or_ambiguous_publications() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for case in 0..6 {
            let fixture = Fixture::new(&AllRecords::default(), &AllRecords::default());
            let directory = fixture.directory();
            let next = directory.join("registry.next");
            let mut bytes = fs::read(&next).unwrap();
            match case {
                0 => bytes.truncate(20),
                1 => bytes[24] ^= 1,
                2 => bytes = fs::read(directory.join("registry")).unwrap(),
                3 => {
                    bytes[8..16].copy_from_slice(&6u64.to_be_bytes());
                    let mut hash = blake3::Hasher::new();
                    hash.update(&bytes[..24]);
                    hash.update(&bytes[56..]);
                    bytes[24..56].copy_from_slice(hash.finalize().as_bytes());
                }
                4 => {
                    // Complete checksum, invalid canonical Records body.
                    *bytes.last_mut().unwrap() = 0xc0;
                    let mut hash = blake3::Hasher::new();
                    hash.update(&bytes[..24]);
                    hash.update(&bytes[56..]);
                    bytes[24..56].copy_from_slice(hash.finalize().as_bytes());
                }
                _ => {
                    fs::write(directory.join("unknown"), b"preserve").unwrap();
                }
            }
            fs::write(&next, &bytes).unwrap();
            let _root = root_fence(&fixture.0).unwrap();
            assert!(!matches!(needs_recovery(&fixture.0, [42; 32]), Ok(false)));
            assert_eq!(fs::read(&next).unwrap(), bytes);
        }
    }
    #[test]
    fn first_publication_cannot_hide_ready_before_any_committed_registry() {
        let _serial = io::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (records, expected) in [
            (AllRecords::default(), false),
            (settlement(true, false), true),
        ] {
            let fixture = Fixture::new(&records, &records);
            let directory = fixture.directory();
            fs::remove_file(directory.join("registry.next")).unwrap();
            fs::rename(directory.join("registry"), directory.join("registry.next")).unwrap();
            let next = fs::read(directory.join("registry.next")).unwrap();
            let _root = root_fence(&fixture.0).unwrap();
            assert_eq!(needs_recovery(&fixture.0, [42; 32]).unwrap(), expected);
            assert!(!directory.join("registry").exists());
            assert_eq!(fs::read(directory.join("registry.next")).unwrap(), next);
        }
    }
    #[test]
    fn adding_pairing_preserves_the_existing_empty_doc_journal_bytes() {
        #[derive(serde::Serialize)]
        struct Before {
            outgoing: Vec<u8>,
            incoming: Vec<u8>,
        }
        let before = rmp_serde::to_vec(&Before {
            outgoing: vec![],
            incoming: vec![],
        })
        .unwrap();
        let after = rmp_serde::to_vec(&super::AllRecords::default()).unwrap();
        assert_eq!(before, after);
        super::super::validate_records(&before, [42; 32]).unwrap();
    }
}
