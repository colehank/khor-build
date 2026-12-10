//! Bounded inventory reads. No transfer State or publication transaction is opened.
use super::{document_version, version_digest};
use crate::{
    doc_transfer_state::{
        Context, Error,
        registry::{ROUND_DOCS, with_doc},
    },
    proto::{self, DocumentInventory, MAX_FRAME},
};
use khor_sync::{chat, store::Doc};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};
use tokio::sync::Semaphore;

// Keep disk inventory work separate from mutation steps and interactive reads.
static READS: Semaphore = Semaphore::const_new(2);
static WAITING: Semaphore = Semaphore::const_new(8);

async fn read<T: Send + 'static>(
    context: Context,
    job: impl FnOnce(&Context) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| String::from(Error::busy()))?;
    let permit = READS
        .acquire()
        .await
        .map_err(|_| String::from(Error::busy()))?;
    drop(waiting);
    tokio::task::spawn_blocking(move || {
        // Cancellation of the awaiting request cannot release an active disk read.
        let _permit = permit;
        job(&context)
    })
    .await
    .map_err(|error| format!("document inventory worker: {error}"))?
}

pub(super) fn known_wide(root: &Path) -> BTreeSet<String> {
    let mut set = BTreeSet::from([format!("{}{}", chat::WIDE, chat::ALL)]);
    if let Ok(rd) = fs::read_dir(root.join(chat::WIDE_DIR)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if chat::valid_channel(&name) {
                set.insert(format!("{}{name}", chat::WIDE));
            }
        }
    }
    set
}

// The canonical bytes and their digest must come from the same checked epoch.
// A missing/incomplete/old snapshot keeps the original mutable load and errors.
fn snapshot_device_version(
    context: &Context,
    name: &str,
) -> Option<Result<serde_bytes::ByteBuf, String>> {
    if name != "devices" {
        return None;
    }
    let (epoch, doc) = context.device_snapshot()?;
    Some(
        khor_sync::doc_transfer::DocumentVersion {
            epoch,
            version: doc.version(),
        }
        .encode()
        .map(serde_bytes::ByteBuf::from)
        .map_err(|error| error.to_string()),
    )
}

pub(super) struct Opening {
    pub names: Vec<String>,
    pub docs: Vec<(String, serde_bytes::ByteBuf)>,
    pub failures: Vec<(String, String)>,
    pub kinds: Vec<String>,
}

pub(super) async fn opening(
    context: Context,
    remote: String,
    round: Arc<tokio::sync::OwnedRwLockReadGuard<()>>,
) -> Result<Opening, String> {
    read(context, move |context| {
        // The round's compaction fence must outlive an abandoned read as well.
        let _round = round;
        let mut names: Vec<String> = ROUND_DOCS.iter().map(|n| (*n).to_owned()).collect();
        names.extend(known_wide(context.root()));
        let mut docs = Vec::with_capacity(names.len());
        let mut failures = Vec::new();
        for name in &names {
            let digest = (|| {
                if let Some(version) = snapshot_device_version(context, name) {
                    return Ok(blake3::hash(&version?).as_bytes()[..16].to_vec());
                }
                with_doc!(context, name.as_str(), |loaded| version_digest(loaded))
            })();
            match digest {
                Ok(digest) => docs.push((name.clone(), serde_bytes::ByteBuf::from(digest))),
                Err(why) => failures.push((name.clone(), why)),
            }
        }
        let mut kinds: Vec<String> = ["sessions", "vitals", "watched", "days", "quotas", "usage"]
            .iter()
            .map(|k| (*k).to_owned())
            .collect();
        let workspace = khor_sync::store::load_pile::<khor_sync::workspaces::WorkspaceDoc>(
            &khor_sync::workspaces::workspaces_dir(context.root()),
            context.writer_peer(),
        )
        .map(|loaded| {
            loaded.doc.all().into_iter().any(|(key, _)| {
                khor_sync::workspaces::split(&key).is_some_and(|(dev, _)| dev == remote)
            })
        });
        if workspace.unwrap_or(false) {
            kinds.push("workspace_facts".to_owned());
        }
        let devices = if let Some((_, doc)) = context.device_snapshot() {
            Ok(doc.all())
        } else {
            khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(
                &khor_sync::devices::devices_dir(context.root()),
                context.writer_peer(),
            )
            .map(|loaded| loaded.doc.all())
        };
        if let Ok(devices) = devices {
            kinds.extend(
                devices
                    .iter()
                    .filter(|device| device.sponsor.as_deref() == Some(remote.as_str()))
                    .map(|device| format!("sat/{}", device.id)),
            );
        }
        Ok(Opening {
            names,
            docs,
            failures,
            kinds,
        })
    })
    .await
}

