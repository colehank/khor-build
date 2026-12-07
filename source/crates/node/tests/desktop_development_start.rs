//! A development window may start a foreground node only for a vacant home.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use khor_node::desktop_start::connect_development_resident;
use std::fs;

#[tokio::test]
async fn an_empty_home_is_left_for_foreground_startup() {
    let root = tempfile::tempdir().unwrap();
    assert!(!connect_development_resident(root.path()).await.unwrap());
    assert!(!root.path().join(".khor").exists());
}

#[tokio::test]
async fn an_unreadable_owner_record_prevents_foreground_startup() {
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join(".khor");
    fs::create_dir(&store).unwrap();
    let endpoint = store.join("endpoint.json");
    fs::write(&endpoint, b"{").unwrap();
    assert!(connect_development_resident(root.path()).await.is_err());
    assert_eq!(fs::read(&endpoint).unwrap(), b"{");
    assert!(!store.join("identity.key").exists());
}
