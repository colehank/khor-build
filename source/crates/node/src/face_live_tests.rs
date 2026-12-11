use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
#[test]
fn face_activity_changes_actual_memory_without_publication_and_refuses_after_retirement() {
    let rt = runtime("live-activity-owner", 2);
    let (root, node, server) = serve(&rt);
    let path = root.path().join(".khor/endpoint.json");
    let publication = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    rt.block_on(face_here(node.clone(), false)).unwrap();
    assert!(!node.face_here());
    rt.block_on(face_here(node.clone(), true)).unwrap();
    assert!(node.face_here());
    rt.block_on(face_here(node.clone(), false)).unwrap();
    assert!(!node.face_here());
    assert!(
        rt.block_on(visit(node.clone(), "no-such-private-live-machine".into()))
            .is_err()
    );
    assert!(!path.exists());
    std::fs::write(&path, publication).unwrap();
    until(|| crate::khor_agent::runtime::idle(root.path()));
    close(&rt, root.path(), server);
    assert!(rt.block_on(face_here(node.clone(), true)).is_err());
    assert!(!node.face_here());
    eprintln!(
        "LIVE_ACTIVITY actual_face_seen_memory=true original_noted_and_refused_replies=true endpoint_absent=true retained_arc_refused_after_retirement=true"
    );
}
