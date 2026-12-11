use super::*;
use std::fs::{File, OpenOptions, TryLockError};

fn locked(path: &Path) -> File {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    file.try_lock().unwrap();
    file
}
fn is_held(path: &Path) -> bool {
    let probe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    match probe.try_lock() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(error) => panic!("probe real resident lease: {error}"),
    }
}
fn listening(root: &Path, generation: &OnceLock<u64>) -> Serve {
    let mut owner = serve(root, generation).unwrap();
    owner.listening().unwrap();
    owner
}
fn retire(root: &Path) {
    seal(root, false).unwrap();
    retired(root);
}

#[test]
fn only_the_same_roots_control_can_be_excluded_from_its_own_generation_drain() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let ga = OnceLock::new();
    let gb = OnceLock::new();
    let owner_a = listening(a.path(), &ga);
    let owner_b = listening(b.path(), &gb);
    let control_a = enter_control(a.path(), &ga).unwrap();
    let control_b = enter_control(b.path(), &gb).unwrap();
    assert!(!idle(a.path()));
    assert!(idle_for_control(a.path(), &control_a));
    assert!(!idle_for_control(a.path(), &control_b));
    assert!(enter_control(a.path(), &ga).is_err());
    drop(control_a);
    drop(control_b);
    retire(a.path());
    retire(b.path());
    drop(owner_a);
    drop(owner_b);
}

#[test]
fn abandoning_a_transition_retains_the_real_role_until_its_control_completion_finishes() {
    let root = tempfile::tempdir().unwrap();
    let lease = root.path().join("control-role");
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&lease));
    let control = enter_control(root.path(), &generation).unwrap();
    retire(root.path());
    assert!(owner.begin_restart().is_err());
    let transition = owner.begin_restart_for(&control).unwrap();
    drop(owner);
    drop(transition);
    assert!(is_held(&lease));
    assert!(!idle(root.path()));
    assert!(serve(root.path(), &OnceLock::new()).is_err());
    drop(control);
    assert!(!is_held(&lease));
    assert!(idle(root.path()));
}

#[test]
fn successor_readiness_does_not_allow_another_control_or_reuse_the_old_drain_exemption() {
    let root = tempfile::tempdir().unwrap();
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    let control = enter_control(root.path(), &generation).unwrap();
    retire(root.path());
    let transition = owner.begin_restart_for(&control).unwrap();
    drop(owner);
    let next_generation = OnceLock::new();
    let mut next = transition.serve(&next_generation, None).unwrap();
    next.listening().unwrap();
    assert!(!idle_for_control(root.path(), &control));
    assert!(enter_control(root.path(), &next_generation).is_err());
    assert!(next.begin_restart_for(&control).is_err());
    drop(control);
    let second = enter_control(root.path(), &next_generation).unwrap();
    drop(second);
    retire(root.path());
    drop(next);
}

#[test]
fn a_final_stop_keeps_the_real_role_for_the_registered_control_even_after_native_retirement() {
    let root = tempfile::tempdir().unwrap();
    let lease = root.path().join("final-control-role");
    let generation = OnceLock::new();
    let owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&lease));
    let control = enter_control(root.path(), &generation).unwrap();
    request_stop(root.path(), true).unwrap();
    retired(root.path());
    drop(owner);
    assert!(!idle(root.path()));
    assert!(is_held(&lease));
    drop(control);
    assert!(!is_held(&lease));
    assert!(serve(root.path(), &OnceLock::new()).is_err());
}

