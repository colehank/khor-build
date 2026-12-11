//! Pair routing must reach the published owner before client initialization.
//! The authenticated loopback peer observes the actual existing Pair frame;
//! full device pairing/receipts are separate real-node acceptance controls.
use khor_node::{NetworkPolicy, Node, ipc, proto};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

const TICKET: &str = "fixture-only-pair-ticket";
const COOKIE: &str = "fixture-only-pair-cookie";
struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "khor-resident-pair-{tag}-{}-{}",
            std::process::id(),
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join(".khor")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&root, &root.join(".khor")] {
                fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.join(".khor/relays.json"),
            serde_json::to_vec(&json!({
                "version":1,"policy":policy,"relays":[],"revision":"pair-fixture-initial"
            }))
            .unwrap(),
        )
        .unwrap();
        Self(root)
    }
    fn no_client_identity(&self) {
        assert!(
            !self.0.join(".khor/identity.key").exists(),
            "resident pair must not construct a client Node"
        );
        assert!(
            !self.0.join(".khor/root.pub").exists(),
            "resident pair must not initialize client trust"
        );
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained pair fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
async fn owner(root: &Scratch, reply: bool) -> (tokio::task::JoinHandle<()>, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    fs::write(
        root.0.join(".khor/endpoint.json"),
        serde_json::to_vec(&json!({
            "id":"fixture", "addrs":[], "pid":std::process::id(),
            "ipc_port":listener.local_addr().unwrap().port(), "ipc_cookie":COOKIE
        }))
        .unwrap(),
    )
    .unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        (&mut stream)
            .take(64 * 1024)
            .read_to_end(&mut bytes)
            .await
            .unwrap();
        let request: ipc::Handoff = proto::decode(&bytes).unwrap();
        assert_eq!(request.cookie, COOKIE);
        assert!(matches!(request.op, ipc::Op::Pair { ticket } if ticket==TICKET));
        count.fetch_add(1, Ordering::SeqCst);
        if reply {
            stream
                .write_all(
                    &proto::encode(&ipc::Reply::Paired {
                        name: "resident-pair-owner".into(),
                    })
                    .unwrap(),
                )
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
    });
    (task, accepted)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pair_handoff_precedes_the_real_initialization_gate() {
    let root = Scratch::new("gate");
    drop(Node::open_hosting(root.0.clone(), "pair-gate", false).unwrap());
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    assert!(Node::try_open(root.0.clone()).is_err());
    let (peer, accepted) = owner(&root, true).await;
    let result = timeout(
        Duration::from_secs(15),
        khor_gui_core::pair(&root.0, TICKET),
    )
    .await;
    let endpoint = fs::read(root.0.join(".khor/endpoint.json")).unwrap();
    let received = accepted.load(Ordering::SeqCst);
    drop(gate);
    peer.abort();
    let _ = peer.await;
    assert_eq!(
        result
            .expect("handoff is bounded")
            .expect("pair bypasses client initialization"),
        "resident-pair-owner"
    );
    assert_eq!(received, 1);
    assert_eq!(
        fs::read(root.0.join(".khor/endpoint.json")).unwrap(),
        endpoint
    );
    eprintln!(
        "PAIR_OWNER actual_initialization_gate=true authenticated_pair_frame=true client_initialization_bypassed=true"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pair_reply_does_not_initialize_another_identity() {
    let root = Scratch::new("success");
    let (peer, accepted) = owner(&root, true).await;
    let result = timeout(
        Duration::from_secs(20),
        khor_gui_core::pair(&root.0, TICKET),
    )
    .await
    .unwrap();
    timeout(Duration::from_secs(5), peer)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap(), "resident-pair-owner");
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    eprintln!(
        "PAIR_REPLY actual_authenticated_pair_frame=true returned_resident_name=true accepted_once=true"
    );
    root.no_client_identity();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_pair_reply_never_initializes_or_replays() {
    let root = Scratch::new("lost");
    let (peer, accepted) = owner(&root, false).await;
    assert!(
        timeout(
            Duration::from_secs(20),
            khor_gui_core::pair(&root.0, TICKET)
        )
        .await
        .unwrap()
        .is_err()
    );
    timeout(Duration::from_secs(5), peer)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    eprintln!(
        "PAIR_LOST_DELIVERY actual_authenticated_pair_frame=true accepted_once=true reply_lost=true"
    );
    root.no_client_identity();
    eprintln!("PAIR_LOST_REPLY actual_pair_frame=true accepted_once=true no_second_identity=true");
}

#[tokio::test]
async fn malformed_pair_owner_metadata_never_authorizes_initialization() {
    let root = Scratch::new("malformed");
    fs::write(root.0.join(".khor/endpoint.json"), b"{invalid").unwrap();
    assert!(khor_gui_core::pair(&root.0, TICKET).await.is_err());
    root.no_client_identity();
}

#[tokio::test]
async fn unreadable_pair_owner_metadata_never_authorizes_initialization() {
    let root = Scratch::new("unreadable");
    fs::create_dir(root.0.join(".khor/endpoint.json")).unwrap();
    assert!(khor_gui_core::pair(&root.0, TICKET).await.is_err());
    root.no_client_identity();
}

#[tokio::test]
async fn a_paused_pair_is_refused_before_any_new_identity_or_ticket() {
    let root = Scratch::new("paused");
    khor_node::pause::set_on(&root.0, true).unwrap();
    assert_eq!(
        khor_gui_core::pair(&root.0, "!").await.unwrap_err(),
        khor_catalog::msg::paired_while_paused()
    );
    root.no_client_identity();
}

#[test]
fn in_process_pair_uses_the_supplied_node() {
    let root = Scratch::new("api");
    let node = Arc::new(Node::open_hosting(root.0.clone(), "pair-api", false).unwrap());
    khor_node::pause::set_on(&root.0, true).unwrap();
    let unused = root.0.join("not-a-node-root");
    fs::write(&unused, b"the supplied Arc owns the operation").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let reply = khor_gui_core::api::answer_on(
        rt.handle(),
        &unused,
        Some(&node),
        "pair",
        json!({"ticket":"!"}),
    );
    assert_eq!(reply.unwrap_err(), khor_catalog::msg::paired_while_paused());
    eprintln!(
        "PAIR_API supplied_arc=true original_pause_before_ticket=true no_alternate_root=true"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pair_without_a_resident_keeps_the_original_standalone_path() {
    let root = Scratch::new("standalone");
    let result = timeout(Duration::from_secs(45), khor_gui_core::pair(&root.0, "!"))
        .await
        .unwrap();
    assert_eq!(
        result.unwrap_err(),
        khor_catalog::msg::not_a_ticket_base64()
    );
    assert!(root.0.join(".khor/identity.key").is_file());
    assert!(!root.0.join(".khor/endpoint.json").exists());
    eprintln!(
        "PAIR_LEGACY no_resident=true original_ticket_validation=true original_identity_path=true"
    );
}
