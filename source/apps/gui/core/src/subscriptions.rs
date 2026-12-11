//! A per-machine request so a slow peer does not hold up the other results.
use khor_node::{
    Node,
    subscriptions::{Action, Answer},
};
use serde::Serialize;
use std::{path::Path, sync::Arc};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
pub struct SubscriptionCandidate {
    pub provider: String,
    pub vendor: String,
    pub account: Option<String>,
}

pub async fn discover(root: &Path, machine: &str) -> Result<Vec<SubscriptionCandidate>, String> {
    discover_in(root, None, machine).await
}

pub async fn discover_in(
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
) -> Result<Vec<SubscriptionCandidate>, String> {
    candidates(request(root, node, machine, Action::Discover).await?)
}

pub async fn import(root: &Path, machine: &str, provider: &str) -> Result<String, String> {
    import_in(root, None, machine, provider).await
}

pub async fn import_in(
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
    provider: &str,
) -> Result<String, String> {
    imported(
        request(
            root,
            node,
            machine,
            Action::Import {
                provider: provider.into(),
            },
        )
        .await?,
    )
}

pub(crate) fn candidates(answer: Answer) -> Result<Vec<SubscriptionCandidate>, String> {
    match answer {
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

pub(crate) fn imported(answer: Answer) -> Result<String, String> {
    match answer {
        Answer::Imported { account } => Ok(account.id),
        other => Err(khor_catalog::msg::peer_non_answer(format_args!(
            "{other:?}"
        ))),
    }
}

async fn request(
    root: &Path,
    node: Option<&Arc<Node>>,
    machine: &str,
    action: Action,
) -> Result<Answer, String> {
    match node {
        Some(node) => node.subscriptions_resident(machine, action).await,
        None => khor_node::subscriptions::on(root, machine, action).await,
    }
}
