//! The installed CLI reads Web state from the real resident, which may
//! have a different environment and an OS-assigned ephemeral port.
#![cfg(unix)]

mod scratch;

use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

fn invoke(root: &Path, args: &[&str]) -> Output {
    scratch::khor(root)
        .env("HOME", root)
        .env("LC_ALL", "C")
        .env("KHOR_WEB_MODE", "off")
        .env("KHOR_WEB_PORT", "1")
        .args(args)
        .output()
        .unwrap()
}

fn serve(root: &Path, mode: &str, port: u16) -> scratch::Reaped {
    fs::create_dir_all(root.join(".khor")).unwrap();
    fs::write(
        root.join(".khor/relays.json"),
        r#"{"relays":[{"url":"http://127.0.0.1:1"}],"only_mine":true}"#,
    )
    .unwrap();
    scratch::serve_with(
        root,
        "web-modes",
        &[
            ("HOME", root.to_str().unwrap()),
            ("LC_ALL", "C"),
            ("KHOR_SHELL", "/bin/bash"),
            ("KHOR_WEB_MODE", mode),
            ("KHOR_WEB_PORT", &port.to_string()),
        ],
    )
}

fn web_receipt(root: &Path) -> Value {
    let path = root.join(".khor/endpoint.json");
    let by = Instant::now() + Duration::from_secs(40);
    while Instant::now() < by {
        if let Ok(file) = fs::read(&path)
            && let Ok(value) = serde_json::from_slice::<Value>(&file)
            && let Some(state) = value["web"]["state"].as_str()
            && state != "starting"
        {
            return value["web"].clone();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("no Web receipt from the resident");
}

fn doctor_web(root: &Path) -> Value {
    let output = invoke(root, &["doctor", "--json"]);
    let mut rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    rows.drain(..).find(|row| row["key"] == "web").unwrap()
}

fn page(addr: SocketAddr, cookie: Option<&str>) -> u16 {
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        socket,
        "GET / HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n"
    )
    .unwrap();
    if let Some(key) = cookie {
        write!(socket, "Cookie: khor_key={key}\r\n").unwrap();
    }
    socket.write_all(b"\r\n").unwrap();
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn issued_key(root: &Path, args: &[&str], addr: SocketAddr) -> String {
    let output = invoke(root, args);
    assert!(output.status.success(), "the CLI did not issue a Web link");
    let text = String::from_utf8(output.stdout).unwrap();
    let prefix = format!("http://{addr}/?k=");
    text.lines()
        .find_map(|line| line.trim().strip_prefix(&prefix))
        .expect("the link must use the resident's actual address")
        .to_owned()
}

fn api_response(addr: SocketAddr, key: &str, action: &str, body: Value) -> String {
    let body = body.to_string();
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    write!(
        socket,
        "POST /api/{action} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len(),
    )
    .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    response
}

fn api(addr: SocketAddr, key: &str, action: &str, body: Value) -> Value {
    let response = api_response(addr, key, action, body);
    assert!(
        response.starts_with("HTTP/1.1 200 "),
        "{action}: {response}"
    );
    let (_, payload) = response.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(payload).unwrap()
}

fn runtime_resources(addr: SocketAddr, key: &str) -> (u16, Value) {
    let mut socket = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    write!(
        socket,
        "GET /api/_runtime_resources HTTP/1.1\r\nHost: {addr}\r\n\
         Authorization: Bearer {key}\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    let (header, body) = response.split_once("\r\n\r\n").unwrap();
    let status = header.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap())
}

#[test]
fn loopback_has_its_actual_port_and_requires_a_key() {
    let home = scratch::scratch("web-loopback");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    assert_eq!(web["state"], "listening");
    let addr: SocketAddr = web["addr"].as_str().unwrap().parse().unwrap();
    assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
    assert_ne!(addr.port(), 0);
    assert_eq!(page(addr, None), 403);
    let old = issued_key(&home.0, &["web"], addr);
    assert_eq!(page(addr, Some(&old)), 200);
    let new = issued_key(&home.0, &["web", "--new"], addr);
    assert_eq!(page(addr, Some(&old)), 403);
    assert_eq!(page(addr, Some(&new)), 200);
    assert_eq!(runtime_resources(addr, &old).0, 401);
    let (status, activity) = runtime_resources(addr, &new);
    assert_eq!(status, 200);
    assert!(activity["tasks"].as_u64().unwrap() > 0);
    assert_eq!(activity["chat"], json!({"views": 0, "resources": 0}));

    #[cfg(target_os = "linux")]
    {
        let other = ([127, 0, 0, 2], addr.port()).into();
        assert!(TcpStream::connect_timeout(&other, Duration::from_millis(500)).is_err());
    }
    let doctor = doctor_web(&home.0);
    assert_eq!(doctor["state"], "ok");
    assert!(doctor["said"].as_str().unwrap().contains(&addr.to_string()));
}

#[test]
fn lan_uses_a_wildcard_listener() {
    let home = scratch::scratch("web-lan");
    let _keeper = serve(&home.0, "lan", 0);
    let web = web_receipt(&home.0);
    assert_eq!(web["state"], "listening");
    let addr: SocketAddr = web["addr"].as_str().unwrap().parse().unwrap();
    assert_eq!(addr.ip(), Ipv4Addr::UNSPECIFIED);
    let loopback = SocketAddr::from(([127, 0, 0, 1], addr.port()));
    assert_eq!(page(loopback, None), 403);
    let key = fs::read_to_string(home.0.join(".khor/web.key")).unwrap();
    assert_eq!(runtime_resources(loopback, key.trim()).0, 404);
    #[cfg(target_os = "linux")]
    assert_eq!(page(([127, 0, 0, 2], addr.port()).into(), None), 403);
    assert_eq!(doctor_web(&home.0)["state"], "ok");
}

#[test]
fn rotating_the_key_releases_the_old_view_and_preserves_the_shell() {
    let home = scratch::scratch("web-key-lease");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    let addr = web["addr"].as_str().unwrap().parse().unwrap();
    let old = issued_key(&home.0, &["web"], addr);
    let session = api(
        addr,
        &old,
        "open_shell",
        json!({
            "machine": "", "cwd": home.0, "command": "", "title": "rotation fixture",
            "token": "web-rotation-fixture-2026"
        }),
    );
    let id = session.as_str().unwrap();
    let host_file = home
        .0
        .join(".khor/sessions")
        .join(id.replace('/', "-"))
        .join("host.json");
    let host = fs::read(&host_file).unwrap();
    let attach = |key| {
        let lease = api(
            addr,
            key,
            "attachment_begin",
            json!({"id": id, "kind": "terminal"}),
        );
        api(
            addr,
            key,
            "term_open",
            json!({"id": id, "lease": lease, "cols": 80, "rows": 24}),
        );
        api(addr, key, "term_attach", json!({"id": id, "lease": lease}));
        api(addr, key, "term_ready", json!({"id": id, "lease": lease}));
        lease
    };
    let retired = attach(&old);
    assert_eq!(
        runtime_resources(addr, &old).1["terminal"],
        json!({"views": 1, "resources": 1})
    );
    assert!(
        api_response(
            addr,
            &old,
            "chat_leave",
            json!({"id": id, "lease": retired}),
        )
        .starts_with("HTTP/1.1 400 ")
    );

    let current = issued_key(&home.0, &["web", "--new"], addr);
    assert!(
        api_response(addr, &old, "sessions", json!({"by": "recent"})).starts_with("HTTP/1.1 401 ")
    );
    assert!(
        api_response(
            addr,
            &current,
            "term_stream",
            json!({
                "id": id, "lease": retired, "since": 0
            })
        )
        .starts_with("HTTP/1.1 400 ")
    );
    assert!(
        !api_response(addr, &current, "window_maximize_toggle", json!({}))
            .starts_with("HTTP/1.1 200 ")
    );
    let deadline = Instant::now() + Duration::from_secs(6);
    while runtime_resources(addr, &current).1["terminal"] != json!({"views": 0, "resources": 0}) {
        assert!(
            Instant::now() < deadline,
            "retired Web key kept its terminal resource"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let fresh = attach(&current);
    assert_eq!(fs::read(&host_file).unwrap(), host);
    api(
        addr,
        &current,
        "term_key",
        json!({
            "id": id, "lease": fresh, "keys": "printf %s ready > rotation-proof\r"
        }),
    );
    let proof = home.0.join("rotation-proof");
    let deadline = Instant::now() + Duration::from_secs(5);
    while fs::read_to_string(&proof).ok().as_deref() != Some("ready") {
        assert!(
            Instant::now() < deadline,
            "the new lease did not reach the same PTY"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    api(
        addr,
        &current,
        "term_leave",
        json!({"id": id, "lease": fresh}),
    );
    assert!(invoke(&home.0, &["close", id]).status.success());
    let log = fs::read_to_string(home.0.join("serve.log")).unwrap();
    assert!(!log.contains(&old) && !log.contains(&current));
}

#[test]
fn the_browser_can_read_empty_child_attention_without_restarting_the_node() {
    let home = scratch::scratch("web-child-attention");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    let addr: SocketAddr = web["addr"].as_str().unwrap().parse().unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let endpoint = home.0.join(".khor/endpoint.json");
    let owner =
        || serde_json::from_slice::<Value>(&fs::read(&endpoint).unwrap()).unwrap()["pid"].clone();
    let pid = owner();
    assert!(pid.is_u64());
    let reply = api(
        addr,
        &key,
        "khor_agent",
        json!({
            "machine": "web-modes",
            "action": "manage",
            "payload": {"operation": "children", "summary_only": true}
        }),
    );
    assert_eq!(
        reply["data"],
        serde_json::json!({"count": 0, "at_least": false})
    );
    assert_eq!(owner(), pid);
}

#[test]
fn cli_top_uses_the_resident_and_keeps_the_older_node_fallback() {
    let home = scratch::scratch("cli-machine-details");
    let _keeper = serve(&home.0, "off", 0);
    assert_eq!(web_receipt(&home.0)["state"], "disabled");
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut receipt: Value = serde_json::from_slice(&published).unwrap();
    let pid = receipt["pid"].clone();

    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let answer = invoke(&home.0, &["top"]);
    assert!(
        answer.status.success(),
        "{}",
        String::from_utf8_lossy(&answer.stderr)
    );
    assert!(String::from_utf8_lossy(&answer.stdout).contains("khor"));
    drop(gate);

    receipt["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let unavailable = invoke(&home.0, &["top"]);
    assert!(!unavailable.status.success());
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("handoff port"));

    receipt["face_read_version"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let older = invoke(&home.0, &["top"]);
    fs::write(&endpoint, published).unwrap();
    assert!(
        older.status.success(),
        "{}",
        String::from_utf8_lossy(&older.stderr)
    );
    let current: Value = serde_json::from_slice(&fs::read(&endpoint).unwrap()).unwrap();
    assert_eq!(current["pid"], pid);
}

#[test]
fn web_machine_details_use_the_resident_while_node_open_is_blocked() {
    let home = scratch::scratch("web-machine-details");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    let addr = web["addr"].as_str().unwrap().parse().unwrap();
    let key = issued_key(&home.0, &["web"], addr);

    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut disabled: Value = serde_json::from_slice(&published).unwrap();
    let pid = disabled["pid"].clone();
    disabled["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&disabled).unwrap()).unwrap();

    let load = api(
        addr,
        &key,
        "load",
        json!({"machine": "", "top": 12, "by": "pid", "desc": false}),
    );
    let current: Value = serde_json::from_slice(&fs::read(&endpoint).unwrap()).unwrap();
    fs::write(&endpoint, published).unwrap();
    assert_eq!(current["pid"], pid);
    let rows = load["top"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.len() <= 12);
    let pids = rows.iter().map(|row| row["pid"].as_u64().unwrap());
    assert!(pids.is_sorted());
    assert!(load["cpu_day"]["buckets"].is_array());
}

#[test]
fn a_web_terminal_joins_the_live_host_with_no_local_ipc() {
    let home = scratch::scratch("web-terminal-route");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    let addr = web["addr"].as_str().unwrap().parse().unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let opened = scratch::khor(&home.0)
        .env("HOME", &home.0)
        .env("KHOR_SHELL", "/bin/sh")
        .current_dir(&home.0)
        .args(["open", "-d", "--title", "web-route-proof"])
        .output()
        .unwrap();
    assert!(opened.status.success(), "{:?}", opened.stderr);
    let session = String::from_utf8(opened.stdout).unwrap();
    let id = session.trim();
    let lease = api(
        addr,
        &key,
        "attachment_begin",
        json!({"id": id, "kind": "terminal"}),
    );

    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut disabled: Value = serde_json::from_slice(&published).unwrap();
    disabled["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&disabled).unwrap()).unwrap();

    assert!(
        api(
            addr,
            &key,
            "term_open",
            json!({"id": id, "lease": lease, "cols": 80, "rows": 24, "history": 2000}),
        )
        .is_null()
    );
    let start = api(addr, &key, "term_attach", json!({"id": id, "lease": lease}));
    assert_eq!(
        runtime_resources(addr, &key).1["terminal"],
        json!({"views": 1, "resources": 1})
    );
    api(addr, &key, "term_ready", json!({"id": id, "lease": lease}));
    api(
        addr,
        &key,
        "term_key",
        json!({
            "id": id, "lease": lease,
            "keys": "printf %s held-gate > terminal-ready; printf 'held-gate\\n'\r"
        }),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let stream = api(
            addr,
            &key,
            "term_stream",
            json!({"id": id, "lease": lease, "since": 0}),
        );
        if stream["seq"].as_u64().unwrap() > start["seq"].as_u64().unwrap()
            && fs::read_to_string(home.0.join("terminal-ready"))
                .ok()
                .as_deref()
                == Some("held-gate")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the live PTY did not execute input"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    drop(gate);
    api(addr, &key, "term_leave", json!({"id": id, "lease": lease}));
    assert_eq!(
        runtime_resources(addr, &key).1["terminal"],
        json!({"views": 0, "resources": 0})
    );
    fs::write(&endpoint, published).unwrap();
    assert!(invoke(&home.0, &["close", id]).status.success());
}

#[test]
fn the_browser_reads_files_without_opening_the_store_or_using_local_ipc() {
    let home = scratch::scratch("web-live-file-reader");
    let text_path = home.0.join("proof.txt");
    let text = "file opened over the resident\n".repeat(12_000);
    fs::write(&text_path, &text).unwrap();
    let svg_path = home.0.join("proof.svg");
    fs::write(&svg_path, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();

    let _keeper = serve(&home.0, "loopback", 0);
    let addr = web_receipt(&home.0)["addr"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut disabled: Value = serde_json::from_slice(&published).unwrap();
    disabled["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&disabled).unwrap()).unwrap();

    let listing = api(addr, &key, "ls", json!({"machine": "", "path": home.0}));
    assert!(
        listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file["name"] == "proof.txt")
    );
    let text_request = json!({"machine": "", "path": text_path});
    let stat = api(addr, &key, "stat_text", text_request.clone());
    assert_eq!(stat["total"], text.len());
    let read = api(addr, &key, "read_text", text_request);
    assert_eq!(read["text"], text);
    assert_eq!(read["cut"], false);
    let svg_request = json!({"machine": "", "path": svg_path});
    let preview = api(addr, &key, "preview", svg_request.clone());
    assert_eq!(preview["kind"], "svg");
    assert!(!preview["data"].as_str().unwrap().is_empty());
    let resource = api(addr, &key, "file_resource_open", svg_request);
    assert!(resource["url"].as_str().unwrap().ends_with("/proof.svg"));
    api(
        addr,
        &key,
        "file_resource_close",
        json!({"id": resource["id"]}),
    );
    fs::write(&endpoint, published).unwrap();
}

#[test]
fn the_browser_edits_files_without_opening_the_store_or_using_local_ipc() {
    let home = scratch::scratch("web-live-file-writer");
    let _keeper = serve(&home.0, "loopback", 0);
    let addr = web_receipt(&home.0)["addr"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut disabled: Value = serde_json::from_slice(&published).unwrap();
    disabled["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&disabled).unwrap()).unwrap();

    let folder = home.0.join("editor");
    let notes = folder.join("notes.txt");
    api(addr, &key, "mkdir", json!({"path": folder}));
    let initial = json!({"machine": "", "path": notes, "was": "", "text": "first\n"});
    let refused = api_response(addr, "invalid-key", "write_text", initial.clone());
    assert!(refused.starts_with("HTTP/1.1 401 "), "{refused}");
    assert!(!notes.exists());
    let first = api(addr, &key, "write_text", initial);
    let updated = "next\n".repeat(80_000);
    let second = api(
        addr,
        &key,
        "write_text",
        json!({"machine": "", "path": notes, "was": first["digest"], "text": updated}),
    );
    assert_ne!(second["digest"], first["digest"]);
    let stale = api_response(
        addr,
        &key,
        "write_text",
        json!({"machine": "", "path": notes, "was": first["digest"], "text": "stale"}),
    );
    assert!(stale.starts_with("HTTP/1.1 400 "), "{stale}");
    assert!(!stale.contains("KHOR_FILE_SAVE_UNCONFIRMED"), "{stale}");
    assert_eq!(fs::read_to_string(&notes).unwrap(), updated);

    let moved = folder.join("moved.txt");
    api(
        addr,
        &key,
        "rename_path",
        json!({"from": notes, "to": moved}),
    );
    assert!(!notes.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), updated);
    api(addr, &key, "touch", json!({"path": notes}));
    assert_eq!(fs::metadata(&notes).unwrap().len(), 0);
    let conflict = api_response(
        addr,
        &key,
        "rename_path",
        json!({"from": notes, "to": moved}),
    );
    assert!(conflict.starts_with("HTTP/1.1 400 "), "{conflict}");
    assert!(notes.is_file());
    assert_eq!(fs::read_to_string(&moved).unwrap(), updated);
    fs::write(&endpoint, published).unwrap();
}

#[test]
fn the_browser_reads_and_edits_the_live_node_without_a_local_handoff() {
    let home = scratch::scratch("web-in-process-drafts");
    let _keeper = serve(&home.0, "loopback", 0);
    let addr = web_receipt(&home.0)["addr"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();

    // Keep the resident running while making its published IPC route unusable.
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut no_handoff: Value = serde_json::from_slice(&published).unwrap();
    no_handoff["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&no_handoff).unwrap()).unwrap();

    assert_eq!(api(addr, &key, "session_drafts", json!({})), json!([]));
    let revision =
        json!({"id": "first-draft", "key": "khor:wide/all", "text": "unsent", "at_ms": 1});
    assert_eq!(
        api(
            addr,
            &key,
            "session_draft_edit",
            json!({"revision": revision, "parents": []})
        ),
        json!([revision])
    );
    assert_eq!(
        api(addr, &key, "session_drafts", json!({})),
        json!([revision])
    );
    let devices = api(addr, &key, "devices", json!({}));
    assert!(devices.as_array().unwrap().iter().any(|row| {
        row["me"] == true && row["id"] == no_handoff["id"] && row["name"] == "web-modes"
    }));

    let board = "wide/all";
    assert!(
        api(
            addr,
            &key,
            "rename_session",
            json!({"id": board, "title": "Live Web title"})
        )
        .is_null()
    );
    assert!(api(addr, &key, "pin_session", json!({"id": board, "on": true})).is_null());
    assert!(api(addr, &key, "seen", json!({"id": board, "at_ms": 1})).is_null());
    assert!(
        api(
            addr,
            &key,
            "seen_snapshot",
            json!({"id": board, "messages": []})
        )
        .is_null()
    );
    let rows = api(addr, &key, "sessions", json!({"by": "recent"}));
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == board)
        .unwrap();
    assert_eq!(row["title"], "Live Web title");
    assert_eq!(row["pinned"], true);
    fs::write(&endpoint, published).unwrap();
}

#[test]
fn web_reads_published_devices_while_the_devices_pile_is_held() {
    let home = scratch::scratch("web-device-pile-read");
    let _keeper = serve(&home.0, "loopback", 0);
    let addr = web_receipt(&home.0)["addr"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let current = api(addr, &key, "devices", json!({}));
    let id = &current
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["me"] == true)
        .unwrap()["id"];
    api(
        addr,
        &key,
        "rename_machine",
        json!({"id": id, "name": "Published device"}),
    );
    api(
        addr,
        &key,
        "rename_session",
        json!({"id": "wide/all", "title": "Published session"}),
    );
    let pile = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/devices/.pile"))
        .unwrap();
    pile.try_lock().unwrap();

    let devices = api(addr, &key, "devices", json!({}));
    assert!(devices.as_array().unwrap().iter().any(|row| {
        row["id"] == *id && row["me"] == true && row["shown"] == "Published device"
    }));
    let rows = api(addr, &key, "sessions", json!({"by": "recent"}));
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .any(|row| { row["id"] == "wide/all" && row["title"] == "Published session" })
    );
}

#[test]
fn web_reads_and_edits_have_a_deadline_while_the_titles_pile_is_held() {
    let home = scratch::scratch("web-in-process-deadline");
    let _keeper = serve(&home.0, "loopback", 0);
    let addr = web_receipt(&home.0)["addr"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let board = "wide/all";
    api(
        addr,
        &key,
        "rename_session",
        json!({"id": board, "title": "Before the lock"}),
    );
    let pile = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/titles/.pile"))
        .unwrap();
    pile.try_lock().unwrap();

    let started = Instant::now();
    let (read, edit) = std::thread::scope(|scope| {
        let read = scope.spawn(|| api_response(addr, &key, "sessions", json!({"by": "recent"})));
        let edit = api_response(
            addr,
            &key,
            "rename_session",
            json!({"id": board, "title": "Committed after timeout"}),
        );
        (read.join().unwrap(), edit)
    });
    assert!(read.starts_with("HTTP/1.1 400 "), "{read}");
    assert!(
        edit.starts_with("HTTP/1.1 400 ") && edit.contains("FaceSessionEdit"),
        "{edit}"
    );
    assert!(started.elapsed() >= Duration::from_secs(4));
    assert!(started.elapsed() < Duration::from_secs(8));
    drop(pile);

    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let rows = api(addr, &key, "sessions", json!({"by": "recent"}));
        if rows
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == board && row["title"] == "Committed after timeout")
        {
            break;
        }
        assert!(
            Instant::now() < until,
            "the admitted write stopped with its reply"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn the_browser_creates_and_closes_shells_with_no_local_ipc() {
    let home = scratch::scratch("web-shell-control");
    let _keeper = serve(&home.0, "loopback", 0);
    let web = web_receipt(&home.0);
    let addr = web["addr"].as_str().unwrap().parse().unwrap();
    let key = issued_key(&home.0, &["web"], addr);
    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.0.join(".khor/trust-mutation/gate"))
        .unwrap();
    gate.try_lock().unwrap();
    let endpoint = home.0.join(".khor/endpoint.json");
    let published = fs::read(&endpoint).unwrap();
    let mut disabled: Value = serde_json::from_slice(&published).unwrap();
    disabled["ipc_port"] = json!(0);
    fs::write(&endpoint, serde_json::to_vec(&disabled).unwrap()).unwrap();

    let start = json!({
        "machine": "",
        "cwd": home.0,
        "command": "printf '%s\\n' once >> startup-count",
        "title": "resident-shell",
        "token": "resident-shell-token-1",
    });
    let session = api(addr, &key, "open_shell", start.clone());
    assert_eq!(api(addr, &key, "open_shell", start.clone()), session);
    let id = session.as_str().unwrap();
    assert!(id.starts_with("shell/"));
    let directory = home.0.join(".khor/sessions").join(id.replace('/', "-"));
    assert!(directory.join("host.json").is_file());

    let lease = api(
        addr,
        &key,
        "attachment_begin",
        json!({"id": id, "kind": "terminal"}),
    );
    api(
        addr,
        &key,
        "term_open",
        json!({"id": id, "lease": lease, "cols": 80, "rows": 24, "history": 2000}),
    );
    api(addr, &key, "term_attach", json!({"id": id, "lease": lease}));
    api(addr, &key, "term_ready", json!({"id": id, "lease": lease}));
    let count = home.0.join("startup-count");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !count.is_file() {
        assert!(Instant::now() < deadline, "shell startup did not run");
        std::thread::sleep(Duration::from_millis(25));
    }
    api(addr, &key, "term_leave", json!({"id": id, "lease": lease}));
    assert!(api(addr, &key, "close_session", json!({"id": id})).is_null());
    assert!(!directory.exists());
    assert_eq!(api(addr, &key, "open_shell", start), session);
    assert!(
        !directory.exists(),
        "a delayed retry reopened the closed shell"
    );
    assert_eq!(fs::read_to_string(count).unwrap(), "once\n");

    let cli_session = api(
        addr,
        &key,
        "open_shell",
        json!({"machine": "", "cwd": home.0, "command": "", "token": "resident-shell-token-2"}),
    );
    fs::write(&endpoint, published).unwrap();
    let closed = invoke(&home.0, &["close", cli_session.as_str().unwrap()]);
    assert!(closed.status.success(), "{:?}", closed.stderr);
}

#[test]
fn off_and_a_busy_port_leave_the_node_up_with_no_new_key() {
    let barrier = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = barrier.local_addr().unwrap().port();
    for (mode, state, health) in [
        ("off", "disabled", "ok"),
        ("lan", "unavailable", "warn"),
        ("unknown", "unavailable", "warn"),
    ] {
        let home = scratch::scratch(mode);
        let _keeper = serve(&home.0, mode, port);
        assert_eq!(web_receipt(&home.0)["state"], state);
        assert!(invoke(&home.0, &["devices"]).status.success());
        let result = invoke(&home.0, &["web", "--new"]);
        assert!(!result.status.success());
        assert!(!String::from_utf8_lossy(&result.stdout).contains("?k="));
        assert!(!home.0.join(".khor/web.key").exists());
        assert_eq!(doctor_web(&home.0)["state"], health);
    }
}
