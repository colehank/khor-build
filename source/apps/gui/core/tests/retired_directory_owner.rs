//! Keep the actual Arc after serve ends: a weak-client failure is not this test.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use serde_json::json;

#[test]
fn retained_actual_node_refuses_directory_edits_after_serve_has_closed() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "retained-directory-owner");
    let identity = std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let live = owner.root.0.join("live.txt");
    rt.block_on(
        owner
            .client
            .edit_directory("", khor_node::DirectoryEdit::Touch(live.to_str().unwrap())),
    )
    .unwrap();
    assert!(live.is_file());
    owner.close();
    assert!(std::sync::Arc::ptr_eq(
        &owner.node,
        &owner.client.node().unwrap().unwrap()
    ));
    assert!(owner.node.require_serving().is_err());
    let replacement = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    replacement.set_nonblocking(true).unwrap();
    std::fs::write(owner.root.0.join(".khor/endpoint.json"), json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":replacement.local_addr().unwrap().port(),"ipc_cookie":"replacement"}).to_string()).unwrap();
    let late = owner.root.0.join("late.txt");
    let result = rt.block_on(
        owner
            .client
            .edit_directory("", khor_node::DirectoryEdit::Touch(late.to_str().unwrap())),
    );
    owner.root.observe(json!({"case":"actual-retained-directory-owner","sameActualArcRetained":true,"actualServeReturnedClosed":true,"liveWriteSucceeded":live.is_file(),"lateResult":result,"lateFileExists":late.exists(),"identityKept":std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap()==identity}));
    assert!(result.is_err());
    assert!(!late.exists());
    assert!(live.is_file());
    assert_eq!(
        std::fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert_eq!(
        replacement.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
