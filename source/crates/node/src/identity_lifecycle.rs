//! Explicit identity changes belong to the resident lifecycle, not an API Call.
use crate::{
    Node,
    khor_agent::runtime::{Restart, Serve},
};
use std::{
    fs::File,
    path::PathBuf,
    sync::{Arc, Weak, atomic::Ordering},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot, watch};

#[derive(Clone)]
enum Phase {
    Starting,
    Ready(Weak<Node>),
    Changing,
    Stopped(Weak<Node>),
    Failed(String),
}

/// A fixed resident's current generation. This never keeps an ended Node alive.
#[derive(Clone)]
pub struct Owner {
    state: watch::Receiver<Phase>,
}
impl Owner {
    pub fn node(&self) -> Result<Arc<Node>, String> {
        match &*self.state.borrow() {
            Phase::Ready(node) | Phase::Stopped(node) => node
                .upgrade()
                .ok_or_else(|| khor_catalog::msg::app_node_stopped().to_owned()),
            Phase::Starting | Phase::Changing => Err(khor_catalog::msg::app_node_starting().into()),
            Phase::Failed(why) => Err(why.clone()),
        }
    }
}

struct Seat {
    node: Weak<Node>,
    _global: OwnedSemaphorePermit,
}
impl Drop for Seat {
    fn drop(&mut self) {
        if let Some(node) = self.node.upgrade() {
            node.identity_reset_pending.store(false, Ordering::Release);
        }
    }
}

pub(crate) struct Control {
    pub(crate) node: Arc<Node>,
    typed: String,
    done: Option<oneshot::Sender<Result<(), String>>>,
    _seat: Arc<Seat>,
    completion: Option<Box<dyn FnOnce(Completion) -> Result<(), String> + Send>>,
    work: Option<crate::khor_agent::runtime::ControlWork>,
}

/// A previously claimed command records its result with the selected actual
/// owner. Its lifecycle admission remains held through this physical callback.
pub struct Completion {
    pub node: Arc<Node>,
    pub result: Result<(), String>,
}
impl Control {
    pub(crate) fn work(&self) -> &crate::khor_agent::runtime::ControlWork {
        self.work.as_ref().expect("lifecycle admission")
    }
    pub(crate) fn finish(self, result: Result<(), String>) {
        let node = self.node.clone();
        self.finish_on(node, result);
    }
    fn finish_on(mut self, node: Arc<Node>, result: Result<(), String>) {
        let Some(complete) = self.completion.take() else {
            self.respond(result);
            return;
        };
        let runtime = self
            .node
            .resident_runtime
            .get()
            .expect("accepted lifecycle runtime")
            .clone();
        runtime.spawn_blocking(move || {
            let result = complete_result(node, result, complete);
            self.respond(result);
        });
    }
    fn respond(mut self, result: Result<(), String>) {
        if let Some(done) = self.done.take() {
            let _ = done.send(result);
        }
    }
}
fn complete_result(
    node: Arc<Node>,
    result: Result<(), String>,
    complete: Box<dyn FnOnce(Completion) -> Result<(), String> + Send>,
) -> Result<(), String> {
    let context = Completion {
        node,
        result: result.clone(),
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| complete(context))) {
        Ok(Ok(())) => result,
        Ok(Err(why)) => Err(why),
        Err(_) => Err(khor_catalog::msg::console_interrupted().into()),
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        let Some(complete) = self.completion.take() else {
            return;
        };
        let (node, seat, work, done) = (
            self.node.clone(),
            self._seat.clone(),
            self.work.take(),
            self.done.take(),
        );
        let runtime = node
            .resident_runtime
            .get()
            .expect("accepted lifecycle runtime")
            .clone();
        runtime.spawn_blocking(move || {
            let _physical = (seat, work);
            let result = complete_result(
                node,
                Err(khor_catalog::msg::console_interrupted().into()),
                complete,
            );
            if let Some(done) = done {
                let _ = done.send(result);
            }
        });
    }
}

/// A canceled caller does not cancel an accepted lifecycle change. The control
/// packet, physical closure, and (for IPC) reply writer retain the same seat.
pub(crate) struct Pending {
    answer: oneshot::Receiver<Result<(), String>>,
    _seat: Arc<Seat>,
}
impl Pending {
    pub(crate) async fn wait(&mut self) -> Result<(), String> {
        (&mut self.answer)
            .await
            .map_err(|_| khor_catalog::msg::app_node_stopped().to_owned())?
    }
}

