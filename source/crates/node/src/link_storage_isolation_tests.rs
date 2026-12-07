use super::*;

// Each actor gets its own process: a stalled global pile cache must not
// contaminate concurrently running unit tests in other scratch roots.
const INVENTORY_WORKER: &str = "link::storage_isolation_tests::owned_inventory_worker";
fn run_owned_inventory_case(case: &str) {
    use std::{
        process::{Command, Stdio},
        thread,
        time::Instant,
    };
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            INVENTORY_WORKER,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("KHOR_INVENTORY_TEST_CASE", case)
        .env("KHOR_INVENTORY_TEST_PARENT", std::process::id().to_string())
        .env("RUST_BACKTRACE", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut forced = false;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            forced = true;
            child.kill().unwrap();
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprintln!(
        "INVENTORY_OWNED case={case} pid={pid} forced={forced} status={:?}\n{stdout}{stderr}",
        output.status.code()
    );
    assert!(
        !forced,
        "the owned inventory fixture must finish within its deadline"
    );
    assert!(
        stdout.contains(&format!(
            "INVENTORY_WORKER case={case} pid={pid} parent={}",
            std::process::id()
        )),
        "the exact owned actor must execute"
    );
    assert!(
        output.status.success(),
        "owned inventory case {case} failed\n{stdout}{stderr}"
    );
}
#[test]
#[ignore = "only the exact owned parent supplies its case and PID"]
fn owned_inventory_worker() {
    let parent: u32 = std::env::var("KHOR_INVENTORY_TEST_PARENT")
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::getppid() } as u32, parent);
    let case = std::env::var("KHOR_INVENTORY_TEST_CASE").unwrap();
    println!(
        "INVENTORY_WORKER case={case} pid={} parent={parent}",
        std::process::id()
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        match case.as_str() {
            "opening" => inventory_opening_case().await,
            "answer" => inventory_answer_case().await,
            "protocol" => inventory_protocol_case().await,
            "cancellation" => inventory::cancellation_case().await,
            "snapshot-opening" => inventory_snapshot_readonly_case(true).await,
            "snapshot-answer" => inventory_snapshot_readonly_case(false).await,
            "snapshot-refresh" => inventory_snapshot_refresh_case().await,
            "snapshot-recovery" => inventory_snapshot_recovery_case().await,
            _ => panic!("unknown owned inventory case"),
        }
    });
}
#[test]
fn inventory_opening_does_not_stall_the_resident_reactor() {
    run_owned_inventory_case("opening");
}
#[test]
fn inventory_answer_does_not_stall_the_resident_reactor() {
    run_owned_inventory_case("answer");
}
#[test]
fn inventory_answers_keep_the_published_version_digest_and_unknown_name_failure() {
    run_owned_inventory_case("protocol");
}

#[test]
fn inventory_cancellation_retains_actual_read_seats_and_round_fences() {
    run_owned_inventory_case("cancellation");
}