#[test]
fn physical_identity_io_starts_after_final_stop_and_cannot_be_admitted_twice() {
    let root = tempfile::tempdir().unwrap();
    let old_generation = OnceLock::new();
    let mut owner = listening(root.path(), &old_generation);
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    assert_eq!(
        transition.enter_io().err().as_deref(),
        Some("AgentResidentBusy")
    );
    drop(owner);
    let physical = transition.enter_io().unwrap();
    assert!(!idle(root.path()));
    transition.check_io().unwrap();
    assert_eq!(
        transition.enter_io().err().as_deref(),
        Some("AgentResidentBusy")
    );
    assert!(serve(root.path(), &OnceLock::new()).is_err());
    drop(physical);
    assert!(idle(root.path()));
    let next = transition.serve(&OnceLock::new(), None).unwrap();
    drop(next);
}

#[test]
fn final_stop_observes_active_identity_io_and_prevents_successor_even_after_it_finishes() {
    let root = tempfile::tempdir().unwrap();
    let old_generation = OnceLock::new();
    let mut owner = listening(root.path(), &old_generation);
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    let physical = transition.enter_io().unwrap();
    request_stop(root.path(), true).unwrap();
    assert!(!idle(root.path()));
    assert_eq!(transition.check_io().unwrap_err(), "RuntimeShutDown");
    drop(physical);
    retired(root.path());
    assert_eq!(
        transition.serve(&OnceLock::new(), None).err().as_deref(),
        Some("RuntimeShutDown")
    );
    assert!(serve(root.path(), &OnceLock::new()).is_err());
}

#[test]
fn an_explicit_nonterminal_stop_cancels_rekey_but_a_later_explicit_start_can_acquire_a_generation()
{
    let root = tempfile::tempdir().unwrap();
    let old_generation = OnceLock::new();
    let mut owner = listening(root.path(), &old_generation);
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    request_stop(root.path(), false).unwrap();
    retired(root.path());
    assert_eq!(
        transition.enter_io().err().as_deref(),
        Some("RuntimeShutDown")
    );
    assert_eq!(
        transition.serve(&OnceLock::new(), None).err().as_deref(),
        Some("RuntimeShutDown")
    );
    let generation = OnceLock::new();
    drop(serve(root.path(), &generation).unwrap());
    assert_eq!(
        *generation.get().unwrap(),
        old_generation.get().unwrap() + 1
    );
}

#[test]
fn identity_transition_cannot_start_before_the_old_physical_calls_retire() {
    let root = tempfile::tempdir().unwrap();
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    assert_eq!(
        owner.begin_restart().err().as_deref(),
        Some("AgentResidentBusy")
    );
    let physical = enter_observer_for(root.path(), &generation).unwrap();
    retire(root.path());
    assert_eq!(
        owner.begin_restart().err().as_deref(),
        Some("AgentResidentBusy")
    );
    assert!(!idle(root.path()));
    drop(physical);
    assert!(idle(root.path()));
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    drop(transition);
}

#[test]
fn identity_transition_keeps_both_real_lease_and_generation_fences_until_successor_admission() {
    let root = tempfile::tempdir().unwrap();
    let old_lease = root.path().join("old-identity-role");
    let new_lease = root.path().join("new-identity-role");
    let old_generation = OnceLock::new();
    let mut owner = listening(root.path(), &old_generation);
    // Use the real OS lease on every platform, including mobile test hosts.
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&old_lease));
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    assert!(is_held(&old_lease));
    assert!(serve(root.path(), &OnceLock::new()).is_err());
    assert!(enter_observer_for(root.path(), &old_generation).is_err());
    assert!(owner.begin_restart().is_err());
    drop(owner);
    assert!(is_held(&old_lease));
    assert!(serve(root.path(), &OnceLock::new()).is_err());
    assert!(enter_observer(root.path()).is_err());
    let successor_lease = locked(&new_lease);
    let next_generation = OnceLock::new();
    let mut successor = transition
        .serve(&next_generation, Some(successor_lease))
        .unwrap();
    successor.listening().unwrap();
    assert!(!is_held(&old_lease));
    assert!(is_held(&new_lease));
    assert_eq!(
        next_generation.get().unwrap(),
        &(old_generation.get().unwrap() + 1)
    );
    assert!(enter_observer_for(root.path(), &old_generation).is_err());
    drop(enter_observer_for(root.path(), &next_generation).unwrap());
    retire(root.path());
    drop(successor);
    assert!(!is_held(&new_lease));
}