impl Node {
    pub fn identity_owner(&self) -> Option<Owner> {
        self.identity_owner.get().cloned()
    }

    pub async fn reset_identity(self: &Arc<Self>, typed: &str) -> Result<(), String> {
        self.request_identity_reset(typed)?.wait().await
    }

    /// Return only acceptance to an already claimed console executor. The
    /// callback owns its durable completion; this never reports reset success.
    pub fn reset_identity_with_completion(
        self: &Arc<Self>,
        typed: &str,
        completion: impl FnOnce(Completion) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        drop(self.request_identity_reset_in(typed, Some(Box::new(completion)))?);
        Ok(())
    }

    /// The explicit cold facade retains its remove-only contract, but cannot
    /// remove a live resident's key or act on an already changed credential.
    pub fn reset_identity_cold(&self, typed: &str) -> Result<(), String> {
        crate::lock::confirm_reset(typed, self.name())?;
        let gate = crate::doc_transfer_state::RootPermit::acquire(self.root())
            .map_err(String::from)?
            .attach()
            .map_err(String::from)?;
        crate::khor_agent::runtime::require_cold_identity(self.root())?;
        check_installed(self.root(), self.device_str())?;
        let _role = claim_role(self.device_str())?;
        crate::lock::reset_identity(self.root(), typed, self.name())?;
        drop(gate);
        Ok(())
    }

    pub(crate) fn request_identity_reset(self: &Arc<Self>, typed: &str) -> Result<Pending, String> {
        self.request_identity_reset_in(typed, None)
    }
    fn request_identity_reset_in(
        self: &Arc<Self>,
        typed: &str,
        completion: Option<Box<dyn FnOnce(Completion) -> Result<(), String> + Send>>,
    ) -> Result<Pending, String> {
        crate::lock::confirm_reset(typed, self.name())?;
        self.require_serving()?;
        // Admission ends before the caller waits for retirement.
        let _admission = crate::khor_agent::runtime::enter(self.root(), &self.agent_generation)?;
        if !self
            .identity_owner
            .get()
            .is_some_and(|owner| owner.node().is_ok_and(|node| Arc::ptr_eq(&node, self)))
        {
            return Err(khor_catalog::msg::app_node_stopped().into());
        }
        static LIMIT: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();
        let global = LIMIT
            .get_or_init(|| Arc::new(Semaphore::new(4)))
            .clone()
            .try_acquire_owned()
            .map_err(|_| "ResourceLimit".to_owned())?;
        let work = crate::khor_agent::runtime::enter_control(self.root(), &self.agent_generation)?;
        if self.identity_reset_pending.swap(true, Ordering::AcqRel) {
            return Err("AgentResidentBusy".into());
        }
        let seat = Arc::new(Seat {
            node: Arc::downgrade(self),
            _global: global,
        });
        let (done, answer) = oneshot::channel();
        let control = Control {
            node: self.clone(),
            typed: typed.to_owned(),
            done: Some(done),
            _seat: seat.clone(),
            completion,
            work: Some(work),
        };
        crate::link::request_identity_reset(control)?;
        Ok(Pending {
            answer,
            _seat: seat,
        })
    }
}

pub(crate) struct Controller {
    state: watch::Sender<Phase>,
    last: Weak<Node>,
    failed: bool,
    pub(crate) web: Option<crate::face::WebStatus>,
    awaiting_ready: Option<Control>,
}
impl Controller {
    pub(crate) fn new() -> Self {
        Self {
            state: watch::Sender::new(Phase::Starting),
            last: Weak::new(),
            failed: false,
            web: None,
            awaiting_ready: None,
        }
    }
    pub(crate) fn owner(&self) -> Owner {
        Owner {
            state: self.state.subscribe(),
        }
    }
    pub(crate) fn changing(&self) {
        self.state.send_replace(Phase::Changing);
    }
    pub(crate) fn ready(&mut self, node: &Arc<Node>) {
        self.last = Arc::downgrade(node);
        self.state.send_replace(Phase::Ready(self.last.clone()));
        if let Some(control) = self.awaiting_ready.take() {
            control.finish_on(node.clone(), Ok(()));
        }
    }
    pub(crate) fn successor(&mut self, control: Control) {
        self.awaiting_ready = Some(control);
    }
    pub(crate) fn failed(&mut self, why: &str) {
        self.failed = true;
        self.state.send_replace(Phase::Failed(why.to_owned()));
        if let Some(control) = self.awaiting_ready.take() {
            control.finish(Err(why.to_owned()));
        }
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        if !self.failed {
            self.state.send_replace(Phase::Stopped(self.last.clone()));
        }
        if let Some(control) = self.awaiting_ready.take() {
            control.finish(Err(khor_catalog::msg::app_node_stopped().into()));
        }
    }
}

