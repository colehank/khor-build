//! Child-only synthetic CLI/editor probes and actual post-timeout processes.
#![cfg(target_os = "linux")]
use khor_node::{NetworkPolicy, Node};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const TEST: &str =
    "real_cli_and_editor_probes_are_unmeasured_and_stop_their_processes_after_each_original_budget";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained doctor process fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn process(pid: u32) -> Option<Value> {
    let p = PathBuf::from(format!("/proc/{pid}"));
    let raw = fs::read_to_string(p.join("stat")).ok()?;
    let fields = raw
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    Some(json!({"pid":pid,"startTicks":fields[19],"state":fields[0],
        "running":fields[0]!="Z","cmdline":String::from_utf8_lossy(&fs::read(p.join("cmdline")).unwrap_or_default()).replace('\0'," ")}))
}
struct Children(Vec<(u32, String)>);
impl Children {
    fn remember(&mut self, pid: u32) {
        if let Some(p) = process(pid) {
            self.0
                .push((pid, p["startTicks"].as_str().unwrap().to_owned()));
        }
    }
}
impl Drop for Children {
    fn drop(&mut self) {
        // Only the synthetic child's recorded, unreused private-namespace PIDs.
        for (pid, ticks) in &self.0 {
            if let Some(p) = process(*pid) {
                if p["startTicks"] == *ticks && p["running"] == true {
                    let _ = std::process::Command::new("/bin/kill")
                        .args(["-KILL", &pid.to_string()])
                        .status();
                }
            }
        }
    }
}
fn root() -> Scratch {
    let path = std::env::temp_dir().join(format!(
        "khor-doctor-process-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    ));
    fs::create_dir(&path).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    for name in ["home", "bin", "store", "store/.khor"] {
        fs::create_dir(path.join(name)).unwrap();
    }
    for name in ["khor", "code"] {
        let exe = path.join("bin").join(name);
        fs::write(&exe,b"#!/bin/sh\nprintf '%s\\n' \"$$\" > \"$0.pids\"\nsleep 8 &\nprintf '%s\\n' \"$!\" >> \"$0.pids\"\nwait\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut policy = NetworkPolicy::self_hosted();
    policy.mdns = false;
    fs::write(
        path.join("store/.khor/relays.json"),
        serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
    )
    .unwrap();
    Scratch(path)
}
fn child(root: &Path) {
    assert_eq!(
        std::env::var_os("HOME").map(PathBuf::from).unwrap(),
        root.join("home")
    );
    assert!(
        std::env::var_os("CODEX_HOME").is_none() && std::env::var_os("KHOR_VENDOR_HOME").is_none()
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let n = Arc::new(Node::open_hosting(root.join("store"), "doctor-process-owner", true).unwrap());
    let began = Instant::now();
    let text = khor_gui_core::api::answer_on(rt.handle(), n.root(), Some(&n), "doctor", json!({}))
        .unwrap();
    let elapsed = began.elapsed().as_millis() as u64;
    let rows: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 14);
    for key in ["version", "vscode"] {
        let row = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["key"] == key)
            .unwrap();
        assert_eq!(row["state"], "unmeasured");
        assert!(row["fix"].is_null());
    }
    assert!(elapsed >= 2900 && elapsed < 6000, "elapsed={elapsed}");
    let mut children = Children(Vec::new());
    let mut probes = Vec::new();
    for name in ["khor", "code"] {
        let file = root.join("bin").join(format!("{name}.pids"));
        let pids = fs::read_to_string(&file)
            .expect("the actual synthetic probe was never reached")
            .lines()
            .map(|s| s.parse::<u32>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(pids.len(), 2);
        for pid in &pids {
            children.remember(*pid);
        }
        probes.push((name, pids));
    }
    let by = Instant::now() + Duration::from_secs(1);
    while probes
        .iter()
        .flat_map(|(_, pids)| pids)
        .any(|pid| process(*pid).is_some_and(|v| v["running"] == true))
        && Instant::now() < by
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    let observations = probes
        .iter()
        .map(|(name, pids)| {
            json!({"probe":name,"pids":pids.iter()
        .map(|pid|json!({"pid":pid,"after":process(*pid)})).collect::<Vec<_>>()})
        })
        .collect::<Vec<_>>();
    let all_stopped = observations.iter().all(|v| {
        v["pids"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["after"].is_null() || v["after"]["running"] == false)
    });
    fs::write(root.join("observed.json"),serde_json::to_vec(&json!({"pid":std::process::id(),"elapsedMs":elapsed,
        "actualFourteenRows":true,"bothProbesUnmeasured":true,"observations":&observations,"allRecordedProcessesStopped":all_stopped})).unwrap()).unwrap();
    assert!(
        all_stopped,
        "actual probes still execute after their original row deadlines: {observations:?}"
    );
    drop(rt);
    fs::write(
        root.join("report.json"),
        serde_json::to_vec(&json!({"pid":std::process::id(),
        "elapsedMs":elapsed,"actualFourteenRows":true,"bothProbesUnmeasured":true,
        "actualSyntheticCliAndEditor":true,"observations":observations,
        "allRecordedProcessesStopped":true,"normalRuntimeClose":true}))
        .unwrap(),
    )
    .unwrap();
}
#[test]
fn real_cli_and_editor_probes_are_unmeasured_and_stop_their_processes_after_each_original_budget() {
    if let Some(root) = std::env::var_os("KHOR_DOCTOR_PROCESS_CHILD").map(PathBuf::from) {
        child(&root);
        return;
    }
    let root = root();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--show-output", "--test-threads=1"])
        .env("KHOR_DOCTOR_PROCESS_CHILD", &root.0)
        .env("HOME", root.0.join("home"))
        .env("KHOR_HOME", root.0.join("store"))
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.0.join("bin").display()),
        )
        .env("NO_PROXY", "127.0.0.1,localhost,::1")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("KHOR_VENDOR_HOME")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated doctor child failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let proof: Value =
        serde_json::from_slice(&fs::read(root.0.join("report.json")).unwrap()).unwrap();
    eprintln!(
        "DOCTOR_PROCESSES {}",
        serde_json::to_string(&proof).unwrap()
    );
}
