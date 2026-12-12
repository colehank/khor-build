use super::resident_ready_at;
use crate::{ipc, proto};
use std::{path::Path, time::Duration};
use tokio::{io::AsyncWriteExt, net::TcpListener};

fn publish(root: &Path, port: u16, version: u8, cookie: &str) {
    std::fs::create_dir_all(root.join(".khor")).unwrap();
    std::fs::write(
        root.join(".khor/endpoint.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": "readiness-fixture", "addrs": [], "pid": std::process::id(),
            "ipc_port": port, "ipc_cookie": cookie, "ipc_max_version": version,
        }))
        .unwrap(),
    )
    .unwrap();
}

async fn respond(listener: TcpListener, expected_cookie: &str, reply: ipc::Reply) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = ipc::lease::read(&mut stream).await.unwrap();
    assert_eq!(request.handoff.cookie, expected_cookie);
    assert!(matches!(request.handoff.op, ipc::Op::Hops));
    stream
        .write_all(&proto::encode(&reply).unwrap())
        .await
        .unwrap();
    stream.shutdown().await.unwrap();
}

#[tokio::test]
async fn readiness_requires_authenticated_reply_with_both_published_framings() {
    for version in [0, ipc::lease::VERSION] {
        let root = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        publish(
            root.path(),
            listener.local_addr().unwrap().port(),
            version,
            "readiness-cookie",
        );
        let server = tokio::spawn(respond(
            listener,
            "readiness-cookie",
            ipc::Reply::Hops { by_device: vec![] },
        ));
        assert!(resident_ready_at(root.path(), std::process::id(), Duration::from_secs(2)).await);
        server.await.unwrap();
    }
}

#[tokio::test]
async fn readiness_refuses_another_pid_without_contacting_its_listener() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    publish(
        root.path(),
        listener.local_addr().unwrap().port(),
        0,
        "cookie",
    );
    assert!(
        !resident_ready_at(
            root.path(),
            std::process::id().wrapping_add(1),
            Duration::from_secs(2)
        )
        .await
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn readiness_does_not_treat_a_refused_cookie_as_service_readiness() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    publish(
        root.path(),
        listener.local_addr().unwrap().port(),
        0,
        "stale-cookie",
    );
    let server = tokio::spawn(respond(
        listener,
        "stale-cookie",
        ipc::Reply::Refused {
            why: "cookie refused".into(),
        },
    ));
    assert!(!resident_ready_at(root.path(), std::process::id(), Duration::from_secs(2)).await);
    server.await.unwrap();
}

#[tokio::test]
async fn readiness_rechecks_the_exact_publication_after_the_reply() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    publish(root.path(), port, 0, "old-cookie");
    let directory = root.path().to_owned();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = ipc::lease::read(&mut stream).await.unwrap();
        assert_eq!(request.handoff.cookie, "old-cookie");
        publish(&directory, port, 0, "new-cookie");
        stream
            .write_all(&proto::encode(&ipc::Reply::Hops { by_device: vec![] }).unwrap())
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
    });
    assert!(!resident_ready_at(root.path(), std::process::id(), Duration::from_secs(2)).await);
    server.await.unwrap();
}

#[tokio::test]
async fn readiness_deadline_includes_a_listener_that_accepts_but_never_answers() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    publish(
        root.path(),
        listener.local_addr().unwrap().port(),
        0,
        "cookie",
    );
    let (accepted, observed) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = ipc::lease::read(&mut stream).await.unwrap();
        assert_eq!(request.handoff.cookie, "cookie");
        assert!(matches!(request.handoff.op, ipc::Op::Hops));
        accepted.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    let answer = tokio::time::timeout(
        Duration::from_secs(2),
        resident_ready_at(root.path(), std::process::id(), Duration::from_millis(300)),
    )
    .await;
    assert!(matches!(answer, Ok(false)));
    tokio::time::timeout(Duration::from_secs(2), observed)
        .await
        .unwrap()
        .unwrap();
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
}
