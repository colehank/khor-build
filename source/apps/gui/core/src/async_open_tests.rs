//! A slow trust fence must not freeze the executor serving GUI commands.
use super::*;

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn async_open_leaves_the_executor_free_to_release_a_root_fence() {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let root = Scratch(std::env::temp_dir().join(format!(
        "khor-gui-async-open-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    )));
    drop(Node::open_hosting(root.0.clone(), "async-open", false).unwrap());
    let fence = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    fence.lock().unwrap();

    // Poll the production constructor first. The old implementation blocks
    // this single executor thread until admission times out, so its peer
    // future never gets to release the fence. No timer/sleep race is needed.
    let (opened, ()) = tokio::join!(biased;
        open_async(&root.0),
        async {
            tokio::task::yield_now().await;
            drop(fence);
        }
    );
    assert!(
        opened.is_ok(),
        "GUI construction blocked its executor: {:?}",
        opened.err()
    );
}
