//! Machine-local account edits; credentials never enter the device protocol.
use std::{fmt, path::Path, sync::Arc};

use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::{AccountKind, Node, Provider};

static EDITS: Semaphore = Semaphore::const_new(1);
static WAITING: Semaphore = Semaphore::const_new(8);
static LISTS: Semaphore = Semaphore::const_new(1);
static LIST_WAITING: Semaphore = Semaphore::const_new(8);
static METADATA: Semaphore = Semaphore::const_new(1);
static METADATA_WAITING: Semaphore = Semaphore::const_new(8);

#[derive(Clone, Serialize, Deserialize)]
pub enum AccountEdit {
    Register {
        name: String,
        provider: Provider,
        kind: AccountKind,
        base_url: Option<String>,
        key: String,
        budget: Option<f64>,
    },
    Remove {
        id: String,
    },
    Pin {
        id: String,
        on: bool,
    },
    Rename {
        id: String,
        name: String,
    },
    Update {
        id: String,
        name: String,
        base_url: Option<String>,
        key: Option<String>,
        budget: Option<f64>,
        unit: Option<String>,
    },
    /// CLI name resolution runs with the same owner and edit admission.
    /// Only a separately advertised owner accepts this tail-appended variant.
    RemoveNamed {
        which: String,
    },
}

// The enclosing IPC Op is Debug. Never let its diagnostics print a credential.
impl fmt::Debug for AccountEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Register { .. } => "RegisterAccount(..)",
            Self::Remove { .. } => "RemoveAccount(..)",
            Self::Pin { .. } => "PinAccount(..)",
            Self::Rename { .. } => "RenameAccount(..)",
            Self::Update { .. } => "UpdateAccount(..)",
            Self::RemoveNamed { .. } => "RemoveNamedAccount(..)",
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum AccountEdited {
    Registered(String),
    Changed,
}

impl AccountEdited {
    pub fn into_id(self) -> Result<String, String> {
        match self {
            Self::Registered(id) => Ok(id),
            _ => Err(khor_catalog::msg::account_edit_unconfirmed("")),
        }
    }

    pub fn into_changed(self) -> Result<(), String> {
        match self {
            Self::Changed => Ok(()),
            _ => Err(khor_catalog::msg::account_edit_unconfirmed("")),
        }
    }
}

impl AccountEdit {
    fn apply(&self, node: &Node) -> Result<AccountEdited, String> {
        match self {
            Self::Register {
                name,
                provider,
                kind,
                base_url,
                key,
                budget,
            } => {
                // Public IPC callers get the same validation as the GUI/CLI.
                let provider = Provider::parse(provider.word())
                    .ok_or_else(|| khor_catalog::msg::no_such_provider(provider.word()))?;
                let kind = AccountKind::parse(kind.word())
                    .ok_or_else(|| khor_catalog::msg::no_such_kind(kind.word()))?;
                return node
                    .register_account(name, provider, kind, base_url.as_deref(), key, *budget)
                    .map(|account| AccountEdited::Registered(account.id));
            }
            Self::Remove { id } => node.remove_account(id)?,
            Self::RemoveNamed { which } => {
                // Preserve the CLI's id-first rule and exact ambiguity errors.
                let all = node.accounts()?;
                let id = if all.iter().any(|a| &a.id == which) {
                    which.clone()
                } else {
                    let named: Vec<&crate::Account> =
                        all.iter().filter(|a| &a.name == which).collect();
                    match named.as_slice() {
                        [one] => one.id.clone(),
                        [] => return Err(khor_catalog::msg::no_such_account(which)),
                        _ => return Err(khor_catalog::cli::account_name_ambiguous(which)),
                    }
                };
                node.remove_account(&id)?;
            }
            Self::Pin { id, on } => node.pin_account(id, *on)?,
            Self::Rename { id, name } => node.rename_account(id, name)?,
            Self::Update {
                id,
                name,
                base_url,
                key,
                budget,
                unit,
            } => node.update_account(
                id,
                name,
                base_url.as_deref(),
                key.as_deref(),
                *budget,
                unit.as_deref(),
            )?,
        }
        Ok(AccountEdited::Changed)
    }
}

/// None means no request was sent; the CLI can retain its original constructor.
pub async fn on_resident(root: &Path, edit: &AccountEdit) -> Result<Option<AccountEdited>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        // Retain the existing legacy/oversized boundary before sending bytes.
        // A dispatched edit can never become a second standalone write.
        const ENVELOPE: usize = 256;
        if crate::proto::encode(&edit)?.len() <= crate::proto::MAX_FRAME - ENVELOPE {
            let operation = || crate::ipc::Op::FaceAccountEdit { edit: edit.clone() };
            let reply = match edit {
                AccountEdit::RemoveNamed { .. } => {
                    crate::link::face_cli_account_edit_on_resident(root, operation).await
                }
                _ => crate::link::face_account_edit_on_resident(root, operation).await,
            }
            .map_err(khor_catalog::msg::account_edit_unconfirmed)?;
            match reply {
                Some(crate::ipc::Reply::FaceAccountEdited { result }) => return Ok(Some(result)),
                Some(crate::ipc::Reply::Refused { why }) => return Err(why),
                Some(_) => return Err(khor_catalog::msg::account_edit_unconfirmed("")),
                None => {}
            }
        }
    }
    let _ = (root, edit);
    Ok(None)
}

