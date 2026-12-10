//! Real selected owners for close/recovery; constructor fences forbid a replacement Node.
#![cfg(target_os = "linux")]
#[path = "support/foreground_owner.rs"]
mod fixture;
use fixture::{Served, runtime};
use khor_core::{SessionId, recovery::RecoveryExecution};
use khor_gui_core::{
    agents::{RecoveryResult, RecoveryToken, ShellRunResult},
    client::Client,
};
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};
fn bad_token() -> RecoveryToken {
    RecoveryToken {
        epoch: "01".into(),
        nonce: "a".repeat(32),
    }
}
fn shell(owner: &Served<'_>) -> SessionId {
    let live = khor_node::live::LiveKind::new(owner.root.0.clone(), owner.node.device());
    let id = SessionId("shell/1021324354657687".into());
    live.register(
        &id,
        khor_core::kind::SHELL,
        "private ended Shell",
        None,
        None,
    )
    .unwrap();
    live.record_exit(&id, 0).unwrap();
    id
}
async fn controls(client: &Client, owner: &Served<'_>, id: &SessionId) {
    let identity = fs::read(owner.root.0.join(".khor/identity.key")).unwrap();
    let offer = client
        .session_recovery(owner.node.device_str(), &id.0)
        .await
        .unwrap();
    assert_eq!(offer.home, owner.node.device_str());
    assert_eq!(offer.id, *id);
    assert_eq!(offer.execution, RecoveryExecution::Ended);
    assert!(matches!(
        client
            .recover_session(owner.node.device_str(), &id.0, None, bad_token())
            .await
            .unwrap(),
        RecoveryResult::Refused { .. }
    ));
    assert!(matches!(
        client
            .new_shell_run(
                owner.node.device_str(),
                &id.0,
                Some(&id.0),
                bad_token(),
                None
            )
            .await
            .unwrap(),
        ShellRunResult::Refused { .. }
    ));
    let absent = "shell/9988776655443322";
    assert_eq!(
        client.close_session(absent).await.unwrap_err(),
        khor_catalog::msg::no_such_session(absent)
    );
    assert_eq!(
        fs::read(owner.root.0.join(".khor/identity.key")).unwrap(),
        identity
    );
    assert!(!owner.root.0.join(".khor/shell-opened").exists());
    assert!(!owner.root.0.join(".khor/import-actions").exists());
}
#[test]
fn close_and_recovery_use_the_actual_node_without_metadata_or_another_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recovery-owned");
    let id = shell(&owner);
    let fence = owner.fence_without_metadata();
    rt.block_on(controls(&owner.client, &owner, &id));
    assert!(!owner.root.0.join(".khor/endpoint.json").exists());
    drop(fence);
}
#[test]
fn external_close_and_recovery_reach_the_published_owner_before_any_constructor() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recovery-external");
    let id = shell(&owner);
    let client = fixture::external(&owner.root);
    let fence = owner.fence();
    rt.block_on(controls(&client, &owner, &id));
    assert!(client.node().unwrap().is_none());
    drop(fence);
}
#[test]
fn shared_close_and_recovery_keep_the_supplied_node_and_leave_another_root_untouched() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recovery-shared");
    let id = shell(&owner);
    let caller = fixture::Scratch::new("recovery-caller");
    let fence = owner.fence_without_metadata();
    for (command, payload) in [
        (
            "session_recovery",
            json!({"home_id":owner.node.device_str(),"id":id.0}),
        ),
        (
            "recover_session",
            json!({"home_id":owner.node.device_str(),"id":id.0,"token":bad_token()}),
        ),
        (
            "new_shell_run",
            json!({"home_id":owner.node.device_str(),"id":id.0,"expected_run":id.0,"token":bad_token()}),
        ),
    ] {
        let raw = khor_gui_core::api::answer_on(
            rt.handle(),
            &caller.0,
            Some(&owner.node),
            command,
            payload,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&raw).unwrap();
        if command == "session_recovery" {
            assert_eq!(value["home"], owner.node.device_str());
            assert_eq!(value["id"], id.0);
        } else {
            assert_eq!(value["kind"], "refused");
        }
        assert!(!caller.0.join(".khor").exists());
    }
    let absent = "shell/9988776655443322";
    let error = khor_gui_core::api::answer_on(
        rt.handle(),
        &caller.0,
        Some(&owner.node),
        "close_session",
        json!({"id":absent}),
    )
    .unwrap_err();
    assert_eq!(error, khor_catalog::msg::no_such_session(absent));
    assert!(!caller.0.join(".khor").exists());
    drop(fence);
}
fn replacement(root: &std::path::Path) -> std::net::TcpListener {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.join(".khor/endpoint.json"),json!({"id":"09".repeat(32),"addrs":[],"pid":std::process::id(),"ipc_port":listener.local_addr().unwrap().port(),"ipc_cookie":"fixture-only-recovery-replacement"}).to_string()).unwrap();
    listener
}
async fn refused(client: &Client, home: &str, id: &str) {
    assert!(client.close_session(id).await.is_err());
    assert!(client.session_recovery(home, id).await.is_err());
    assert!(
        client
            .recover_session(home, id, None, bad_token())
            .await
            .is_err()
    );
    assert!(
        client
            .new_shell_run(home, id, Some(id), bad_token(), None)
            .await
            .is_err()
    );
}
#[test]
fn retired_close_and_recovery_refuse_native_shared_and_direct_calls_without_replacement_contact() {
    let rt = runtime();
    let mut owner = Served::start_isolated(&rt, "recovery-retired");
    let id = shell(&owner);
    owner.close();
    let listener = replacement(&owner.root.0);
    let began = Instant::now();
    rt.block_on(refused(&owner.client, owner.node.device_str(), &id.0));
    assert!(
        rt.block_on(owner.node.session_recovery_on(owner.node.device_str(), &id))
            .is_err()
    );
    assert!(
        rt.block_on(
            owner
                .node
                .recover_session_on(owner.node.device_str(), &id, None, bad_token())
        )
        .is_err()
    );
    assert!(
        rt.block_on(owner.node.new_shell_run_on(
            owner.node.device_str(),
            &id,
            Some(&id.0),
            bad_token(),
            None
        ))
        .is_err()
    );
    assert!(
        rt.block_on(owner.node.close_session_resident(id.clone()))
            .is_err()
    );
    for command in [
        "session_recovery",
        "recover_session",
        "new_shell_run",
        "close_session",
    ] {
        assert!(khor_gui_core::api::answer_on(rt.handle(),&owner.root.0,Some(&owner.node),command,json!({"home_id":owner.node.device_str(),"id":id.0,"expected_run":id.0,"token":bad_token()})).is_err());
    }
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[test]
fn starting_failed_stopped_and_absent_external_recovery_create_no_node_metadata() {
    let rt = runtime();
    let root = fixture::Scratch::new("recovery-unavailable");
    let home = "09".repeat(32);
    let id = "shell/1021324354657687";
    let (client, startup) = Client::starting(root.0.clone());
    rt.block_on(refused(&client, &home, id));
    startup.finished(Err("fixture startup failed".into()));
    rt.block_on(refused(&client, &home, id));
    let (client, startup) = Client::starting(root.0.clone());
    startup.finished(Ok(()));
    rt.block_on(refused(&client, &home, id));
    // Use a valid token for the absent External case: validation refusal is not evidence of reaching absence.
    let external = fixture::external(&root);
    let token = || RecoveryToken {
        epoch: "1".into(),
        nonce: "a".repeat(32),
    };
    assert!(rt.block_on(external.close_session(id)).is_err());
    assert!(rt.block_on(external.session_recovery(&home, id)).is_err());
    assert!(
        rt.block_on(external.recover_session(&home, id, None, token()))
            .is_err()
    );
    assert!(
        rt.block_on(external.new_shell_run(&home, id, Some(id), token(), None))
            .is_err()
    );
    assert!(!root.0.join(".khor").exists());
}
#[test]
fn serving_recovery_and_close_ignore_a_reachable_replacement_publication() {
    let rt = runtime();
    let owner = Served::start_isolated(&rt, "recovery-replacement");
    let id = shell(&owner);
    let listener = replacement(&owner.root.0);
    let fence = owner.fence();
    rt.block_on(controls(&owner.client, &owner, &id));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(fence);
}
