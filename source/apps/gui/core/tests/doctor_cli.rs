//! The compatibility path must still announce the root it actually created.
#![cfg(target_os = "linux")]
use khor_node::{NetworkPolicy, Node};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

const TEST: &str = "cold_checklist_and_identity_remedy_keep_the_original_cli_root_birth_notice";
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("retained doctor CLI fixture: {}", self.0.display());
        } else {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
fn child(root: &Path) {
    assert_eq!(
        std::env::var_os("HOME").map(PathBuf::from).unwrap(),
        root.join("home")
    );
    let mut observations = Vec::new();
    for (label, words) in [
        ("checklist", vec!["doctor", "--json"]),
        ("identity", vec!["doctor", "--fix", "identity"]),
    ] {
        let store = root.join(label);
        fs::create_dir(&store).unwrap();
        fs::create_dir(store.join(".khor")).unwrap();
        let mut policy = NetworkPolicy::self_hosted();
        policy.mdns = false;
        fs::write(
            store.join(".khor/relays.json"),
            serde_json::to_vec(&json!({"version":1,"policy":policy,"relays":[]})).unwrap(),
        )
        .unwrap();
        assert!(!store.join(".khor/identity.key").exists());
        let out = khor_commands::execute(
            &store,
            &words.into_iter().map(String::from).collect::<Vec<_>>(),
            None,
        );
        let had_identity = store.join(".khor/identity.key").is_file();
        let had_root = store.join(".khor/root.pub").is_file();
        let n = Node::open(store).unwrap();
        assert!(
            !n.root_born(),
            "the actual CLI should already have initialized its root"
        );
        let hint = khor_catalog::cli::root_born_hint(n.shown_name());
        let original_stdout = if label == "checklist" {
            let rows: Vec<khor_node::doctor::Check> = serde_json::from_str(&out.stdout).unwrap();
            rows.iter()
                .map(|r| r.key.as_str())
                .collect::<Vec<_>>()
                .as_slice()
                == khor_node::doctor::KEYS
        } else {
            out.stdout == format!("{}\n", khor_catalog::cli::doctor_fixed_chmod())
        };
        observations.push(json!({"command":label,"exit":out.exit_code,"hadIdentityBeforeReopen":had_identity,
            "hadRootBeforeReopen":had_root,"originalStdoutShape":original_stdout,
            "originalHint":hint,"stderr":out.stderr,"birthNoticePresent":out.stderr.contains(&hint)}));
    }
    let all_notices = observations.iter().all(|v| v["birthNoticePresent"] == true);
    fs::write(
        root.join("observed.json"),
        serde_json::to_vec(
            &json!({"observations":observations,"allOriginalBirthNoticesPresent":all_notices}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(observations.iter().all(|v| v["exit"] == 0
        && v["originalStdoutShape"] == true
        && v["hadIdentityBeforeReopen"] == true
        && v["hadRootBeforeReopen"] == true));
    assert!(
        all_notices,
        "the standalone CLI lost its original root-birth notice: {observations:?}"
    );
}
#[test]
fn cold_checklist_and_identity_remedy_keep_the_original_cli_root_birth_notice() {
    if let Some(root) = std::env::var_os("KHOR_DOCTOR_CLI_CHILD").map(PathBuf::from) {
        child(&root);
        return;
    }
    let root = Scratch(std::env::temp_dir().join(format!(
        "khor-doctor-cli-{}-{}",
        std::process::id(),
        khor_node::link::fresh_hex().unwrap()
    )));
    fs::create_dir(&root.0).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&root.0, fs::Permissions::from_mode(0o700)).unwrap();
    for name in ["home", "bin"] {
        fs::create_dir(root.0.join(name)).unwrap();
    }
    for (name, answer) in [
        ("khor", khor_node::VERSION),
        ("code", "1.2.3\ndoctor-fixture-commit"),
    ] {
        let path = root.0.join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{answer}'\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--show-output", "--test-threads=1"])
        .env("KHOR_DOCTOR_CLI_CHILD", &root.0)
        .env("HOME", root.0.join("home"))
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.0.join("bin").display()),
        )
        .env_remove("KHOR_VENDOR_HOME")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .output()
        .unwrap();
    let p = root.0.join("observed.json");
    if p.exists() {
        eprintln!("DOCTOR_CLI_BIRTH {}", fs::read_to_string(p).unwrap());
    }
    assert!(
        out.status.success(),
        "isolated original CLI compatibility failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
