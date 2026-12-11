//! Typed calls from a front end to its local resident. Discovering an
//! endpoint does not construct a node or open its data store.

use std::path::Path;

use khor_catalog::msg;

use crate::{
    Node, ipc,
    link::{
        Rejoin, RoadsUnread, face_read_on_resident, read_capped_file, resident_supports_file_reads,
        resident_supports_file_reads_async, save_on_resident, via_serve_at,
    },
    proto,
};

mod file_pull;
pub use file_pull::FilePullClient;

pub struct NodeClient<'a> {
    root: &'a Path,
}

impl<'a> NodeClient<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self { root }
    }

    async fn via_serve(&self, op: ipc::Op) -> Option<Result<ipc::Reply, String>> {
        via_serve_at(self.root, op).await
    }

    /// Only the resident owns live wires. Reading its answer never opens
    /// identity, trust or a document store in the client.
    pub async fn connections(&self) -> Result<khor_core::ConnectionsView, RoadsUnread> {
        match self.via_serve(ipc::Op::Connections).await {
            Some(Ok(ipc::Reply::Connections { view })) => Ok(view),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// The resident's original dial counters, without constructing a client Node.
    pub async fn road_tallies(&self) -> Result<Vec<(String, khor_core::RoadTally)>, RoadsUnread> {
        match self.via_serve(ipc::Op::Roads).await {
            Some(Ok(ipc::Reply::Roads { by_device })) => Ok(by_device),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// Listing predates the file-read capability marker. A foreground client
    /// can use that original operation without initializing another Node.
    pub async fn list_on_resident(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<Option<(String, Vec<proto::DirEntry>, bool)>, String> {
        let Some(reply) = via_serve_at(
            self.root,
            ipc::Op::Ls {
                machine: machine.to_owned(),
                path: path.to_owned(),
            },
        )
        .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Dir {
                path,
                entries,
                truncated,
            } => Ok(Some((path, entries, truncated))),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn search_on_resident(
        &self,
        machine: &str,
        dir: &str,
        query: &str,
    ) -> Result<Option<crate::files::Found>, String> {
        let Some(reply) = self
            .via_serve(ipc::Op::SearchOn {
                machine: machine.into(),
                dir: dir.into(),
                query: query.into(),
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Found { found } => Ok(Some(found)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn launch_on_resident(
        &self,
        machine: &str,
        target: &str,
    ) -> Result<Option<()>, String> {
        let Some(reply) = self
            .via_serve(ipc::Op::LaunchOn {
                machine: machine.into(),
                target: target.into(),
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Launched => Ok(Some(())),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn workspaces(&self) -> Result<Vec<crate::face_places::WorkspaceRow>, String> {
        if let Some(reply) =
            crate::face_places::on_resident(self.root, crate::face_places::Request::Workspaces)
                .await?
        {
            return match reply {
                ipc::Reply::FaceWorkspaces { rows } => Ok(rows),
                ipc::Reply::Refused { why } => Err(why),
                _ => Err(msg::serve_non_answer("workspace list reply")),
            };
        }
        match face_read_on_resident(self.root, ipc::FACE_READ_PLACES, ipc::Op::FaceWorkspaces)
            .await?
        {
            Some(ipc::Reply::FaceWorkspaces { rows }) => Ok(rows),
            Some(ipc::Reply::Refused { why }) => Err(why),
            Some(ipc::Reply::FaceReadTooLarge) => {
                Err("Workspace list exceeds this node's local IPC limit".into())
            }
            None => {
                Err("Workspace reads require a running node with workspace-list support".into())
            }
            Some(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn recents(
        &self,
        kind: crate::PlaceKind,
        limit: usize,
    ) -> Result<Vec<crate::face_places::RecentRow>, String> {
        if let Some(reply) = crate::face_places::on_resident(
            self.root,
            crate::face_places::Request::Recents {
                kind: kind.as_str().into(),
                limit,
            },
        )
        .await?
        {
            return match reply {
                ipc::Reply::FaceRecents { rows } => Ok(rows),
                ipc::Reply::Refused { why } => Err(why),
                _ => Err(msg::serve_non_answer("recent list reply")),
            };
        }
        match face_read_on_resident(
            self.root,
            ipc::FACE_READ_PLACES,
            ipc::Op::FaceRecents {
                kind: kind.as_str().into(),
                limit,
            },
        )
        .await?
        {
            Some(ipc::Reply::FaceRecents { rows }) => Ok(rows),
            Some(ipc::Reply::Refused { why }) => Err(why),
            Some(ipc::Reply::FaceReadTooLarge) => {
                Err("Recent list exceeds this node's local IPC limit".into())
            }
            None => Err("Recent reads require a running node with recent-list support".into()),
            Some(_) => Err(msg::serve_non_answer("recent list reply")),
        }
    }

    pub async fn place_edit(&self, edit: crate::face_edits::PlaceEdit) -> Result<(), String> {
        const ENVELOPE: usize = 256;
        if proto::encode(&edit)?.len() > proto::MAX_FRAME - ENVELOPE {
            return Err("Workspace edit exceeds the local IPC limit".into());
        }
        let reply =
            crate::link::face_place_edit_on_resident(self.root, || ipc::Op::FacePlaceEdit { edit })
                .await
                .map_err(msg::place_edit_unconfirmed)?;
        match reply {
            Some(ipc::Reply::FacePlaceEdited) => Ok(()),
            Some(ipc::Reply::Refused { why }) => Err(why),
            None => {
                Err("Workspace edits require a running node with workspace-edit support".into())
            }
            Some(_) => Err(msg::place_edit_unconfirmed("")),
        }
    }

    pub async fn file_resource(
        &self,
        machine: &str,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<crate::file_resource::Slice, String> {
        FileClient::published_resource(self.root, machine, anchor, resource, offset, limit)
            .await
            .map(|(_, slice)| slice)
    }

    /// Search through the published owner before opening any local identity.
    /// Only an absent owner permits the legacy standalone path.
    pub async fn history_on_resident(
        &self,
        machine: &str,
        ask: &crate::commands::HistoryAsk,
    ) -> Result<Option<Vec<crate::commands::HistoryHit>>, String> {
        let Some(reply) = self
            .via_serve(ipc::Op::HistoryOn {
                machine: machine.to_owned(),
                ask: ask.clone(),
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::History { hits } => Ok(Some(hits)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn pane_history_on_resident(
        &self,
        machine: &str,
        session: &str,
        since: Option<crate::adaptor::tmux::HistoryAnchor>,
    ) -> Result<Option<crate::adaptor::tmux::PaneHistory>, String> {
        let Some(reply) = self
            .via_serve(ipc::Op::PaneHistoryOn {
                machine: machine.to_owned(),
                session: session.to_owned(),
                since,
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::PaneHistory { history } => Ok(Some(history)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// The locally configured preference remains readable when the
    /// resident is unavailable. This is configuration, not a live route.
    pub async fn configured_preferred_relay(&self) -> Result<Option<String>, String> {
        let root = self.root.to_path_buf();
        tokio::task::spawn_blocking(move || crate::chosen_relays(&root).preferred)
            .await
            .map_err(|error| error.to_string())
    }

    /// Preserve the source-home and metadata checks before opening local
    /// state. A dispatched action is never replayed through a new node.
    pub async fn session_import_on_resident(
        &self,
        home_hex: &str,
        action: khor_core::session_import::SessionImportAction,
    ) -> Result<Option<khor_core::session_import::SessionImportReply>, String> {
        let home = Node::import_home(home_hex, &action)?;
        let Some(reply) = self
            .via_serve(ipc::Op::SessionImport { home, action })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::SessionImport { value } => Node::import_reply(home, value).map(Some),
            ipc::Reply::Refused { why } => Err(why),
            _ => Err("Unexpected session import response".into()),
        }
    }

    // Older owners required the original caller's observation hint. Reuse
    // the same read-only Node parser; never initialize identity or a store here.
    async fn recovery_hint(
        &self,
        home: khor_core::DeviceId,
        id: &crate::SessionId,
    ) -> Result<Option<khor_core::ObservationRef>, String> {
        if !id.0.starts_with("observe/")
            || crate::link::resident_resolves_recovery_hints(self.root).await?
        {
            return Ok(None);
        }
        let (root, id) = (self.root.to_path_buf(), id.clone());
        crate::face_reads::bounded_query_until(crate::deadline::earlier(None), move || {
            Node::recovery_reference_at(&root, crate::ChatDoc::fresh_peer(), home, &id)
        })
        .await
    }

    pub async fn session_recovery_on_resident(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
    ) -> Result<Option<khor_core::recovery::SessionRecovery>, String> {
        let home = Node::recovery_home(home_hex)?;
        let Some(reply) = self
            .via_serve(ipc::Op::SessionRecovery {
                home,
                id: id.clone(),
                observation: self.recovery_hint(home, id).await?,
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::SessionRecovery { value } => {
                Node::recovery_offer_reply(home, id, value).map(Some)
            }
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn recover_session_on_resident(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
    ) -> Result<Option<khor_core::recovery::RecoveryResult>, String> {
        use khor_core::recovery::RecoveryResult;
        let home = match Node::recovery_home(home_hex) {
            Ok(home) => home,
            Err(reason) => return Ok(Some(RecoveryResult::Refused { reason })),
        };
        if let Err(reason) = Node::check_recovery_token(&token) {
            return Ok(Some(RecoveryResult::Refused { reason }));
        }
        let Some(reply) = self
            .via_serve(ipc::Op::RecoverSession {
                home,
                id: id.clone(),
                expected_run: expected_run.map(str::to_owned),
                token: token.clone(),
                observation: self.recovery_hint(home, id).await?,
            })
            .await
        else {
            return Ok(None);
        };
        match reply {
            Ok(ipc::Reply::RecoverSession { value }) => Node::recovered_reply(id, value).map(Some),
            Ok(ipc::Reply::Refused { why }) => Err(why),
            Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            Err(error) => Ok(Some(RecoveryResult::Unknown {
                id: id.clone(),
                attempt_epoch: token.epoch,
                reason: format!("resident-outcome-unknown: {error}"),
            })),
        }
    }

    pub async fn new_shell_run_on_resident(
        &self,
        home_hex: &str,
        id: &crate::SessionId,
        expected_run: Option<&str>,
        token: khor_core::recovery::RecoveryToken,
        cwd: Option<&str>,
    ) -> Result<Option<khor_core::recovery::ShellRunResult>, String> {
        use khor_core::recovery::ShellRunResult;
        let home = match Node::recovery_home(home_hex) {
            Ok(home) => home,
            Err(reason) => return Ok(Some(ShellRunResult::Refused { reason })),
        };
        if let Err(reason) = Node::check_recovery_token(&token) {
            return Ok(Some(ShellRunResult::Refused { reason }));
        }
        let Some(reply) = self
            .via_serve(ipc::Op::NewShellRun {
                home,
                id: id.clone(),
                expected_run: expected_run.map(str::to_owned),
                token: token.clone(),
                cwd: cwd.map(str::to_owned),
            })
            .await
        else {
            return Ok(None);
        };
        match reply {
            Ok(ipc::Reply::NewShellRun { value }) => Node::shell_run_reply(id, value).map(Some),
            Ok(ipc::Reply::Refused { why }) => Err(why),
            Ok(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            Err(error) => Ok(Some(ShellRunResult::Unknown {
                id: id.clone(),
                attempt_epoch: token.epoch,
                reason: format!("resident-outcome-unknown: {error}"),
            })),
        }
    }

    /// Ask the existing owner before opening identity or transfer state.
    /// A failed exchange never permits a second node for this read.
    pub async fn touched_on_resident(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<Option<i64>, String> {
        let Some(reply) = self
            .via_serve(ipc::Op::TouchedOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Touched { at_ms } => Ok(Some(at_ms)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Pair through the already published owner before opening client identity
    /// or trust state. Paused is still refused before inspecting the ticket.
    /// Only an absent owner permits the original standalone path; a sent
    /// refusal, lost reply or endpoint-read failure never authorizes replay.
    pub async fn pair_on_resident(&self, ticket: &str) -> Result<Option<String>, String> {
        if crate::pause::is_on(self.root) {
            return Err(msg::paired_while_paused().to_owned());
        }
        let Some(reply) = self
            .via_serve(ipc::Op::Pair {
                ticket: ticket.to_owned(),
            })
            .await
        else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Paired { name } => Ok(Some(name)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Join the resident's existing rounds before opening any client node.
    /// Only an absent resident permits standalone sync. Once dispatched,
    /// a refusal, timeout or lost reply is the result of that request.
    pub async fn sync_now_on_resident(
        &self,
    ) -> Result<Option<Vec<(String, Result<String, String>)>>, String> {
        let Some(reply) = self.via_serve(ipc::Op::SyncNow).await else {
            return Ok(None);
        };
        match reply? {
            ipc::Reply::Synced { outcomes } => Ok(Some(outcomes)),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Read the machine details through a capable resident. An absent
    /// capability or oversized table permits the caller's existing read path.
    pub async fn load_on_resident(
        &self,
        machine: &str,
        top: u32,
        by: khor_core::TopBy,
        desc: bool,
    ) -> Result<Option<khor_core::Load>, String> {
        let request = ipc::Op::LoadOn {
            machine: machine.to_owned(),
            top,
            by,
            desc,
        };
        match face_read_on_resident(self.root, ipc::FACE_READ_LOAD, request).await? {
            Some(ipc::Reply::Load { load }) => Ok(Some(load)),
            None | Some(ipc::Reply::FaceReadTooLarge) => Ok(None),
            Some(ipc::Reply::Refused { why }) => Err(why),
            Some(other) => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_begin(
        &self,
        machine: &str,
        scopes: Vec<crate::watch::Scope>,
    ) -> Result<crate::watch::Opened, String> {
        let reply = self
            .via_serve(ipc::Op::WatchBegin {
                machine: machine.into(),
                scopes,
            })
            .await
            .ok_or("Directory watching requires a live resident")??;
        match reply {
            ipc::Reply::WatchOpened { opened } => Ok(opened),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_wait(
        &self,
        machine_id: &str,
        id: &str,
        cursor: Option<&str>,
        wait_ms: u32,
    ) -> Result<crate::watch::Batch, String> {
        let machine_id = crate::device_id_from_hex(machine_id)?.hex();
        let reply = self
            .via_serve(ipc::Op::WatchWait {
                machine_id,
                id: id.into(),
                cursor: cursor.map(str::to_owned),
                wait_ms,
            })
            .await
            .ok_or("Directory watching requires a live resident")??;
        match reply {
            ipc::Reply::WatchChanged { batch } => Ok(batch),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn dirs_leave(&self, machine_id: &str, id: &str) -> Result<(), String> {
        let machine_id = crate::device_id_from_hex(machine_id)?.hex();
        let reply = self
            .via_serve(ipc::Op::WatchLeave {
                machine_id,
                id: id.into(),
            })
            .await
            .ok_or("Directory watching requires a live resident")??;
        match reply {
            ipc::Reply::WatchLeft => Ok(()),
            ipc::Reply::Refused { why } => Err(why),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// Reserve a session stream on the resident's current endpoint.
    pub async fn reach(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(String, String), String> {
        match self
            .via_serve(ipc::Op::ReachOn {
                machine: machine.to_owned(),
                session: session.0.clone(),
            })
            .await
        {
            Some(reply) => match reply? {
                ipc::Reply::Reaching { addr, cookie } => Ok((addr, cookie)),
                ipc::Reply::Refused { why } => Err(why),
                other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
            },
            None => Err(msg::reach_needs_serve().into()),
        }
    }

    /// [`Self::reach`] for a face whose pipe to that session just ended
    /// (docs/IOS.md 第三步) — and the answer says whether to try again.
    ///
    /// **The same reach, not a second road**: the resident binds a pipe
    /// onto the far host on its own endpoint (a fresh one after
    /// [`resume`]), and the far host pours its ring to the new client as
    /// it does for every attacher — so what happened while the old pipe
    /// was dead is on the screen again. The difference is the answer:
    /// [`Rejoin::Unreached`] when the far machine was not reached (worth
    /// asking again, after the next [`resume`] or a beat), [`Rejoin::Gone`]
    /// when it answered and the session is not there.
    pub async fn rejoin(
        &self,
        machine: &str,
        session: &crate::SessionId,
    ) -> Result<(String, String), Rejoin> {
        let op = ipc::Op::Rejoin {
            machine: machine.to_owned(),
            session: session.0.clone(),
        };
        match self.via_serve(op).await {
            Some(Ok(ipc::Reply::Reaching { addr, cookie })) => Ok((addr, cookie)),
            Some(Ok(ipc::Reply::Unreached { why })) => Err(Rejoin::Unreached(why)),
            Some(Ok(ipc::Reply::Refused { why })) => Err(Rejoin::Gone(why)),
            Some(Ok(other)) => Err(Rejoin::Gone(msg::serve_non_answer(format_args!(
                "{other:?}"
            )))),
            // The resident did not answer the hand-off: its own ears are
            // what is down, which is the case for asking again.
            Some(Err(why)) => Err(Rejoin::Unreached(why)),
            None => Err(Rejoin::Unreached(msg::reach_needs_serve().into())),
        }
    }

    /// A face says it is on screen, or stopped being (`ipc::Op::FaceHere`).
    /// Nothing to tell without a resident.
    pub async fn face_is_here(&self, visible: bool) -> Result<(), RoadsUnread> {
        match self.via_serve(ipc::Op::FaceHere { visible }).await {
            Some(Ok(ipc::Reply::Noted)) => Ok(()),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }

    /// A machine's page was opened (`ipc::Op::Visit`): the resident has a
    /// round with it now, past its backoff. Nothing to tell without a
    /// resident.
    pub async fn visit(&self, machine: &str) -> Result<(), RoadsUnread> {
        match self
            .via_serve(ipc::Op::Visit {
                machine: machine.to_owned(),
            })
            .await
        {
            Some(Ok(ipc::Reply::Noted)) => Ok(()),
            None => Err(RoadsUnread::NoServe),
            Some(_) => Err(RoadsUnread::Unanswered),
        }
    }
}

/// A directory mutation on the machine holding the paths.
pub enum DirectoryEdit<'a> {
    Remove(&'a str),
    Mkdir(&'a str),
    Touch(&'a str),
    Rename { from: &'a str, to: &'a str },
}

impl DirectoryEdit<'_> {
    /// Standalone and older residents retain the original node verbs.
    pub async fn apply(self, node: &Node, machine: &str) -> Result<(), String> {
        match self {
            Self::Remove(path) => node.remove_path(machine, path).await,
            Self::Mkdir(path) => node.mkdir(machine, path).await,
            Self::Touch(path) => node.touch(machine, path).await,
            Self::Rename { from, to } => node.rename_path(machine, from, to).await,
        }
    }
}

/// File operations for one foreground request. Pick an owner once so
/// repeated slices never reopen the store or switch to standalone mode
/// after a resident has started serving the request.
pub struct FileClient<'a> {
    root: &'a Path,
    access: FileAccess<'a>,
    standalone_save_on_missing: bool,
    local_read_channel: std::sync::OnceLock<Option<String>>,
}

enum FileAccess<'a> {
    InProcess(&'a Node),
    Ipc,
    Standalone(Box<Node>),
}

impl<'a> FileClient<'a> {
    /// The original file protocol, without creating or replaying through a
    /// standalone Node. Its read operations predate the capability marker.
    pub fn published(root: &'a Path) -> Self {
        Self {
            root,
            access: FileAccess::Ipc,
            standalone_save_on_missing: false,
            local_read_channel: std::sync::OnceLock::new(),
        }
    }

    /// Keep the selected local channel with a browser resource, so later ranges
    /// keep the metadata request's target. Explicit targets remain unchanged.
    pub async fn published_resource(
        root: &Path,
        machine: &str,
        anchor: &str,
        resource: &str,
        offset: Option<u64>,
        limit: u64,
    ) -> Result<(String, crate::file_resource::Slice), String> {
        let client = FileClient::published(root);
        let reply = client
            .request(ipc::Op::FileResource {
                machine: machine.to_owned(),
                anchor: anchor.to_owned(),
                resource: resource.to_owned(),
                offset,
                limit,
            })
            .await?;
        let selected = if machine.is_empty() {
            client
                .local_read_channel
                .get()
                .cloned()
                .flatten()
                .unwrap_or_default()
        } else {
            machine.to_owned()
        };
        match reply {
            ipc::Reply::FileResource { slice } => Ok((selected, slice)),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    /// A published transfer reuses Pull/Pulled and its original deadline.
    /// Refusal or a lost reply never authorizes a standalone replay.
    pub async fn pull_on_resident(
        root: &Path,
        machine: &str,
        path: &str,
        dir: &Path,
        temporary: bool,
    ) -> Result<Option<std::path::PathBuf>, String> {
        crate::link::pull_on_resident(root, machine, path, dir, temporary).await
    }

    /// None means no capable node accepted the request. A failed exchange
    /// with a capable node is never a request to save through another route.
    pub async fn save_to_resident(
        root: &Path,
        machine: &str,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<Option<(u64, String)>, crate::files::SaveError> {
        use crate::files::{self, SaveError, SaveRequest};

        files::check_save_size(bytes.len())?;
        let save = SaveRequest {
            machine: machine.to_owned(),
            path: path.to_owned(),
            was: was.to_owned(),
            bytes: bytes.len() as u32,
        };
        match save_on_resident(root, save, bytes).await? {
            None => Ok(None),
            Some(ipc::Reply::Wrote { at_ms, digest }) => Ok(Some((at_ms, digest))),
            Some(ipc::Reply::Refused { why }) => Err(SaveError::Refused(why)),
            Some(ipc::Reply::FileSaveUnconfirmed { why }) => Err(SaveError::Unconfirmed(why)),
            Some(_) => Err(SaveError::Unconfirmed(
                msg::file_edit_unexpected_reply().to_owned(),
            )),
        }
    }

    pub fn resident(root: &'a Path) -> Result<Option<Self>, String> {
        Ok(resident_supports_file_reads(root)?.then_some(Self {
            root,
            access: FileAccess::Ipc,
            standalone_save_on_missing: true,
            local_read_channel: std::sync::OnceLock::new(),
        }))
    }

    pub async fn open(root: &'a Path) -> Result<Self, String> {
        if resident_supports_file_reads_async(root).await? {
            Ok(Self {
                root,
                access: FileAccess::Ipc,
                standalone_save_on_missing: true,
                local_read_channel: std::sync::OnceLock::new(),
            })
        } else {
            use crate::directory_timing::{Stage, mark};
            mark(Stage::OpenStarted);
            let node = Node::open_async(root.to_path_buf()).await;
            mark(Stage::OpenFinished);
            if node.is_err() {
                mark(Stage::OpenFailed);
            }
            Ok(Self {
                root,
                access: FileAccess::Standalone(Box::new(node?)),
                standalone_save_on_missing: true,
                local_read_channel: std::sync::OnceLock::new(),
            })
        }
    }

    /// The embedded face can borrow its node for the lifetime of a request.
    pub async fn open_with_node(
        root: &'a Path,
        in_process: Option<&'a Node>,
    ) -> Result<Self, String> {
        match in_process {
            Some(node) => Ok(Self {
                root: node.root(),
                access: FileAccess::InProcess(node),
                standalone_save_on_missing: true,
                local_read_channel: std::sync::OnceLock::new(),
            }),
            None => Self::open(root).await,
        }
    }

    pub fn new_root_name(&self) -> Option<String> {
        match &self.access {
            FileAccess::Standalone(node) if node.root_born() => Some(node.shown_name()),
            _ => None,
        }
    }

    pub async fn save(
        &self,
        machine: &str,
        path: &str,
        was: &str,
        bytes: &[u8],
    ) -> Result<(u64, String), String> {
        match &self.access {
            FileAccess::InProcess(node) => {
                return node
                    .save_resident(machine, path, was, bytes.to_vec())
                    .await
                    .map_err(crate::files::SaveError::words);
            }
            FileAccess::Standalone(node) => {
                return node.write_path(machine, path, was, bytes).await;
            }
            FileAccess::Ipc => {}
        }
        match Self::save_to_resident(self.root, machine, path, was, bytes)
            .await
            .map_err(crate::files::SaveError::words)?
        {
            Some(saved) => Ok(saved),
            None if !self.standalone_save_on_missing => {
                Err(msg::file_resident_stopped().to_owned())
            }
            None => {
                Node::open_async(self.root.to_path_buf())
                    .await?
                    .write_path(machine, path, was, bytes)
                    .await
            }
        }
    }

    async fn request(&self, mut op: ipc::Op) -> Result<ipc::Reply, String> {
        let local_read = matches!(
            &op,
            ipc::Op::StatOn { machine, .. }
                | ipc::Op::ReadAt { machine, .. }
                | ipc::Op::FileResource { machine, .. }
                if machine.is_empty()
        );
        if !local_read {
            return self.request_original(op).await;
        }
        // The metadata lookup and the original RPC share one original operation
        // deadline. Queuing the lookup cannot restart the RPC's clock.
        let by = tokio::time::Instant::now() + op.deadline();
        crate::deadline::scope(by, async {
            let channel = match self.local_read_channel.get() {
                Some(channel) => channel.clone(),
                None => {
                    let channel =
                        crate::local_metadata::existing_channel_until(self.root, Some(by)).await?;
                    let _ = self.local_read_channel.set(channel);
                    // Concurrent slices use the same winning publication too.
                    self.local_read_channel.get().cloned().flatten()
                }
            };
            if let Some(channel) = channel {
                match &mut op {
                    ipc::Op::StatOn { machine, .. }
                    | ipc::Op::ReadAt { machine, .. }
                    | ipc::Op::FileResource { machine, .. } => {
                        *machine = channel;
                    }
                    _ => unreachable!("only a local file read resolves its selector"),
                }
            }
            self.request_original(op).await
        })
        .await
    }

    async fn request_original(&self, op: ipc::Op) -> Result<ipc::Reply, String> {
        let reply = via_serve_at(self.root, op)
            .await
            .ok_or_else(|| msg::file_resident_stopped().to_owned())??;
        match reply {
            ipc::Reply::Refused { why } => Err(why),
            reply => Ok(reply),
        }
    }

    pub async fn edit_directory(
        &self,
        machine: &str,
        edit: DirectoryEdit<'_>,
    ) -> Result<(), String> {
        match &self.access {
            FileAccess::InProcess(node) => {
                return node.edit_directory_resident(machine, edit).await;
            }
            FileAccess::Standalone(node) => return edit.apply(node, machine).await,
            FileAccess::Ipc => {}
        }
        let machine = machine.to_owned();
        let (op, expected) = match edit {
            DirectoryEdit::Remove(path) => (
                ipc::Op::RemoveOn {
                    machine,
                    path: path.to_owned(),
                },
                ipc::Reply::Removed,
            ),
            DirectoryEdit::Mkdir(path) => (
                ipc::Op::MkdirOn {
                    machine,
                    path: path.to_owned(),
                },
                ipc::Reply::Made,
            ),
            DirectoryEdit::Touch(path) => (
                ipc::Op::TouchOn {
                    machine,
                    path: path.to_owned(),
                },
                ipc::Reply::Made,
            ),
            DirectoryEdit::Rename { from, to } => (
                ipc::Op::RenameOn {
                    machine,
                    from: from.to_owned(),
                    to: to.to_owned(),
                },
                ipc::Reply::Renamed,
            ),
        };
        let reply = via_serve_at(self.root, op)
            .await
            .ok_or_else(|| msg::file_resident_stopped().to_owned())?
            .map_err(msg::file_edit_unconfirmed)?;
        match reply {
            ipc::Reply::Refused { why } => Err(why),
            reply if std::mem::discriminant(&reply) == std::mem::discriminant(&expected) => Ok(()),
            _ => Err(msg::file_edit_unconfirmed(msg::file_edit_unexpected_reply())),
        }
    }

    pub async fn list(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(String, Vec<proto::DirEntry>, bool), String> {
        match &self.access {
            FileAccess::InProcess(node) => return node.list_resident(machine, path).await,
            FileAccess::Standalone(node) => return node.ls_of(machine, path).await,
            FileAccess::Ipc => {}
        }
        match self
            .request(ipc::Op::Ls {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await?
        {
            ipc::Reply::Dir {
                path,
                entries,
                truncated,
            } => Ok((path, entries, truncated)),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn stat(&self, machine: &str, path: &str) -> Result<(u64, u64, String), String> {
        match &self.access {
            FileAccess::InProcess(node) => return node.stat_resident(machine, path).await,
            FileAccess::Standalone(node) => return node.stat_of(machine, path).await,
            FileAccess::Ipc => {}
        }
        match self
            .request(ipc::Op::StatOn {
                machine: machine.to_owned(),
                path: path.to_owned(),
            })
            .await?
        {
            ipc::Reply::Stat {
                total,
                at_ms,
                digest,
            } => Ok((total, at_ms, digest)),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn read_head(
        &self,
        machine: &str,
        path: &str,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        if let FileAccess::Standalone(node) = &self.access {
            return node.read_head(machine, path).await;
        }
        self.read_at(machine, path, 0).await
    }

    pub async fn read_at(
        &self,
        machine: &str,
        path: &str,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        match &self.access {
            FileAccess::InProcess(node) => {
                return node.read_at_resident(machine, path, offset).await;
            }
            FileAccess::Standalone(node) => return node.read_at(machine, path, offset).await,
            FileAccess::Ipc => {}
        }
        match self
            .request(ipc::Op::ReadAt {
                machine: machine.to_owned(),
                path: path.to_owned(),
                offset,
            })
            .await?
        {
            ipc::Reply::Head {
                total,
                at_ms,
                bytes,
            } => Ok((total, at_ms, bytes.into_vec())),
            other => Err(msg::serve_non_answer(format_args!("{other:?}"))),
        }
    }

    pub async fn read_capped(
        &self,
        machine: &str,
        path: &str,
        cap: u64,
        complete: bool,
    ) -> Result<(u64, u64, Vec<u8>, bool), String> {
        read_capped_file(path, cap, complete, |at| self.read_at(machine, path, at)).await
    }
}

#[cfg(test)]
mod file_client_tests {
    use super::*;
    use std::{fs, time::Duration};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn a_lost_directory_reply_does_not_repeat_the_rename() {
        let root = tempfile::tempdir().unwrap();
        let dot = root.path().join(".khor");
        fs::create_dir(&dot).unwrap();
        let from = root.path().join("from");
        let to = root.path().join("to");
        fs::write(&from, b"belongs at the destination").unwrap();

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        fs::write(
            dot.join("endpoint.json"),
            serde_json::json!({
                "id": "fixture", "pid": std::process::id(), "addrs": [],
                "ipc_port": listener.local_addr().unwrap().port(),
                "ipc_cookie": "file-fixture", "face_read_version": ipc::FACE_READ_FILES,
            })
            .to_string(),
        )
        .unwrap();
        let expected_from = from.clone();
        let expected_to = to.clone();
        let resident = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).await.unwrap();
            let request: ipc::Handoff = proto::decode(&bytes).unwrap();
            assert_eq!(request.cookie, "file-fixture");
            let ipc::Op::RenameOn { machine, from, to } = request.op else {
                panic!("unexpected operation");
            };
            assert!(machine.is_empty());
            assert_eq!(Path::new(&from), expected_from);
            assert_eq!(Path::new(&to), expected_to);
            crate::files::rename_path(&from, &to).unwrap();
            drop(stream);
            assert!(
                tokio::time::timeout(Duration::from_millis(150), listener.accept())
                    .await
                    .is_err()
            );
        });

        let client = FileClient::resident(root.path()).unwrap().unwrap();
        let error = client
            .edit_directory(
                "",
                DirectoryEdit::Rename {
                    from: from.to_str().unwrap(),
                    to: to.to_str().unwrap(),
                },
            )
            .await
            .unwrap_err();
        assert!(error.starts_with(msg::file_edit_unconfirmed("").trim_end()));
        assert!(!from.exists());
        assert_eq!(fs::read(&to).unwrap(), b"belongs at the destination");
        resident.await.unwrap();
    }

    #[tokio::test]
    async fn a_lost_save_receipt_is_unconfirmed_after_one_complete_body() {
        let root = tempfile::tempdir().unwrap();
        let dot = root.path().join(".khor");
        fs::create_dir(&dot).unwrap();
        let file = root.path().join("file.txt");
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        fs::write(
            dot.join("endpoint.json"),
            serde_json::json!({
                "id": "fixture", "pid": std::process::id(), "addrs": [],
                "ipc_port": listener.local_addr().unwrap().port(),
                "ipc_cookie": "save-fixture", "ipc_max_version": ipc::lease::VERSION,
                "file_save_stream": true,
            })
            .to_string(),
        )
        .unwrap();
        let expected = file.clone();
        let resident = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = ipc::lease::read(&mut stream).await.unwrap();
            assert_eq!(request.handoff.cookie, "save-fixture");
            let ipc::Op::SaveFile { save } = request.handoff.op else {
                panic!("expected a save");
            };
            assert_eq!(Path::new(&save.path), expected);
            stream.write_u8(ipc::SAVE_BODY_READY).await.unwrap();
            let mut bytes = vec![0; save.bytes as usize];
            stream.read_exact(&mut bytes).await.unwrap();
            crate::files::write_whole(&save.path, &bytes, &save.was).unwrap();
            drop(stream);
            assert!(
                tokio::time::timeout(Duration::from_millis(150), listener.accept())
                    .await
                    .is_err()
            );
        });
        let result = FileClient::save_to_resident(
            root.path(),
            "",
            file.to_str().unwrap(),
            "",
            b"applied once",
        )
        .await;
        assert!(matches!(
            result,
            Err(crate::files::SaveError::Unconfirmed(_))
        ));
        assert_eq!(fs::read(&file).unwrap(), b"applied once");
        resident.await.unwrap();
    }
}