pub fn legacy(node: &Node, edit: AccountEdit) -> Result<AccountEdited, String> {
    edit.apply(node)
}

pub async fn edit(root: &Path, edit: AccountEdit) -> Result<AccountEdited, String> {
    if let Some(result) = on_resident(root, &edit).await? {
        return Ok(result);
    }
    let root = root.to_path_buf();
    // Keep the legacy registration's cancellable foreground admission. Moving
    // its wait into a blocking job would admit a write after cancellation.
    let opened = if matches!(&edit, AccountEdit::Register { .. }) {
        Some(Node::open_foreground_async(root.clone()).await?)
    } else {
        None
    };
    tokio::task::spawn_blocking(move || {
        let node = match opened {
            Some(node) => node,
            None => Node::open(root)?,
        };
        edit.apply(&node)
    })
    .await
    .map_err(khor_catalog::msg::account_edit_unconfirmed)?
}

pub async fn resident(node: Arc<Node>, edit: AccountEdit) -> Result<AccountEdited, String> {
    let owner = crate::face_io::Owner::node(node.clone())?;
    let by = owner.deadline(crate::ipc::DEADLINE_LOCAL);
    blocking(owner, &EDITS, &WAITING, by, move || {
        let result = edit.apply(&node)?;
        node.note_session_change();
        Ok(result)
    })
    .await
}

/// Exactly the original CLI's six columns. No credential or provider fetch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountListing {
    pub id: String,
    pub name: String,
    pub provider: Provider,
    pub kind: AccountKind,
    pub home: String,
    pub base_url: Option<String>,
}

pub fn list_legacy(node: &Node) -> Result<Vec<AccountListing>, String> {
    {
        let _import = crate::subscriptions::IMPORT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _ = node.adopt_subscriptions();
    }
    let names: std::collections::HashMap<String, String> = node
        .devices()?
        .into_iter()
        .map(|d| (d.id.clone(), d.shown().to_owned()))
        .collect();
    Ok(node
        .accounts()?
        .into_iter()
        .map(|a| AccountListing {
            id: a.id,
            name: a.name,
            provider: a.provider,
            kind: a.kind,
            home: names.get(&a.home).cloned().unwrap_or(a.home),
            base_url: a.base_url,
        })
        .collect())
}

pub async fn list_on_resident(root: &Path) -> Result<Option<Vec<AccountListing>>, String> {
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    match crate::link::face_account_list_on_resident(root)
        .await
        .map_err(khor_catalog::msg::account_edit_unconfirmed)?
    {
        Some(crate::ipc::Reply::FaceAccountList { rows }) => return Ok(Some(rows)),
        Some(crate::ipc::Reply::Refused { why }) => return Err(why),
        Some(_) => return Err(khor_catalog::msg::account_edit_unconfirmed("")),
        None => {}
    }
    let _ = root;
    Ok(None)
}

pub async fn list_resident(node: Arc<Node>) -> Result<Vec<AccountListing>, String> {
    // Adoption can wait for the original credential reader; this is not a
    // five-second pure read. Standalone keeps its original unbounded path.
    let by = crate::deadline::earlier(Some(
        tokio::time::Instant::now() + crate::ipc::DEADLINE_SLOW,
    ));
    let owner = crate::face_io::Owner::node(node.clone())?;
    blocking(owner, &LISTS, &LIST_WAITING, by, move || list_legacy(&node)).await
}

pub(crate) async fn metadata<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let by = crate::deadline::earlier(Some(
        tokio::time::Instant::now() + crate::ipc::DEADLINE_LOCAL,
    ));
    blocking(
        crate::face_io::Owner::caller(),
        &METADATA,
        &METADATA_WAITING,
        by,
        read,
    )
    .await
}

async fn blocking<T: Send + 'static>(
    owner: crate::face_io::Owner,
    work: &'static Semaphore,
    waiting: &'static Semaphore,
    by: Option<tokio::time::Instant>,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let waiting = waiting
        .try_acquire()
        .map_err(|_| khor_catalog::msg::account_edit_busy())?;
    let permit = crate::deadline::wait(by, work.acquire())
        .await
        .map_err(|_| khor_catalog::msg::account_edit_unconfirmed(""))?
        .map_err(khor_catalog::msg::account_edit_unconfirmed)?;
    drop(waiting);
    let receive = owner.spawn(by, move || {
        // The queued job owns its closure (including any Node) and seat.
        // A cancelled/expired request cannot start late; started I/O finishes.
        let _permit = permit;
        let result = run();
        drop(_permit);
        result
    });
    crate::deadline::wait(by, receive)
        .await
        .map_err(|_| khor_catalog::msg::account_edit_unconfirmed(""))?
        .map_err(khor_catalog::msg::account_edit_unconfirmed)?
}

#[cfg(test)]
#[path = "face_accounts_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "face_accounts_cli_tests.rs"]
mod cli_tests;
