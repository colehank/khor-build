//! Process-local admission for resident work and observations.
//! Only an explicit new resident can advance a retired generation. Final
//! process exit additionally seals the Root against any new generation.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread::JoinHandle,
};

const ROOT_LIMIT: usize = 256;
const CALL_LIMIT: usize = 256;
#[derive(Default)]
struct Root {
    generation: u64,
    terminal: bool,
    sealed: bool,
    retired: bool,
    draining: bool,
    serving: bool,
    // An explicit lifecycle transition keeps the old resident lease until
    // its successor owns the new one. Ordinary startup cannot enter the gap.
    restarting: Option<u64>,
    // The accepted lifecycle operation also owns its physical completion.
    control: Option<u64>,
    stop_requested: bool,
    // The process role outlives a Busy/canceled serve while accepted work
    // still belongs to this Root. A retained idle Node is not its owner.
    resident: Option<std::fs::File>,
    calls: usize,
    producers: Vec<JoinHandle<()>>,
    unconfirmed: bool,
}
fn roots() -> &'static Mutex<HashMap<PathBuf, Root>> {
    static ROOTS: OnceLock<Mutex<HashMap<PathBuf, Root>>> = OnceLock::new();
    ROOTS.get_or_init(Default::default)
}
fn reserve<'a>(roots: &'a mut HashMap<PathBuf, Root>, root: &Path) -> Result<&'a mut Root, String> {
    if !roots.contains_key(root) && roots.len() >= ROOT_LIMIT {
        return Err("ResourceLimit".into());
    }
    Ok(roots.entry(root.into()).or_default())
}
/// API futures and separately registered executors or I/O closures retain
/// their own admission until their actual completion or discard.
pub(crate) struct Call(PathBuf);

