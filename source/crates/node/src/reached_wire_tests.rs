//! Real paired residents and byte-carrying TCP targets. No fabricated wire reply.
use crate::{
    Node, SessionId,
    face_reads::metadata_runtime_tests::{runtime, until},
};
use std::{fs, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

struct Fixture {
    rt: tokio::runtime::Runtime,
    _roots: Vec<tempfile::TempDir>,
    entry: Arc<Node>,
    host: Arc<Node>,
    servers: Vec<(PathBuf, tokio::task::JoinHandle<Result<(), String>>)>,
}
struct StopControl {
    stop: tokio::sync::oneshot::Receiver<()>,
    dropped: std::sync::mpsc::Sender<()>,
    wait: std::sync::mpsc::Receiver<()>,
}
struct Release(Option<std::sync::mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}
impl Fixture {
    fn new() -> Self {
        Self::with_stop(None)
    }
    fn with_stop(mut control: Option<StopControl>) -> Self {
        let rt = runtime("session-pipe-actual-owner", 4);
        let mut roots = Vec::new();
        let mut nodes = Vec::new();
        let mut servers = Vec::new();
        for name in ["pipe-entry", "pipe-host"] {
            let root = tempfile::tempdir().unwrap();
            fs::create_dir(root.path().join(".khor")).unwrap();
            let mut policy = crate::NetworkPolicy::self_hosted();
            policy.mdns = false;
            fs::write(
                root.path().join(".khor/relays.json"),
                serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]}))
                    .unwrap(),
            )
            .unwrap();
            let node = Node::open_hosting(root.path().to_owned(), name, true).unwrap();
            let (send, receive) = tokio::sync::oneshot::channel();
            let serving = node.serve_with(move |node| {
                let _ = send.send(node.clone());
                crate::face::WebStatus::Disabled
            });
            let server = if name == "pipe-entry" && control.is_some() {
                let StopControl {
                    stop,
                    dropped,
                    wait,
                } = control.take().unwrap();
                rt.spawn(async move {
                    let mut serving = Box::pin(serving);
                    tokio::select! {
                        result = &mut serving => result,
                        _ = stop => {
                            // Drop the real serve future synchronously, then
                            // hold this actual worker before any proxy can run.
                            drop(serving);
                            let _ = dropped.send(());
                            let _ = wait.recv_timeout(Duration::from_secs(40));
                            Ok(())
                        }
                    }
                })
            } else {
                rt.spawn(serving)
            };
            nodes.push(rt.block_on(async {
                timeout(Duration::from_secs(15), receive)
                    .await
                    .unwrap()
                    .unwrap()
            }));
            until(|| root.path().join(".khor/endpoint.json").is_file());
            servers.push((root.path().to_owned(), server));
            roots.push(root);
        }
        let entry = nodes.remove(0);
        let host = nodes.remove(0);
        let ticket = entry.invite().unwrap();
        rt.block_on(async {
            timeout(Duration::from_secs(90), host.pair(&ticket))
                .await
                .unwrap()
                .unwrap()
        });
        Self {
            rt,
            _roots: roots,
            entry,
            host,
            servers,
        }
    }
    // A real listening TCP target is published through a real live host record.
    // It echoes transport bytes; it does not pretend to be a session-host test.
    fn target(&self, port: u16) -> SessionId {
        let id = SessionId(format!(
            "gui/{}",
            crate::live::clean_leaf(&crate::link::fresh_hex().unwrap())
        ));
        let live = crate::live::LiveKind::new(self.host.root().clone(), self.host.device());
        live.register(
            &id,
            "gui",
            "session proxy byte target",
            Some(std::process::id()),
            None,
        )
        .unwrap();
        let record = crate::host::HostFile {
            port,
            cookie: "paired-pipe-target-cookie".into(),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
        };
        fs::write(
            crate::host::host_file_path(&live.dir_of(&id).unwrap()),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        id
    }
    fn stop_entry(&mut self) {
        let (root, server) = self.servers.remove(0);
        assert_eq!(
            self.rt.block_on(crate::link::stop_serving(&root)).unwrap(),
            crate::khor_agent::RuntimeClose::Closed
        );
        self.rt.block_on(server).unwrap().unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for (role, node) in [("entry", &self.entry), ("host", &self.host)] {
                // Inspect only after the original assertion failed. In
                // particular, do not read or warm the cold route beforehand.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    eprintln!(
                        "wire-fixture-failure {}",
                        serde_json::json!({
                            "role": role,
                            "root": node.root().display().to_string(),
                            "device": node.device(),
                            "devices": node.devices().map(|devices| devices.into_iter().map(|device| {
                                serde_json::json!({
                                    "id": device.id,
                                    "name": device.name,
                                    "addrs": device.addrs,
                                })
                            }).collect::<Vec<_>>()),
                            "held": node.wires.held(),
                            "counts": node.wires.counts.snapshot(),
                            "endpoint": node.resident_endpoint().map(|ep| serde_json::json!({
                                "local": khor_net::endpoint::local_addrs(&ep),
                                "published": khor_net::endpoint::table_addrs(&ep),
                            })),
                        })
                    );
                }));
            }
        }
        for (root, server) in self.servers.drain(..) {
            let _ = self.rt.block_on(crate::link::stop_serving(&root));
            let _ = self.rt.block_on(server);
        }
    }
}

