use super::*;

#[test]
fn console_origin_keeps_the_first_identity_and_existing_id_prefix_after_rekey() {
    let root = tempfile::tempdir().unwrap();
    let first = "ab".repeat(32);
    let next = "cd".repeat(32);
    assert_eq!(origin(root.path(), &first).unwrap(), first);
    assert_eq!(origin(root.path(), &next).unwrap(), first);
    assert_eq!(existing_origin(root.path()).unwrap(), Some(first.clone()));
    assert_eq!(
        fs::read(root.path().join(".khor/console/origin")).unwrap(),
        first.as_bytes()
    );
    assert!(!root.path().join(".khor/console/origin.tmp").exists());
}

#[test]
fn missing_and_corrupt_console_origins_are_not_created_or_repaired_by_reading() {
    let root = tempfile::tempdir().unwrap();
    assert_eq!(existing_origin(root.path()).unwrap(), None);
    assert!(!root.path().join(".khor").exists());
    origin(root.path(), &"ab".repeat(32)).unwrap();
    let target = root.path().join(".khor/console/origin");
    let invalid = vec![b'a'; 1024 * 1024];
    fs::write(&target, &invalid).unwrap();
    assert!(existing_origin(root.path()).is_err());
    assert!(origin(root.path(), &"cd".repeat(32)).is_err());
    assert_eq!(fs::read(target).unwrap(), invalid);
}

#[test]
fn a_legacy_receipt_keeps_its_disk_shape_and_does_not_gain_managed_origin_authority() {
    let old = Stored {
        board: crate::wide::BROADCAST.into(),
        fingerprint: "original input hash".into(),
        pid: 1,
        process_started: 100,
        private: true,
        record: CommandRecord {
            id: "command-original-1234".into(),
            owner: "ab".repeat(32),
            ..Default::default()
        },
        origin: None,
    };
    let value = serde_json::to_value(&old).unwrap();
    assert!(value.get("origin").is_none());
    let decoded: Stored = serde_json::from_value(value.clone()).unwrap();
    assert!(decoded.origin.is_none());
    assert_eq!(serde_json::to_value(decoded).unwrap(), value);
}
