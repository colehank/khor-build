//! A per-machine request so a slow peer does not hold up the other results.
use khor_node::{
    Node,
    subscriptions::{Action, Answer},
};
use serde::Serialize;
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
pub struct SubscriptionCandidate {
    pub provider: String,
    pub vendor: String,
    pub account: Option<String>,
}

pub async fn discover(root: &Path, machine: &str) -> Result<Vec<SubscriptionCandidate>, String> {
    match Node::open(root.to_path_buf())?
        .subscriptions_on(machine, Action::Discover)
        .await?
    {
        Answer::Candidates { candidates } => Ok(candidates
            .into_iter()
            .map(|c| SubscriptionCandidate {
                provider: c.provider,
                vendor: c.vendor,
                account: c.account,
            })
            .collect()),
        other => Err(khor_catalog::msg::peer_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

pub async fn import(root: &Path, machine: &str, provider: &str) -> Result<String, String> {
    match Node::open(root.to_path_buf())?
        .subscriptions_on(
            machine,
            Action::Import {
                provider: provider.into(),
            },
        )
        .await?
    {
        Answer::Imported { account } => Ok(account.id),
        other => Err(khor_catalog::msg::peer_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

/// Explicit quota preview on the selected credential home. Does not adopt it.
pub async fn preview(
    root: &Path,
    machine: &str,
    provider: String,
    name: String,
    kind: String,
    base_url: Option<String>,
    key: Option<String>,
) -> Result<crate::AccountRing, String> {
    let n = Node::open(root.to_path_buf())?;
    match n
        .subscriptions_on(
            machine,
            Action::Preview {
                provider,
                name,
                kind: kind.clone(),
                base_url: base_url.clone(),
                key,
            },
        )
        .await?
    {
        Answer::Previewed { reading } => {
            let reading = *reading;
            let home_name = n
                .devices()?
                .into_iter()
                .find(|d| d.id == reading.home)
                .map(|d| d.name)
                .unwrap_or_else(|| reading.home.clone());
            Ok(crate::AccountRing {
                mine: reading.home == n.device_str(),
                home_name,
                strain: khor_node::accounts::strain_of(reading.fill),
                age_ms: 0,
                base_url,
                budget: None,
                unit: None,
                pinned: false,
                kind,
                reading,
            })
        }
        other => Err(khor_catalog::msg::peer_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}
