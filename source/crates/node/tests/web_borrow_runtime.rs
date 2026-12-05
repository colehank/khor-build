//! Real paired page borrows must outlive the runtime of a borrowing caller.
#![cfg(target_os = "linux")]
use khor_node::{Node, WebBorrowClient};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
mod util;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-borrow-runtime-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        util::hermetic(&path);
        fs::set_permissions(path.join(".khor"), fs::Permissions::from_mode(0o700)).unwrap();
        Self(path)
    }
    fn observe(&self, value: Value) {
        fs::write(self.0.join("observed.json"), value.to_string()).unwrap();
        eprintln!("BORROW_RUNTIME {} {value}", self.0.display());
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        eprintln!("retained borrow runtime fixture: {}", self.0.display());
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
struct Served {
    root: Scratch,
    node: Arc<Node>,
    publication: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl Served {
    fn start(rt: &tokio::runtime::Runtime, root: Scratch, name: &str) -> Self {
        let node = Node::open_hosting(root.0.clone(), name, false).unwrap();
        let (send, receive) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            send.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            timeout(Duration::from_secs(90), receive)
                .await
                .unwrap()
                .unwrap()
        });
        let path = root.0.join(".khor/endpoint.json");
        let by = Instant::now() + Duration::from_secs(90);
        let publication = loop {
            if let Ok(bytes) = fs::read(&path) {
                if serde_json::from_slice::<Value>(&bytes)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break bytes;
                }
            }
            assert!(Instant::now() < by, "final node publication missing");
            std::thread::sleep(Duration::from_millis(10));
        };
        Self {
            root,
            node,
            publication,
            server: Some(server),
        }
    }
    fn close(&mut self, rt: &tokio::runtime::Runtime) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.publication).unwrap();
        let state = rt.block_on(async {
            timeout(
                Duration::from_secs(15),
                khor_node::link::stop_serving(&self.root.0),
            )
            .await
            .unwrap()
            .unwrap()
        });
        assert_eq!(state, khor_node::khor_agent::RuntimeClose::Closed);
        rt.block_on(async {
            timeout(Duration::from_secs(15), self.server.take().unwrap())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        });
    }
}
async fn echo_server() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let (mut r, mut w) = stream.into_split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    (addr, task)
}
async fn connect_proxy(proxy: &str, target: &str) -> Result<TcpStream, String> {
    let mut stream = TcpStream::connect(proxy).await.map_err(|e| e.to_string())?;
    stream
        .write_all(format!("CONNECT {target} HTTP/1.1\r\n\r\n").as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() == 8192 {
            return Err("proxy header exceeded fixture bound".into());
        }
        header.push(stream.read_u8().await.map_err(|e| e.to_string())?);
    }
    if !header.starts_with(b"HTTP/1.1 200 ") {
        return Err(format!(
            "proxy did not establish: {}",
            String::from_utf8_lossy(&header)
        ));
    }
    Ok(stream)
}
async fn echo(stream: &mut TcpStream, payload: &[u8]) -> Result<(), String> {
    stream.write_all(payload).await.map_err(|e| e.to_string())?;
    let mut back = vec![0u8; payload.len()];
    stream
        .read_exact(&mut back)
        .await
        .map_err(|e| e.to_string())?;
    if back != payload {
        return Err("paired echo bytes differed".into());
    }
    Ok(())
}
async fn within<T>(
    work: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    timeout(Duration::from_secs(10), work)
        .await
        .map_err(|_| "fixture browser request exceeded ten seconds".to_owned())?
}
fn held_constructor(node: &Served) -> fs::File {
    let file = fs::File::options()
        .read(true)
        .write(true)
        .open(node.root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    file.try_lock().unwrap();
    assert!(Node::try_open(node.root.0.clone()).is_err());
    file
}
fn probe(foreign: bool) {
    // These helpers set the hermetic network/tmux environment before either
    // caller runtime or its node threads exist; the relay is loopback-only.
    let far_root = Scratch::new();
    let home_root = Scratch::new();
    home_root
        .observe(json!({"phase":"setup","foreignCallerRuntime":foreign,"setupQualified":false}));
    let resident = runtime();
    let caller = runtime();
    let mut far = Served::start(&resident, far_root, "borrow-far");
    let mut home = Served::start(&resident, home_root, "borrow-home");
    let ticket = far.node.invite().unwrap();
    resident.block_on(Box::pin(async {
        timeout(Duration::from_secs(60), Box::pin(home.node.pair(&ticket)))
            .await
            .unwrap()
            .unwrap()
    }));
    let far_id = far.node.device();
    let home_id = home.node.device();
    let machine = home
        .node
        .devices()
        .unwrap()
        .into_iter()
        .find(|v| v.id == far.node.device_str())
        .unwrap()
        .name;
    let home_identity = fs::read(home.root.0.join(".khor/identity.key")).unwrap();
    let far_identity = fs::read(far.root.0.join(".khor/identity.key")).unwrap();
    let (target, origin) = resident.block_on(echo_server());
    fs::remove_file(home.root.0.join(".khor/endpoint.json")).unwrap();
    let fence = held_constructor(&home);
    assert!(!home.root.0.join(".khor/endpoint.json").exists());
    let open = Box::pin(async {
        timeout(
            Duration::from_secs(60),
            WebBorrowClient::borrowed(&home.node)
                .unwrap()
                .open(&machine),
        )
        .await
        .unwrap()
        .unwrap()
    });
    let (session, proxy) = if foreign {
        caller.block_on(open)
    } else {
        resident.block_on(open)
    };
    let payload: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    // Both browser sockets belong to the resident runtime, including the
    // one retained over caller shutdown. A failed echo cannot be blamed on
    // destroying the runtime of the test browser itself.
    let mut held = resident
        .block_on(within(async {
            let mut stream = connect_proxy(&proxy, &target).await?;
            echo(&mut stream, &payload).await?;
            Ok(stream)
        }))
        .unwrap();
    let unlisted = home
        .node
        .sessions()
        .unwrap()
        .iter()
        .all(|row| row.session.id.0 != session && row.session.kind.0 != "borrow");
    assert!(unlisted);
    home.root.observe(json!({"phase":"before-caller-exit","setupQualified":true,"foreignCallerRuntime":foreign,"actualPair":true,"actualConstructorFence":true,"actualArcWithoutEndpoint":true,"pairedEchoBefore":true,"payloadBytes":payload.len(),"unlisted":unlisted,"session":session,"proxy":proxy}));
    caller.shutdown_timeout(Duration::from_secs(2));
    let held_after = resident.block_on(within(echo(&mut held, &payload)));
    let fresh_after = resident.block_on(within(async {
        let mut stream = connect_proxy(&proxy, &target).await?;
        echo(&mut stream, &payload).await
    }));
    let identities_kept = home.node.device() == home_id
        && far.node.device() == far_id
        && fs::read(home.root.0.join(".khor/identity.key")).unwrap() == home_identity
        && fs::read(far.root.0.join(".khor/identity.key")).unwrap() == far_identity;
    let owners_ready = WebBorrowClient::borrowed(&home.node).is_ok()
        && WebBorrowClient::borrowed(&far.node).is_ok();
    drop(held);
    resident.block_on(async {
        WebBorrowClient::borrowed(&home.node)
            .unwrap()
            .close(&session)
            .await
            .unwrap();
        WebBorrowClient::borrowed(&home.node)
            .unwrap()
            .close(&session)
            .await
            .unwrap();
    });
    let proxy_closed = resident.block_on(async {
        let by = tokio::time::Instant::now() + Duration::from_secs(4);
        loop {
            if TcpStream::connect(&proxy).await.is_err() {
                break true;
            }
            if tokio::time::Instant::now() >= by {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    drop(fence);
    let home_weak = Arc::downgrade(&home.node);
    let far_weak = Arc::downgrade(&far.node);
    home.close(&resident);
    far.close(&resident);
    origin.abort();
    let _ = resident.block_on(origin);
    let proof = home.root.0.clone();
    drop(home);
    drop(far);
    resident.shutdown_timeout(Duration::from_secs(2));
    let by = Instant::now() + Duration::from_secs(2);
    while (home_weak.upgrade().is_some() || far_weak.upgrade().is_some()) && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    let nodes_released = home_weak.upgrade().is_none() && far_weak.upgrade().is_none();
    let observation = json!({"phase":"lifecycle-observed","setupQualified":true,"foreignCallerRuntime":foreign,"actualPair":true,"actualConstructorFence":true,"actualArcWithoutEndpoint":true,"pairedEchoBefore":true,"payloadBytes":payload.len(),"unlisted":unlisted,"callerRuntimeEnded":true,"browserRuntimeWasResident":true,"heldEchoAfter":held_after,"freshEchoAfter":fresh_after,"identitiesKept":identities_kept,"ownersStillReadyAfterCallerExit":owners_ready,"closeTwiceSucceeded":true,"proxyPortClosed":proxy_closed,"ownersStoppedNormally":true,"nodesReleased":nodes_released,"session":session,"proxy":proxy});
    fs::write(proof.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("BORROW_RUNTIME {} {observation}", proof.display());
    assert!(
        identities_kept && owners_ready && proxy_closed && nodes_released,
        "fixture cleanup or owner checks failed"
    );
    assert!(
        held_after.is_ok() && fresh_after.is_ok(),
        "the resident's paired proxy must survive its borrowing caller runtime"
    );
}
#[test]
fn resident_runtime_proxy_survives_an_unrelated_caller_runtime_exit() {
    probe(false)
}
#[test]
fn foreign_runtime_arc_proxy_survives_the_borrowing_caller_runtime_exit() {
    probe(true)
}

#[test]
fn stopping_one_node_closes_its_active_proxy_while_the_runtime_and_peer_remain_alive() {
    let far_root = Scratch::new();
    let home_root = Scratch::new();
    home_root.observe(json!({"phase":"owner-stop-setup","setupQualified":false}));
    let resident = runtime();
    let mut far = Served::start(&resident, far_root, "stop-far");
    let mut home = Served::start(&resident, home_root, "stop-home");
    let ticket = far.node.invite().unwrap();
    resident.block_on(Box::pin(async {
        timeout(Duration::from_secs(60), Box::pin(home.node.pair(&ticket)))
            .await
            .unwrap()
            .unwrap()
    }));
    let machine = home
        .node
        .devices()
        .unwrap()
        .into_iter()
        .find(|v| v.id == far.node.device_str())
        .unwrap()
        .name;
    let far_identity = fs::read(far.root.0.join(".khor/identity.key")).unwrap();
    let (target, origin) = resident.block_on(echo_server());
    fs::remove_file(home.root.0.join(".khor/endpoint.json")).unwrap();
    let fence = held_constructor(&home);
    assert!(!home.root.0.join(".khor/endpoint.json").exists());
    let (session, proxy) = resident.block_on(Box::pin(async {
        timeout(
            Duration::from_secs(60),
            WebBorrowClient::borrowed(&home.node)
                .unwrap()
                .open(&machine),
        )
        .await
        .unwrap()
        .unwrap()
    }));
    let payload: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let mut held = resident
        .block_on(within(async {
            let mut stream = connect_proxy(&proxy, &target).await?;
            echo(&mut stream, &payload).await?;
            Ok(stream)
        }))
        .unwrap();
    let unlisted = home
        .node
        .sessions()
        .unwrap()
        .iter()
        .all(|row| row.session.id.0 != session && row.session.kind.0 != "borrow");
    assert!(unlisted);
    home.root.observe(json!({"phase":"before-owner-stop","setupQualified":true,"actualPair":true,"actualConstructorFence":true,"actualArcWithoutEndpoint":true,"pairedEchoBefore":true,"payloadBytes":payload.len(),"unlisted":unlisted,"proxy":proxy,"session":session}));
    // Keep the real proxy open. Closing the borrow here would conceal a
    // proxy that outlives its stopped owner, which is this control's subject.
    drop(fence);
    home.close(&resident);
    let rejects_new_work = WebBorrowClient::borrowed(&home.node).is_err();
    let port_closed = resident.block_on(async {
        let by = tokio::time::Instant::now() + Duration::from_secs(4);
        loop {
            if TcpStream::connect(&proxy).await.is_err() {
                break true;
            }
            if tokio::time::Instant::now() >= by {
                break false;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let held_after_stop = resident.block_on(within(echo(&mut held, &payload)));
    drop(held);
    let far_ready = WebBorrowClient::borrowed(&far.node).is_ok();
    let origin_after_stop = resident.block_on(within(async {
        let mut stream = TcpStream::connect(&target)
            .await
            .map_err(|e| e.to_string())?;
        echo(&mut stream, &payload).await
    }));
    let far_identity_kept =
        fs::read(far.root.0.join(".khor/identity.key")).unwrap() == far_identity;
    let proof = home.root.0.clone();
    let weak = Arc::downgrade(&home.node);
    drop(home);
    let by = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() && Instant::now() < by {
        std::thread::sleep(Duration::from_millis(10));
    }
    let released_while_runtime_alive = weak.upgrade().is_none();
    // All subject observations were made while the same runtime still
    // serves the peer and origin. Its final shutdown is harness cleanup.
    far.close(&resident);
    origin.abort();
    let _ = resident.block_on(origin);
    drop(far);
    resident.shutdown_timeout(Duration::from_secs(2));
    let observation = json!({"phase":"owner-stop-observed","setupQualified":true,"actualPair":true,"actualConstructorFence":true,"actualArcWithoutEndpoint":true,"pairedEchoBefore":true,"payloadBytes":payload.len(),"unlisted":unlisted,"borrowWasNotExplicitlyClosed":true,"ownerStoppedNormally":true,"stoppedArcRefusesNewWork":rejects_new_work,"portClosedWhileRuntimeAlive":port_closed,"heldEchoAfterOwnerStop":held_after_stop,"peerStillReady":far_ready,"originEchoAfterOwnerStop":origin_after_stop,"peerIdentityKept":far_identity_kept,"stoppedNodeReleasedWhileRuntimeAlive":released_while_runtime_alive,"runtimeWasAliveDuringAllSubjectObservations":true,"proxy":proxy,"session":session});
    fs::write(proof.join("observed.json"), observation.to_string()).unwrap();
    eprintln!("BORROW_RUNTIME {} {observation}", proof.display());
    assert!(
        rejects_new_work && far_ready && far_identity_kept && origin_after_stop.is_ok(),
        "owner stop fixture lost its live peer or origin"
    );
    assert!(
        port_closed && held_after_stop.is_err() && released_while_runtime_alive,
        "stopping a node must close its active proxy and release it while the shared runtime stays alive"
    );
}