#[test]
fn inventory_snapshot_opening_keeps_the_actual_held_device_pen() {
    run_owned_inventory_case("snapshot-opening");
}
#[test]
fn inventory_snapshot_answer_keeps_the_actual_held_device_pen() {
    run_owned_inventory_case("snapshot-answer");
}
#[test]
fn inventory_snapshot_refreshes_after_an_actual_external_publication() {
    run_owned_inventory_case("snapshot-refresh");
}
#[test]
fn inventory_snapshot_preserves_broken_block_recovery() {
    run_owned_inventory_case("snapshot-recovery");
}
fn inventory_device_pens(dir: &std::path::Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".pen-"))
        .count()
}
async fn inventory_snapshot_readonly_case(opening: bool) {
    let root = tempfile::tempdir().unwrap();
    let node =
        Node::open_hosting(root.path().to_owned(), "inventory-device-reader", false).unwrap();
    let satellite = format!("{:064x}", 91_u64);
    {
        let mut published = node.devices_loaded().unwrap();
        published
            .doc
            .upsert(&satellite, "private satellite", &[])
            .unwrap();
        published
            .doc
            .set_satellite(
                &satellite,
                node.device_str(),
                &khor_sync::devices::SshRoad {
                    host: "private-unused.invalid",
                    ..Default::default()
                },
                true,
            )
            .unwrap();
        published.store.flush(&published.doc).unwrap();
        let mut workspaces = node.workspaces_loaded().unwrap();
        workspaces
            .doc
            .set(
                &khor_sync::workspaces::key(node.device_str(), root.path().to_str().unwrap()),
                khor_sync::workspaces::State::Yes,
            )
            .unwrap();
        workspaces.store.flush(&workspaces.doc).unwrap();
    }
    let context = node.doc_context().unwrap();
    context.version("devices").unwrap();
    let dir = khor_sync::devices::devices_dir(root.path());
    let held =
        khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(&dir, context.writer).unwrap();
    let expected = document_version(&held).unwrap();
    let before = inventory_device_pens(&dir);
    assert!(
        before > 0,
        "an actual mutable device lease must hold its pen"
    );
    if opening {
        let own = held
            .doc
            .all()
            .into_iter()
            .find(|device| device.id == node.device_str())
            .unwrap();
        let guard = std::sync::Arc::new(node.store_gate.clone().read_owned().await);
        let result = node.opening(&own, guard).await.unwrap();
        let Request::Versions { docs, .. } = result.request else {
            panic!("actual opening request");
        };
        assert!(docs.iter().any(|(name, digest)| name == "devices"
            && &digest[..] == &blake3::hash(&expected).as_bytes()[..16]));
        assert!(result.kinds.iter().any(|kind| kind == "workspace_facts"));
        assert!(
            result
                .kinds
                .iter()
                .any(|kind| kind == &format!("sat/{satellite}"))
        );
        assert!(!result.failures.iter().any(|(name, _)| name == "devices"));
    } else {
        let endpoint = bound_endpoint(node.secret_key().clone()).await;
        let response = node
            .answer_versions(
                node.device_str(),
                vec![("devices".into(), Vec::new().into())],
                Vec::new(),
                &endpoint,
            )
            .await
            .unwrap();
        endpoint.close().await;
        assert!(
            matches!(response, Response::Versions {docs, readings} if readings.is_empty() && matches!(&docs[..],[(name,DocumentInventory::Version {version})] if name == "devices" && version == &expected))
        );
    }
    let after = inventory_device_pens(&dir);
    eprintln!(
        "INVENTORY_SNAPSHOT opening={opening} pens_before={before} pens_after={after} actual_held_lease=true"
    );
    assert_eq!(
        after, before,
        "read-only inventory must not borrow another device writer pen"
    );
}
async fn inventory_snapshot_refresh_case() {
    let root = tempfile::tempdir().unwrap();
    let node =
        Node::open_hosting(root.path().to_owned(), "inventory-device-refresh", false).unwrap();
    let context = node.doc_context().unwrap();
    let first = context.version("devices").unwrap().encode().unwrap();
    let mut writer = khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(
        &khor_sync::devices::devices_dir(root.path()),
        u64::MAX - 91,
    )
    .unwrap();
    writer
        .doc
        .set_label(node.device_str(), "published after inventory cache")
        .unwrap();
    writer.store.flush(&writer.doc).unwrap();
    let expected = document_version(&writer).unwrap();
    assert_ne!(&expected[..], &first[..]);
    let endpoint = bound_endpoint(node.secret_key().clone()).await;
    let response = node
        .answer_versions(
            node.device_str(),
            vec![(
                "devices".into(),
                blake3::hash(&first).as_bytes()[..16].to_vec().into(),
            )],
            Vec::new(),
            &endpoint,
        )
        .await
        .unwrap();
    endpoint.close().await;
    assert!(
        matches!(response, Response::Versions {docs,readings} if readings.is_empty() && matches!(&docs[..],[(name,DocumentInventory::Version {version})] if name == "devices" && version == &expected))
    );
    eprintln!(
        "INVENTORY_SNAPSHOT_REFRESH actual_external_writer=true canonical_version_matches=true"
    );
}
async fn inventory_snapshot_recovery_case() {
    let root = tempfile::tempdir().unwrap();
    let node =
        Node::open_hosting(root.path().to_owned(), "inventory-device-recovery", false).unwrap();
    let context = node.doc_context().unwrap();
    let before_version = context.version("devices").unwrap().encode().unwrap();
    let dir = khor_sync::devices::devices_dir(root.path());
    let _held =
        khor_sync::store::load_pile::<khor_sync::devices::DeviceDoc>(&dir, context.writer).unwrap();
    let before = inventory_device_pens(&dir);
    let broken = dir.join("u-fffffffffffffffe-00000000.loro");
    fs::write(&broken, b"broken immutable inventory block").unwrap();
    let endpoint = bound_endpoint(node.secret_key().clone()).await;
    let response = node
        .answer_versions(
            node.device_str(),
            vec![("devices".into(), Vec::new().into())],
            Vec::new(),
            &endpoint,
        )
        .await
        .unwrap();
    endpoint.close().await;
    assert!(
        matches!(response, Response::Versions {docs,readings} if readings.is_empty() && matches!(&docs[..],[(name,DocumentInventory::Version {version})] if name == "devices" && &version[..] == &before_version[..]))
    );
    assert!(
        inventory_device_pens(&dir) > before,
        "a broken strict snapshot must retain original mutable recovery"
    );
    assert_eq!(
        fs::read(broken).unwrap(),
        b"broken immutable inventory block"
    );
    eprintln!("INVENTORY_SNAPSHOT_RECOVERY mutable_fallback=true broken_block_unchanged=true");
}

