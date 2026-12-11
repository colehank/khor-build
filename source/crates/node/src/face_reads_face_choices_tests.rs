use super::*;
use serde_json::json;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn owned_node() -> (tempfile::TempDir, Arc<Node>) {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".khor")).unwrap();
    let mut policy = crate::NetworkPolicy::self_hosted();
    policy.mdns = false;
    std::fs::write(
        root.path().join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node =
        Arc::new(Node::open_hosting(root.path().to_owned(), "usage-agent-owner", false).unwrap());
    let mut style = AvatarStyle::default();
    style.palette = PRESETS.last().unwrap().palette();
    style.variant = *Variant::ALL.last().unwrap();
    style.shape = *FaceShape::ALL.last().unwrap();
    node.set_avatar_style_of(node.device_str(), &style).unwrap();
    (root, node)
}

#[test]
fn actual_styles_complete_previews_and_named_wire_remain_identical() {
    let rt = runtime();
    let (_root, node) = owned_node();
    let expected = node
        .face_under_for(
            node.device_str(),
            &node
                .checked_avatar_style_of(node.device_str())
                .unwrap()
                .unwrap(),
        )
        .unwrap();
    let view = rt
        .block_on(resident_face_choices(node.clone(), String::new()))
        .unwrap();
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["face"], serde_json::to_value(expected).unwrap());
    assert_eq!(json.as_object().unwrap().len(), 8);
    let explicit = rt
        .block_on(resident_face_choices(
            node.clone(),
            node.device_str().to_owned(),
        ))
        .unwrap();
    assert_eq!(serde_json::to_value(explicit).unwrap(), json);
    let why = node
        .checked_avatar_style_of("missing-face-target")
        .unwrap_err();
    assert_eq!(
        rt.block_on(resident_face_choices(node, "missing-face-target".into()))
            .unwrap_err(),
        why
    );
    let encoded =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceChoices { view: view.clone() }).unwrap();
    let crate::ipc::Reply::FaceChoices { view: decoded } = crate::proto::decode(&encoded).unwrap()
    else {
        panic!("face choices reply required")
    };
    assert_eq!(serde_json::to_value(decoded).unwrap(), json);
    let mut large = view;
    large.colors[0] = "x".repeat(crate::proto::MAX_FRAME);
    let encoded =
        crate::ipc::encode_reply(&crate::ipc::Reply::FaceChoices { view: large }).unwrap();
    assert!(matches!(
        crate::proto::decode::<crate::ipc::Reply>(&encoded).unwrap(),
        crate::ipc::Reply::FaceReadTooLarge
    ));
    eprintln!(
        "FACE_CHOICES_WIRE actual_nondefault_face=true original_all_fields=true original_empty_and_unknown_target=true original_frame_limit=true bounded_encoder=true"
    );
}
#[test]
fn face_preview_waiting_obeys_the_original_absolute_deadline_without_detaching() {
    let rt = runtime();
    let (_root, node) = owned_node();
    let waiting = JOURNAL_WAITING.available_permits();
    let seats = READS.try_acquire_many(READ_SLOTS as u32).unwrap();
    let result = rt.block_on(crate::deadline::scope(
        tokio::time::Instant::now() + Duration::from_millis(30),
        resident_face_choices(node.clone(), String::new()),
    ));
    assert!(result.is_err());
    assert_eq!(READS.available_permits(), 0);
    assert_eq!(JOURNAL_WAITING.available_permits(), waiting);
    drop(seats);
    assert!(
        rt.block_on(resident_face_choices(node, String::new()))
            .is_ok()
    );
    assert_eq!(READS.available_permits(), READ_SLOTS);
    eprintln!(
        "FACE_CHOICES_DEADLINE actual_public_resident_query=true real_four_seats_held=true absolute_deadline=true queued_caller_not_detached=true waiting_and_physical_seats_restored=true"
    );
}
#[test]
fn an_unframeable_target_does_not_initialize_another_identity() {
    let rt = runtime();
    let root = tempfile::tempdir().unwrap();
    assert!(
        rt.block_on(face_choices(
            root.path(),
            &"x".repeat(crate::proto::MAX_FRAME)
        ))
        .is_err()
    );
    assert!(!root.path().join(".khor/identity.key").exists());
    eprintln!(
        "FACE_CHOICES_REQUEST_LIMIT original_frame_limit=true oversized_request_no_identity=true"
    );
}
