//! The quota board includes best-effort local adoption and original provider reads.
use crate::Node;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use tokio::sync::Semaphore;
use ts_rs::TS;

static WORK: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);

#[cfg(test)]
#[path = "face_quota_tests.rs"]
mod tests;

/// One ring on the 额度 page: an account's reading, whose it is and how
/// old it is, with the strain decided by the node (`accounts::strain_of`)
/// so the face only paints.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AccountRing {
    pub reading: khor_core::AccountReading,
    /// How long ago the reading was carried here — 0 for this machine's
    /// own, which is read now.
    #[ts(type = "number")]
    pub age_ms: u64,
    /// The name of the machine holding the key (`reading.home` is its id).
    pub home_name: String,
    pub mine: bool,
    pub strain: Option<khor_core::Strain>,
    pub base_url: Option<String>,
    #[ts(type = "number | null")]
    pub budget: Option<f64>,
    /// The unit the person set on this account, or `None` where they
    /// have not — **for the edit form's value, not for display**.
    ///
    /// What a screen prints is `reading.currency`, which already has
    /// this applied (`Node::quota_board`, one place for both faces).
    /// The form needs the raw fact instead: an empty box there means
    /// 「use what the endpoint said」, and it may only be empty when
    /// that is actually true.
    pub unit: Option<String>,
    /// Floated to the top of the list, on every machine
    /// (`khor_sync::accounts::Account::pinned`). Carried here rather
    /// than read a second time by the face: the order is the doc's, and
    /// a screen sorting by its own copy of the rule is how two faces
    /// come to disagree about what is at the top.
    pub pinned: bool,
    /// `bill` or `sub` (`khor_sync::accounts::AccountKind`), the word
    /// the row's 类型 axis is made of.
    ///
    /// **From the registration, not from the reading**, and that is
    /// what makes it usable: the account document replicates, so this
    /// is known for every row on every machine — including a row whose
    /// home has never answered. Read off the reading instead (「it has
    /// windows, so it must be a subscription」) it would be *inferred*,
    /// and a subscription whose login expired has no windows: the row
    /// would quietly change kind at the moment it broke, which is the
    /// moment a person most needs it to say what it is.
    pub kind: String,
}

/// None is chosen only before sending, for an absent or older owner.
pub async fn on_resident(root: &Path) -> Result<Option<Vec<AccountRing>>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_quota_on_resident(root)
        .await
        .map_err(khor_catalog::msg::account_edit_unconfirmed)?
    {
        Some(crate::ipc::Reply::FaceQuotaBoard { rows }) => return Ok(Some(rows)),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(crate::ipc::Reply::FaceReadTooLarge) => {
            return Err(khor_catalog::msg::account_edit_unconfirmed(
                "quota board exceeds the response size limit",
            ));
        }
        Some(_) => {
            return Err(khor_catalog::msg::account_edit_unconfirmed(
                "resident returned another quota board reply",
            ));
        }
        None => {}
    }
    let _ = root;
    Ok(None)
}

pub async fn board(root: &Path) -> Result<Vec<AccountRing>, String> {
    if let Some(rows) = on_resident(root).await? {
        return Ok(rows);
    }
    let node = Arc::new(Node::open_async(root.to_path_buf()).await?);
    // Standalone and old owners retain their original cold/provider waits.
    legacy(node).await
}

pub async fn legacy(node: Arc<Node>) -> Result<Vec<AccountRing>, String> {
    physical(node, crate::deadline::earlier(None)).await
}

pub async fn resident(node: Arc<Node>) -> Result<Vec<AccountRing>, String> {
    let by = crate::deadline::earlier(Some(
        tokio::time::Instant::now() + crate::ipc::DEADLINE_SLOW,
    ));
    physical(node, by).await
}

fn unconfirmed() -> String {
    khor_catalog::msg::account_edit_unconfirmed("")
}

async fn physical(
    node: Arc<Node>,
    by: Option<tokio::time::Instant>,
) -> Result<Vec<AccountRing>, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::account_edit_busy())?;
    let permit = crate::deadline::wait(by, WORK.acquire())
        .await
        .map_err(|_| unconfirmed())?
        .map_err(|e| khor_catalog::msg::account_edit_unconfirmed(e))?;
    drop(waiting);
    let runtime = owner.runtime();
    let receive = owner.spawn(by, move || {
        // Owner::spawn preserves the original queued cancellation/deadline check.
        // Started adoption/provider/cache work retains this Node and physical seat.
        let result = runtime.block_on(Box::pin(original(&node)));
        drop(node);
        drop(permit);
        result
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| unconfirmed())?
        .map_err(khor_catalog::msg::account_edit_unconfirmed)?
}

async fn original(n: &Node) -> Result<Vec<AccountRing>, String> {
    // This machine's own login joins the list as a registration the
    // first time it is found (`Node::adopt_subscriptions`). A failure
    // here is not the board's: the list is still the list.
    {
        let _import = crate::subscriptions::IMPORT
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let _ = n.adopt_subscriptions();
    }
    let me = n.device_str().to_owned();
    let names: std::collections::HashMap<String, String> =
        n.devices()?.into_iter().map(|d| (d.id, d.name)).collect();
    let accounts = n.accounts()?;
    Ok(n.quota_board()
        .await?
        .into_iter()
        .map(|(reading, age_ms)| {
            let account = accounts.iter().find(|a| a.id == reading.account);
            AccountRing {
                home_name: names
                    .get(&reading.home)
                    .cloned()
                    .unwrap_or_else(|| reading.home.clone()),
                mine: reading.home == me,
                strain: crate::accounts::strain_of(reading.fill),
                base_url: account.and_then(|a| {
                    a.base_url.clone().or_else(|| {
                        (a.provider == crate::Provider::Newapi)
                            .then(|| a.inference.as_ref().and_then(|i| i.base_url.clone()))
                            .flatten()
                    })
                }),
                budget: account.and_then(|a| a.budget),
                unit: account.and_then(|a| a.unit.clone()),
                pinned: account.is_some_and(|a| a.pinned),
                kind: account
                    .map(|a| a.kind.word().to_owned())
                    .unwrap_or_else(|| crate::AccountKind::Bill.word().to_owned()),
                age_ms,
                reading,
            }
        })
        .collect())
}
