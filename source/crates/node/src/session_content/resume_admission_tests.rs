//! A local resume must reach the actual connection admission before another poll.
use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn local_resume_accepts_a_new_connection_before_the_next_pause_poll() {
    let root_a = crate::testdir::TempTree::fresh("resume-reader");
    let root_b = crate::testdir::TempTree::fresh("resume-home");
    util::hermetic(&root_a);
    util::hermetic(&root_b);
    let mut serve_a = Server::start(&root_a, "resume-reader").await;
    let mut serve_b = Server::start(&root_b, "resume-home").await;
    let a = Node::open_as(root_a.path(), "resume-reader").unwrap();
    let b = Node::open_as(root_b.path(), "resume-home").unwrap();
    timeout(Duration::from_secs(60), a.pair(&b.invite().unwrap()))
        .await
        .unwrap()
        .unwrap();
    let directory = root_b.path().join("only-this-resume-fixture");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("resume-marker.txt"), b"owned fixture\n").unwrap();
    let directory = directory.to_str().unwrap();
    let (_, entries, truncated) = a.ls_of("resume-home", directory).await.unwrap();
    assert!(!truncated);
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "resume-marker.txt")
    );

    let held = HoldWork::install(&root_b, Stage::PausePoll);
    crate::pause::set_on(&root_b, true).unwrap();
    held.entered(1).await;
    assert!(b.paused());
    // The real observer has set its admission bit and closed the old
    // wires. Keep the next poll blocked rather than racing a 500ms timer.
    crate::pause::set_on(&root_b, false).unwrap();
    assert!(!b.paused());
    let restored = timeout(Duration::from_secs(3), a.ls_of("resume-home", directory))
        .await
        .expect("local resume must accept a new connection within the existing call budget")
        .expect("a completed local resume must not retain the old paused admission");
    assert!(!*held.1.released.lock().unwrap());
    assert!(!restored.2);
    assert!(
        restored
            .1
            .iter()
            .any(|entry| entry.name == "resume-marker.txt")
    );
    held.release();
    serve_a.stop().await;
    serve_b.stop().await;
    eprintln!(
        "[resume-admission] local_resume=true next_poll_held=true real_directory_verified=true"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pairing_queues_before_issuer_and_joiner_settlement() {
    use crate::doc_transfer_state::RootPermit;
    let a = crate::testdir::TempTree::fresh("pair-joiner");
    let b = crate::testdir::TempTree::fresh("pair-issuer");
    util::hermetic(&a);
    util::hermetic(&b);
    let mut serve_a = Server::start(&a, "pair-joiner").await;
    let mut serve_b = Server::start(&b, "pair-issuer").await;
    let joiner = Node::open_as(a.path(), "pair-joiner").unwrap();
    let issuer = Node::open_as(b.path(), "pair-issuer").unwrap();
    let ticket = issuer.invite().unwrap();

    // Compete with a real Pair request at both ends. Pass the reservation
    // from issuer to joiner only after the request actually queues. In
    // particular the joiner's initial local claim is already durable then.
    let issuer_slot = RootPermit::try_acquire(issuer.root()).unwrap();
    let pairing = joiner.pair(&ticket);
    tokio::pin!(pairing);
    timeout(Duration::from_secs(15), async {
        tokio::select! {
            result = &mut pairing => panic!("issuer did not queue: {result:?}"),
            _ = wait_for_peer(&issuer_slot) => {}
        }
        let joiner_slot = RootPermit::try_acquire(joiner.root()).unwrap();
        drop(issuer_slot);
        tokio::select! {
            result = &mut pairing => panic!("joiner did not queue: {result:?}"),
            _ = wait_for_peer(&joiner_slot) => {}
        }
        drop(joiner_slot);
    })
    .await
    .expect("both settlement workers must reach admission");
    let name = timeout(Duration::from_secs(60), pairing)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(name, "pair-issuer");
    serve_a.stop().await;
    serve_b.stop().await;

    async fn wait_for_peer(slot: &RootPermit) {
        while !slot.has_waiter() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}
