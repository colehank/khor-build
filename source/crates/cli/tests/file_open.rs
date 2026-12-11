//! A foreground file request on a live node does not take the lock used
//! to construct a new node and publish document state.
#![cfg(unix)]

mod scratch;

use std::fs::{self, OpenOptions};
use std::time::{Duration, Instant};

#[test]
fn listing_and_reading_continue_while_another_process_owns_the_constructor_gate() {
    let home = scratch::scratch("live-file-read");
    let root = &home.0;
    fs::create_dir_all(root.join(".khor")).unwrap();
    fs::write(
        root.join(".khor/relays.json"),
        r#"{"relays":[],"only_mine":true}"#,
    )
    .unwrap();
    let path = root.join("proof.md");
    let content = "a verified file read\n".repeat(16_000);
    fs::write(&path, &content).unwrap();
    let _keeper = scratch::serve_with(
        root,
        "file-reader",
        &[
            ("HOME", root.to_str().unwrap()),
            ("KHOR_WEB_MODE", "off"),
            ("LC_ALL", "C"),
        ],
    );
    let by = Instant::now() + Duration::from_secs(40);
    loop {
        if let Ok(text) = fs::read_to_string(root.join(".khor/endpoint.json"))
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && value["web"]["state"] == "disabled"
        {
            break;
        }
        assert!(Instant::now() < by, "the machine node did not start");
        std::thread::sleep(Duration::from_millis(50));
    }

    let gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(".khor/trust-mutation/gate"))
        .unwrap();
    // Acquire the same OS lock Node::open would wait on. Keep it for
    // both commands so retries cannot hide a bootstrap dependency.
    gate.try_lock().unwrap();
    let run = |args: &[&str]| {
        let output = scratch::khor(root)
            .env("HOME", root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(run(&["ls", "", root.to_str().unwrap()]).contains("proof.md"));
    assert_eq!(
        run(&["read", "file-reader", path.to_str().unwrap()]),
        content
    );
}
