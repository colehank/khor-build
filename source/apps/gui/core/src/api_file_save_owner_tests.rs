use super::*;
use khor_node::Node;
use serde_json::json;
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

#[test]
fn borrowed_and_owned_text_requests_both_keep_the_supplied_actual_writer_with_no_publication() {
    let root = std::env::temp_dir().join(format!(
        "khor-shared-save-{}",
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir_all(root.join(".khor")).unwrap();
    fs::write(
        root.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let node = Node::open_hosting(root.clone(), "shared-save-owner", false).unwrap();
    let (send, receive) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        send.send(node.clone()).ok();
        khor_node::face::WebStatus::Disabled
    }));
    let node: Arc<Node> = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let by = Instant::now() + Duration::from_secs(8);
    let publication = loop {
        if let Ok(bytes) = fs::read(root.join(".khor/endpoint.json")) {
            if serde_json::from_slice::<serde_json::Value>(&bytes)
                .is_ok_and(|v| v["web"]["state"] == "disabled")
            {
                break bytes;
            }
        }
        assert!(Instant::now() < by);
        std::thread::sleep(Duration::from_millis(10));
    };
    let fence = fs::File::options()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    let by = Instant::now() + Duration::from_secs(8);
    loop {
        match fence.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("constructor fence: {e}"),
        }
    }
    assert!(Node::try_open(root.clone()).is_err());
    fs::remove_file(root.join(".khor/endpoint.json")).unwrap();
    let path = root.join("actual-text.txt");
    let first = json!({"machine":"","path":path.display().to_string(),"was":"","text":"original owned text"});
    let owned = answer_with(
        RuntimeDriver::Handle(rt.handle()),
        &root,
        Some(&node),
        None,
        "write_text",
        Cow::Owned(first),
    )
    .unwrap();
    let receipt: serde_json::Value = serde_json::from_str(&owned).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"original owned text");
    let next = json!({"machine":"","path":path.display().to_string(),"was":receipt["digest"],"text":"original borrowed text"});
    let borrowed = answer_with(
        RuntimeDriver::Handle(rt.handle()),
        &root,
        Some(&node),
        None,
        "write_text",
        Cow::Borrowed(&next),
    );
    let actual = fs::read(&path).unwrap();
    let no_publication = !root.join(".khor/endpoint.json").exists();
    drop(fence);
    fs::write(root.join(".khor/endpoint.json"), publication).unwrap();
    assert_eq!(
        rt.block_on(khor_node::link::stop_serving(&root)).unwrap(),
        khor_node::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(server).unwrap().unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert!(
        borrowed.is_ok(),
        "a supplied actual writer was ignored: {borrowed:?}"
    );
    assert_eq!(actual, b"original borrowed text");
    assert!(no_publication);
}

#[test]
fn the_explicit_root_text_facade_keeps_its_original_cold_write_and_conflict_check() {
    let root = std::env::temp_dir().join(format!(
        "khor-cold-save-{}",
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&root).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let path = root.join("explicit-text.txt");
    let first = rt
        .block_on(crate::files::write_text(
            &root,
            "",
            path.to_str().unwrap(),
            "",
            "explicit cold text",
        ))
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"explicit cold text");
    assert!(
        rt.block_on(crate::files::write_text(
            &root,
            "",
            path.to_str().unwrap(),
            "",
            "must not overwrite"
        ))
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"explicit cold text");
    assert_eq!(
        first.digest,
        khor_node::files::digest(b"explicit cold text")
    );
    assert!(!root.join(".khor/endpoint.json").exists());
    fs::remove_dir_all(root).unwrap();
}