pub(crate) struct ControlWork {
    root: PathBuf,
    generation: u64,
}
pub(crate) fn enter_control(
    root: &Path,
    generation: &OnceLock<u64>,
) -> Result<ControlWork, String> {
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    if state.sealed || state.terminal || generation.get() != Some(&state.generation) {
        return Err("RuntimeShutDown".into());
    }
    if !state.serving || state.control.is_some() {
        return Err("AgentResidentBusy".into());
    }
    state.control = Some(state.generation);
    Ok(ControlWork {
        root: root.into(),
        generation: state.generation,
    })
}
fn release_retired_role(state: &mut Root) {
    if state.retired
        && !state.serving
        && state.control.is_none()
        && state.calls == 0
        && state.producers.is_empty()
        && !state.unconfirmed
        && state.restarting.is_none()
    {
        state.resident = None;
    }
}
impl Drop for ControlWork {
    fn drop(&mut self) {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("lifecycle admission");
        assert_eq!(state.control, Some(self.generation));
        state.control = None;
        release_retired_role(state);
    }
}
pub(crate) fn enter(root: &Path, generation: &OnceLock<u64>) -> Result<Call, String> {
    reap_finished(root);
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    if state.sealed || *generation.get_or_init(|| state.generation) != state.generation {
        return Err("RuntimeShutDown".into());
    }
    if state.calls + state.producers.len() >= CALL_LIMIT {
        return Err("ResourceLimit".into());
    }
    state.calls += 1;
    Ok(Call(root.into()))
}
/// Account observations remain available when agent hosting is paused. They
/// still join the same shutdown barrier and cannot enter a draining/closed Root.
pub(crate) fn enter_observer(root: &Path) -> Result<Call, String> {
    enter_observer_in(root, None)
}
/// Storage work from a node that has served must stay in its own generation.
/// A cold node's I/O does not claim the generation its later serve will use.
pub(crate) fn enter_observer_for(root: &Path, generation: &OnceLock<u64>) -> Result<Call, String> {
    enter_observer_in(root, Some(generation))
}
fn enter_observer_in(root: &Path, generation: Option<&OnceLock<u64>>) -> Result<Call, String> {
    reap_finished(root);
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    if state.terminal
        || state.draining
        || state.restarting.is_some()
        || (state.control.is_some() && (!state.serving || state.sealed))
        || state.unconfirmed
        || (state.sealed && !state.retired)
        || generation
            .and_then(OnceLock::get)
            .is_some_and(|bound| *bound != state.generation)
    {
        return Err("RuntimeShutDown".into());
    }
    if state.calls + state.producers.len() >= CALL_LIMIT {
        return Err("ResourceLimit".into());
    }
    state.calls += 1;
    Ok(Call(root.into()))
}
impl Drop for Call {
    fn drop(&mut self) {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.0).expect("admitted agent call");
        state.calls -= 1;
    }
}
pub(crate) fn register_producer(root: &Path, producer: JoinHandle<()>) {
    reap_finished(root);
    // The starting API still holds its Call. Shutdown cannot observe zero calls until
    // this handle is installed, including a thread that has already finished.
    roots()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_mut(root)
        .expect("producer admission")
        .producers
        .push(producer);
}
pub(super) fn reap_finished(root: &Path) {
    let finished = {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let Some(state) = roots.get_mut(root) else {
            return;
        };
        let mut finished = Vec::new();
        let mut index = 0;
        while index < state.producers.len() {
            if state.producers[index].is_finished() {
                finished.push(state.producers.swap_remove(index));
            } else {
                index += 1;
            }
        }
        // Keep the reservation until joins finish, even when the last API
        // future went away. No root lock is held across a join.
        state.calls += 1;
        finished
    };
    for producer in finished {
        if producer.join().is_err() {
            unconfirmed(root);
        }
    }
    drop(Call(root.into()));
}
pub(crate) fn idle(root: &Path) -> bool {
    idle_in(root, None)
}
pub(crate) fn idle_for_control(root: &Path, control: &ControlWork) -> bool {
    if root != control.root {
        return false;
    }
    if !roots()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(root)
        .is_some_and(|state| state.generation == control.generation)
    {
        return false;
    }
    idle_in(root, Some(control.generation))
}
pub(crate) fn control_active(root: &Path) -> bool {
    roots()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(root)
        .is_some_and(|state| state.control.is_some())
}
fn idle_in(root: &Path, control: Option<u64>) -> bool {
    reap_finished(root);
    roots()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(root)
        .is_none_or(|state| {
            state.calls == 0
                && state.producers.is_empty()
                && !state.unconfirmed
                && state.control == control
        })
}
/// Retained after Busy, errors, and dropped async waiters. Final process exit
/// also prohibits an explicit new resident from advancing the generation.
pub(crate) fn seal(root: &Path, terminal: bool) -> Result<(), String> {
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    state.retired = false;
    state.sealed = true;
    state.terminal |= terminal;
    Ok(())
}
/// An explicit stop cancels a pending lifecycle successor. The lifecycle's
/// own drain uses seal, so it does not cancel itself.
pub(crate) fn request_stop(root: &Path, terminal: bool) -> Result<(), String> {
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    state.stop_requested = true;
    state.retired = false;
    state.sealed = true;
    state.terminal |= terminal;
    Ok(())
}
pub(crate) fn require_cold_identity(root: &Path) -> Result<(), String> {
    let roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let Some(state) = roots.get(root) else {
        return Ok(());
    };
    if state.terminal {
        return Err("RuntimeShutDown".into());
    }
    if state.serving
        || state.draining
        || state.restarting.is_some()
        || state.control.is_some()
        || state.calls != 0
        || !state.producers.is_empty()
        || state.unconfirmed
        || (state.sealed && !state.retired)
    {
        return Err("AgentResidentBusy".into());
    }
    Ok(())
}
pub(crate) fn require_constructor(root: &Path) -> Result<(), String> {
    let roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    if roots.get(root).is_some_and(|state| state.control.is_some()) {
        return Err("AgentResidentBusy".into());
    }
    Ok(())
}
/// A process/reader owner ended without a trustworthy completion receipt.
/// Retain its Root: a joined Rust thread alone cannot assert native retirement.
pub(crate) fn unconfirmed(root: &Path) {
    roots()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_mut(root)
        .expect("producer reservation")
        .unconfirmed = true;
}
pub(super) fn retired(root: &Path) {
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = roots.get_mut(root).expect("shutdown reservation");
    state.retired = true;
    if !state.serving
        && state.control.is_none()
        && state.calls == 0
        && state.producers.is_empty()
        && !state.unconfirmed
    {
        state.resident = None;
    }
}
pub(super) struct Drain(PathBuf);
pub(super) fn drain(root: &Path, terminal: bool) -> Result<Option<Drain>, String> {
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    state.sealed = true;
    state.terminal |= terminal;
    if state.draining {
        return Ok(None);
    }
    state.retired = false;
    state.draining = true;
    Ok(Some(Drain(root.into())))
}
impl Drop for Drain {
    fn drop(&mut self) {
        roots()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_mut(&self.0)
            .expect("shutdown reservation")
            .draining = false;
    }
}
/// Startup errors release only this reservation. Once listening, a canceled
/// serve future fails closed; its owner must still await normal shutdown.
pub(crate) struct Serve {
    root: PathBuf,
    listening: bool,
    generation: u64,
}
pub(crate) fn serve(root: &Path, generation: &OnceLock<u64>) -> Result<Serve, String> {
    serve_in(root, generation, None, None, None)
}

