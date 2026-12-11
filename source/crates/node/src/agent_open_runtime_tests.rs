//! Runtime/receipt boundary controls; the launch callback is not a real ACP provider.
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

fn receipt(node: &Node, token: &str, launch: impl FnOnce()) -> Result<SessionId, String> {
    fenced(node.root(), token, "runtime-control".into(), |admit| {
        admit()?;
        launch();
        // An exclusive marker makes a second launch a real filesystem error.
        let _file = File::options()
            .create_new(true)
            .write(true)
            .open(node.root().join("launch-marker"))
            .map_err(|error| error.to_string())?;
        Ok(SessionId("tui/runtime-control".into()))
    })
}

fn confirmed(node: &Node, token: &str) {
    assert_eq!(
        once::made(node.root(), token).as_deref(),
        Some("tui/runtime-control")
    );
    assert_eq!(
        receipt(node, token, || panic!(
            "a receipt retry must not launch again"
        ))
        .unwrap(),
        SessionId("tui/runtime-control".into())
    );
    assert!(node.root().join("launch-marker").is_file());
}

#[test]
fn running_startup_keeps_the_actual_owner_token_receipt_and_seat_after_caller_runtime_exit() {
    let rt = runtime("agent-start-actual-owner", 2);
    let caller = runtime("agent-start-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    let token = "runtime-agent-start-running";
    let (send, receive) = std::sync::mpsc::channel();
    let release = Release(Some(send));
    let (started, ready) = std::sync::mpsc::channel();
    let request = caller.spawn(run_here(
        root.path().to_owned(),
        Some(node.clone()),
        Some(token.into()),
        move |node, token| {
            receipt(node, token.unwrap(), || {
                started
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap();
                let _ = receive.recv();
            })
        },
    ));
    assert_eq!(
        ready.recv_timeout(Duration::from_secs(5)).unwrap(),
        "agent-start-actual-owner"
    );
    assert_eq!(STARTS.available_permits(), 3);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(once::made(root.path(), token), None);
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(50), once::lock(token)).await
        })
        .is_err()
    );
    assert_eq!(STARTS.available_permits(), 3);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(release);
    until(|| STARTS.available_permits() == 4 && crate::khor_agent::runtime::idle(root.path()));
    confirmed(&node, token);
    close(&rt, root.path(), server);
    assert!(
        rt.block_on(run_here(
            root.path().to_owned(),
            Some(node),
            None,
            |_, _| -> Result<(), String> { panic!("retired owner must not start") }
        ))
        .is_err()
    );
    assert_eq!(STARTS.available_permits(), 4);
    eprintln!(
        "AGENT_START_RUNTIME actual_resident=true actual_owner_thread=true caller_runtime_ended=true original_token_seat_and_generation_retained=true original_fenced_receipt_once=true retired_owner_refused=true launch_callback_not_actual_provider=true"
    );
}

#[test]
fn accepted_startup_queued_in_the_actual_owner_pool_survives_caller_exit_without_releasing_its_token()
 {
    let rt = runtime("agent-start-actual-owner", 1);
    let caller = runtime("agent-start-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    let token = "runtime-agent-start-queued";
    let (send, receive) = std::sync::mpsc::channel();
    let release = Release(Some(send));
    let (occupied, ready) = std::sync::mpsc::channel();
    let occupy = rt.spawn_blocking(move || {
        occupied.send(()).unwrap();
        let _ = receive.recv();
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let (started, began) = std::sync::mpsc::channel();
    let request = caller.spawn(run_here(
        root.path().to_owned(),
        Some(node.clone()),
        Some(token.into()),
        move |node, token| {
            receipt(node, token.unwrap(), || {
                started
                    .send(std::thread::current().name().unwrap().to_owned())
                    .unwrap();
            })
        },
    ));
    until(|| STARTS.available_permits() == 3);
    assert!(!root.path().join("launch-marker").exists());
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    assert!(
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(50), once::lock(token)).await
        })
        .is_err()
    );
    assert_eq!(STARTS.available_permits(), 3);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    drop(release);
    rt.block_on(occupy).unwrap();
    assert_eq!(
        began.recv_timeout(Duration::from_secs(5)).unwrap(),
        "agent-start-actual-owner"
    );
    until(|| STARTS.available_permits() == 4 && crate::khor_agent::runtime::idle(root.path()));
    confirmed(&node, token);
    close(&rt, root.path(), server);
    eprintln!(
        "AGENT_START_QUEUED actual_resident=true actual_owner_pool=true accepted_before_caller_exit=true queued_original_startup_retained=true token_and_seat_and_generation_retained=true original_receipt_once=true launch_callback_not_actual_provider=true"
    );
}

#[test]
fn cancelling_before_the_original_startup_seat_is_available_does_not_launch_or_consume_a_token() {
    let rt = runtime("agent-start-actual-owner", 2);
    let caller = runtime("agent-start-foreign-caller", 1);
    let (root, node, server) = serve(&rt);
    let held = rt.block_on(STARTS.acquire_many(4)).unwrap();
    let token = "runtime-agent-start-not-admitted";
    let request = caller.spawn(run_here(
        root.path().to_owned(),
        Some(node.clone()),
        Some(token.into()),
        |_, _| -> Result<(), String> { panic!("not admitted startup must not run") },
    ));
    until(|| !crate::khor_agent::runtime::idle(root.path()));
    request.abort();
    assert!(caller.block_on(request).unwrap_err().is_cancelled());
    caller.shutdown_timeout(Duration::from_millis(100));
    until(|| crate::khor_agent::runtime::idle(root.path()));
    let token_guard = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(1), once::lock(token))
            .await
            .unwrap()
    });
    assert_eq!(once::made(root.path(), token), None);
    assert!(!root.path().join("launch-marker").exists());
    drop((held, token_guard));
    assert_eq!(STARTS.available_permits(), 4);
    close(&rt, root.path(), server);
    eprintln!(
        "AGENT_START_NOT_ADMITTED original_four_seats=true cancelled_while_waiting=true token_and_generation_released=true no_launch_or_receipt=true"
    );
}