// Stall the actual epoch read, then restore the original regular file before
// releasing its already-open FIFO. Subsequent reads do not need another writer.
pub(super) fn stalled_inventory_epoch(node: &Node) -> std::thread::JoinHandle<bool> {
    use std::{ffi::CString, io::Write, os::unix::ffi::OsStrExt, os::unix::fs::OpenOptionsExt};

    let epoch = khor_sync::devices::devices_dir(node.root()).join(".epoch");
    let original = fs::read(&epoch).unwrap();
    fs::remove_file(&epoch).unwrap();
    let path = CString::new(epoch.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(550));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let (mut writer, reader_seen) = loop {
            match fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&epoch)
            {
                Ok(writer) => break (writer, true),
                Err(error) if error.raw_os_error() == Some(libc::ENXIO) => {
                    if std::time::Instant::now() >= deadline {
                        // Even a broken fixture cannot leave a late disk worker
                        // waiting forever when the runtime is dropped.
                        let writer = fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .custom_flags(libc::O_NONBLOCK)
                            .open(&epoch)
                            .unwrap();
                        break (writer, false);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(error) => panic!("private epoch release: {error}"),
            }
        };
        let restored = epoch.with_extension("inventory-restored");
        fs::write(&restored, &original).unwrap();
        fs::rename(restored, &epoch).unwrap();
        writer.write_all(&original).unwrap();
        drop(writer);
        reader_seen
    })
}

async fn inventory_opening_case() {
    let root = tempfile::tempdir().unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "opening-isolation", false).unwrap();
    let own = node
        .devices()
        .unwrap()
        .into_iter()
        .find(|device| device.id == node.device_str())
        .unwrap();
    let ep = bound_endpoint(node.secret_key().clone()).await;
    let release = stalled_inventory_epoch(&node);
    let started = tokio::time::Instant::now();
    let beat = async {
        tokio::time::sleep_until(started + Duration::from_millis(40)).await;
        started.elapsed()
    };
    // A self endpoint avoids external networking. sync_device still prepares
    // the real opening before its early dial; the dial outcome is immaterial.
    let (_, elapsed) = tokio::join!(biased; node.sync_device(&ep, &own), beat);
    eprintln!(
        "INVENTORY_REACTOR case=opening elapsed_ns={}",
        elapsed.as_nanos()
    );
    assert!(
        release.join().unwrap(),
        "opening must reach the real epoch FIFO"
    );
    ep.close().await;
    assert!(
        elapsed < Duration::from_millis(350),
        "sync opening blocked the resident reactor for {elapsed:?}"
    );
}

async fn inventory_answer_case() {
    let root = tempfile::tempdir().unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "inventory-isolation", false).unwrap();
    let ep = bound_endpoint(node.secret_key().clone()).await;
    let expected = document_version(&node.devices_loaded().unwrap()).unwrap();
    let release = stalled_inventory_epoch(&node);
    let started = tokio::time::Instant::now();
    let beat = async {
        tokio::time::sleep_until(started + Duration::from_millis(40)).await;
        started.elapsed()
    };
    let request = node.answer_versions(
        node.device_str(),
        vec![("devices".into(), Vec::new().into())],
        Vec::new(),
        &ep,
    );
    let (reply, elapsed) = tokio::join!(biased; request, beat);
    eprintln!(
        "INVENTORY_REACTOR case=answer elapsed_ns={}",
        elapsed.as_nanos()
    );
    assert!(
        release.join().unwrap(),
        "inventory must reach the real epoch FIFO"
    );
    ep.close().await;
    let Response::Versions { docs, readings } = reply.unwrap() else {
        panic!("expected the existing inventory response");
    };
    assert!(readings.is_empty());
    assert!(
        matches!(&docs[..], [(name, DocumentInventory::Version { version })]
        if name == "devices" && version == &expected)
    );
    assert!(
        elapsed < Duration::from_millis(350),
        "inventory answer blocked the resident reactor for {elapsed:?}"
    );
}

