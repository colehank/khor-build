//! Machine-local network preferences, owned by the existing node.
//!
//! Stored choices describe the next bind. Reading or changing them never
//! replaces the resident's current relay plan or live connections.
use crate::{
    AvatarStyle, NetworkPolicy, NetworkProfile, Node, chosen_relays, network_configuration,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Semaphore;
use ts_rs::TS;

static WORK: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);
static DOWNLOADS: Semaphore = Semaphore::const_new(1);
static DOWNLOAD_WAITING: Semaphore = Semaphore::const_new(8);

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RelayChoices {
    pub mine: Vec<String>,
    /// Which entries carry a local credential; the credential is never a reply.
    pub keyed: Vec<String>,
    /// Merged configuration for the next bind, as before this migration.
    pub in_use: Vec<String>,
    pub only_mine: bool,
    pub preferred: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RelayWant {
    pub url: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub qad: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkSettings {
    pub profile: NetworkProfile,
    pub source: Option<network_configuration::ProfileSource>,
    pub explicit: bool,
    pub invalid: bool,
    pub resident: bool,
    pub pending_restart: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Action {
    Settings,
    Status,
    Relays,
    Policy {
        policy: NetworkPolicy,
    },
    SetRelays {
        wants: Vec<RelayWant>,
        only_mine: bool,
    },
    Preferred {
        url: Option<String>,
    },
    Restyle {
        machine: String,
        colors: Option<Vec<String>>,
        variant: Option<String>,
        shape: Option<String>,
    },
    Import {
        input: String,
        key: Option<String>,
    },
    Refresh,
}
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Local relay tokens travel in this request, never in diagnostics.
        f.write_str(match self {
            Self::Settings => "NetworkSettings",
            Self::Status => "NetworkStatus",
            Self::Relays => "RelayChoices",
            Self::Policy { .. } => "NetworkPolicy",
            Self::SetRelays { .. } => "SetRelays",
            Self::Preferred { .. } => "PreferredRelay",
            Self::Restyle { .. } => "RestyleDevice",
            Self::Import { .. } => "ImportNetworkProfile",
            Self::Refresh => "RefreshNetworkProfile",
        })
    }
}
impl Action {
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Settings | Self::Relays | Self::Status)
    }
    pub fn deadline(&self) -> std::time::Duration {
        if matches!(self, Self::Import { .. } | Self::Refresh) {
            crate::ipc::DEADLINE_FAR
        } else {
            crate::ipc::DEADLINE_LOCAL
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Answer {
    Status {
        settings: NetworkSettings,
        configured_relays: Vec<String>,
    },
    Settings(NetworkSettings),
    Relays(RelayChoices),
    Changed,
    Styled(AvatarStyle),
}
impl Answer {
    pub fn into_settings(self) -> Result<NetworkSettings, String> {
        match self {
            Self::Settings(value) => Ok(value),
            _ => Err(unconfirmed("")),
        }
    }
    pub fn into_relays(self) -> Result<RelayChoices, String> {
        match self {
            Self::Relays(value) => Ok(value),
            _ => Err(unconfirmed("")),
        }
    }
    pub fn into_changed(self) -> Result<(), String> {
        match self {
            Self::Changed | Self::Styled(_) => Ok(()),
            _ => Err(unconfirmed("")),
        }
    }
}
fn unconfirmed(why: impl std::fmt::Display) -> String {
    khor_catalog::msg::network_edit_unconfirmed(why)
}

#[derive(Clone)]
enum Owner {
    Existing(Arc<Node>),
    Legacy(PathBuf),
}
impl Owner {
    fn root(&self) -> &Path {
        match self {
            Self::Existing(node) => node.root(),
            Self::Legacy(root) => root,
        }
    }
    fn with_node<T>(
        &self,
        foreground: bool,
        f: impl FnOnce(&Node) -> Result<T, String>,
    ) -> Result<T, String> {
        match self {
            Self::Existing(node) => f(node),
            Self::Legacy(root) => {
                // Preserve the original compatibility constructor and its admission.
                let node = if foreground {
                    Node::open_foreground(root.clone())?
                } else {
                    Node::open(root.clone())?
                };
                f(&node)
            }
        }
    }
}

async fn disk<T: Send + 'static>(
    owner: Owner,
    write: bool,
    f: impl FnOnce(&Owner) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let worker = match &owner {
        Owner::Existing(node) => crate::face_io::Owner::node(node.clone())?,
        Owner::Legacy(_) => crate::face_io::Owner::caller(),
    };
    let by = crate::deadline::current();
    let waiting = WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::network_edit_busy())?;
    let active = crate::deadline::wait(by, WORK.acquire())
        .await
        .map_err(|_| {
            if write {
                unconfirmed("")
            } else {
                khor_catalog::msg::storage_io_busy().to_owned()
            }
        })?
        .map_err(|e| e.to_string())?;
    drop(waiting);
    let receive = worker.spawn(by, move || {
        // Physical filesystem work, including an admitted legacy constructor,
        // keeps its node and seat after its caller stops waiting.
        let _active = active;
        f(&owner)
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| {
            if write {
                unconfirmed("")
            } else {
                khor_catalog::msg::storage_io_busy().to_owned()
            }
        })?
        .map_err(|e| if write { unconfirmed(e) } else { e.to_string() })?
}

fn urls(plan: &crate::RelayPlan) -> Vec<String> {
    let relays = plan.relays();
    let mut urls: Vec<_> = relays.iter().map(|r| r.url.clone()).collect();
    urls.extend(khor_net::endpoint::public_relay_urls(
        &relays,
        plan.resolved_policy().n0_relays,
        plan.policy.is_none(),
    ));
    urls
}
fn relays(root: &Path) -> RelayChoices {
    let plan = chosen_relays(root);
    RelayChoices {
        mine: plan.mine.iter().map(|r| r.url.clone()).collect(),
        keyed: plan
            .mine
            .iter()
            .filter(|r| r.token.is_some())
            .map(|r| r.url.clone())
            .collect(),
        in_use: urls(&plan),
        only_mine: plan.only_mine,
        preferred: plan.preferred.clone(),
    }
}
fn settings(node: &Node) -> Result<NetworkSettings, String> {
    let plan = chosen_relays(node.root());
    settings_from(node, &plan)
}
fn changed_settings(node: &Node) -> Result<Answer, String> {
    // Persistence has succeeded even if the subsequent endpoint observation
    // fails. Wake readers and report an unconfirmed reply rather than implying
    // that the write was refused before it happened.
    node.note_session_change();
    settings(node).map(Answer::Settings).map_err(unconfirmed)
}
fn settings_from(node: &Node, plan: &crate::RelayPlan) -> Result<NetworkSettings, String> {
    let active = node.resident_network_revision()?;
    Ok(NetworkSettings {
        profile: network_configuration::profile_of(
            &plan,
            crate::config::on(node.root(), "peer-hop"),
        ),
        source: plan.source.clone(),
        explicit: plan.policy.is_some(),
        invalid: plan.invalid,
        resident: active.is_some(),
        pending_restart: active.is_some_and(|r| r != plan.revision),
    })
}

pub async fn request(root: &Path, action: Action) -> Result<Answer, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        // Missing capability and oversized input are selected before sending.
        // A delivered write (including a too-large reply) can never be replayed.
        const ENVELOPE: usize = 256;
        if crate::proto::encode(&action)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            let is_read = action.is_read();
            let response =
                crate::link::face_network_on_resident(root, || crate::ipc::Op::FaceNetwork {
                    action: action.clone(),
                })
                .await
                .map_err(|why| if is_read { why } else { unconfirmed(why) })?;
            match response {
                Some(crate::ipc::Reply::FaceNetwork { answer }) => return Ok(answer),
                Some(crate::ipc::Reply::Refused { why }) => return Err(why),
                None => {}
                Some(crate::ipc::Reply::FaceReadTooLarge) if is_read => {}
                Some(_) => return Err(unconfirmed("")),
            }
        }
    }
    execute(Owner::Legacy(root.to_owned()), action).await
}
pub async fn resident(node: Arc<Node>, action: Action) -> Result<Answer, String> {
    let by = crate::deadline::earlier(
        node.resident_runtime
            .get()
            .map(|_| tokio::time::Instant::now() + action.deadline()),
    );
    match by {
        Some(by) => crate::deadline::scope(by, execute(Owner::Existing(node), action)).await,
        None => execute(Owner::Existing(node), action).await,
    }
}