async fn echo() -> TcpListener {
    TcpListener::bind(("127.0.0.1", 0)).await.unwrap()
}
fn echo_on(listener: TcpListener) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut reader, mut writer) = stream.split();
                let _ = tokio::io::copy(&mut reader, &mut writer).await;
                let _ = writer.shutdown().await;
            });
        }
    })
}
async fn bytes(stream: &mut TcpStream, payload: &[u8]) {
    timeout(Duration::from_secs(10), async {
        stream.write_all(payload).await.unwrap();
        let mut back = vec![0; payload.len()];
        stream.read_exact(&mut back).await.unwrap();
        assert_eq!(back, payload);
    })
    .await
    .expect("paired proxy must carry every byte");
}
fn listening(addr: SocketAddr) -> bool {
    let key = format!("0100007F:{:04X}", addr.port());
    fs::read_to_string("/proc/net/tcp")
        .unwrap()
        .lines()
        .skip(1)
        .any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            fields.get(1) == Some(&key.as_str()) && fields.get(3) == Some(&"0A")
        })
}
async fn released(addr: SocketAddr) {
    timeout(Duration::from_secs(5), async {
        while listening(addr) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the original session proxy listener must physically retire");
}
async fn reach(f: &Fixture, id: &SessionId) -> SocketAddr {
    timeout(
        Duration::from_secs(45),
        f.entry.reach_resident("pipe-host", id),
    )
    .await
    .unwrap()
    .unwrap()
    .0
}

#[test]
fn last_remote_terminal_connection_releases_its_listener_and_a_new_reach_still_echoes() {
    let f = Fixture::new();
    f.rt.block_on(async {
        let listener = echo().await;
        let id = f.target(listener.local_addr().unwrap().port());
        let target = echo_on(listener);
        let addr = reach(&f, &id).await;
        let mut stream = TcpStream::connect(addr).await.unwrap();
        bytes(&mut stream, &vec![b'a'; 100_000]).await;
        drop(stream);
        released(addr).await;
        let again = reach(&f, &id).await;
        let mut stream = TcpStream::connect(again).await.unwrap();
        bytes(&mut stream, b"same live target after proxy retirement").await;
        drop(stream);
        released(again).await;
        target.abort();
    });
}

#[test]
fn one_remote_view_leaving_keeps_the_other_and_the_last_view_releases_the_shared_proxy() {
    let f = Fixture::new();
    f.rt.block_on(async {
        let listener = echo().await;
        let id = f.target(listener.local_addr().unwrap().port());
        let target = echo_on(listener);
        let addr = reach(&f, &id).await;
        let mut first = TcpStream::connect(addr).await.unwrap();
        let mut second = TcpStream::connect(reach(&f, &id).await).await.unwrap();
        bytes(&mut first, b"first view").await;
        bytes(&mut second, b"second view").await;
        drop(first);
        bytes(&mut second, &vec![b'b'; 100_000]).await;
        assert!(listening(addr));
        drop(second);
        released(addr).await;
        target.abort();
    });
}

#[test]
fn a_remote_terminal_half_close_keeps_the_original_final_bytes_until_far_eof() {
    let f = Fixture::new();
    f.rt.block_on(async {
        let listener = echo().await;
        let id = f.target(listener.local_addr().unwrap().port());
        let (ended, got_eof) = tokio::sync::oneshot::channel();
        let (release, wait) = tokio::sync::oneshot::channel();
        let target = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut sent = Vec::new();
            stream.read_to_end(&mut sent).await.unwrap();
            assert_eq!(sent, b"request before half close");
            let _ = ended.send(());
            wait.await.unwrap();
            stream.write_all(&vec![b'z'; 100_000]).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let addr = reach(&f, &id).await;
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"request before half close")
            .await
            .unwrap();
        stream.shutdown().await.unwrap();
        timeout(Duration::from_secs(10), got_eof)
            .await
            .unwrap()
            .unwrap();
        assert!(listening(addr));
        release.send(()).unwrap();
        let mut final_bytes = Vec::new();
        timeout(
            Duration::from_secs(10),
            stream.read_to_end(&mut final_bytes),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(final_bytes, vec![b'z'; 100_000]);
        target.await.unwrap();
    });
}

#[test]
fn stopping_a_retained_resident_releases_connected_and_never_connected_session_proxies() {
    let mut f = Fixture::new();
    let (unused, active, stream, target) = f.rt.block_on(async {
        let listener = echo().await;
        let port = listener.local_addr().unwrap().port();
        let unused_id = f.target(port);
        let active_id = f.target(port);
        let target = echo_on(listener);
        let unused = reach(&f, &unused_id).await;
        let active = reach(&f, &active_id).await;
        let mut stream = TcpStream::connect(active).await.unwrap();
        bytes(&mut stream, b"still connected when the resident stops").await;
        (unused, active, stream, target)
    });
    assert!(listening(unused) && listening(active));
    f.stop_entry();
    f.rt.block_on(async {
        released(unused).await;
        released(active).await;
        assert!(f.entry.require_serving().is_err());
        assert!(f.host.require_serving().is_ok());
        assert!(
            !crate::face_reads::node_query(f.host.clone(), None, |node| node.devices())
                .await
                .unwrap()
                .is_empty()
        );
    });
    drop(stream);
    target.abort();
}

#[test]
fn a_failed_remote_close_preserves_the_live_proxy_and_its_original_stream() {
    let f = Fixture::new();
    f.rt.block_on(async {
        let listener = echo().await;
        let id = f.target(listener.local_addr().unwrap().port());
        let target = echo_on(listener);
        let addr = reach(&f, &id).await;
        let mut stream = TcpStream::connect(addr).await.unwrap();
        bytes(&mut stream, b"before refused close").await;
        assert!(
            f.entry
                .close_on("unregistered-pipe-host", &id)
                .await
                .is_err()
        );
        bytes(&mut stream, b"same stream after refused close").await;
        assert!(listening(addr));
        drop(stream);
        target.abort();
    });
}

#[test]
fn a_foreign_callers_runtime_can_end_without_owning_the_actual_residents_terminal_listener() {
    let f = Fixture::new();
    let foreign = runtime("session-pipe-foreign-caller", 1);
    let (id, target) = f.rt.block_on(async {
        let listener = echo().await;
        let id = f.target(listener.local_addr().unwrap().port());
        (id, echo_on(listener))
    });
    let addr = foreign.block_on(async {
        timeout(
            Duration::from_secs(45),
            f.entry.reach_resident("pipe-host", &id),
        )
        .await
        .unwrap()
        .unwrap()
        .0
    });
    foreign.shutdown_timeout(Duration::from_millis(100));
    f.rt.block_on(async {
        let mut stream = TcpStream::connect(addr)
            .await
            .expect("the listener belongs to the actual resident, not the dead caller runtime");
        bytes(&mut stream, &vec![b'f'; 100_000]).await;
        assert!(f.entry.require_serving().is_ok());
        drop(stream);
        released(addr).await;
        target.abort();
    });
}

#[test]
fn dropping_the_actual_serve_keeps_its_role_busy_until_its_unscheduled_physical_proxies_retire() {
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let (dropped, did_drop) = std::sync::mpsc::channel();
    let (release_driver, wait_driver) = std::sync::mpsc::channel();
    let mut f = Fixture::with_stop(Some(StopControl {
        stop: stopped,
        dropped,
        wait: wait_driver,
    }));
    let driver_release = Release(Some(release_driver));
    let (unused, active, mut stream, target) = f.rt.block_on(async {
        let listener = echo().await;
        let port = listener.local_addr().unwrap().port();
        let target = echo_on(listener);
        let unused = reach(&f, &f.target(port)).await;
        let active = reach(&f, &f.target(port)).await;
        let mut stream = TcpStream::connect(active).await.unwrap();
        bytes(
            &mut stream,
            b"actual physical connection before serve future drop",
        )
        .await;
        (unused, active, stream, target)
    });
    let (release_worker, wait_worker) = std::sync::mpsc::channel();
    let worker_release = Release(Some(release_worker));
    let (occupied, is_occupied) = std::sync::mpsc::channel();
    let worker = f.rt.spawn(async move {
        let _ = occupied.send(());
        let _ = wait_worker.recv_timeout(Duration::from_secs(40));
    });
    is_occupied.recv_timeout(Duration::from_secs(5)).unwrap();
    stop.send(()).unwrap();
    did_drop
        .recv_timeout(Duration::from_secs(5))
        .expect("real serve must drop before the retirement observation");
    // Both actual workers are now held. The original ten-second retirement
    // cannot claim completion while the actual listeners/children still live.
    assert!(listening(unused) && listening(active));
    let observer = runtime("session-pipe-retirement-observer", 1);
    let retired = observer
        .block_on(Node::retire_agent_runtime(f.entry.root(), false))
        .unwrap();
    assert_eq!(retired, crate::khor_agent::RuntimeClose::Busy);
    assert!(crate::resident_owner::claim(f.entry.device_str()).is_err());
    assert!(listening(unused) && listening(active));
    drop(driver_release);
    drop(worker_release);
    let (root, driver) = f.servers.remove(0);
    f.rt.block_on(driver).unwrap().unwrap();
    f.rt.block_on(worker).unwrap();
    f.rt.block_on(async {
        released(unused).await;
        released(active).await;
        let ended = timeout(Duration::from_secs(5), stream.read(&mut [0]))
            .await
            .unwrap();
        assert!(matches!(ended, Ok(0) | Err(_)));
        assert_eq!(
            Node::retire_agent_runtime(&root, false).await.unwrap(),
            crate::khor_agent::RuntimeClose::Closed
        );
        assert!(crate::resident_owner::claim(f.entry.device_str()).is_ok());
        assert!(
            !crate::face_reads::node_query(f.host.clone(), None, |node| node.devices())
                .await
                .unwrap()
                .is_empty()
        );
    });
    target.abort();
}
