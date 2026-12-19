use super::*;
use std::time::Duration;

#[cfg(unix)]
#[test]
fn injected_transport_preserves_permissions_cooperative_cancel_and_shared_shutdown() {
    let root = std::env::temp_dir().join(format!(
        "khor-owned-acp-{}",
        crate::link::fresh_hex().unwrap()
    ));
    std::fs::create_dir(&root).unwrap();
    let script = root.join("agent.py");
    std::fs::write(&script, include_str!("fixtures/acp-owned.py")).unwrap();
    let command = serde_json::json!({"command":"python3","args":[script]}).to_string();
    let transport = spawn(&command).unwrap();
    let lifecycle = transport.lifecycle.clone();
    let control = transport.control.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (handle, mut events) = tokio::time::timeout(
            Duration::from_secs(3),
            khor_acp::start_configured_on(
                transport.streams,
                transport.lifecycle,
                root.clone(),
                None,
                khor_acp::Environment::default(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        let handle = Arc::new(handle);
        for cancel in [true, false] {
            let operation = control.begin_operation().unwrap();
            let pending = {
                let handle = handle.clone();
                tokio::spawn(async move { handle.prompt("synthetic permission turn").await })
            };
            let ask = loop {
                match tokio::time::timeout(Duration::from_secs(3), events.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    khor_acp::Event::Ask(ask) => break ask,
                    _ => {}
                }
            };
            if cancel {
                assert!(control.cancel_operation(&operation, Duration::from_secs(1)));
                handle.cancel().unwrap();
            }
            ask.dismiss();
            let stop = tokio::time::timeout(Duration::from_secs(3), pending)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(
                format!("{stop:?}"),
                if cancel { "Cancelled" } else { "EndTurn" }
            );
            assert!(control.complete_operation(&operation));
            if cancel {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                let pid = std::fs::read_to_string(script.with_extension("pid"))
                    .unwrap()
                    .parse::<libc::pid_t>()
                    .unwrap();
                assert_eq!(
                    unsafe { libc::kill(pid, 0) },
                    0,
                    "an acknowledged cancellation killed the process after its old grace"
                );
            }
        }
        let clone = handle.clone();
        let outcome = tokio::time::timeout(Duration::from_secs(2), handle.shutdown())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            outcome,
            khor_acp::ShutdownOutcome::ProcessReaped(_)
        ));
        assert_eq!(clone.shutdown().await.unwrap(), outcome);
        lifecycle.confirmed_exit().await.unwrap();
        assert!(clone.prompt("no admission after shutdown").await.is_err());
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_invalid_executable_fails_before_a_lifecycle_is_published() {
    assert!(spawn(r#"{"command":"/khor-synthetic-missing-executable"}"#).is_err());
}

#[test]
fn setup_failure_categories_report_the_cause_without_echoing_arbitrary_stderr() {
    assert_eq!(
        startup_reason("npm error ENOTDIR mkdir /private/user/.npm/_cacache token=private"),
        Some("npm_cache_unavailable")
    );
    assert_eq!(
        startup_reason("npm ERR! EACCES npm cache /private/user"),
        Some("npm_cache_unavailable")
    );
    assert_eq!(
        startup_reason("npm error ENOENT mkdir /private/user/.npm/_npx"),
        Some("npm_cache_unavailable")
    );
    assert_eq!(
        startup_reason("npm error ETARGET No matching version"),
        Some("npm_package_unavailable")
    );
    assert_eq!(
        startup_reason("npm error ECONNRESET registry"),
        Some("npm_download_failed")
    );
    assert_eq!(
        startup_reason("env: node: No such file or directory"),
        Some("node_unavailable")
    );
    assert_eq!(startup_reason("authentication token=private"), None);
}

#[test]
fn acp_launch_uses_the_complete_environment_then_applies_explicit_overrides() {
    let command =
        command_of(r#"{"command":"synthetic","env":{"KHOR_ACP_EXPLICIT":"synthetic-value"}}"#)
            .unwrap();
    let environment: std::collections::BTreeMap<_, _> = command
        .get_envs()
        .map(|(key, value)| (key.to_os_string(), value.map(|value| value.to_os_string())))
        .collect();
    for (key, value) in std::env::vars_os() {
        if key != "KHOR_ACP_EXPLICIT" {
            assert!(
                environment.get(&key) == Some(&Some(value)),
                "ACP lost an inherited environment entry"
            );
        }
    }
    assert_eq!(
        environment.get(std::ffi::OsStr::new("KHOR_ACP_EXPLICIT")),
        Some(&Some("synthetic-value".into()))
    );
    assert_eq!(
        command.get_current_dir(),
        Some(std::env::current_dir().unwrap().as_path())
    );
}

#[cfg(unix)]
#[test]
fn refused_initialization_closes_the_owned_process_without_a_handle() {
    let root = std::env::temp_dir().join(format!(
        "khor-owned-refusal-{}",
        crate::link::fresh_hex().unwrap()
    ));
    std::fs::create_dir(&root).unwrap();
    let script = root.join("agent.py");
    std::fs::write(&script, include_str!("fixtures/acp-owned.py")).unwrap();
    let transport =
        spawn(&serde_json::json!({"command":"python3","args":[script,"refuse"]}).to_string())
            .unwrap();
    let lifecycle = transport.lifecycle.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        assert!(
            tokio::time::timeout(
                Duration::from_secs(3),
                khor_acp::start_configured_on(
                    transport.streams,
                    transport.lifecycle,
                    root.clone(),
                    None,
                    khor_acp::Environment::default()
                )
            )
            .await
            .unwrap()
            .is_err()
        );
        futures::FutureExt::now_or_never(lifecycle.confirmed_exit())
            .expect("refusal returned before process confirmation")
            .unwrap();
        let pid = std::fs::read_to_string(script.with_extension("pid"))
            .unwrap()
            .parse::<libc::pid_t>()
            .unwrap();
        assert_eq!(
            unsafe { libc::kill(pid, 0) },
            -1,
            "refusal returned before the actual child was reaped"
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn dropping_the_driver_runtime_retires_the_process_even_when_a_handle_survives() {
    let root = std::env::temp_dir().join(format!(
        "khor-owned-runtime-{}",
        crate::link::fresh_hex().unwrap()
    ));
    std::fs::create_dir(&root).unwrap();
    let script = root.join("agent.py");
    std::fs::write(&script, include_str!("fixtures/acp-owned.py")).unwrap();
    let transport =
        spawn(&serde_json::json!({"command":"python3","args":[script]}).to_string()).unwrap();
    let lifecycle = transport.lifecycle.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (handle, _events) = runtime
        .block_on(khor_acp::start_configured_on(
            transport.streams,
            transport.lifecycle,
            root.clone(),
            None,
            khor_acp::Environment::default(),
        ))
        .unwrap();
    drop(runtime);
    let check = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    check.block_on(async {
        let outcome = tokio::time::timeout(Duration::from_secs(2), handle.shutdown())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            outcome,
            khor_acp::ShutdownOutcome::ProcessReaped(_)
        ));
        lifecycle.confirmed_exit().await.unwrap();
        assert!(
            handle
                .prompt("old handle must not admit work")
                .await
                .is_err()
        );
    });
    drop(handle);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn an_operation_deadline_alone_reaps_the_live_process_and_finishes_its_io_workers() {
    let root = std::env::temp_dir().join(format!(
        "khor-owned-expiry-{}",
        crate::link::fresh_hex().unwrap()
    ));
    std::fs::create_dir(&root).unwrap();
    let script = root.join("agent.py");
    std::fs::write(&script, include_str!("fixtures/acp-owned.py")).unwrap();
    let transport =
        spawn(&serde_json::json!({"command":"python3","args":[script]}).to_string()).unwrap();
    let lifecycle = transport.lifecycle.clone();
    let control = transport.control.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (handle, mut events) = tokio::time::timeout(
            Duration::from_secs(3),
            khor_acp::start_configured_on(
                transport.streams,
                transport.lifecycle,
                root.clone(),
                None,
                khor_acp::Environment::default(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        let handle = Arc::new(handle);
        let pending = {
            let handle = handle.clone();
            tokio::spawn(async move { handle.prompt("synthetic blocked permission").await })
        };
        let ask = loop {
            match tokio::time::timeout(Duration::from_secs(3), events.recv())
                .await
                .unwrap()
                .unwrap()
            {
                khor_acp::Event::Ask(ask) => break ask,
                _ => {}
            }
        };
        let pid = std::fs::read_to_string(script.with_extension("pid"))
            .unwrap()
            .parse::<libc::pid_t>()
            .unwrap();
        assert_eq!(
            unsafe { libc::kill(pid, 0) },
            0,
            "fixture must be live before cancellation is armed"
        );
        let operation = control.begin_operation().unwrap();
        assert!(control.cancel_operation(&operation, Duration::from_millis(200)));
        // A late repeat may legitimately find expiry already committed on a busy CI host.
        // Either way it must not postpone the original grace to this much longer one.
        let _ = control.cancel_operation(&operation, Duration::from_secs(30));
        let exited = tokio::time::timeout(Duration::from_secs(5), lifecycle.confirmed_exit()).await;
        if exited.is_err() {
            // Failure cleanup is separate from the assertion; it cannot make the case pass.
            handle.request_shutdown();
            let _ = tokio::time::timeout(Duration::from_secs(2), lifecycle.confirmed_exit()).await;
            panic!(
                "the supervisor ignored the operation deadline or renewed it on a repeated Stop"
            );
        }
        exited.unwrap().unwrap();
        assert_eq!(
            unsafe { libc::kill(pid, 0) },
            -1,
            "operation confirmation preceded child reap"
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
        // No cancel notification, complete_operation, shutdown or finish preceded this proof.
        drop(ask);
        assert!(
            tokio::time::timeout(Duration::from_secs(2), pending)
                .await
                .unwrap()
                .unwrap()
                .is_err()
        );
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn windows_batch_setup_and_session_use_owned_transport_and_literal_arguments() {
    let root = tempfile::Builder::new()
        .prefix("khor ACP & %PATH% 中文 ")
        .tempdir()
        .unwrap();
    let shim = root.path().join("demo.cmd");
    let script = root.path().join("agent.py");
    let arg = "literal %PATH% & 资料";
    std::fs::write(&shim, "@echo off\r\npython.exe -u \"%~dp0agent.py\" %*\r\n").unwrap();
    std::fs::write(
        &script,
        format!(
            "import sys\nassert sys.argv[1:] == ['--profile', '{arg}']\n{}",
            include_str!("fixtures/acp-owned.py")
        ),
    )
    .unwrap();
    let command = serde_json::json!({"command":shim,"args":["--profile",arg]}).to_string();
    for setup in [true, false] {
        let transport = if setup {
            spawn_setup(&command, root.path())
        } else {
            spawn(&command)
        }
        .unwrap();
        let lifecycle = transport.lifecycle.clone();
        let (handle, _events) = tokio::time::timeout(
            Duration::from_secs(10),
            khor_acp::start_configured_on(
                transport.streams,
                transport.lifecycle,
                root.path().to_owned(),
                None,
                khor_acp::Environment::default(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(5), handle.shutdown())
                .await
                .unwrap()
                .unwrap(),
            khor_acp::ShutdownOutcome::ProcessReaped(_)
        ));
        lifecycle.confirmed_exit().await.unwrap();
    }
}

#[cfg(windows)]
#[test]
fn windows_batch_rejects_unrepresentable_arguments_before_launch() {
    for value in ["quote\"in argument", "control\nline", "!delayed!"] {
        let command = serde_json::json!({"command":"demo.cmd","args":[value]}).to_string();
        assert!(command_of(&command).is_err());
    }
    assert!(command_of(r#"{"command":"demo.exe","args":["quote\"ok"]}"#).is_ok());
}
