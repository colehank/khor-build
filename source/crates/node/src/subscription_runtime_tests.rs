//! Real resident runtime controls; run serially with the original lane controls.
use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, until};
use std::time::Duration;

#[path = "agent_runtime_test_util.rs"]
mod util;
use util::serve;

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}

fn prepare(_node: &Node) {
    assert!(
        !crate::quota::as_the_account(),
        "subscription controls require a private HOME"
    );
}
fn original_write(node: &Node) -> Result<(), String> {
    node.subscriptions_with_login(
        Action::Import {
            provider: "codex".into(),
        },
        |provider| provider.id == "codex",
    )
    .map(|_| ())
}
fn has_write(node: &Node) -> bool {
    node.accounts()
        .unwrap()
        .iter()
        .any(|account| account.provider.word() == "codex" && account.kind.is_sub())
}

#[test]
fn a_real_write_runs_on_its_resident_and_retains_the_generation_after_the_caller_runtime_ends() {
    let rt = runtime("subscription-actual-owner", 2);
    let caller = runtime("subscription-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    prepare(&node);
    let (send, receive) = std::sync::mpsc::channel();
    let release = Release(Some(send));
    let (started, ready) = std::sync::mpsc::channel();
    let request = caller.spawn(physical(node.clone(), true, move |node| {
        started
            .send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        let _ = receive.recv();
        original_write(node)
    }));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "subscription-actual-owner"
    );
    assert_eq!(WORK.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(WORK.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert!(!has_write(&node));
    drop(release);
    until(|| WORK.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path()));
    assert!(has_write(&node));
    assert_eq!(WAITING.available_permits(), 8);
    close(&rt, root.path(), server);
    let touched = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = touched.clone();
    assert!(
        rt.block_on(physical(node, true, move |_| {
            observed.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }))
        .is_err()
    );
    assert!(!touched.load(std::sync::atomic::Ordering::SeqCst));
    eprintln!(
        "SUBSCRIPTION_RESIDENT_RUNTIME actual_resident=true actual_owner_thread=true foreign_caller_ended=true original_write_finished=true generation_and_physical_seat_held=true retired_owner_refused=true"
    );
}

#[test]
fn a_cancelled_write_in_the_actual_owner_pool_is_discarded_without_changing_the_original_store() {
    let rt = runtime("subscription-actual-owner", 1);
    let caller = runtime("subscription-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    prepare(&node);
    let (send, receive) = std::sync::mpsc::channel();
    let release = Release(Some(send));
    let (started, ready) = std::sync::mpsc::channel();
    let occupy = rt.spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = receive.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let request = caller.spawn(physical(node.clone(), true, original_write));
    until(|| WORK.available_permits() == 0);
    assert!(!has_write(&node));
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(WORK.available_permits(), 0);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(release);
    rt.block_on(occupy).unwrap();
    until(|| WORK.available_permits() == 1 && crate::khor_agent::runtime::idle(root.path()));
    assert!(!has_write(&node));
    assert_eq!(WAITING.available_permits(), 8);
    close(&rt, root.path(), server);
    eprintln!(
        "SUBSCRIPTION_RESIDENT_RUNTIME_QUEUED actual_resident=true actual_owner_pool=true cancelled_before_physical_start=true no_late_original_write=true generation_and_seats_released_on_discard=true"
    );
}
