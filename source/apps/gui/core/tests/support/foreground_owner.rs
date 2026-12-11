use khor_node::Node;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}
pub struct Scratch(pub PathBuf);
impl Scratch {
    pub fn new(label: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "khor-foreground-files-{label}-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&p).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
        Self(p)
    }
    pub fn no_relays(&self) {
        fs::create_dir(self.0.join(".khor")).unwrap();
        fs::write(
            self.0.join(".khor/relays.json"),
            br#"{"relays":[],"only_mine":true}"#,
        )
        .unwrap();
    }
    pub fn observe(&self, v: Value) {
        fs::write(self.0.join("observed.json"), v.to_string()).unwrap();
        eprintln!("FOREGROUND_FILES {} {v}", self.0.display());
    }
}
pub struct Served<'a> {
    rt: &'a tokio::runtime::Runtime,
    pub root: Scratch,
    pub node: Arc<Node>,
    pub client: khor_gui_core::client::Client,
    _startup: Arc<khor_gui_core::client::Startup>,
    endpoint: Vec<u8>,
    server: Option<tokio::task::JoinHandle<Result<(), String>>>,
}
impl<'a> Served<'a> {
    pub fn start(rt: &'a tokio::runtime::Runtime, label: &str) -> Self {
        let root = Scratch::new(label);
        root.no_relays();
        let node = Node::open_hosting(root.0.clone(), "foreground-actual-owner", false).unwrap();
        let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
        let startup = Arc::new(startup);
        let ready = startup.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            ready.ready(node).unwrap();
            tx.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), rx)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(b) = fs::read(root.0.join(".khor/endpoint.json")) {
                if serde_json::from_slice::<Value>(&b)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break b;
                }
            }
            assert!(Instant::now() < by, "final publication absent");
            std::thread::sleep(Duration::from_millis(10));
        };
        Self {
            rt,
            root,
            node,
            client,
            _startup: startup,
            endpoint,
            server: Some(server),
        }
    }
    pub fn fence_without_metadata(&self) -> fs::File {
        fs::remove_file(self.root.0.join(".khor/endpoint.json")).unwrap();
        self.fence()
    }
    pub fn fence(&self) -> fs::File {
        let f = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.0.join(".khor/trust-mutation/gate"))
            .unwrap();
        f.try_lock().unwrap();
        assert_eq!(
            Node::try_open(self.root.0.clone()).err().as_deref(),
            Some("document transfer state busy")
        );
        f
    }
    pub fn close(&mut self) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        assert_eq!(
            self.rt
                .block_on(khor_node::link::stop_serving(&self.root.0))
                .unwrap(),
            khor_node::khor_agent::RuntimeClose::Closed
        );
        self.rt
            .block_on(self.server.take().unwrap())
            .unwrap()
            .unwrap();
    }
}
impl Drop for Served<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.server.take() {
            let _ = fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint);
            let _ = self
                .rt
                .block_on(khor_node::link::stop_serving(&self.root.0));
            s.abort();
        }
    }
}
pub fn external(root: &Scratch) -> khor_gui_core::client::Client {
    let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
    startup.external_ready();
    client
}
pub async fn get(url: &str, extra: &str) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let url = url::Url::parse(url).unwrap();
    let port = url.port().unwrap();
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    s.write_all(
        format!(
            "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{extra}\r\n",
            url.path()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut all = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut all))
        .await
        .unwrap()
        .unwrap();
    let split = all.windows(4).position(|b| b == b"\r\n\r\n").unwrap();
    (
        String::from_utf8(all[..split].to_vec())
            .unwrap()
            .to_lowercase(),
        all[split + 4..].to_vec(),
    )
}

impl<'a> Served<'a> {
    /// New lifecycle cases use the current self-hosted policy spelling.
    pub fn start_isolated(rt: &'a tokio::runtime::Runtime, label: &str) -> Self {
        Self::start_named(rt, label, "workspace-actual-owner")
    }
    pub fn start_named(rt: &'a tokio::runtime::Runtime, label: &str, name: &str) -> Self {
        Self::start_named_capability(rt, label, name, false)
    }
    /// Only fixtures that seed a locally hosted shell opt into this capability.
    pub fn start_isolated_hosting(rt: &'a tokio::runtime::Runtime, label: &str) -> Self {
        Self::start_named_capability(rt, label, "workspace-actual-owner", true)
    }
    pub fn start_named_hosting(rt: &'a tokio::runtime::Runtime, label: &str, name: &str) -> Self {
        Self::start_named_capability(rt, label, name, true)
    }
    fn start_named_capability(
        rt: &'a tokio::runtime::Runtime,
        label: &str,
        name: &str,
        hosts: bool,
    ) -> Self {
        let root = Scratch::new(label);
        fs::create_dir(root.0.join(".khor")).unwrap();
        let mut policy = khor_node::NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            root.0.join(".khor/relays.json"),
            serde_json::to_vec(&serde_json::json!({"version":1,"policy":policy,"relays":[]}))
                .unwrap(),
        )
        .unwrap();
        let node = Node::open_hosting(root.0.clone(), name, hosts).unwrap();
        let (client, startup) = khor_gui_core::client::Client::starting(root.0.clone());
        let startup = Arc::new(startup);
        let ready = startup.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let server = rt.spawn(node.serve_with(move |node| {
            ready.ready(node).unwrap();
            tx.send(node.clone())
                .unwrap_or_else(|_| panic!("ready receiver ended"));
            khor_node::face::WebStatus::Disabled
        }));
        let node = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(15), rx)
                .await
                .unwrap()
                .unwrap()
        });
        let by = Instant::now() + Duration::from_secs(8);
        let endpoint = loop {
            if let Ok(b) = fs::read(root.0.join(".khor/endpoint.json")) {
                if serde_json::from_slice::<Value>(&b)
                    .is_ok_and(|v| v["web"]["state"] == "disabled")
                {
                    break b;
                }
            }
            assert!(Instant::now() < by);
            std::thread::sleep(Duration::from_millis(10));
        };
        Self {
            rt,
            root,
            node,
            client,
            _startup: startup,
            endpoint,
            server: Some(server),
        }
    }
    pub fn shutdown_observed(
        &mut self,
    ) -> (khor_node::khor_agent::RuntimeClose, Result<(), String>) {
        fs::write(self.root.0.join(".khor/endpoint.json"), &self.endpoint).unwrap();
        let outcome = self
            .rt
            .block_on(khor_node::link::shutdown(&self.root.0))
            .unwrap();
        let result = self.rt.block_on(self.server.take().unwrap()).unwrap();
        (outcome, result)
    }
}
