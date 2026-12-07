//! A refused admitted constructor must not leave a detached account write.
use std::{fs, path::PathBuf};

use khor_node::{AccountKind, Node, Provider};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_refused_foreground_constructor_never_registers_after_the_gate_opens() {
    let root = Scratch(std::env::temp_dir().join(format!(
        "khor-account-cancel-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    )));
    let node = Node::open_hosting(root.0.clone(), "account-cancel", false).unwrap();
    let original = node
        .register_account(
            "original",
            Provider::Deepseek,
            AccountKind::Bill,
            None,
            "fixture-only-original-key",
            None,
        )
        .unwrap()
        .id;
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.lock().unwrap();
    let refused_open = Node::try_open(root.0.clone())
        .err()
        .expect("the actual OS fence must refuse construction");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let refused = rt.block_on(khor_gui_core::register_account(
        &root.0,
        "cancelled",
        "deepseek",
        "bill",
        None,
        "fixture-only-cancelled-key",
        None,
    ));
    // The OS trust fence is synchronous after local root admission. It
    // refuses at its original deadline; it is not the cancellable root queue.
    assert_eq!(refused.unwrap_err(), refused_open);
    drop(gate);
    // Drain all blocking jobs before checking, so a detached legacy write
    // cannot merely finish just after an optimistic timed observation.
    drop(rt);
    let rows = node.accounts().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, original);
    assert_eq!(fs::read_dir(root.0.join(".khor/keys")).unwrap().count(), 1);
}