#[test]
fn abandoning_identity_transition_never_revives_the_sealed_old_generation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("resident-role");
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&path));
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    assert!(is_held(&path));
    drop(transition);
    assert!(!is_held(&path));
    assert!(enter(root.path(), &generation).is_err());
    let next_generation = OnceLock::new();
    let successor = serve(root.path(), &next_generation).unwrap();
    assert_eq!(
        next_generation.get().unwrap(),
        &(generation.get().unwrap() + 1)
    );
    retire(root.path());
    drop(successor);
}

#[test]
fn premature_successor_or_cancelled_transition_keeps_the_old_lease_through_its_final_stop() {
    let root = tempfile::tempdir().unwrap();
    let old_lease = root.path().join("old-role");
    let new_lease = root.path().join("new-role");
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&old_lease));
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    assert_eq!(
        transition
            .serve(&OnceLock::new(), Some(locked(&new_lease)))
            .err()
            .as_deref(),
        Some("AgentResidentBusy")
    );
    assert!(is_held(&old_lease));
    assert!(!is_held(&new_lease));
    let cancelled = owner.begin_restart().unwrap();
    drop(cancelled);
    assert!(is_held(&old_lease));
    drop(owner);
    assert!(!is_held(&old_lease));
}

#[test]
fn final_process_shutdown_wins_over_a_pending_identity_transition() {
    let root = tempfile::tempdir().unwrap();
    let old_lease = root.path().join("old-role");
    let new_lease = root.path().join("new-role");
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&old_lease));
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    seal(root.path(), true).unwrap();
    assert_eq!(
        transition
            .serve(&OnceLock::new(), Some(locked(&new_lease)))
            .err()
            .as_deref(),
        Some("RuntimeShutDown")
    );
    assert!(!is_held(&old_lease) && !is_held(&new_lease));
    assert!(serve(root.path(), &OnceLock::new()).is_err());
    assert!(enter_observer(root.path()).is_err());
}

#[test]
fn stale_identity_owner_cannot_admit_itself_as_the_successor() {
    let root = tempfile::tempdir().unwrap();
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    assert_eq!(
        transition.serve(&generation, None).err().as_deref(),
        Some("AgentResidentStaleOwner")
    );
    assert!(enter(root.path(), &generation).is_err());
    let next_generation = OnceLock::new();
    let successor = serve(root.path(), &next_generation).unwrap();
    assert_eq!(
        next_generation.get().unwrap(),
        &(generation.get().unwrap() + 1)
    );
    retire(root.path());
    drop(successor);
}

#[test]
fn identity_transition_requires_a_new_real_role_before_releasing_the_old_role() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("resident-role");
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    roots()
        .lock()
        .unwrap()
        .get_mut(root.path())
        .unwrap()
        .resident = Some(locked(&path));
    retire(root.path());
    let transition = owner.begin_restart().unwrap();
    let next_generation = OnceLock::new();
    assert_eq!(
        transition.serve(&next_generation, None).err().as_deref(),
        Some("AgentResidentBusy")
    );
    assert!(next_generation.get().is_none());
    assert!(is_held(&path));
    drop(owner);
    assert!(!is_held(&path));
}

#[test]
fn identity_transition_cannot_bypass_a_still_owned_drain() {
    let root = tempfile::tempdir().unwrap();
    let generation = OnceLock::new();
    let mut owner = listening(root.path(), &generation);
    let draining = drain(root.path(), false).unwrap().unwrap();
    retired(root.path());
    assert_eq!(
        owner.begin_restart().err().as_deref(),
        Some("AgentResidentBusy")
    );
    drop(draining);
    let transition = owner.begin_restart().unwrap();
    drop(owner);
    drop(transition);
}
