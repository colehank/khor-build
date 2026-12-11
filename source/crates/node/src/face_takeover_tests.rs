use super::*;
use crate::face_reads::metadata_runtime_tests::{close, runtime, serve, until};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}

#[test]
fn an_admitted_conversion_uses_the_actual_node_runtime_generation_and_existing_startup_seat() {
    let actual = runtime("takeover-actual-node", 8);
    let (root, node, server) = serve(&actual);
    let pointer = Arc::as_ptr(&node) as usize;
    let observed = Arc::new(Mutex::new(None));
    let mark = observed.clone();
    let completion = begin(node.clone(), move |node| {
        let (send, receive) = std::sync::mpsc::channel();
        tokio::runtime::Handle::current().spawn(async move {
            let _ = send.send(std::thread::current().name().unwrap().to_owned());
        });
        let nested = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        *mark.lock().unwrap() = Some((
            std::thread::current().name().unwrap().to_owned(),
            nested,
            node as *const Node as usize,
            !crate::khor_agent::runtime::idle(node.root()),
            crate::agent_open::STARTS.available_permits(),
        ));
        Ok(())
    })
    .unwrap();
    let face = runtime("takeover-foreign-face", 2);
    face.block_on(completion.finish()).unwrap();
    assert_eq!(
        observed.lock().unwrap().take(),
        Some((
            "takeover-actual-node".into(),
            "takeover-actual-node".into(),
            pointer,
            true,
            3
        ))
    );
    until(|| crate::agent_open::STARTS.available_permits() == 4);
    close(&actual, root.path(), server);
}

#[test]
fn accepted_physical_work_keeps_its_owner_and_seat_after_both_observers_and_runtimes_end() {
    let actual = runtime("takeover-actual-node", 8);
    let (root, node, server) = serve(&actual);
    let (release, wait) = std::sync::mpsc::channel();
    let release = Release(Some(release));
    let (began, started) = std::sync::mpsc::channel();
    let (done, finished) = std::sync::mpsc::channel();
    let completion = begin(node.clone(), move |node| {
        began
            .send(!crate::khor_agent::runtime::idle(node.root()))
            .unwrap();
        wait.recv_timeout(Duration::from_secs(30)).unwrap();
        done.send(std::thread::current().name().unwrap().to_owned())
            .unwrap();
        Ok(())
    })
    .unwrap();
    assert!(started.recv_timeout(Duration::from_secs(5)).unwrap());
    let face = runtime("takeover-foreign-face", 2);
    let caller = face.spawn(completion.finish());
    caller.abort();
    assert!(face.block_on(caller).unwrap_err().is_cancelled());
    face.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(crate::agent_open::STARTS.available_permits(), 3);
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    actual.shutdown_timeout(Duration::from_millis(100));
    assert_eq!(crate::agent_open::STARTS.available_permits(), 3);
    drop(release);
    assert_eq!(
        finished.recv_timeout(Duration::from_secs(5)).unwrap(),
        "takeover-actual-node"
    );
    until(|| crate::agent_open::STARTS.available_permits() == 4);
    drop(server);
    drop(node);
}

#[test]
fn runtime_shutdown_discards_an_unpolled_conversion_and_wakes_its_original_waiter() {
    let actual = runtime("takeover-actual-node", 8);
    let (root, node, server) = serve(&actual);
    let mut releases = Vec::new();
    for _ in 0..2 {
        let (release, wait) = std::sync::mpsc::channel();
        let (began, started) = std::sync::mpsc::channel();
        actual.spawn(async move {
            let _ = began.send(());
            let _ = wait.recv_timeout(Duration::from_secs(15));
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        releases.push(Release(Some(release)));
    }
    let called = Arc::new(AtomicBool::new(false));
    let mark = called.clone();
    let completion = begin(node.clone(), move |_| {
        mark.store(true, Ordering::Release);
        Ok(())
    })
    .unwrap();
    assert!(!crate::khor_agent::runtime::idle(root.path()));
    actual.shutdown_timeout(Duration::from_millis(100));
    drop(releases);
    let face = runtime("takeover-foreign-face", 2);
    let result = face.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), completion.finish())
            .await
            .unwrap()
    });
    assert!(result.is_err());
    assert!(!called.load(Ordering::Acquire));
    until(|| crate::face_takeover::WAITING.available_permits() == 8);
    assert_eq!(crate::agent_open::STARTS.available_permits(), 4);
    drop(server);
    drop(node);
}

#[test]
fn conversions_share_the_existing_four_startup_seats_and_bound_their_own_eight_waiters() {
    let actual = runtime("takeover-actual-node", 8);
    let (root, node, server) = serve(&actual);
    let mut held = Vec::new();
    let mut releases = Vec::new();
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    for _ in 0..4 {
        let (release, wait) = std::sync::mpsc::channel();
        let (began, started) = std::sync::mpsc::channel();
        let (active, peak) = (active.clone(), peak.clone());
        held.push(
            begin(node.clone(), move |_| {
                peak.fetch_max(active.fetch_add(1, Ordering::AcqRel) + 1, Ordering::AcqRel);
                began.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(30)).unwrap();
                active.fetch_sub(1, Ordering::AcqRel);
                Ok(())
            })
            .unwrap(),
        );
        releases.push(Release(Some(release)));
        started.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    assert_eq!(crate::agent_open::STARTS.available_permits(), 0);
    let interactive = actual.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(5),
            crate::face_terminal::resident_action(
                node.clone(),
                crate::face_terminal::Action::Prompt {
                    id: SessionId("shell/no-prompt-fixture".into()),
                    up: true,
                },
            ),
        )
        .await
        .expect("a conversion must not occupy terminal action seats")
    });
    assert!(
        interactive.is_err(),
        "the missing prompt is an original business refusal"
    );
    let ran = Arc::new(AtomicUsize::new(0));
    let mut queued = Vec::new();
    for _ in 0..8 {
        let (active, peak, ran) = (active.clone(), peak.clone(), ran.clone());
        queued.push(
            begin(node.clone(), move |_| {
                peak.fetch_max(active.fetch_add(1, Ordering::AcqRel) + 1, Ordering::AcqRel);
                ran.fetch_add(1, Ordering::AcqRel);
                active.fetch_sub(1, Ordering::AcqRel);
                Ok(())
            })
            .unwrap(),
        );
    }
    assert_eq!(crate::face_takeover::WAITING.available_permits(), 0);
    assert!(matches!(begin(node.clone(), |_| Ok(())), Err(why) if why == "ResourceLimit"));
    assert_eq!(ran.load(Ordering::Acquire), 0);
    drop(releases);
    actual.block_on(async {
        for done in held.into_iter().chain(queued) {
            done.finish().await.unwrap();
        }
    });
    assert_eq!(ran.load(Ordering::Acquire), 8);
    assert_eq!(peak.load(Ordering::Acquire), 4);
    assert_eq!(crate::agent_open::STARTS.available_permits(), 4);
    assert_eq!(crate::face_takeover::WAITING.available_permits(), 8);
    close(&actual, root.path(), server);
}