pub(super) async fn answer(
    context: Context,
    docs: Vec<(String, serde_bytes::ByteBuf)>,
) -> Result<Vec<(String, DocumentInventory)>, String> {
    read(context, move |context| {
        let mut differ = Vec::new();
        let baseline = docs
            .iter()
            .map(|(name, _)| proto::encode(&(name, DocumentInventory::Deferred)).map(|b| b.len()))
            .collect::<Result<Vec<_>, _>>()?;
        let reserve: usize = baseline.iter().sum::<usize>().saturating_add(128);
        let budget = (reserve.saturating_add(proto::DOC_TRANSFER_FRAME_BYTES))
            .min(MAX_FRAME.saturating_sub(128));
        let mut spent = reserve;
        for ((name, theirs), reserved) in docs.into_iter().zip(baseline) {
            if spent.saturating_add(khor_sync::transfer::MAX_METADATA_BYTES) > budget
                && !differ.is_empty()
            {
                differ.push((name, DocumentInventory::Deferred));
                continue;
            }
            let inventory = (|| {
                if let Some(version) = snapshot_device_version(context, &name) {
                    let version = version?;
                    return Ok((blake3::hash(&version).as_bytes()[..16].to_vec(), version));
                }
                with_doc!(context, name.as_str(), |loaded| Ok::<_, String>((
                    version_digest(loaded)?,
                    document_version(loaded)?
                )))
            })();
            let inventory = match inventory {
                Ok((mine, version)) if mine[..] != theirs[..] => {
                    DocumentInventory::Version { version }
                }
                Ok(_) => continue,
                Err(why) => DocumentInventory::Failed { why },
            };
            let bytes = proto::encode(&(&name, &inventory))?.len();
            let extra = bytes.saturating_sub(reserved);
            if spent.saturating_add(extra) > budget {
                differ.push((name, DocumentInventory::Deferred));
            } else {
                spent = spent.saturating_add(extra);
                differ.push((name, inventory));
            }
        }
        Ok(differ)
    })
    .await
}

#[cfg(all(test, target_os = "linux"))]
pub(super) async fn cancellation_case() {
    use super::storage_isolation_tests::{bound_endpoint, stalled_inventory_epoch};
    use crate::Node;
    use std::time::Duration;

    let roots: Vec<_> = (0..2).map(|_| tempfile::tempdir().unwrap()).collect();
    let nodes: Vec<_> = roots
        .iter()
        .map(|root| {
            Arc::new(Node::open_hosting(root.path().to_owned(), "inventory-cancel", false).unwrap())
        })
        .collect();
    let mut endpoints = Vec::new();
    let mut devices = Vec::new();
    for node in &nodes {
        endpoints.push(bound_endpoint(node.secret_key().clone()).await);
        devices.push(
            node.devices()
                .unwrap()
                .into_iter()
                .find(|device| device.id == node.device_str())
                .unwrap(),
        );
    }
    let releases: Vec<_> = nodes
        .iter()
        .map(|node| stalled_inventory_epoch(node))
        .collect();
    let mut jobs = Vec::new();
    for index in 0..2 {
        let node = nodes[index].clone();
        let endpoint = endpoints[index].clone();
        let device = devices[index].clone();
        jobs.push(tokio::spawn(async move {
            node.sync_device(&endpoint, &device).await
        }));
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    for job in jobs {
        job.abort();
        let Err(error) = job.await else {
            panic!("the real inventory read must still be stalled");
        };
        assert!(error.is_cancelled());
    }
    assert_eq!(
        READS.available_permits(),
        0,
        "canceled requests cannot lend their still-active disk seats"
    );
    for node in &nodes {
        assert!(
            node.store_gate.try_write().is_err(),
            "the actual opening work must retain its compaction fence"
        );
    }
    for release in releases {
        assert!(
            release.join().unwrap(),
            "both physical readers must reach their private FIFOs"
        );
    }
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let free = nodes.iter().all(|node| node.store_gate.try_write().is_ok());
            if READS.available_permits() == 2 && free {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("finished workers must release their seats and compaction fences");
    for endpoint in endpoints {
        endpoint.close().await;
    }
    eprintln!(
        "INVENTORY_CANCELLATION physical_readers=2 retained_seats=2 retained_fences=2 released=true"
    );
}