fn serve_in(
    root: &Path,
    generation: &OnceLock<u64>,
    restarting: Option<u64>,
    resident: Option<std::fs::File>,
    control: Option<u64>,
) -> Result<Serve, String> {
    reap_finished(root);
    let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
    let state = reserve(&mut roots, root)?;
    if state.terminal {
        return Err("RuntimeShutDown".into());
    }
    if restarting.is_some() && state.stop_requested {
        return Err("RuntimeShutDown".into());
    }
    if state.serving
        || state.draining
        || state.restarting != restarting
        || state.control != control
        || state.calls != 0
        || !state.producers.is_empty()
        || state.unconfirmed
        || (state.sealed && !state.retired)
    {
        return Err("AgentResidentBusy".into());
    }
    let next = if state.sealed {
        state.generation + 1
    } else {
        state.generation
    };
    if *generation.get_or_init(|| next) != next {
        return Err("AgentResidentStaleOwner".into());
    }
    state.generation = next;
    state.sealed = false;
    state.serving = true;
    state.restarting = None;
    state.stop_requested = false;
    if restarting.is_some() {
        assert!(state.resident.is_none());
        state.resident = resident;
    }
    Ok(Serve {
        root: root.into(),
        listening: false,
        generation: state.generation,
    })
}
impl Serve {
    /// The old serve must have completed its existing drain. This reservation
    /// is not an API Call: counting it as one would make its own drain busy.
    #[cfg(test)]
    pub(crate) fn begin_restart(&mut self) -> Result<Restart, String> {
        self.begin_restart_in(None)
    }
    pub(crate) fn begin_restart_for(&mut self, control: &ControlWork) -> Result<Restart, String> {
        if self.root != control.root || self.generation != control.generation {
            return Err("AgentResidentBusy".into());
        }
        self.begin_restart_in(Some(control.generation))
    }
    fn begin_restart_in(&mut self, control: Option<u64>) -> Result<Restart, String> {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("resident reservation");
        if state.terminal || state.stop_requested {
            return Err("RuntimeShutDown".into());
        }
        if !self.listening
            || state.generation != self.generation
            || !state.serving
            || !state.sealed
            || !state.retired
            || state.draining
            || state.calls != 0
            || !state.producers.is_empty()
            || state.unconfirmed
            || state.restarting.is_some()
            || state.control != control
        {
            return Err("AgentResidentBusy".into());
        }
        state.restarting = Some(self.generation);
        Ok(Restart {
            root: self.root.clone(),
            generation: self.generation,
            control,
            _resident: state.resident.take(),
        })
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(crate) fn hold_resident(&mut self, lease: std::fs::File) {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("resident reservation");
        assert!(state.serving && state.generation == self.generation && state.resident.is_none());
        state.resident = Some(lease);
    }

    pub(crate) fn listening(&mut self) -> Result<(), String> {
        if roots()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&self.root)
            .expect("resident reservation")
            .sealed
        {
            return Err("RuntimeShutDown".into());
        }
        self.listening = true;
        Ok(())
    }
}

/// Owned by the lifecycle controller across identity I/O and construction of
/// the successor. Dropping/canceling it releases the transition, while leaving
/// the old generation sealed; it never silently revives the old Node.
pub(crate) struct Restart {
    root: PathBuf,
    generation: u64,
    control: Option<u64>,
    _resident: Option<std::fs::File>,
}

impl Restart {
    /// The physical identity phase starts only after the old drain. It joins
    /// any later final shutdown, without counting against its own old drain.
    pub(crate) fn enter_io(&self) -> Result<Call, String> {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("restart reservation");
        if state.terminal || state.stop_requested {
            return Err("RuntimeShutDown".into());
        }
        if state.serving
            || state.restarting != Some(self.generation)
            || state.control != self.control
            || !state.retired
            || state.draining
            || state.calls != 0
            || !state.producers.is_empty()
            || state.unconfirmed
        {
            return Err("AgentResidentBusy".into());
        }
        state.calls += 1;
        Ok(Call(self.root.clone()))
    }

    pub(crate) fn check_io(&self) -> Result<(), String> {
        let roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get(&self.root).expect("restart reservation");
        if state.terminal || state.stop_requested {
            return Err("RuntimeShutDown".into());
        }
        if state.serving
            || state.restarting != Some(self.generation)
            || state.control != self.control
            || !state.retired
            || state.draining
            || state.calls != 1
            || state.unconfirmed
        {
            return Err("AgentResidentBusy".into());
        }
        Ok(())
    }

