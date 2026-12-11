//! The app's startup owns Node creation. Commands borrow that ready owner.
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};

use khor_node::{Node, face_control, transfer::TransferKind};
use khor_node::{face_published::Request as PublishedRequest, ipc::Reply as PublishedReply};
use tokio::sync::watch;

#[cfg(all(test, target_os = "linux"))]
#[path = "attachment_managed_tests.rs"]
mod attachment_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "takeover_owner_tests.rs"]
mod takeover_tests;

#[derive(Clone)]
enum State {
    Starting,
    External,
    Owned {
        initial: Weak<Node>,
        owner: Option<khor_node::identity_lifecycle::Owner>,
    },
    Failed(String),
    Stopped,
}

/// A window's fixed root and foreground owner. Keeping this client alive
/// never keeps an ended Node alive. Requests retain their own Arc only.
#[derive(Clone)]
pub struct Client {
    root: PathBuf,
    state: watch::Receiver<State>,
    tabs_migration_probe: Arc<std::sync::atomic::AtomicBool>,
    attachment_runtime: Option<tokio::runtime::Handle>,
}

/// Held by the startup/serve task, independently of commands and their cancellation.
pub struct Startup {
    root: PathBuf,
    state: watch::Sender<State>,
}

impl Client {
    pub async fn reset_identity(&self, typed: &str) -> Result<(), String> {
        match self.node()? {
            Some(node) => node.reset_identity(typed).await,
            None => Self::require_resident(
                khor_node::identity_lifecycle::reset_on_resident(&self.root, typed).await?,
            ),
        }
    }
    pub async fn machine_installation(
        &self,
        machine: &str,
    ) -> Result<crate::updates::MachineInstallation, String> {
        let info = match self.node()? {
            Some(node) => khor_node::face_updates::installation(node, machine).await?,
            None => Self::require_resident(
                khor_node::face_updates::installation_on_resident(&self.root, machine).await?,
            )?,
        };
        Ok(crate::updates::installation_view(info))
    }

    pub async fn machine_update(
        &self,
        machine: &str,
        check_only: bool,
        channel: Option<crate::updates::UpdateChannel>,
    ) -> Result<crate::updates::MachineUpdateResult, String> {
        let request = crate::updates::machine_request(check_only, channel);
        let outcome = match self.node()? {
            Some(node) => khor_node::face_updates::upgrade(node, machine, request).await?,
            None => Self::require_resident(
                khor_node::face_updates::upgrade_on_resident(&self.root, machine, request).await?,
            )?,
        };
        Ok(crate::updates::machine_result(outcome))
    }

    pub async fn takeover(&self, id: &str) -> Result<(), String> {
        self.takeover_form(id, false).await
    }

    pub async fn takeover_term(&self, id: &str) -> Result<(), String> {
        self.takeover_form(id, true).await
    }

    async fn takeover_form(&self, id: &str, terminal: bool) -> Result<(), String> {
        let request = khor_node::face_takeover::Request {
            id: khor_node::SessionId(id.to_owned()),
            terminal,
        };
        match self.node()? {
            Some(node) => crate::takeover_owner::supplied(node, request).await,
            None => {
                let root = self.root.clone();
                tokio::task::spawn_blocking(move || {
                    khor_node::face_takeover::on_published(&root, request)
                })
                .await
                .map_err(|e| e.to_string())?
            }
        }
    }

    /// Use the face's existing transport runtime for long-lived external readers.
    /// No runtime or Node is created by this constructor.
    pub fn starting_with_transport(
        root: PathBuf,
        runtime: tokio::runtime::Handle,
    ) -> (Self, Startup) {
        let (mut client, startup) = Self::starting(root);
        client.attachment_runtime = Some(runtime);
        (client, startup)
    }

    pub(crate) fn attachment_runtime(&self) -> Option<tokio::runtime::Handle> {
        self.attachment_runtime.clone()
    }

    /// Sharing an already admitted live attachment precedes new-owner admission.
    pub async fn chat_open(&self, id: &str, lease: &str) -> Result<bool, String> {
        let (client, id, lease) = (self.clone(), id.to_owned(), lease.to_owned());
        tokio::task::spawn_blocking(move || crate::chat::chat_open_managed(&client, &id, &lease))
            .await
            .map_err(|error| error.to_string())?
    }

    pub async fn term_open(
        &self,
        id: &str,
        lease: &str,
        cols: u16,
        rows: u16,
        history: u32,
    ) -> Result<Option<crate::miss::Miss>, String> {
        let (client, id, lease) = (self.clone(), id.to_owned(), lease.to_owned());
        tokio::task::spawn_blocking(move || {
            crate::term::term_open_status_managed(&client, &id, &lease, cols, rows, history)
        })
        .await
        .map_err(|error| error.to_string())?
    }

    /// The native Windows HTTP worker already owns a streaming request body.
    /// Keep it streaming through the original staging and physical completion.
    pub fn chat_put_reader(
        &self,
        id: &str,
        lease: &str,
        name: &str,
        into: &str,
        mut reader: impl std::io::Read,
    ) -> Result<String, String> {
        let _ = crate::chat::file_target(&self.root, id, lease)?;
        let node = self.node()?;
        crate::chat::put_with(
            &self.root,
            id,
            lease,
            name,
            into.to_owned(),
            node.is_none(),
            &mut reader,
            |machine, paths, into, stage| match node {
                Some(node) => node
                    .submit_chat_files(machine, paths, into)?
                    .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?
                    .wait(),
                None => khor_node::face_chat_files::on_published(
                    &self.root,
                    khor_node::face_chat_files::Request {
                        machine,
                        into,
                        stage,
                    },
                    paths,
                ),
            },
        )
    }