async fn inventory_protocol_case() {
    let root = tempfile::tempdir().unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "inventory-contract", false).unwrap();
    let ep = bound_endpoint(node.secret_key().clone()).await;
    let held = version_digest(&node.devices_loaded().unwrap()).unwrap();
    let unchanged = node
        .answer_versions(
            node.device_str(),
            vec![("devices".into(), held.into())],
            Vec::new(),
            &ep,
        )
        .await
        .unwrap();
    assert!(matches!(unchanged, Response::Versions { docs, readings }
        if docs.is_empty() && readings.is_empty()));
    let unknown = node
        .answer_versions(
            node.device_str(),
            vec![("not-a-document".into(), Vec::new().into())],
            Vec::new(),
            &ep,
        )
        .await
        .unwrap();
    ep.close().await;
    assert!(matches!(unknown, Response::Versions { docs, readings }
        if readings.is_empty() && matches!(&docs[..], [(name, DocumentInventory::Failed { why })]
            if name == "not-a-document" && !why.is_empty())));
}

#[tokio::test(flavor = "current_thread")]
async fn stalled_receipts_do_not_hold_the_directory_listing() {
    use std::{ffi::CString, fs, os::unix::ffi::OsStrExt, os::unix::fs::OpenOptionsExt};

    let root = tempfile::tempdir().unwrap();
    let listed = tempfile::tempdir().unwrap();
    fs::write(listed.path().join("ordinary.txt"), b"readable").unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "storage-isolation", false).unwrap();
    let receipts = crate::road::received_dir(root.path());
    fs::create_dir_all(&receipts).unwrap();
    let blocked = receipts.join("blocked.json");
    let raw_path = CString::new(blocked.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(raw_path.as_ptr(), 0o600) }, 0);

    let reply = tokio::time::timeout(
        Duration::from_millis(650),
        node.list_here(listed.path().to_str().unwrap()),
    )
    .await;
    let release = fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&blocked);
    assert!(
        release.is_ok(),
        "the receipt worker must have reached the FIFO"
    );
    drop(release);

    let (_, rows, _) = reply
        .expect("directory returns while the receipt is stalled")
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "ordinary.txt");
    assert_eq!(rows[0].received_ms, None);
}

#[tokio::test(flavor = "current_thread")]
async fn blocked_admission_does_not_starve_the_resident_reactor() {
    use std::{ffi::CString, fs, io::Write, os::unix::ffi::OsStrExt};

    let root = tempfile::tempdir().unwrap();
    let node = Node::open_hosting(root.path().to_owned(), "storage-isolation", false).unwrap();
    let ep = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap();
    let anchor = root.path().join(".khor/root.pub");
    let contents = fs::read(&anchor).unwrap();
    fs::remove_file(&anchor).unwrap();
    let raw_path = CString::new(anchor.as_os_str().as_bytes()).unwrap();
    // This fixture stalls the real filesystem read with a FIFO, confined to its scratch home.
    assert_eq!(unsafe { libc::mkfifo(raw_path.as_ptr(), 0o600) }, 0);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(550));
        let mut writer = fs::OpenOptions::new().write(true).open(&anchor).unwrap();
        writer.write_all(&contents).unwrap();
    });

    let started = tokio::time::Instant::now();
    let beat = async {
        tokio::time::sleep_until(started + Duration::from_millis(40)).await;
        started.elapsed()
    };
    let request = node.dispatch(
        node.device_str(),
        Request::Ls {
            path: root.path().display().to_string(),
        },
        &ep,
        None,
    );
    let (reply, elapsed) = tokio::join!(biased; request, beat);
    release.join().unwrap();
    ep.close().await;
    assert!(matches!(reply, Response::Dir { .. }), "{reply:?}");
    assert!(
        elapsed < Duration::from_millis(350),
        "a real admission file read stalled the reactor for {elapsed:?}"
    );
}