    /// The caller acquires the successor's real lease before this transfer.
    /// Its identity may differ, so the old lease cannot stand in for the new.
    pub(crate) fn serve(
        self,
        generation: &OnceLock<u64>,
        resident: Option<std::fs::File>,
    ) -> Result<Serve, String> {
        if self._resident.is_some() && resident.is_none() {
            return Err("AgentResidentBusy".into());
        }
        serve_in(
            &self.root,
            generation,
            Some(self.generation),
            resident,
            self.control,
        )
    }
}

impl Drop for Restart {
    fn drop(&mut self) {
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("restart reservation");
        if state.generation == self.generation && state.restarting == Some(self.generation) {
            state.restarting = None;
            if state.serving || state.control.is_some() {
                // Cancellation can race the old guard's final producer stop.
                // Give its lease back until that stop and Serve::drop finish.
                assert!(state.resident.is_none());
                state.resident = self._resident.take();
            }
        }
    }
}

#[cfg(test)]
#[path = "khor_agent_runtime_restart_tests.rs"]
mod restart_tests;
impl Drop for Serve {
    fn drop(&mut self) {
        {
            let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
            let state = roots.get_mut(&self.root).expect("resident reservation");
            if self.listening && !state.sealed {
                state.retired = false;
            }
            state.sealed |= self.listening;
        }
        if self.listening {
            // Keep this generation's serving reservation through the last
            // root-scoped stop, including after its drain marked it retired.
            // A new resident cannot advance and be stopped by this old owner.
            #[cfg(all(test, unix))]
            super::runtime_close_tests::producer_point(&self.root, "serve-final-stop");
            super::stop_local_producers(&self.root);
        }
        let mut roots = roots().lock().unwrap_or_else(|p| p.into_inner());
        let state = roots.get_mut(&self.root).expect("resident reservation");
        if state.generation == self.generation {
            state.serving = false;
            // A successful drain and the last serve stop must both finish.
            // Failed startup may release an unused role; a listening serve
            // canceled before confirmed retirement deliberately keeps it.
            if (state.retired || !self.listening)
                && state.calls == 0
                && state.control.is_none()
                && state.producers.is_empty()
                && !state.unconfirmed
            {
                state.resident = None;
            }
        }
    }
}

#[cfg(test)]
mod observer_tests {
    use super::*;

    #[test]
    fn storage_observation_keeps_pause_and_cold_start_but_rejects_stale_and_closed_nodes() {
        let root = std::env::temp_dir().join(format!(
            "khor-storage-observer-{}",
            crate::link::fresh_hex().unwrap()
        ));
        let first_generation = OnceLock::new();
        let first = serve(&root, &first_generation).unwrap();
        seal(&root, false).unwrap();
        retired(&root);
        drop(enter_observer_for(&root, &first_generation).unwrap());
        drop(first);

        let next_generation = OnceLock::new();
        drop(enter_observer_for(&root, &next_generation).unwrap());
        let next = serve(&root, &next_generation).unwrap();
        assert!(enter_observer_for(&root, &first_generation).is_err());
        drop(enter_observer_for(&root, &next_generation).unwrap());
        seal(&root, false).unwrap();
        retired(&root);
        drop(enter_observer_for(&root, &next_generation).unwrap());
        seal(&root, true).unwrap();
        assert!(enter_observer_for(&root, &next_generation).is_err());
        assert!(enter_observer_for(&root, &OnceLock::new()).is_err());
        drop(next);
        retired(&root);
        assert!(!root.exists(), "admission must not create a store");
    }

    #[test]
    fn observations_survive_a_completed_pause_but_not_drain_or_final_close() {
        let root = std::env::temp_dir().join(format!(
            "khor-observer-{}",
            crate::link::fresh_hex().unwrap()
        ));
        let generation = OnceLock::new();
        drop(enter(&root, &generation).unwrap());
        seal(&root, false).unwrap();
        assert!(
            enter_observer(&root).is_err(),
            "an incomplete close is not a pause"
        );
        retired(&root);
        let observation = enter_observer(&root).unwrap();
        assert!(!idle(&root));
        assert!(
            enter(&root, &generation).is_err(),
            "observation admission does not reopen agent execution"
        );
        drop(observation);
        assert!(idle(&root));
        let drain = drain(&root, false).unwrap().unwrap();
        assert!(enter_observer(&root).is_err());
        retired(&root);
        drop(drain);
        drop(enter_observer(&root).unwrap());
        seal(&root, true).unwrap();
        retired(&root);
        assert!(enter_observer(&root).is_err());
    }
}