    /// The root selected by app startup, including local staging before transfer.
    /// Reading it never discovers an endpoint or opens a second Node.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub async fn chat_put_paths(
        &self,
        id: &str,
        lease: &str,
        paths: Vec<String>,
        into: &str,
    ) -> Result<Vec<String>, String> {
        let _ = crate::chat::file_target(&self.root, id, lease)?;
        let node = self.node()?;
        let (root, id, lease, into) = (
            self.root.clone(),
            id.to_owned(),
            lease.to_owned(),
            into.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let published = root.clone();
            crate::chat::put_paths_with(
                &root,
                &id,
                &lease,
                paths,
                into,
                node.is_none(),
                move |machine, paths, into, stage| match node {
                    Some(node) => node
                        .submit_chat_files(machine, paths, into)?
                        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?
                        .wait(),
                    None => khor_node::face_chat_files::on_published(
                        &published,
                        khor_node::face_chat_files::Request {
                            machine,
                            into,
                            stage,
                        },
                        paths,
                    ),
                },
            )
        })
        .await
        .map_err(|error| error.to_string())?
    }

    pub async fn chat_put(
        &self,
        id: &str,
        lease: &str,
        name: &str,
        into: &str,
        bytes: Vec<u8>,
    ) -> Result<String, String> {
        let _ = crate::chat::file_target(&self.root, id, lease)?;
        let node = self.node()?;
        let (root, id, lease, name, into) = (
            self.root.clone(),
            id.to_owned(),
            lease.to_owned(),
            name.to_owned(),
            into.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let published = root.clone();
            crate::chat::put_with(
                &root,
                &id,
                &lease,
                &name,
                into,
                node.is_none(),
                &mut bytes.as_slice(),
                move |machine, paths, into, stage| match node {
                    Some(node) => node
                        .submit_chat_files(machine, paths, into)?
                        .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned())?
                        .wait(),
                    None => khor_node::face_chat_files::on_published(
                        &published,
                        khor_node::face_chat_files::Request {
                            machine,
                            into,
                            stage,
                        },
                        paths,
                    ),
                },
            )
        })
        .await
        .map_err(|error| error.to_string())?
    }

    pub fn starting(root: PathBuf) -> (Self, Startup) {
        let (sender, state) = watch::channel(State::Starting);
        (
            Self {
                root: root.clone(),
                state,
                tabs_migration_probe: Arc::default(),
                attachment_runtime: None,
            },
            Startup {
                root,
                state: sender,
            },
        )
    }

    /// Owned foreground commands never construct a fallback or replay after
    /// their owner ends. External mode carries no in-process Node handle.
    /// Startup refusal is immediate and creates no waiting requests.
    pub fn node(&self) -> Result<Option<Arc<Node>>, String> {
        match &*self.state.borrow() {
            State::Starting if self.state.has_changed().is_ok() => {
                Err(khor_catalog::msg::app_node_starting().into())
            }
            State::External => Ok(None),
            State::Owned { initial, owner } if self.state.has_changed().is_ok() => match owner {
                Some(owner) => owner.node().map(Some),
                None => initial
                    .upgrade()
                    .map(Some)
                    .ok_or_else(|| khor_catalog::msg::app_node_stopped().into()),
            },
            State::Failed(why) => Err(why.clone()),
            _ => Err(khor_catalog::msg::app_node_stopped().into()),
        }
    }

    /// A window in external mode may only submit to its published owner.
    fn require_resident<T>(reply: Option<T>) -> Result<T, String> {
        reply.ok_or_else(|| khor_catalog::msg::app_node_stopped().into())
    }

    async fn published(&self, request: PublishedRequest) -> Result<PublishedReply, String> {
        Box::pin(khor_node::face_published::call(&self.root, request)).await
    }

    fn wrong_published_reply() -> String {
        khor_catalog::msg::serve_non_answer("foreground owner reply")
    }

    async fn published_trust(
        &self,
        action: khor_node::face_trust::Action,
    ) -> Result<khor_node::face_trust::Answer, String> {
        let read = action.is_read();
        match self
            .published(PublishedRequest::Trust { action })
            .await
            .map_err(|why| {
                if read {
                    why
                } else {
                    khor_node::face_trust::unconfirmed(why)
                }
            })? {
            PublishedReply::FaceTrust { answer } => Ok(answer),
            PublishedReply::Refused { why } => Err(why),
            _ => Err(khor_node::face_trust::unconfirmed("")),
        }
    }

    // This automatic, best-effort migration must not gate the local tab cache
    // on startup or on an unreachable resident. Its actual writes belong to
    // the selected Node; the old explicit-root functions retain their path.
    fn begin_tabs_migration(&self) {
        match self.node() {
            Ok(Some(node)) => {
                let _ = khor_node::face_edits::start_place_pin_migration(node);
            }
            Ok(None) => {
                use std::sync::atomic::{AtomicBool, Ordering};
                if self.tabs_migration_probe.swap(true, Ordering::AcqRel) {
                    return;
                }
                struct Probe(Arc<AtomicBool>);
                impl Drop for Probe {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let probe = Probe(self.tabs_migration_probe.clone());
                let root = self.root.clone();
                tokio::spawn(async move {
                    let _probe = probe;
                    let _ = khor_node::face_edits::migrate_place_pins_on_resident(&root).await;
                });
            }
            Err(_) => {}
        }
    }

    pub async fn tabs_list(&self, kind: &str) -> Result<crate::tabs::TabsOpen, String> {
        self.begin_tabs_migration();
        let kind = kind.to_owned();
        crate::tabs::local_io(self.root.clone(), move |root| {
            Ok(crate::tabs::local_list(root, &kind))
        })
        .await
    }

    pub async fn tabs_open(
        &self,
        kind: String,
        device: String,
        url: String,
        session: String,
        after: String,
        view: Option<String>,
        request: Option<String>,
    ) -> Result<String, String> {
        crate::tabs::local_io(self.root.clone(), move |root| {
            crate::tabs::open(
                root,
                &kind,
                &device,
                &url,
                &session,
                &after,
                view.as_deref(),
                request.as_deref(),
            )
        })
        .await
    }

    async fn tabs_edit(
        &self,
        kind: &str,
        edit: impl FnOnce(&std::path::Path, &str) -> Result<(), String> + Send + 'static,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.begin_tabs_migration();
        let kind = kind.to_owned();
        crate::tabs::local_io(self.root.clone(), move |root| {
            edit(root, &kind)?;
            Ok(crate::tabs::local_list(root, &kind))
        })
        .await
    }

    pub async fn tabs_go(
        &self,
        kind: &str,
        id: String,
        device: String,
        url: String,
        title: String,
        view: Option<String>,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            khor_node::tabs::go_with_view(root, kind, &id, &device, &url, &title, view.as_deref())
        })
        .await
    }
    pub async fn tabs_focus(
        &self,
        kind: &str,
        id: String,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            khor_node::tabs::focus(root, kind, &id)
        })
        .await
    }
    pub async fn tabs_close(
        &self,
        kind: &str,
        id: String,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            khor_node::tabs::close(root, kind, &id)
        })
        .await
    }
    pub async fn tabs_pin(
        &self,
        kind: &str,
        id: String,
        on: bool,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            khor_node::tabs::pin(root, kind, &id, on)
        })
        .await
    }
    pub async fn tabs_reorder(
        &self,
        kind: &str,
        session: String,
        ids: Vec<String>,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            khor_node::tabs::reorder(root, kind, &session, &ids)
        })
        .await
    }
    pub async fn tabs_save(
        &self,
        kind: &str,
        open: crate::tabs::TabsOpen,
    ) -> Result<crate::tabs::TabsOpen, String> {
        self.tabs_edit(kind, move |root, kind| {
            crate::tabs::save_rows(root, kind, &open)
        })
        .await
    }

    pub async fn console_complete(
        &self,
        line: &str,
        caret: usize,
    ) -> Result<crate::console_complete::Completion, String> {
        Box::pin(crate::console_complete::complete_resolving(
            &self.root,
            line,
            caret,
            false,
            || self.node(),
        ))
        .await
    }

    pub async fn console_run(
        &self,
        line: &str,
        token: &str,
        input: Option<&str>,
        board: &str,
    ) -> Result<String, String> {
        let node = self.node()?;
        Box::pin(crate::console::submit_in(
            &self.root,
            node.as_ref(),
            line,
            token,
            input,
            board,
            false,
        ))
        .await
    }

    pub async fn borrow_web(&self, machine: &str) -> Result<crate::web::WebBorrow, String> {
        match self.node()? {
            Some(node) => crate::web::borrow_web_in(&self.root, Some(&node), machine).await,
            None => {
                let owner = khor_node::WebBorrowClient::published(&self.root)
                    .await?
                    .ok_or_else(|| khor_catalog::msg::borrow_needs_serve().to_owned())?;
                crate::web::borrow_with(owner, machine).await
            }
        }
    }

    pub async fn drop_web_borrow(&self, session: &str) -> Result<(), String> {
        match self.node()? {
            Some(node) => crate::web::drop_web_borrow_in(&self.root, Some(&node), session).await,
            None => match khor_node::WebBorrowClient::published(&self.root).await? {
                Some(owner) => owner.close(session).await,
                // No serve means no hosted proxy. Keep the original idempotent
                // close without constructing an identity in the foreground.
                None => Ok(()),
            },
        }
    }

    pub async fn history(
        &self,
        machine: &str,
        text: &str,
        dir: &str,
        failed: bool,
    ) -> Result<Vec<crate::term::HistoryRow>, String> {
        match self.node()? {
            Some(node) => {
                crate::term::history_in(&self.root, Some(&node), machine, text, dir, failed).await
            }
            None => {
                let ask = khor_node::commands::HistoryAsk {
                    text: text.to_owned(),
                    dir: dir.to_owned(),
                    failed,
                };
                let hits = khor_node::NodeClient::new(&self.root)
                    .history_on_resident(machine, &ask)
                    .await?;
                Self::require_resident(hits).map(crate::term::history_rows)
            }
        }
    }

    pub async fn git_status(
        &self,
        machine: &str,
        dir: &str,
    ) -> Result<crate::git::GitStatus, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::status_with(owner, machine, dir).await
    }

    pub async fn git_diff(&self, machine: &str, path: &str) -> Result<crate::git::GitDiff, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::diff_with(owner, machine, path).await
    }

    pub async fn git_log(&self, machine: &str, path: &str) -> Result<crate::git::GitLog, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::log_with(owner, machine, path).await
    }

    pub async fn git_branches(
        &self,
        machine: &str,
        dir: &str,
    ) -> Result<crate::git::GitBranches, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::branches_with(owner, machine, dir).await
    }

    pub async fn git_explore(
        &self,
        machine: &str,
        dir: &str,
        query: crate::git::GitExploreQuery,
    ) -> Result<crate::git::GitExploreResult, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::explore_with(owner, machine, dir, query).await
    }

    pub async fn git_history(
        &self,
        machine: &str,
        dir: &str,
        cursor: Option<&str>,
        limit: u32,
        reference: Option<&str>,
        snapshot: Option<&str>,
    ) -> Result<crate::git::GitHistoryPage, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::history_with(owner, machine, dir, cursor, limit, reference, snapshot).await
    }

    pub async fn git_blame(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<crate::git::GitBlame, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::blame_with(owner, machine, path).await
    }

    pub async fn git_show(
        &self,
        machine: &str,
        path: &str,
        rev: &str,
    ) -> Result<crate::git::GitShow, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::show_with(owner, machine, path, rev).await
    }

    pub async fn checkout(&self, machine: &str, dir: &str) -> Result<bool, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::checkout_with(owner, machine, dir).await
    }

    pub async fn git_commit(
        &self,
        machine: &str,
        dir: &str,
        rev: &str,
    ) -> Result<crate::git::GitCommitShow, String> {
        let node = self.node()?;
        let owner = crate::git::foreground(&self.root, node.as_deref()).await?;
        crate::git::commit_show_with(owner, machine, dir, rev).await
    }

    pub async fn code_here(&self, machine: &str) -> Result<crate::code::Editor, String> {
        let node = self.node()?;
        let owner = crate::code::foreground(&self.root, node.as_deref()).await?;
        crate::code::here_with(owner, machine).await
    }

    pub async fn code_open(&self, machine: &str, dir: &str) -> Result<crate::code::CodeAt, String> {
        let node = self.node()?;
        let owner = crate::code::foreground(&self.root, node.as_deref()).await?;
        crate::code::open_with(owner, machine, dir).await
    }

    pub async fn code_stop(&self, machine: &str) -> Result<(), String> {
        let node = self.node()?;
        let owner = crate::code::foreground(&self.root, node.as_deref()).await?;
        owner.stop(machine).await
    }

    pub async fn ended(&self, id: &str) -> Result<Option<crate::term::EndedPage>, String> {
        match self.node()? {
            Some(node) => crate::term::ended_in(&self.root, Some(&node), id).await,
            None => crate::term::ended_published(&self.root, id).await,
        }
    }

    pub async fn session_content(
        &self,
        id: &str,
        locator: &str,
    ) -> Result<crate::chat::SessionContent, String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::session_content_in(content, id, locator).await
    }

    pub async fn history_begin(&self, id: &str, binding: &str) -> Result<String, String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::history_begin_in(content, id, binding).await
    }

    pub async fn history_cancel(
        &self,
        id: &str,
        binding: &str,
        request_key: &str,
    ) -> Result<(), String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::history_cancel_in(content, id, binding, request_key).await
    }

    pub async fn history_seek(
        &self,
        id: &str,
        binding: &str,
        cursor: &str,
        fraction: f64,
        request_key: &str,
    ) -> Result<String, String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::history_seek_in(content, id, binding, cursor, fraction, request_key).await
    }

    pub async fn history_record(
        &self,
        id: &str,
        binding: &str,
        cursor: &str,
        from: u64,
        request_key: &str,
    ) -> Result<crate::chat::HistoryRecordChunk, String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::history_record_in(content, id, binding, cursor, from, request_key).await
    }

    pub async fn history_page(
        &self,
        id: &str,
        binding: &str,
        cursor: Option<&str>,
        newer: bool,
        request_key: &str,
    ) -> Result<crate::chat::HistoryPage, String> {
        let node = self.node()?;
        let content = khor_node::session_content::remote::Client::new(&self.root, node.as_deref());
        crate::chat::history_page_in(content, id, binding, cursor, newer, request_key).await
    }

    pub async fn history_projection(
        &self,
        id: &str,
        binding: &str,
        request_key: &str,
        cursor: &str,
        start: u64,
        end: u64,
        scaffold: Option<String>,
    ) -> Result<crate::chat::HistoryProjection, String> {
        let node = self.node()?;
        let reply = crate::chat::history_projection(
            &self.root,
            id,
            binding,
            request_key,
            cursor,
            start,
            end,
            scaffold,
        )
        .await;
        drop(node);
        reply
    }

    pub async fn ls(
        &self,
        machine: &str,
        path: &str,
        timing: Option<khor_node::directory_timing::UiTiming>,
    ) -> Result<crate::files::DirListing, String> {
        // Refuse Starting/Stopped before the diagnostic writer or read starts.
        let node = self.node()?;
        let read = async {
            if let Some(node) = node.as_deref() {
                return crate::files::ls_in(&self.root, Some(node), machine, path).await;
            }
            let listing = khor_node::NodeClient::new(&self.root)
                .list_on_resident(machine, path)
                .await?;
            Self::require_resident(listing).map(crate::files::directory_listing)
        };
        Box::pin(khor_node::directory_timing::record(
            &self.root, timing, read,
        ))
        .await
    }

    async fn file_owner<'a>(
        &'a self,
        node: Option<&'a Node>,
    ) -> Result<khor_node::FileClient<'a>, String> {
        match node {
            Some(node) => khor_node::FileClient::open_with_node(&self.root, Some(node)).await,
            None => Ok(khor_node::FileClient::published(&self.root)),
        }
    }

    pub async fn stat_text(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<crate::files::FileStat, String> {
        let node = self.node()?;
        let files = self.file_owner(node.as_deref()).await?;
        Box::pin(crate::files::stat_text_with(&files, machine, path)).await
    }

    pub async fn read_text(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<crate::files::FileText, String> {
        let node = self.node()?;
        let files = self.file_owner(node.as_deref()).await?;
        Box::pin(crate::files::read_text_with(&files, machine, path)).await
    }

    pub async fn preview(
        &self,
        machine: &str,
        path: &str,
        office_bytes: bool,
    ) -> Result<crate::files::Preview, String> {
        let node = self.node()?;
        let files = self.file_owner(node.as_deref()).await?;
        Box::pin(crate::files::preview_with(
            &files,
            machine,
            path,
            office_bytes,
        ))
        .await
    }

    pub async fn file_resource_open(
        &self,
        machine: &str,
        path: &str,
        html: Option<String>,
    ) -> Result<crate::resource_preview::ResourcePreview, String> {
        let node = self.node()?;
        Box::pin(crate::resource_preview::open_foreground(
            &self.root,
            node.as_ref(),
            machine,
            path,
            html,
        ))
        .await
    }

    pub async fn dirs_begin(
        &self,
        machine: &str,
        scopes: Vec<crate::files::DirWatchScope>,
    ) -> Result<crate::files::DirWatchOpened, String> {
        let node = self.node()?;
        let scopes = crate::files::directory_watch_scopes(scopes);
        let opened = match node {
            Some(node) => Box::pin(node.dirs_begin_resident(machine, scopes)).await?,
            None => {
                khor_node::NodeClient::new(&self.root)
                    .dirs_begin(machine, scopes)
                    .await?
            }
        };
        Ok(crate::files::directory_watch_opened(opened))
    }

    pub async fn dirs_wait(
        &self,
        machine_id: &str,
        id: &str,
        cursor: Option<&str>,
        wait_ms: u32,
    ) -> Result<crate::files::DirWatchBatch, String> {
        let batch = match self.node()? {
            Some(node) => {
                Box::pin(node.dirs_wait_resident(machine_id, id, cursor, wait_ms)).await?
            }
            None => {
                khor_node::NodeClient::new(&self.root)
                    .dirs_wait(machine_id, id, cursor, wait_ms)
                    .await?
            }
        };
        Ok(batch.into())
    }

    pub async fn dirs_leave(&self, machine_id: &str, id: &str) -> Result<(), String> {
        match self.node()? {
            Some(node) => Box::pin(node.dirs_leave_resident(machine_id, id)).await,
            None => {
                khor_node::NodeClient::new(&self.root)
                    .dirs_leave(machine_id, id)
                    .await
            }
        }
    }

    pub async fn edit_directory(
        &self,
        machine: &str,
        edit: khor_node::DirectoryEdit<'_>,
    ) -> Result<(), String> {
        let node = self.node()?;
        let files = self.file_owner(node.as_deref()).await?;
        Box::pin(files.edit_directory(machine, edit)).await
    }

    pub async fn search(
        &self,
        machine: &str,
        dir: &str,
        query: &str,
    ) -> Result<crate::files::Found, String> {
        match self.node()? {
            Some(node) => {
                Box::pin(crate::files::search_in(
                    &self.root,
                    Some(&node),
                    machine,
                    dir,
                    query,
                ))
                .await
            }
            None => Self::require_resident(
                khor_node::NodeClient::new(&self.root)
                    .search_on_resident(machine, dir, query)
                    .await?,
            )
            .map(crate::files::search_found),
        }
    }

    pub async fn launch(&self, machine: &str, target: &str) -> Result<(), String> {
        match self.node()? {
            Some(node) => {
                Box::pin(crate::files::launch_in(
                    &self.root,
                    Some(&node),
                    machine,
                    target,
                ))
                .await
            }
            None => Self::require_resident(
                khor_node::NodeClient::new(&self.root)
                    .launch_on_resident(machine, target)
                    .await?,
            ),
        }
    }

    pub async fn touched(&self, machine: &str, path: &str) -> Result<i64, String> {
        match self.node()? {
            Some(node) => Box::pin(node.touched_resident(machine, path)).await,
            None => Self::require_resident(
                khor_node::NodeClient::new(&self.root)
                    .touched_on_resident(machine, path)
                    .await?,
            ),
        }
    }

    pub async fn quota_board(&self) -> Result<Vec<crate::AccountRing>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::face_quota::resident(node).await
            }
            None => Self::require_resident(khor_node::face_quota::on_resident(&self.root).await?),
        }
    }
    async fn agent_registry(
        &self,
        request: khor_node::face_agent_registry::Request,
    ) -> Result<khor_node::face_agent_registry::Reply, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::face_agent_registry::resident(node, request).await
            }
            None => Self::require_resident(
                khor_node::face_agent_registry::on_resident(&self.root, request).await?,
            ),
        }
    }

    pub async fn register_known_agent(&self, id: &str) -> Result<(), String> {
        self.agent_registry(khor_node::face_agent_registry::Request::RegisterKnown {
            id: id.into(),
        })
        .await?
        .registered()
    }

    pub async fn agent_seen(&self, name: &str) -> Result<crate::agents::AgentSaid, String> {
        Ok(self
            .agent_registry(khor_node::face_agent_registry::Request::Seen { name: name.into() })
            .await?
            .seen()?
            .into())
    }

    pub async fn agent_ask(&self, name: &str) -> Result<crate::agents::AgentSaid, String> {
        let answer = self
            .agent_registry(khor_node::face_agent_registry::Request::Ask { name: name.into() })
            .await?
            .asked()?;
        Ok(Some(answer).into())
    }

    pub async fn resume_session(&self, agent: &str, session: &str) -> Result<String, String> {
        Ok(self
            .agent_registry(khor_node::face_agent_registry::Request::Resume {
                agent: agent.into(),
                session: session.into(),
            })
            .await?
            .resumed()?
            .0)
    }

    pub async fn subscription_candidates(
        &self,
        machine: &str,
    ) -> Result<Vec<crate::subscriptions::SubscriptionCandidate>, String> {
        let action = khor_node::subscriptions::Action::Discover;
        let answer = match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.subscriptions_resident(machine, action).await?
            }
            None => Self::require_resident(
                khor_node::subscriptions::on_resident(&self.root, machine, action).await?,
            )?,
        };
        crate::subscriptions::candidates(answer)
    }

    pub async fn import_subscription(
        &self,
        machine: &str,
        provider: &str,
    ) -> Result<String, String> {
        let action = khor_node::subscriptions::Action::Import {
            provider: provider.into(),
        };
        let answer = match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.subscriptions_resident(machine, action).await?
            }
            None => Self::require_resident(
                khor_node::subscriptions::on_resident(&self.root, machine, action).await?,
            )?,
        };
        crate::subscriptions::imported(answer)
    }

    pub async fn agent_recognition(
        &self,
        machine: &str,
        action: &str,
        agent: Option<&str>,
    ) -> Result<Vec<crate::RecognitionEntry>, String> {
        let action = crate::recognition_action(action, agent)?;
        let report = match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.recognition_resident(machine, action).await?
            }
            None => Self::require_resident(
                khor_node::recognition::on_resident(&self.root, machine, action).await?,
            )?,
        };
        Ok(crate::recognition_rows(report))
    }

    pub async fn open_session(
        &self,
        dir: &str,
        title: &str,
        form: &str,
        agent: &str,
        machine: &str,
        token: Option<&str>,
    ) -> Result<String, String> {
        let start = face_control::AgentStart {
            dir: dir.into(),
            title: title.into(),
            form: form.into(),
            agent: agent.into(),
        };
        let session = match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.open_agent_resident(machine, start, token).await?
            }
            None => Self::require_resident(
                face_control::open_agent_on_resident(&self.root, machine, &start, token).await?,
            )?,
        };
        Ok(session.0)
    }

    pub async fn close_session(&self, id: &str) -> Result<(), String> {
        let id = khor_core::SessionId(id.to_owned());
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.close_session_resident(id).await
            }
            None => Self::require_resident(
                khor_node::face_control::close_on_resident(&self.root, &id).await?,
            ),
        }
    }

    pub async fn session_recovery(
        &self,
        home: &str,
        id: &str,
    ) -> Result<crate::agents::SessionRecovery, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::agents::session_recovery_with(&node, home, id).await
            }
            None => {
                let wanted = khor_core::SessionId(id.to_owned());
                let offer = Self::require_resident(
                    khor_node::NodeClient::new(&self.root)
                        .session_recovery_on_resident(home, &wanted)
                        .await?,
                )?;
                if offer.id != wanted || offer.home.hex() != home {
                    return Err("recovery offer changed its session or execution home".to_owned());
                }
                Ok(offer.into())
            }
        }
    }

    pub async fn recover_session(
        &self,
        home: &str,
        id: &str,
        expected: Option<&str>,
        token: crate::agents::RecoveryToken,
    ) -> Result<crate::agents::RecoveryResult, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::agents::recover_session_with(&node, home, id, expected, token).await
            }
            None => Self::require_resident(
                khor_node::NodeClient::new(&self.root)
                    .recover_session_on_resident(
                        home,
                        &khor_core::SessionId(id.to_owned()),
                        expected,
                        token,
                    )
                    .await?,
            ),
        }
    }

    pub async fn new_shell_run(
        &self,
        home: &str,
        id: &str,
        expected: Option<&str>,
        token: crate::agents::RecoveryToken,
        cwd: Option<&str>,
    ) -> Result<crate::agents::ShellRunResult, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::agents::new_shell_run_with(&node, home, id, expected, token, cwd).await
            }
            None => Self::require_resident(
                khor_node::NodeClient::new(&self.root)
                    .new_shell_run_on_resident(
                        home,
                        &khor_core::SessionId(id.to_owned()),
                        expected,
                        token,
                        cwd,
                    )
                    .await?,
            ),
        }
    }

    pub async fn session_import(
        &self,
        home: &str,
        action: crate::import::SessionImportAction,
    ) -> Result<crate::import::SessionImportReply, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                node.session_import_on(home, action).await
            }
            None => khor_node::NodeClient::new(&self.root)
                .session_import_on_resident(home, action)
                .await?
                .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned()),
        }
    }

    pub async fn import_candidates(&self) -> Result<Vec<crate::import::CandidateRow>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::face_import::resident_candidates(node).await
            }
            None => Self::require_resident(
                khor_node::face_import::candidates_on_resident(&self.root).await?,
            ),
        }
    }
    pub async fn import_sessions(&self, ids: Vec<String>) -> Result<Vec<String>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::face_import::resident_import(node, ids).await
            }
            None => Self::require_resident(
                khor_node::face_import::import_on_resident(&self.root, &ids).await?,
            ),
        }
    }
    pub async fn journal_report(&self, minutes: u64) -> Result<String, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::face_journal_report::resident(node, minutes).await
            }
            None => Self::require_resident(
                khor_node::face_journal_report::on_resident(&self.root, minutes).await?,
            ),
        }
    }
    pub async fn machine_log(&self, id: &str) -> Result<crate::MachineLog, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::machine_log_in(&self.root, Some(&node), id).await
            }
            None => Self::require_resident(
                khor_node::face_machine_log::on_resident(&self.root, id).await?,
            ),
        }
    }
    pub async fn doctor(&self) -> Result<Vec<crate::DoctorRow>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::doctor_with(&self.root, Some(&node)).await
            }
            None => Self::require_resident(khor_node::face_doctor::on_resident(&self.root).await?)
                .map(crate::doctor_rows),
        }
    }
    pub async fn doctor_fix(&self, key: &str) -> Result<String, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::doctor_fix_with(&self.root, Some(&node), key).await
            }
            None => Self::require_resident(
                khor_node::face_doctor::fix_on_resident(&self.root, key).await?,
            ),
        }
    }

    pub async fn load(
        &self,
        machine: &str,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    ) -> Result<khor_core::Load, String> {
        match self.node()? {
            Some(node) => khor_node::face_live::load(node, machine.to_owned(), top, by, desc).await,
            None => {
                match self
                    .published(PublishedRequest::Load {
                        machine: machine.into(),
                        top,
                        by,
                        desc,
                    })
                    .await?
                {
                    PublishedReply::Load { load } => Ok(load),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }
    pub async fn road_share(&self) -> Result<crate::RoadShare, String> {
        match self.node()? {
            Some(node) => crate::road_share_with(&self.root, Some(node)).await,
            None => crate::road_share_resident(&self.root).await,
        }
    }
    pub async fn connections(&self) -> Result<crate::Connections, String> {
        match self.node()? {
            Some(node) => crate::connections_with(&self.root, Some(node)).await,
            None => {
                let client = khor_node::NodeClient::new(&self.root);
                let view = match client.connections().await {
                    Ok(view) => view,
                    Err(why) => {
                        return Ok(crate::connections_unread(
                            why,
                            client.configured_preferred_relay().await?,
                        ));
                    }
                };
                // Names remain best-effort. An old owner or a failed read may
                // leave the original short-id labels, never a new Node.
                let names = self
                    .devices()
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .map(|device| (device.id, device.shown))
                    .collect();
                Ok(crate::connections_view(view, names))
            }
        }
    }
    pub async fn reach_probe(
        &self,
        host: String,
        port: Option<u16>,
    ) -> Result<crate::ReachReport, String> {
        match self.node()? {
            Some(node) => crate::reach_probe_with(&self.root, Some(node), host, port).await,
            None => match self
                .published(PublishedRequest::Reach {
                    host,
                    port: khor_node::reach::port_or_ssh(port),
                    names: khor_node::face_reach::NamesAt::BeforeBestEffort,
                })
                .await?
            {
                PublishedReply::FaceReachProbe { view } => Ok(crate::reach_report(view)),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }
    pub async fn face_here(&self, visible: bool) -> Result<(), String> {
        crate::face_here_with(&self.root, self.node()?, visible).await
    }
    pub async fn visit(&self, machine: &str) -> Result<(), String> {
        crate::visit_with(&self.root, self.node()?, machine).await
    }
    pub async fn rejoin_now(&self, machine: &str) -> Result<(), String> {
        crate::rejoin_now_with(&self.root, self.node()?, machine).await
    }

    pub async fn session_drafts(&self) -> Result<Vec<crate::DraftRevision>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::session_drafts::resident_list(&node).await
            }
            None => match self.published(PublishedRequest::Drafts).await? {
                PublishedReply::FaceSessionDrafts { revisions } => Ok(revisions),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }
    pub async fn edit_session_draft(
        &self,
        revision: crate::DraftRevision,
        parents: Vec<String>,
    ) -> Result<Vec<crate::DraftRevision>, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                khor_node::session_drafts::resident_edit(&node, revision, parents).await
            }
            None => {
                match self
                    .published(PublishedRequest::DraftEdit { revision, parents })
                    .await
                    .map_err(khor_catalog::msg::session_edit_unconfirmed)?
                {
                    PublishedReply::FaceSessionDrafts { revisions } => Ok(revisions),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(khor_catalog::msg::session_edit_unconfirmed(
                        "unexpected foreground reply",
                    )),
                }
            }
        }
    }
    pub async fn invite(&self) -> Result<crate::Ticket, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::invite_with(&self.root, Some(&node)).await
            }
            None => match self
                .published_trust(khor_node::face_trust::Action::Invite)
                .await?
            {
                khor_node::face_trust::Answer::Invitation { ticket } => Ok(crate::Ticket {
                    qr: crate::qr::encode(&ticket),
                    token: ticket,
                    minutes: khor_node::link::invite_window_minutes(),
                }),
                _ => Err(khor_node::face_trust::unconfirmed("")),
            },
        }
    }
    pub async fn waiting(&self) -> Result<crate::Waiting, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::waiting_with(&self.root, Some(&node)).await
            }
            None => match self
                .published_trust(khor_node::face_trust::Action::Waiting)
                .await?
            {
                khor_node::face_trust::Answer::Waiting { holds, rows } => Ok(crate::Waiting {
                    holds,
                    rows: rows
                        .into_iter()
                        .map(|row| crate::PendingRow {
                            id: row.id,
                            name: row.name,
                            kind: row.kind,
                        })
                        .collect(),
                }),
                _ => Err(khor_node::face_trust::unconfirmed("")),
            },
        }
    }
    pub async fn approve(&self, machine: &str) -> Result<crate::Waiting, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::approve_with(&self.root, Some(&node), machine).await
            }
            None => {
                let answer = self
                    .published_trust(khor_node::face_trust::Action::Approve {
                        machine: machine.into(),
                    })
                    .await?;
                if !matches!(answer, khor_node::face_trust::Answer::Approved { .. }) {
                    return Err(khor_node::face_trust::unconfirmed(""));
                }
                // Approval is already persisted. A later view error is unconfirmed, not
                // a pre-signing refusal or permission to repeat the approval.
                self.waiting()
                    .await
                    .map_err(khor_node::face_trust::unconfirmed)
            }
        }
    }
    pub async fn root_words(&self) -> Result<String, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::root_words_with(&self.root, Some(&node)).await
            }
            None => match self
                .published_trust(khor_node::face_trust::Action::RootWords { confirmation: None })
                .await?
            {
                khor_node::face_trust::Answer::Words { words } => Ok(words),
                _ => Err(khor_node::face_trust::unconfirmed("")),
            },
        }
    }
    pub async fn leave(&self, machine: &str) -> Result<crate::LeaveOutcome, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::leave_with(&self.root, Some(&node), machine).await
            }
            None => match self
                .published_trust(khor_node::face_trust::Action::Leave {
                    name_typed: machine.into(),
                })
                .await?
            {
                khor_node::face_trust::Answer::Left { left, .. } => Ok(crate::LeaveOutcome {
                    told: left.told,
                    untold: left.untold,
                }),
                _ => Err(khor_node::face_trust::unconfirmed("")),
            },
        }
    }
    pub async fn pair(&self, ticket: &str) -> Result<String, String> {
        match self.node()? {
            Some(node) => khor_node::face_trust::pair_owned(node, ticket.to_owned()).await,
            None => {
                // Preserve paused refusal before ticket decoding or any network delivery.
                if khor_node::pause::is_on(&self.root) {
                    return Err(khor_catalog::msg::paired_while_paused().to_owned());
                }
                match self
                    .published(PublishedRequest::Pair {
                        ticket: ticket.into(),
                    })
                    .await?
                {
                    PublishedReply::Paired { name } => Ok(name),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }
    pub async fn sync_now(&self) -> Result<Vec<crate::SyncOutcome>, String> {
        match self.node()? {
            Some(node) => khor_node::face_trust::sync_owned(node)
                .await
                .map(crate::sync_outcomes),
            None => match self.published(PublishedRequest::Sync).await? {
                PublishedReply::Synced { outcomes } => Ok(crate::sync_outcomes(outcomes)),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }

    pub async fn session_edit(
        &self,
        id: &str,
        edit: khor_node::face_edits::SessionEdit,
    ) -> Result<(), String> {
        let id = khor_node::SessionId(id.to_owned());
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::api::with_resident_deadline(
                    khor_node::face_edits::resident_session(node, id, edit),
                    || {
                        khor_catalog::msg::session_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceSessionEdit",
                                khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                            ),
                        )
                    },
                )
                .await
            }
            None => {
                match self
                    .published(PublishedRequest::SessionEdit { id, edit })
                    .await
                    .map_err(khor_catalog::msg::session_edit_unconfirmed)?
                {
                    PublishedReply::FaceSessionEdited => Ok(()),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(khor_catalog::msg::session_edit_unconfirmed(
                        "unexpected foreground reply",
                    )),
                }
            }
        }
    }

    pub async fn device_edit(
        &self,
        edit: khor_node::face_edits::DeviceEdit,
    ) -> Result<khor_node::face_edits::DeviceEdited, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::api::with_resident_deadline(
                    khor_node::face_edits::resident_device(node, edit),
                    || {
                        khor_catalog::msg::device_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceDeviceEdit",
                                khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                            ),
                        )
                    },
                )
                .await
            }
            None => {
                match self
                    .published(PublishedRequest::DeviceEdit { edit })
                    .await
                    .map_err(khor_catalog::msg::device_edit_unconfirmed)?
                {
                    PublishedReply::FaceDeviceEdited { result } => Ok(result),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(khor_catalog::msg::device_edit_unconfirmed(
                        "unexpected foreground reply",
                    )),
                }
            }
        }
    }

    pub async fn account_edit(
        &self,
        edit: khor_node::face_accounts::AccountEdit,
    ) -> Result<khor_node::face_accounts::AccountEdited, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                crate::api::with_resident_deadline(
                    khor_node::face_accounts::resident(node, edit),
                    || {
                        khor_catalog::msg::account_edit_unconfirmed(
                            khor_catalog::msg::serve_op_timed_out(
                                "FaceAccountEdit",
                                khor_node::ipc::DEADLINE_LOCAL.as_secs(),
                            ),
                        )
                    },
                )
                .await
            }
            None => {
                match self
                    .published(PublishedRequest::AccountEdit { edit })
                    .await
                    .map_err(khor_catalog::msg::account_edit_unconfirmed)?
                {
                    PublishedReply::FaceAccountEdited { result } => Ok(result),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(khor_catalog::msg::account_edit_unconfirmed(
                        "unexpected foreground reply",
                    )),
                }
            }
        }
    }

    pub async fn register_account(
        &self,
        name: &str,
        provider: &str,
        kind: &str,
        base_url: Option<&str>,
        key: &str,
        budget: Option<f64>,
    ) -> Result<String, String> {
        self.node()?;
        let edit = crate::account_registration(name, provider, kind, base_url, key, budget)?;
        self.account_edit(edit).await?.into_id()
    }

    pub async fn network(
        &self,
        action: khor_node::face_network::Action,
    ) -> Result<khor_node::face_network::Answer, String> {
        match self.node()? {
            Some(node) => {
                node.require_serving()?;
                let budget = action.deadline();
                let read = action.is_read();
                tokio::time::timeout(budget, khor_node::face_network::resident(node, action))
                    .await
                    .map_err(|error| {
                        if read {
                            error.to_string()
                        } else {
                            khor_catalog::msg::network_edit_unconfirmed(error)
                        }
                    })?
            }
            None => {
                let read = action.is_read();
                match self
                    .published(PublishedRequest::Network { action })
                    .await
                    .map_err(|why| {
                        if read {
                            why
                        } else {
                            khor_catalog::msg::network_edit_unconfirmed(why)
                        }
                    })? {
                    PublishedReply::FaceNetwork { answer } => Ok(answer),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(khor_catalog::msg::network_edit_unconfirmed(
                        "unexpected foreground reply",
                    )),
                }
            }
        }
    }

    pub async fn set_network_policy(
        &self,
        policy: serde_json::Value,
    ) -> Result<crate::NetworkSettings, String> {
        self.node()?;
        self.network(khor_node::face_network::Action::Policy {
            policy: crate::network_policy(policy)?,
        })
        .await?
        .into_settings()
    }

    pub async fn sessions(&self, by: &str) -> Result<Vec<crate::SessionRow>, String> {
        match self.node()? {
            Some(node) => {
                let mode = khor_node::face_reads::session_arrangement(by)?;
                khor_node::face_reads::resident_sessions(node, mode)
                    .await
                    .map(Arc::unwrap_or_clone)
            }
            None => {
                let mode = khor_node::face_reads::session_arrangement(by)?;
                match self.published(PublishedRequest::Sessions { mode }).await? {
                    PublishedReply::FaceSessions { rows } => Ok(rows),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }

    pub async fn sessions_next(
        &self,
        by: &str,
        after: Option<String>,
    ) -> Result<Option<khor_node::face_reads::SessionUpdate>, String> {
        let node = self.node()?;
        let mode = khor_node::face_reads::session_arrangement(by)?;
        match node {
            Some(node) => khor_node::face_reads::resident_sessions_next(node, mode, after).await,
            None => khor_node::face_reads::sessions_next(&self.root, mode, after).await,
        }
    }

    pub async fn devices(&self) -> Result<Vec<crate::DeviceRow>, String> {
        match self.node()? {
            Some(node) => khor_node::face_reads::resident_devices(node)
                .await
                .map(crate::device_rows),
            None => match self.published(PublishedRequest::Devices).await? {
                PublishedReply::FaceDevices { rows } => Ok(crate::device_rows(rows)),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }

    pub async fn usage(&self) -> Result<khor_node::Usage, String> {
        match self.node()? {
            Some(node) => khor_node::face_reads::resident_usage(node).await,
            None => match self.published(PublishedRequest::Usage).await? {
                PublishedReply::FaceUsage { view } => Ok(view),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }

    pub async fn journal(
        &self,
        machine: &str,
        minutes: u64,
    ) -> Result<Vec<crate::JournalLine>, String> {
        match self.node()? {
            Some(node) => {
                khor_node::face_reads::resident_journal(node, machine.to_owned(), minutes)
                    .await
                    .map(crate::journal_rows)
            }
            None => {
                match self
                    .published(PublishedRequest::Journal {
                        machine: machine.into(),
                        minutes,
                    })
                    .await?
                {
                    PublishedReply::FaceJournal { rows } => Ok(crate::journal_rows(rows)),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }

    pub async fn agents(&self) -> Result<Vec<crate::AgentRow>, String> {
        match self.node()? {
            Some(node) => khor_node::face_reads::resident_agents(node)
                .await
                .map(crate::agent_rows),
            None => match self.published(PublishedRequest::Agents).await? {
                PublishedReply::FaceAgents { rows } => Ok(crate::agent_rows(rows)),
                PublishedReply::Refused { why } => Err(why),
                _ => Err(Self::wrong_published_reply()),
            },
        }
    }

    pub async fn face_choices(&self, machine: &str) -> Result<crate::FaceChoices, String> {
        match self.node()? {
            Some(node) => {
                khor_node::face_reads::resident_face_choices(node, machine.to_owned()).await
            }
            None => {
                match self
                    .published(PublishedRequest::Choices {
                        machine: machine.into(),
                    })
                    .await?
                {
                    PublishedReply::FaceChoices { view } => Ok(view),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }

    pub async fn find(&self, word: &str) -> Result<Vec<crate::FindHit>, String> {
        match self.node()? {
            Some(node) => khor_node::face_reads::resident_find(node, word.to_owned()).await,
            None => {
                match self
                    .published(PublishedRequest::Find { word: word.into() })
                    .await?
                {
                    PublishedReply::FaceFind { rows } => Ok(rows),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }

    pub async fn day_strips(
        &self,
        cells: u32,
    ) -> Result<std::collections::BTreeMap<String, Vec<crate::DayRun>>, String> {
        match self.node()? {
            Some(node) => khor_node::face_reads::resident_day_strips(node, cells).await,
            None => {
                match self
                    .published(PublishedRequest::DayStrips { cells })
                    .await?
                {
                    PublishedReply::FaceDayStrips { rows } => Ok(rows),
                    PublishedReply::Refused { why } => Err(why),
                    _ => Err(Self::wrong_published_reply()),
                }
            }
        }
    }

    pub async fn workspaces(&self) -> Result<Vec<crate::workspaces::WorkspaceRow>, String> {
        match self.node()? {
            Some(node) => Box::pin(node.workspaces_resident()).await,
            None => khor_node::NodeClient::new(&self.root).workspaces().await,
        }
    }

    pub async fn recents(
        &self,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<crate::recents::RecentRow>, String> {
        let kind = crate::recents::kind_of(kind)?;
        match self.node()? {
            Some(node) => Box::pin(node.recents_resident(kind, limit)).await,
            None => {
                khor_node::NodeClient::new(&self.root)
                    .recents(kind, limit)
                    .await
            }
        }
    }

    pub async fn recent_visit(
        &self,
        kind: &str,
        machine: &str,
        place: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::Visit {
            kind: crate::recents::kind_of(kind)?.as_str().into(),
            machine: machine.into(),
            place: place.into(),
            session: session.map(str::to_owned),
        })
        .await
    }

    pub async fn forget_recent(
        &self,
        kind: &str,
        machine: &str,
        place: &str,
    ) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::Forget {
            kind: crate::recents::kind_of(kind)?.as_str().into(),
            machine: machine.into(),
            place: place.into(),
        })
        .await
    }

    pub async fn forget_recent_by_device(
        &self,
        kind: &str,
        device: &str,
        place: &str,
    ) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::ForgetByDevice {
            kind: crate::recents::kind_of(kind)?.as_str().into(),
            device: device.into(),
            place: place.into(),
        })
        .await
    }

    async fn place_edit(&self, edit: khor_node::face_edits::PlaceEdit) -> Result<(), String> {
        match self.node()? {
            Some(node) => Box::pin(node.place_edit_resident(edit)).await,
            None => {
                khor_node::NodeClient::new(&self.root)
                    .place_edit(edit)
                    .await
            }
        }
    }

    pub async fn ws_add(&self, machine: &str, path: &str) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::WorkspaceAdd {
            machine: machine.into(),
            path: path.into(),
        })
        .await
    }
    pub async fn ws_rm(&self, device: &str, path: &str) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::WorkspaceRemove {
            device: device.into(),
            path: path.into(),
        })
        .await
    }
    pub async fn ws_pin(&self, device: &str, path: &str, on: bool) -> Result<(), String> {
        self.place_edit(khor_node::face_edits::PlaceEdit::WorkspacePin {
            device: device.into(),
            path: path.into(),
            on,
        })
        .await
    }

    pub async fn write_text(
        &self,
        machine: &str,
        path: &str,
        was: &str,
        text: String,
    ) -> Result<crate::files::Wrote, String> {
        match self.node()? {
            Some(node) => crate::files::save_receipt(
                Box::pin(node.save_resident(machine, path, was, text.into_bytes())).await,
            ),
            None => crate::files::write_text_published(&self.root, machine, path, was, &text).await,
        }
    }

    /// A completed app cache file has its own reader lease, even before startup
    /// or after its producing Node stops. This never queries the Node state.
    pub async fn file_handoff_ready(
        &self,
        id: &str,
    ) -> Result<crate::file_handoff::ReadyFile, String> {
        crate::file_handoff::acquire_ready_async(self.root.clone(), id.to_owned()).await
    }

    pub async fn pull(&self, machine: &str, path: &str) -> Result<String, String> {
        match self.node()? {
            Some(node) => crate::files::pull_in(&self.root, Some(&node), machine, path).await,
            None => Self::require_resident(
                crate::files::pull_published(&self.root, machine, path, false).await?,
            ),
        }
    }

    pub async fn pull_temp(&self, machine: &str, path: &str) -> Result<String, String> {
        match self.node()? {
            Some(node) => crate::files::pull_temp_in(&self.root, Some(&node), machine, path).await,
            None => Self::require_resident(
                crate::files::pull_published(&self.root, machine, path, true).await?,
            ),
        }
    }

    pub fn history_export_start(
        &self,
        transfer: &str,
        id: &str,
        binding: &str,
        cursor: &str,
        start: u64,
        end: u64,
    ) -> Result<crate::file_handoff::FileHandoff, String> {
        let owner = match self.node()? {
            Some(node) => crate::history_export::Owner::Resident(node),
            None => crate::history_export::Owner::Published,
        };
        crate::history_export::start_with_owner(
            &self.root, owner, transfer, id, binding, cursor, start, end,
        )
    }

    pub fn file_handoff_start(
        &self,
        id: &str,
        machine: &str,
        path: &str,
    ) -> Result<crate::file_handoff::FileHandoff, String> {
        let owner = match self.node()? {
            Some(node) => crate::file_handoff::Owner::Resident(node),
            None => crate::file_handoff::Owner::Published,
        };
        crate::file_handoff::start_with_owner(&self.root, owner, id, machine, path)
    }

    pub async fn prompt(&self, id: &str, lease: &str, up: bool) -> Result<(), String> {
        match self.node()? {
            Some(node) => crate::term::prompt_in(&self.root, Some(&node), id, lease, up).await,
            None => crate::term::prompt_published(&self.root, id, lease, up).await,
        }
    }

    pub async fn scroll(&self, id: &str, lease: &str, rows: i32) -> Result<bool, String> {
        match self.node()? {
            Some(node) => crate::term::scroll_in(&self.root, Some(&node), id, lease, rows).await,
            None => crate::term::scroll_published(&self.root, id, lease, rows).await,
        }
    }

    pub async fn pane_history(
        &self,
        id: &str,
        lease: &str,
        since: Option<crate::term::PaneAnchor>,
    ) -> Result<crate::term::PaneHistory, String> {
        match self.node()? {
            Some(node) => {
                crate::term::pane_history_in(&self.root, Some(&node), id, lease, since).await
            }
            None => crate::term::pane_history_published(&self.root, id, lease, since).await,
        }
    }

    pub async fn post(&self, typed: &str, files: &[String]) -> Result<String, String> {
        let node = self.node()?;
        let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        match node {
            Some(node) => node.note(typed, &paths).await,
            None => Self::require_resident(
                face_control::note_on_resident(&self.root, typed, &paths).await?,
            ),
        }
    }

    pub async fn retry_transfer(&self, msg: &str) -> Result<Vec<String>, String> {
        let node = self.node()?;
        let id = TransferKind::session_id(msg);
        let (_, landed) = match node {
            Some(node) => node.take(&id).await?,
            None => Self::require_resident(face_control::take_on_resident(&self.root, &id).await?)?,
        };
        Ok(landed)
    }

    pub async fn stop_transfer(&self, msg: &str) -> Result<(), String> {
        let node = self.node()?;
        let id = TransferKind::session_id(msg);
        match node {
            Some(node) => node.stop_take(&id).await,
            None => {
                Self::require_resident(face_control::stop_take_on_resident(&self.root, &id).await?)
            }
        }
    }

    pub async fn khor_agent(
        &self,
        machine: &str,
        action: &str,
        payload: &serde_json::Value,
    ) -> Result<crate::KhorAgentView, String> {
        let node = self.node()?;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if node.is_none() {
            return Box::pin(khor_node::face_agent::desktop(
                &self.root, machine, action, payload,
            ))
            .await;
        }
        Box::pin(crate::khor_agent_in(
            &self.root,
            node.as_ref(),
            machine,
            action,
            payload,
        ))
        .await
    }

    pub async fn open_term_on(
        &self,
        machine: &str,
        title: &str,
        cwd: &str,
        size: Option<(u16, u16)>,
        token: Option<&str>,
    ) -> Result<String, String> {
        let node = self.node()?;
        if node.is_none() {
            let id = Box::pin(face_control::desktop_machine_terminal(
                &self.root,
                machine,
                title,
                cwd,
                crate::terminal_size(size),
                token,
            ))
            .await?;
            return Ok(id.0);
        }
        Box::pin(crate::open_term_on_in(
            &self.root,
            node.as_ref(),
            machine,
            title,
            cwd,
            size,
            token,
        ))
        .await
    }

    pub async fn open_shell(
        &self,
        machine: &str,
        cwd: &str,
        command: &str,
        title: &str,
        size: Option<(u16, u16)>,
        token: &str,
        shell: Option<khor_node::shell_start::WindowsShell>,
    ) -> Result<String, String> {
        let node = self.node()?;
        let start = crate::shell_start(cwd, command, title, size, token, shell);
        let id = match node {
            Some(node) => node.open_shell_resident(machine, start).await?,
            None => face_control::desktop_open_shell(&self.root, machine, start).await?,
        };
        Ok(id.0)
    }

    pub async fn add_start(&self, token: String, ask: crate::add::AddAsk) -> Result<(), String> {
        let node = self.node()?;
        let host = ask.host.trim().to_owned();
        if host.is_empty() {
            return Err(khor_catalog::msg::add_need_host().into());
        }
        let request = khor_node::face_join::Request::Add {
            token: token.clone(),
            ask: khor_node::face_join::Add {
                host,
                port: ask.port,
                jump: ask.jump,
                on: ask.on,
                identity: ask.identity,
                secret: ask.secret,
                install: ask.install,
            },
        };
        crate::add::start_selected(self.root.clone(), node, token, request)
    }

    pub async fn promote_start(&self, token: String, machine: String) -> Result<(), String> {
        let node = self.node()?;
        let request = khor_node::face_join::Request::Promote {
            token: token.clone(),
            machine,
        };
        crate::add::start_selected(self.root.clone(), node, token, request)
    }

    pub async fn open_copy_id(&self, ask: crate::add::LoginAsk) -> Result<String, String> {
        let node = self.node()?;
        let request = khor_node::face_join::Request::CopyId {
            argv: crate::add::copy_id_command(ask)?,
            workdir: khor_node::console_submit::Workdir::capture(),
        };
        let reply = match node {
            Some(node) => khor_node::face_join::resident(node, request).await?,
            None => khor_node::face_join::published(&self.root, request).await?,
        };
        match reply {
            khor_node::face_join::Reply::Opened(id) => Ok(id.0),
            _ => Err("The resident returned another SSH terminal reply".into()),
        }
    }
}

impl Startup {
    /// Publish only after the actual serve has finished endpoint setup.
    /// Root spelling stays fixed: this does no filesystem canonicalization.
    pub fn ready(&self, node: &Arc<Node>) -> Result<(), String> {
        if node.root() != &self.root {
            return Err(khor_catalog::msg::app_node_wrong_root().into());
        }
        self.state
            .send_if_modified(|state| {
                if matches!(state, State::Starting) {
                    *state = State::Owned {
                        initial: Arc::downgrade(node),
                        owner: node.identity_owner(),
                    };
                    true
                } else {
                    false
                }
            })
            .then_some(())
            .ok_or_else(|| khor_catalog::msg::app_node_stopped().into())
    }

    /// Packaged desktop startup connected to its independent resident.
    pub fn external_ready(&self) {
        self.state.send_if_modified(|state| {
            if matches!(state, State::Starting) {
                *state = State::External;
                true
            } else {
                false
            }
        });
    }

    pub fn finished(&self, result: Result<(), String>) {
        self.state.send_replace(match result {
            Ok(()) => State::Stopped,
            Err(why) => State::Failed(why),
        });
    }
}