pub(super) async fn bound_endpoint(secret: iroh::SecretKey) -> iroh::Endpoint {
    iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .secret_key(secret)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap()
}

async fn read_over_wire(conn: &iroh::endpoint::Connection, path: &std::path::Path) -> Response {
    tokio::time::timeout(Duration::from_secs(3), async {
        let request = Request::FetchPath {
            path: path.display().to_string(),
            offset: 0,
        };
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(&proto::encode(&request).unwrap())
            .await
            .unwrap();
        send.finish().unwrap();
        proto::answer(&recv.read_to_end(MAX_FRAME).await.unwrap()).unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn stalled_network_file_keeps_its_slot_while_a_fresh_wire_reads_local_files() {
    use std::{ffi::CString, fs, os::unix::ffi::OsStrExt, sync::Arc};

    let root = tempfile::tempdir().unwrap();
    let network = tempfile::tempdir().unwrap();
    let stalled = network.path().join("stalled");
    let raw_path = CString::new(stalled.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(raw_path.as_ptr(), 0o600) }, 0);
    let available = network.path().join("available");
    let local = root.path().join("local");
    fs::write(&available, b"network ready").unwrap();
    fs::write(&local, b"local ready").unwrap();

    let client = bound_endpoint(iroh::SecretKey::generate()).await;
    let newcomer = bound_endpoint(iroh::SecretKey::generate()).await;
    let mut node = Node::open_hosting(root.path().to_owned(), "storage-isolation", false).unwrap();
    node.storage_io
        .test_network_mount(network.path().to_owned(), Duration::from_millis(200));
    let mut table = node.devices_loaded().unwrap();
    let client_id = client.id().to_string();
    let newcomer_id = newcomer.id().to_string();
    table.doc.upsert(&client_id, "client", &[]).unwrap();
    table.doc.upsert(&newcomer_id, "newcomer", &[]).unwrap();
    node.enroll_after_pair(
        &table.doc,
        &[(&client_id, "client"), (&newcomer_id, "newcomer")],
    )
    .unwrap();
    table.store.flush(&table.doc).unwrap();

    let server = Arc::new(bound_endpoint(iroh::SecretKey::generate()).await);
    let node = Arc::new(node);
    let serving = tokio::spawn({
        let server = server.clone();
        async move {
            while let Some(incoming) = server.accept().await {
                let server = server.clone();
                let node = node.clone();
                tokio::spawn(async move {
                    let conn = incoming.accept().unwrap().await.unwrap();
                    let remote = conn.remote_id().to_string();
                    let (_done, verified) = tokio::sync::watch::channel(Some(true));
                    node.handle(conn, remote, server, verified, Some(ALPN.to_vec()))
                        .await
                        .unwrap();
                });
            }
        }
    });
    let connect = |ep: iroh::Endpoint| {
        let addr = server.addr();
        async move {
            tokio::time::timeout(Duration::from_secs(3), ep.connect(addr, ALPN))
                .await
                .unwrap()
                .unwrap()
        }
    };

    let wire = connect(client.clone()).await;
    let timed_out = read_over_wire(&wire, &stalled).await;
    assert!(matches!(timed_out, Response::Refused { why } if why == msg::storage_io_busy()));
    let blocked = read_over_wire(&wire, &available).await;
    assert!(matches!(blocked, Response::Refused { why } if why == msg::storage_io_busy()));

    // The FIFO still has no writer while a distinct peer handshakes and reads from local disk.
    let fresh_wire = connect(newcomer.clone()).await;
    let local_read = read_over_wire(&fresh_wire, &local).await;
    assert!(
        matches!(local_read, Response::PathSlice { bytes, .. } if bytes.as_ref() == b"local ready")
    );

    // An opener with O_NONBLOCK fails if the stalled request did not reach the kernel.
    use std::os::unix::fs::OpenOptionsExt;
    let release = async {
        tokio::time::sleep(Duration::from_millis(75)).await;
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&stalled)
            .unwrap();
    };
    let (recovered, ()) = tokio::join!(biased; read_over_wire(&wire, &available), release);
    assert!(
        matches!(recovered, Response::PathSlice { bytes, .. } if bytes.as_ref() == b"network ready")
    );
    client.close().await;
    newcomer.close().await;
    server.close().await;
    serving.await.unwrap();
}
