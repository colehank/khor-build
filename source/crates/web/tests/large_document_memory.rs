//! Manual Linux gate against an owned, actually listening HTTP process.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HELPER: &str = "owned_document_http_worker";
const OWNER: &str = "KHOR_WEB_MEMORY_OWNER";
const ROOT: &str = "KHOR_WEB_MEMORY_ROOT";
const TEXT: usize = 12 * 1024 * 1024;

fn birth(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .unwrap()
        .rsplit_once(") ")
        .unwrap()
        .1
        .split_whitespace()
        .nth(19)
        .unwrap()
        .to_owned()
}

fn private_network() {
    // An inherited sysfs mount can still describe the host's network namespace.
    let interfaces: Vec<_> = fs::read_to_string("/proc/net/dev")
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, _)| name.trim().to_owned())
        .collect();
    assert_eq!(
        interfaces,
        ["lo"],
        "use a private loopback-only network namespace"
    );
}

struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        if self.0.try_wait().is_ok_and(|status| status.is_none()) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn snapshot(child: &mut Owned, started: &str) -> serde_json::Value {
    let pid = child.0.id();
    assert!(child.0.try_wait().unwrap().is_none(), "HTTP owner exited");
    assert_eq!(birth(pid), started);
    let actual = fs::metadata(format!("/proc/{pid}/exe")).unwrap();
    let expected = fs::metadata(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(
        (actual.dev(), actual.ino()),
        (expected.dev(), expected.ino())
    );
    let mut memory = serde_json::Map::new();
    for line in fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
        .unwrap()
        .lines()
    {
        if let Some((name, value)) = line.split_once(':')
            && matches!(name, "Pss" | "Pss_Anon" | "Private_Dirty" | "Rss")
        {
            memory.insert(
                name.to_owned(),
                value
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap()
                    .into(),
            );
        }
    }
    assert_eq!(birth(pid), started);
    serde_json::json!({"pid":pid,"startTicks":started,"memoryKiB":memory})
}

fn read_text(addr: SocketAddr, key: &str, path: &Path) -> (usize, u128) {
    let started = Instant::now();
    let body = serde_json::to_vec(&serde_json::json!({"machine":"","path":path})).unwrap();
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut stream = BufReader::new(stream);
    write!(stream.get_mut(), "POST /api/read_text HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
    stream.get_mut().write_all(&body).unwrap();
    let mut status = String::new();
    stream.read_line(&mut status).unwrap();
    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(stream.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let length = length.expect("original full JSON response length");
    assert!(length < 32 * 1024 * 1024);
    let mut reply = vec![0; length];
    stream.read_exact(&mut reply).unwrap();
    assert!(
        status.starts_with("HTTP/1.1 200 "),
        "HTTP result {status}: {}",
        String::from_utf8_lossy(&reply[..reply.len().min(512)])
    );
    let reply: serde_json::Value = serde_json::from_slice(&reply).unwrap();
    let text = reply["text"].as_str().expect("real FileText reply");
    assert_eq!(text.len(), TEXT);
    assert!(text.bytes().all(|byte| byte == b's'));
    assert_eq!(reply["total"].as_u64(), Some(TEXT as u64));
    assert_eq!(reply["binary"].as_bool(), Some(false));
    assert_eq!(reply["cut"].as_bool(), Some(false));
    (text.len(), started.elapsed().as_millis())
}

#[test]
#[ignore = "manual real 12MiB HTTP memory gate; run in a private Linux PID/network namespace"]
fn repeated_large_documents_keep_the_original_32mib_recovery_budget() {
    private_network();
    let root = std::env::temp_dir().join(format!(
        "khor-web-document-memory-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let home = root.join("home");
    fs::create_dir(&home).unwrap();
    fs::create_dir(home.join(".khor")).unwrap();
    fs::write(
        home.join(".khor/relays.json"),
        br#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let text = home.join("large.txt");
    File::create(&text)
        .unwrap()
        .write_all(&vec![b's'; TEXT])
        .unwrap();
    let log = File::create(root.join("child.log")).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            HELPER,
            "--nocapture",
            "--test-threads=1",
        ])
        .env(OWNER, std::process::id().to_string())
        .env(ROOT, &root)
        .env("HOME", &home)
        .env("KHOR_HOME", &home)
        .env("KHOR_RUNTIME_DIR", root.join("runtime"))
        .env("KHOR_NO_MDNS", "1")
        .env("KHOR_WEB_MODE", "loopback")
        .env("KHOR_WEB_PORT", "0")
        .env_remove("KHOR_SESSION")
        .env_remove("LD_PRELOAD")
        .env_remove("RUST_MIN_STACK")
        .env_remove("GLIBC_TUNABLES")
        .stdin(Stdio::piped())
        .stdout(log.try_clone().unwrap())
        .stderr(log);
    // Own only this child's allocator policy. Never change the invoking shell.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MALLOC_") {
            command.env_remove(name);
        }
    }
    let mut child = Owned(command.spawn().unwrap());
    let born = birth(child.0.id());
    let until = Instant::now() + Duration::from_secs(45);
    let ready = root.join("ready.json");
    while !ready.is_file() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "owned HTTP child exited; fixture {}",
            root.display()
        );
        assert!(Instant::now() < until, "owned HTTP readiness deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
    let ready: serde_json::Value = serde_json::from_slice(&fs::read(ready).unwrap()).unwrap();
    assert_eq!(ready["pid"].as_u64(), Some(u64::from(child.0.id())));
    assert_eq!(ready["startTicks"].as_str(), Some(born.as_str()));
    let addr: SocketAddr = ready["addr"].as_str().unwrap().parse().unwrap();
    let key = ready["key"].as_str().unwrap();
    // The original steady-window budget starts after a real large-document warmup.
    read_text(addr, key, &text);
    let before = snapshot(&mut child, &born);
    let mut samples = Vec::new();
    for index in 0..80 {
        let (bytes, elapsed) = read_text(addr, key, &text);
        samples.push(serde_json::json!({"request":index,"bytes":bytes,"elapsedMs":elapsed,"resident":snapshot(&mut child,&born)}));
    }
    let after = snapshot(&mut child, &born);
    drop(child.0.stdin.take());
    let until = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < until,
            "owned HTTP process cleanup deadline"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    println!(
        "[WEB-DOCUMENT-CHILD] {}",
        fs::read_to_string(root.join("child.log")).unwrap()
    );
    println!(
        "[WEB-DOCUMENT-MEMORY] {}",
        serde_json::json!({"before":before,"after":after,"samples":samples,"requests":81,"textBytes":TEXT,"normalChildExit":status.success(),"fixture":root})
    );
    assert!(status.success(), "real HTTP helper failed");
    let delta = after["memoryKiB"]["Pss"]
        .as_u64()
        .unwrap()
        .saturating_sub(before["memoryKiB"]["Pss"].as_u64().unwrap());
    assert!(
        delta <= 32 * 1024,
        "the original 32MiB steady recovery budget failed after 80 real large HTTP reads: growth {delta}KiB; fixture {}",
        root.display()
    );
}

#[test]
#[ignore = "owned HTTP memory helper only, never an independent parent test"]
fn owned_document_http_worker() {
    private_network();
    let parent = fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("PPid:").map(str::trim))
        .unwrap()
        .to_owned();
    assert_eq!(parent, std::env::var(OWNER).expect("owned invocation only"));
    let root = PathBuf::from(std::env::var_os(ROOT).expect("owned private root"));
    assert!(root.is_absolute());
    let node = khor_node::Node::open_hosting(root.join("home"), "memory", false).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let ready_root = root.clone();
    // File reads require the resident's real endpoint, installed by serve_with.
    let serving = runtime.spawn(async move {
        node.serve_with(move |node| {
            let status = khor_web::start_resident_web(node, &tokio::runtime::Handle::current());
            let addr = match &status {
                khor_node::face::WebStatus::Listening { addr } => addr,
                _ => panic!("real resident Web did not listen"),
            };
            let key = khor_web::key::read(node.root()).unwrap().unwrap();
            let ready = serde_json::to_vec(&serde_json::json!({"pid":std::process::id(),"startTicks":birth(std::process::id()),"addr":addr,"key":key})).unwrap();
            let next = ready_root.join("ready.next");
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&next)
                .unwrap()
                .write_all(&ready)
                .unwrap();
            fs::rename(next, ready_root.join("ready.json")).unwrap();
            status
        })
        .await
    });
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    assert!(
        input.is_empty(),
        "only the owning parent's EOF stops this helper"
    );
    runtime.block_on(async {
        let closed = khor_node::link::shutdown(&root.join("home")).await.unwrap();
        assert!(!matches!(closed, khor_node::khor_agent::RuntimeClose::Busy));
        tokio::time::timeout(Duration::from_secs(15), serving)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
}