pub(crate) struct Transition {
    pub(crate) ticket: Restart,
    pub(crate) control: Control,
}
pub(crate) struct Successor {
    pub(crate) node: Node,
    pub(crate) admission: Serve,
    pub(crate) control: Control,
}

/// The closure retains the ticket and I/O admission even if its async waiter
/// disappears. The old role is released only after the new real role is held.
pub(crate) async fn construct(transition: Transition) -> Result<Successor, String> {
    tokio::task::spawn_blocking(move || {
        let Transition { ticket, control } = transition;
        let result = (|| {
            let physical = ticket.enter_io()?;
            let old = &control.node;
            let gate = crate::doc_transfer_state::RootPermit::acquire(old.root())
                .map_err(String::from)?
                .attach()
                .map_err(String::from)?;
            ticket.check_io()?;
            // A changed credential must never be deleted by this old request.
            check_installed(old.root(), old.device_str())?;
            crate::lock::reset_identity(old.root(), &control.typed, old.name())?;
            let (node, gate) = Node::open_identity_admitted(
                old.root().to_owned(),
                old.name(),
                old.hosts(),
                crate::ConstructionAdmission::Identity(gate),
            )?;
            if let Some(executor) = old.console_executor.get() {
                node.install_console_executor(*executor);
            }
            let role = claim_role(node.device_str())?;
            drop(physical);
            let admission = ticket.serve(&node.agent_generation, role)?;
            drop(gate);
            Ok::<_, String>((node, admission))
        })();
        match result {
            Ok((node, admission)) => Ok(Successor {
                node,
                admission,
                control,
            }),
            Err(why) => {
                control.finish(Err(why.clone()));
                Err(why)
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

fn check_installed(root: &std::path::Path, expected: &str) -> Result<(), String> {
    let key = khor_net::identity::load_existing(&crate::doctor::identity_path(root))
        .map_err(|error| error.to_string())?;
    if key.public().to_string() != expected {
        return Err("AgentResidentStaleOwner".into());
    }
    Ok(())
}

fn claim_role(device: &str) -> Result<Option<File>, String> {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    {
        crate::resident_owner::claim(device).map(Some)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = device;
        Ok(None)
    }
}

pub(crate) async fn initial_admission(
    root: PathBuf,
    expected: String,
    generation: Arc<std::sync::OnceLock<u64>>,
) -> Result<Serve, String> {
    tokio::task::spawn_blocking(move || {
        let gate = crate::doc_transfer_state::RootPermit::acquire(&root)
            .map_err(String::from)?
            .attach()
            .map_err(String::from)?;
        check_installed(&root, &expected)?;
        let role = claim_role(&expected)?;
        let mut owner = crate::khor_agent::runtime::serve(&root, &generation)?;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if let Some(role) = role {
            owner.hold_resident(role);
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        let _ = role;
        drop(gate);
        Ok(owner)
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(crate) async fn reply(
    stream: tokio::net::TcpStream,
    mut pending: Result<Pending, String>,
    by: Option<tokio::time::Instant>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let (mut reader, mut writer) = stream.into_split();
    crate::ipc::lease::within(&mut reader, by, async {
        let result = match &mut pending {
            Ok(pending) => pending.wait().await,
            Err(why) => Err(why.clone()),
        };
        let reply = match result {
            Ok(()) => crate::ipc::Reply::FaceIdentityReset,
            Err(why) => crate::ipc::Reply::Refused { why },
        };
        let frame = crate::ipc::encode_reply(&reply)?;
        crate::ipc::validate_reply(&reply, frame.len())?;
        writer
            .write_all(&frame)
            .await
            .map_err(khor_catalog::msg::cant_reply)?;
        writer
            .shutdown()
            .await
            .map_err(khor_catalog::msg::cant_close_stream)?;
        Ok(())
    })
    .await
}

/// Only an absent endpoint permits an explicit cold caller to choose its old
/// path. An older resident or uncertain exchange must never trigger a replay.
pub async fn reset_on_resident(root: &std::path::Path, typed: &str) -> Result<Option<()>, String> {
    crate::link::reset_identity_on_resident(root, typed).await
}

#[cfg(all(test, target_os = "linux"))]
#[path = "identity_lifecycle_tests.rs"]
mod tests;