async fn execute(owner: Owner, action: Action) -> Result<Answer, String> {
    match action {
        Action::Import { input, key }
            if !(input.trim().starts_with('{') && key.as_deref().is_none_or(str::is_empty)) =>
        {
            import_url(owner, Some((input, key))).await
        }
        Action::Refresh => import_url(owner, None).await,
        action => {
            let write = !action.is_read();
            disk(owner, write, move |owner| {
                owner.with_node(false, |node| {
                    let answer = match action {
                        Action::Settings => return settings(node).map(Answer::Settings),
                        Action::Status => {
                            let plan = chosen_relays(node.root());
                            return Ok(Answer::Status {
                                settings: settings_from(node, &plan)?,
                                configured_relays: urls(&plan),
                            });
                        }
                        Action::Relays => return Ok(Answer::Relays(relays(node.root()))),
                        Action::Policy { policy } => {
                            network_configuration::set_network_policy_at(node.root(), policy)?;
                            return changed_settings(node);
                        }
                        Action::SetRelays { wants, only_mine } => {
                            let entries: Vec<_> = wants
                                .into_iter()
                                .map(|r| crate::Relay {
                                    url: r.url,
                                    token: r.token,
                                    qad: r.qad,
                                    ..Default::default()
                                })
                                .collect();
                            network_configuration::set_relays_at(node.root(), &entries, only_mine)?;
                            Answer::Relays(relays(node.root()))
                        }
                        Action::Preferred { url } => {
                            let plan = chosen_relays(node.root());
                            network_configuration::set_preferred_relay_at(
                                node.root(),
                                url.as_deref(),
                                &urls(&plan),
                            )?;
                            Answer::Changed
                        }
                        Action::Restyle {
                            machine,
                            colors,
                            variant,
                            shape,
                        } => {
                            let id = if machine.is_empty() {
                                node.device_str()
                            } else {
                                &machine
                            };
                            Answer::Styled(node.restyle_device_from(
                                id,
                                colors.as_deref(),
                                variant.as_deref(),
                                shape.as_deref(),
                                crate::AvatarChangeOrigin::Gui,
                            )?)
                        }
                        Action::Import { input, .. } => {
                            let profile = network_configuration::decode(input.trim().as_bytes())?;
                            let before = chosen_relays(node.root());
                            network_configuration::store_profile_at(
                                node.root(),
                                before.revision,
                                profile,
                                None,
                            )?;
                            return changed_settings(node);
                        }
                        Action::Refresh => unreachable!(),
                    };
                    node.note_session_change();
                    Ok(answer)
                })
            })
            .await
        }
    }
}
async fn import_url(
    owner: Owner,
    request: Option<(String, Option<String>)>,
) -> Result<Answer, String> {
    import_from(owner, request, |url, key| async move {
        network_configuration::download_profile(url.trim(), key.as_deref()).await
    })
    .await
}
async fn import_from<F, Fut>(
    owner: Owner,
    request: Option<(String, Option<String>)>,
    fetch: F,
) -> Result<Answer, String>
where
    F: FnOnce(String, Option<String>) -> Fut + Send,
    Fut: std::future::Future<
            Output = Result<(NetworkProfile, Option<network_configuration::ProfileSource>), String>,
        > + Send,
{
    let waiting = DOWNLOAD_WAITING
        .try_acquire()
        .map_err(|_| khor_catalog::msg::network_edit_busy())?;
    let _download = DOWNLOADS.acquire().await.map_err(|e| e.to_string())?;
    drop(waiting);
    let (revision, url, key) = disk(owner.clone(), false, move |owner| {
        let old = chosen_relays(owner.root());
        let (url, key) = match request {
            Some((url, key)) => (url, key),
            None => {
                let source = old
                    .source
                    .ok_or_else(|| khor_catalog::msg::no_network_profile_source().to_owned())?;
                (source.url, Some(source.public_key))
            }
        };
        Ok((old.revision, url, key))
    })
    .await?;
    let (profile, source) = fetch(url, key).await?;
    disk(owner, true, move |owner| {
        owner.with_node(true, |node| {
            network_configuration::store_profile_at(node.root(), revision, profile, source)?;
            changed_settings(node)
        })
    })
    .await
}

#[cfg(test)]
#[path = "face_network_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_network_https_tests.rs"]
mod https_tests;
