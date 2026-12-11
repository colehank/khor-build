use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, serve_hosting, until};

#[test]
fn an_inherited_device_edit_deadline_expires_before_admission_and_never_writes_later() {
    let rt = runtime("device-edit-owner", 2);
    let caller = runtime("device-edit-caller", 1);
    let (root, node, server) = serve(&rt);
    let original = node.shown_name();
    let active = caller.block_on(DEVICE_EDITS.acquire()).unwrap();
    let result = caller.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            crate::deadline::scope(
                tokio::time::Instant::now() + std::time::Duration::from_millis(30),
                resident_device(
                    node.clone(),
                    DeviceEdit::Rename {
                        id: node.device_str().into(),
                        name: "expired late rename".into(),
                    },
                ),
            ),
        )
        .await
        .unwrap()
    });
    assert!(result.is_err());
    assert_eq!(DEVICE_WAITING.available_permits(), 8);
    drop(active);
    until(|| crate::khor_agent::runtime::idle(root.path()));
    assert_eq!(node.shown_name(), original);
    assert_eq!(DEVICE_EDITS.available_permits(), 1);
    close(&rt, root.path(), server);
    eprintln!(
        "FACE_DEVICE_DEADLINE actual_serve=true inherited_absolute_deadline=true no_physical_admission=true no_late_rename=true waiters_and_generation_restored=true"
    );
}

#[test]
fn eight_cancelled_session_edits_leave_no_late_rename_and_restore_the_real_owner() {
    let rt = runtime("session-edit-owner", 2);
    let caller = runtime("session-edit-caller", 1);
    let (root, node, server) = serve_hosting(&rt);
    let id = node
        .open_ephemeral("shell", "original before queued edits")
        .unwrap();
    let active = caller.block_on(SESSION_EDITS.acquire()).unwrap();
    let mut pending = Vec::new();
    for _ in 0..8 {
        pending.push(caller.spawn(resident_session(
            node.clone(),
            id.clone(),
            SessionEdit::Rename("cancelled late edit".into()),
        )));
    }
    until(|| SESSION_WAITING.available_permits() == 0);
    assert_eq!(
        caller
            .block_on(resident_session(
                node.clone(),
                id.clone(),
                SessionEdit::Pin(true)
            ))
            .unwrap_err(),
        khor_catalog::msg::storage_io_busy()
    );
    for request in pending {
        request.abort();
        assert!(caller.block_on(request).unwrap_err().is_cancelled());
    }
    until(|| {
        SESSION_WAITING.available_permits() == 8 && crate::khor_agent::runtime::idle(root.path())
    });
    assert!(
        node.sessions()
            .unwrap()
            .iter()
            .any(|row| row.session.id == id && row.session.title == "original before queued edits")
    );
    drop(active);
    caller
        .block_on(resident_session(
            node.clone(),
            id.clone(),
            SessionEdit::Rename("original admitted after cancellation".into()),
        ))
        .unwrap();
    assert!(
        node.sessions()
            .unwrap()
            .iter()
            .any(|row| row.session.id == id
                && row.session.title == "original admitted after cancellation")
    );
    assert_eq!(SESSION_EDITS.available_permits(), 1);
    assert_eq!(SESSION_WAITING.available_permits(), 8);
    close(&rt, root.path(), server);
    eprintln!(
        "FACE_SESSION_WAIT actual_serve=true eight_waiters=true ninth_busy_without_write=true all_cancelled_no_late_rename=true following_original_edit_completed=true"
    );
}
