use super::*;
use serde_json::json;
use std::fs;

struct Home(PathBuf);
impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "khor-web-managed-cache-{}",
            khor_node::link::fresh_hex().unwrap()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn authenticated_http_cache_works_while_node_starts_without_creating_an_identity() {
    let rt = runtime();
    let home = Home::new();
    let key = key::ensure(&home.0).unwrap();
    let (client, _startup) = khor_gui_core::client::Client::starting(home.0.clone());
    let views = view_lifetime::Views::new(home.0.clone());
    let (parts, _) = hyper::Request::builder()
        .method("POST")
        .uri("/api/tabs_open")
        .header("host", "localhost")
        .header("authorization", format!("Bearer {key}"))
        .body(())
        .unwrap()
        .into_parts();
    let bytes = serde_json::to_vec(&json!({"kind":"page","url":"","device":""})).unwrap();
    let reply = answer_managed(
        rt.handle(),
        &home.0,
        None,
        Some(&client),
        true,
        &views,
        &parts,
        &mut bytes.as_slice(),
    );
    assert_eq!(reply.code, 200);
    assert_eq!(khor_node::tabs::list(&home.0, "page").tabs.len(), 1);
    let (parts, _) = hyper::Request::builder()
        .method("POST")
        .uri("/api/devices")
        .header("host", "localhost")
        .header("authorization", format!("Bearer {key}"))
        .body(())
        .unwrap()
        .into_parts();
    let reply = answer_managed(
        rt.handle(),
        &home.0,
        None,
        Some(&client),
        true,
        &views,
        &parts,
        &mut b"{}".as_slice(),
    );
    assert_eq!(reply.code, 400);
    assert!(!home.0.join(".khor/identity.key").exists());
    assert!(!home.0.join(".khor/endpoint.json").exists());
}

#[test]
fn managed_cache_still_requires_the_original_http_credential_before_any_effect() {
    let rt = runtime();
    let home = Home::new();
    key::ensure(&home.0).unwrap();
    let (client, _startup) = khor_gui_core::client::Client::starting(home.0.clone());
    let views = view_lifetime::Views::new(home.0.clone());
    let (parts, _) = hyper::Request::builder()
        .method("POST")
        .uri("/api/tabs_open")
        .header("host", "localhost")
        .body(())
        .unwrap()
        .into_parts();
    let bytes = serde_json::to_vec(&json!({"kind":"page","url":"","device":""})).unwrap();
    let reply = answer_managed(
        rt.handle(),
        &home.0,
        None,
        Some(&client),
        true,
        &views,
        &parts,
        &mut bytes.as_slice(),
    );
    assert_eq!(reply.code, 401);
    assert!(!home.0.join(".khor/tabs.json").exists());
    assert!(!home.0.join(".khor/identity.key").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn the_same_authenticated_http_listener_answers_reset_then_reads_the_new_owner_and_old_tab_cache() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpStream,
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };
    fn post(
        addr: SocketAddr,
        key: &str,
        command: &str,
        value: serde_json::Value,
    ) -> (u16, serde_json::Value) {
        let body = serde_json::to_vec(&value).unwrap();
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        write!(stream, "POST /api/{command} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
        stream.write_all(&body).unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).unwrap();
        let status = line.split_whitespace().nth(1).unwrap().parse().unwrap();
        let mut length = None;
        loop {
            line.clear();
            assert_ne!(stream.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = Some(value.trim().parse().unwrap());
                }
            }
        }
        let mut body = vec![0; length.expect("sized HTTP response")];
        stream.read_exact(&mut body).unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }
    let rt = runtime();
    let home = Home::new();
    fs::create_dir(home.0.join(".khor")).unwrap();
    let mut policy = khor_node::NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        home.0.join(".khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    let node = Node::open_hosting(home.0.clone(), "web-identity-owner", false).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let started = starts.clone();
    let root = home.0.clone();
    let handle = rt.handle().clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    let server = rt.spawn(node.serve_with(move |node| {
        started.fetch_add(1, Ordering::SeqCst);
        let face = listen_impl(root, ([127, 0, 0, 1], 0).into(), Some((&handle, node))).unwrap();
        send.send((node.clone(), face.addr))
            .unwrap_or_else(|_| panic!("HTTP ready receiver ended"));
        WebStatus::Listening { addr: face.addr }
    }));
    let (old, addr) = rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(15), receive)
            .await
            .unwrap()
            .unwrap()
    });
    let key = key::read(&home.0).unwrap().unwrap();
    let original_key = fs::read(home.0.join(".khor/identity.key")).unwrap();
    let (status, tab) = post(
        addr,
        &key,
        "tabs_open",
        json!({"kind":"page","url":"","device":""}),
    );
    assert_eq!(status, 200);
    let (status, reset) = post(addr, &key, "reset_identity", json!({"name":old.name()}));
    assert_eq!(status, 200);
    assert!(reset.is_null());
    let next = old.identity_owner().unwrap().node().unwrap();
    assert_ne!(next.device_str(), old.device_str());
    assert_ne!(
        fs::read(home.0.join(".khor/identity.key")).unwrap(),
        original_key
    );
    let (status, devices) = post(addr, &key, "devices", json!({}));
    assert_eq!(status, 200);
    assert!(
        devices
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == next.device_str())
    );
    let (status, tabs) = post(addr, &key, "tabs_list", json!({"kind":"page"}));
    assert_eq!(status, 200);
    assert_eq!(tabs["tabs"][0]["id"], tab);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert_eq!(key::read(&home.0).unwrap().unwrap(), key);
    let endpoint: serde_json::Value =
        serde_json::from_slice(&fs::read(home.0.join(".khor/endpoint.json")).unwrap()).unwrap();
    assert_eq!(endpoint["web"]["addr"], addr.to_string());
    assert_eq!(endpoint["pid"], std::process::id());
    assert_eq!(
        rt.block_on(khor_node::link::stop_serving(&home.0)).unwrap(),
        khor_node::khor_agent::RuntimeClose::Closed
    );
    rt.block_on(server).unwrap().unwrap();
}
