use super::*;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::Command,
    sync::{Arc, Barrier},
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).unwrap();
        let path = std::env::temp_dir().join(format!(
            "khor-runtime-check-{:x}",
            u64::from_ne_bytes(bytes)
        ));
        Self(path)
    }
    fn store(&self) -> Store {
        Store::open(
            self.0.clone(),
            Limits {
                cache_bytes: 512 * 1024 * 1024,
                free_bytes: 0,
            },
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn contract() -> Contract {
    Contract {
        terminal: 5,
        gui: "khor-gui/2".into(),
        node: "wire-fixture".into(),
        store: 1,
        journal: 1,
        agent: 1,
    }
}
fn image(store: &Store, version: &str, bytes: &[u8]) -> Image {
    store
        .publish(
            Role::Cli,
            version,
            contract(),
            BTreeMap::new(),
            Source::Bytes(bytes),
        )
        .unwrap()
}
fn id(image: &Image) -> String {
    image
        .path()
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .into()
}

fn app(fixture: &Fixture, resources: &[u8]) -> PathBuf {
    let app = fixture.0.join("Khor.app");
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::create_dir_all(app.join("Contents/Resources")).unwrap();
    fs::write(app.join("Contents/Info.plist"), b"sealed metadata").unwrap();
    fs::write(app.join("Contents/MacOS/khor-gui"), b"desktop host").unwrap();
    fs::write(app.join("Contents/Resources/icon"), resources).unwrap();
    app
}
fn desktop(store: &Store, version: &str, source: &std::path::Path) -> Image {
    store
        .publish(
            Role::DesktopHost,
            version,
            contract(),
            BTreeMap::new(),
            Source::MacApp(source),
        )
        .unwrap()
}

#[test]
fn desktop_bundle_identity_owns_all_signed_resources_and_nested_lease() {
    let source = Fixture::new();
    let app = app(&source, b"first icon");
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = desktop(&store, "one", &app);
    assert!(first.path().ends_with("Khor.app/Contents/MacOS/khor-gui"));
    assert_eq!(
        first.directory(),
        store.directory().join(first.id().unwrap())
    );
    assert_eq!(
        fs::read(first.directory().join("Khor.app/Contents/Info.plist")).unwrap(),
        b"sealed metadata"
    );
    assert_eq!(
        desktop(&store, "one", &app).id().unwrap(),
        first.id().unwrap()
    );
    let nested = Store::image_for_program(first.path()).unwrap().unwrap();
    assert_eq!(nested.path(), first.path());
    fs::write(app.join("Contents/Resources/icon"), b"other icon").unwrap();
    assert_ne!(
        desktop(&store, "one", &app).id().unwrap(),
        first.id().unwrap()
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(first.directory().join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["schema"], 2);
    assert_eq!(
        manifest["bytes"],
        b"sealed metadata".len() + b"desktop host".len() + b"first icon".len()
    );
}

#[test]
fn desktop_bundle_collection_retains_occupied_generations_and_removes_complete_payloads() {
    let source = Fixture::new();
    let app = app(&source, b"icon");
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = desktop(&store, "one", &app);
    let path = first.directory().to_path_buf();
    drop(desktop(&store, "two", &app));
    drop(desktop(&store, "three", &app));
    assert!(path.exists());
    assert!(
        store
            .collect()
            .unwrap()
            .occupied
            .contains(&first.id().unwrap())
    );
    drop(first);
    let collected = store.collect().unwrap();
    assert_eq!(collected.removed.len(), 1);
    assert!(!path.exists());
}

#[test]
fn changed_bundle_metadata_is_neither_reused_nor_collected() {
    let source = Fixture::new();
    let app = app(&source, b"icon");
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = desktop(&store, "one", &app);
    let identity = first.id().unwrap();
    let path = first.directory().to_path_buf();
    let metadata = path.join("Khor.app/Contents/Info.plist");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&metadata, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(&metadata, b"changed record").unwrap();
    assert!(store.hold(&identity).is_err());
    drop(first);
    drop(desktop(&store, "two", &app));
    drop(desktop(&store, "three", &app));
    assert!(store.collect().unwrap().unknown.contains(&identity));
    assert!(path.exists());
}

#[test]
fn bundle_publication_budgets_resources_and_rejects_incomplete_or_wrong_role_payloads() {
    let source = Fixture::new();
    let app = app(&source, &[0; 128 * 1024]);
    let fixture = Fixture::new();
    let store = Store::open(
        fixture.0.clone(),
        Limits {
            cache_bytes: 64 * 1024,
            free_bytes: 0,
        },
    )
    .unwrap();
    let error = store
        .publish(
            Role::DesktopHost,
            "one",
            contract(),
            BTreeMap::new(),
            Source::MacApp(&app),
        )
        .err()
        .unwrap();
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert!(
        store
            .publish(
                Role::Cli,
                "one",
                contract(),
                BTreeMap::new(),
                Source::MacApp(&app)
            )
            .is_err()
    );
    fs::remove_file(app.join("Contents/Info.plist")).unwrap();
    assert!(
        store
            .publish(
                Role::DesktopHost,
                "one",
                contract(),
                BTreeMap::new(),
                Source::MacApp(&app)
            )
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn bundle_publication_rejects_links_without_following_their_targets() {
    let source = Fixture::new();
    let app = app(&source, b"icon");
    let target = source.0.join("not-a-bundle-resource");
    fs::write(&target, b"user data").unwrap();
    std::os::unix::fs::symlink(&target, app.join("Contents/Resources/link")).unwrap();
    let fixture = Fixture::new();
    let store = fixture.store();
    assert!(
        store
            .publish(
                Role::DesktopHost,
                "one",
                contract(),
                BTreeMap::new(),
                Source::MacApp(&app)
            )
            .is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"user data");
}

#[test]
fn same_content_reuses_one_immutable_generation_and_changed_contract_does_not() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"program");
    let reused = image(&store, "one", b"program");
    assert_eq!(first.path(), reused.path());
    let mut changed = contract();
    changed.journal += 1;
    assert!(!contract().accepts(&changed));
    let incompatible = store
        .publish(
            Role::Cli,
            "one",
            changed,
            BTreeMap::new(),
            Source::Bytes(b"program"),
        )
        .unwrap();
    assert_ne!(first.path(), incompatible.path());
    assert_eq!(fs::read(first.path()).unwrap(), b"program");
}

#[test]
fn live_contracts_follow_kernel_occupancy_while_idle_rollback_remains_available() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let old = id(&first);
    let lease = first.lease().try_clone().unwrap();
    drop(first);
    assert_eq!(store.occupied_contracts().unwrap(), vec![contract()]);
    drop(lease);
    assert!(store.occupied_contracts().unwrap().is_empty());
    assert_eq!(store.contracts().unwrap(), vec![contract()]);
    let selected = store.hold(&old).unwrap();
    assert_eq!(store.occupied_contracts().unwrap(), vec![contract()]);
    drop(selected);
    assert!(store.occupied_contracts().unwrap().is_empty());
}

#[test]
fn old_occupied_generation_survives_until_last_cloned_lease_closes() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let old = id(&first);
    let clone = first.lease().try_clone().unwrap();
    drop(first);
    drop(image(&store, "two", b"second"));
    drop(image(&store, "three", b"third"));
    assert!(store.collect().unwrap().occupied.contains(&old));
    assert!(store.hold(&old).is_ok());
    drop(clone);
    assert!(store.collect().unwrap().removed.contains(&old));
    assert!(store.hold(&old).is_err());
}

#[test]
fn usage_counts_retained_and_live_old_bytes_once_and_cleanup_only_releases_idle_images() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let old = image(&store, "one", b"first");
    let lease = old.lease().try_clone().unwrap();
    drop(old);
    drop(image(&store, "two", b"second"));
    drop(image(&store, "three", b"third"));
    let usage = store.usage_all().unwrap();
    assert_eq!(usage.retained_bytes, 11);
    assert_eq!(usage.active_old_bytes, 5);
    assert_eq!(usage.idle_bytes, 0);
    store.collect_all().unwrap();
    assert_eq!(store.usage_all().unwrap().active_old_bytes, 5);
    drop(lease);
    assert_eq!(store.usage_all().unwrap().idle_bytes, 5);
    store.collect_all().unwrap();
    let usage = store.usage_all().unwrap();
    assert_eq!(usage.retained_bytes, 11);
    assert_eq!(usage.active_old_bytes + usage.idle_bytes, 0);
}

#[test]
fn node_collection_reaches_registered_cli_stores_and_preserves_live_and_rollback_images() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let parent = fixture
        .0
        .join("cli")
        .join("a".repeat(64))
        .join("khor-macos-arm64");
    let mut directories = fs::DirBuilder::new();
    directories.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directories.mode(0o700);
    }
    directories.create(&parent).unwrap();
    let child = Store::open(
        parent.join("versions"),
        Limits {
            free_bytes: 0,
            ..Limits::default()
        },
    )
    .unwrap();
    let first = image(&child, "one", b"first");
    let old = id(&first);
    let lease = first.lease().try_clone().unwrap();
    drop(first);
    let second = image(&child, "two", b"second");
    let rollback = second.path().to_path_buf();
    drop(second);
    let third = image(&child, "v0.2.0-rc.9001", b"third");
    let current = third.path().to_path_buf();
    let installed = store.open_cli_image(&current).unwrap().unwrap();
    assert_eq!(installed.version(), "v0.2.0-rc.9001");
    assert!(store.owns_installed_cli(installed.path()).unwrap());
    drop(installed);
    let foreign = Fixture::new();
    let foreign_cli = image(&foreign.store(), "v0.2.0-rc.9001", b"outside");
    assert!(store.open_cli_image(foreign_cli.path()).unwrap().is_none());
    drop(third);
    assert!(store.collect_all().unwrap().occupied.contains(&old));
    assert!(rollback.exists() && current.exists());
    drop(lease);
    assert!(store.collect_all().unwrap().removed.contains(&old));
    assert!(rollback.exists() && current.exists());
    let unowned = parent.join("unclaimed");
    fs::write(&unowned, b"personal data").unwrap();
    store.collect_all().unwrap();
    assert_eq!(fs::read(unowned).unwrap(), b"personal data");
}

#[test]
fn session_images_share_the_current_catalog_and_collect_only_after_the_last_lease() {
    let directory = tempfile::tempdir().unwrap();
    let limits = Limits {
        free_bytes: 0,
        ..Limits::default()
    };
    let legacy = Store::open(directory.path().join("runtime"), limits).unwrap();
    let server = Store::open(directory.path().join("runtime-session-hosts"), limits).unwrap();
    let publish = |bytes: &[u8]| {
        server
            .publish(
                Role::SessionHost,
                "1",
                contract(),
                BTreeMap::new(),
                Source::Bytes(bytes),
            )
            .unwrap()
    };
    let first = publish(b"old");
    let peer = publish(b"old");
    assert_eq!(first.path(), peer.path());
    let retired = first.path().to_path_buf();
    let current = publish(b"new");
    assert_eq!(legacy.usage_all().unwrap().active_old_bytes, 3);
    assert!(legacy.occupied_contracts().unwrap().contains(&contract()));
    drop(first);
    legacy.collect_all().unwrap();
    assert!(retired.is_file());
    drop(peer);
    legacy.collect_all().unwrap();
    assert!(!retired.exists());
    assert!(current.path().is_file());
    assert!(legacy.contracts().unwrap().is_empty());
}

#[test]
fn both_session_layouts_keep_their_executable_handles_and_index() {
    let directory = tempfile::tempdir().unwrap();
    let limits = Limits {
        free_bytes: 0,
        ..Limits::default()
    };
    let root = Store::open(directory.path().join("runtime"), limits).unwrap();
    let legacy = Store::open(directory.path().join("runtime-sessions"), limits).unwrap();
    let new = Store::open(directory.path().join("runtime-session-hosts"), limits).unwrap();

    let current = new
        .publish(
            Role::SessionHost,
            "1",
            contract(),
            BTreeMap::new(),
            Source::Bytes(b"session executable"),
        )
        .unwrap();
    let manifest = fs::read_to_string(current.directory().join("manifest.json")).unwrap();
    assert!(manifest.contains(r#""schema":3"#));
    assert!(current.path().ends_with(Role::SessionHost.executable()));

    // Construct the unmodified v1 manifest and directory as an old CLI would
    // have written them. Their ID continues to hash the exact same bytes.
    let manifest = manifest.replacen(r#""schema":3"#, r#""schema":1"#, 1);
    let old_id = blake3::hash(manifest.as_bytes()).to_hex().to_string();
    let old_directory = legacy.directory().join(&old_id);
    fs::create_dir(&old_directory).unwrap();
    let old_program = old_directory.join(if cfg!(windows) {
        "khor-server.exe"
    } else {
        "khor-server"
    });
    fs::write(&old_program, b"session executable").unwrap();
    fs::write(old_directory.join("manifest.json"), manifest.as_bytes()).unwrap();
    fs::write(old_directory.join("lease"), b"").unwrap();

    let old = Store::image_for_program(&old_program).unwrap().unwrap();
    assert_eq!(old.path(), old_program);
    assert_eq!(old.id().unwrap(), old_id);
    assert_eq!(
        root.occupied_contracts().unwrap(),
        vec![contract(), contract()]
    );
    assert!(root.collect_all().unwrap().occupied.contains(&old_id));
    assert!(old_program.is_file());
    assert_eq!(
        fs::read(old_directory.join("manifest.json")).unwrap(),
        manifest.as_bytes(),
    );
    assert!(legacy.collect_all().unwrap().removed.is_empty());
    assert!(current.path().is_file());

    drop(old);
    assert!(root.collect_all().unwrap().removed.contains(&old_id));
    assert!(!old_program.exists());
    assert!(current.path().is_file());
}

#[test]
fn current_and_one_rollback_are_retained_and_a_failed_publication_does_not_evict_either() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let a = id(&first);
    drop(first);
    let second = image(&store, "two", b"second");
    let b = id(&second);
    drop(second);
    let limited = Store::open(
        fixture.0.clone(),
        Limits {
            cache_bytes: 1,
            free_bytes: 0,
        },
    )
    .unwrap();
    assert!(
        limited
            .publish(
                Role::Cli,
                "three",
                contract(),
                BTreeMap::new(),
                Source::Bytes(b"third")
            )
            .is_err()
    );
    assert!(store.hold(&a).is_ok());
    assert!(store.hold(&b).is_ok());
    drop(image(&store, "three", b"third"));
    assert!(!fixture.0.join(&a).exists());
    assert!(store.hold(&b).is_ok());
}

#[test]
fn concurrent_publication_and_collection_never_remove_a_selected_image() {
    let fixture = Fixture::new();
    let store = Arc::new(fixture.store());
    let barrier = Arc::new(Barrier::new(6));
    let workers: Vec<_> = (0..6)
        .map(|number| {
            let store = store.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let bytes = format!("program-{number}");
                barrier.wait();
                let selected = image(&store, &number.to_string(), bytes.as_bytes());
                for _ in 0..4 {
                    store.collect().unwrap();
                    assert_eq!(fs::read(selected.path()).unwrap(), bytes.as_bytes());
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    store.collect().unwrap();
    assert_eq!(store.contracts().unwrap().len(), 2);
}

#[test]
fn unreadable_manifest_and_extra_resources_are_preserved() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let a = id(&first);
    drop(first);
    fs::write(fixture.0.join(&a).join("unknown.data"), b"keep").unwrap();
    drop(image(&store, "two", b"second"));
    drop(image(&store, "three", b"third"));
    assert!(store.collect().unwrap().unknown.contains(&a));
    assert_eq!(
        fs::read(fixture.0.join(a).join("unknown.data")).unwrap(),
        b"keep"
    );
}

#[test]
fn failed_compatibility_check_keeps_both_previously_selected_versions() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let a = id(&first);
    drop(first);
    let second = image(&store, "two", b"second");
    let b = id(&second);
    drop(second);
    let failed = store.publish_checked(
        Role::Cli,
        "three",
        contract(),
        BTreeMap::new(),
        Source::Bytes(b"incompatible"),
        |candidate| {
            // Verification is allowed to consult the same store without a reentrant catalog lock.
            let held = store.hold(&id(candidate))?;
            assert_eq!(held.path(), candidate.path());
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "incompatible storage",
            ))
        },
    );
    assert!(failed.is_err());
    store.collect().unwrap();
    assert!(store.hold(&a).is_ok());
    assert!(store.hold(&b).is_ok());
}

#[test]
fn a_corrupted_inactive_program_is_retained_without_blocking_a_valid_selection() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let old = id(&first);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(first.path(), fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(first.path(), b"corrupt").unwrap();
    drop(first);
    drop(image(&store, "two", b"second"));
    drop(image(&store, "three", b"third"));
    assert!(store.collect().unwrap().unknown.contains(&old));
    assert!(fixture.0.join(old).is_dir());
}

#[test]
fn interrupted_collection_and_publication_are_finished_without_trusting_pids() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let first = image(&store, "one", b"first");
    let a = id(&first);
    let program = first.path().file_name().unwrap().to_owned();
    drop(first);
    let manifest = fs::read(fixture.0.join(&a).join("manifest.json")).unwrap();
    let staging = fixture.0.join(".publish-interrupted");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("transaction.json"), &manifest).unwrap();
    fs::write(staging.join(&program), b"partial").unwrap();
    let garbage = fixture.0.join(format!(".gc-{a}"));
    fs::rename(fixture.0.join(&a), &garbage).unwrap();
    fs::remove_file(garbage.join(program)).unwrap();
    store.collect().unwrap();
    assert!(!staging.exists());
    assert!(!garbage.exists());
}

#[cfg(unix)]
#[test]
fn unknown_symlinks_are_never_followed_for_collection() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let elsewhere = Fixture::new();
    let other = elsewhere.store();
    let protected = image(&other, "other", b"foreign");
    let fake = fixture.0.join("a".repeat(64));
    std::os::unix::fs::symlink(protected.path().parent().unwrap(), &fake).unwrap();
    assert!(store.collect().unwrap().unknown.contains(&"a".repeat(64)));
    assert_eq!(fs::read(protected.path()).unwrap(), b"foreign");
}

fn wait_for(mut condition: impl FnMut() -> bool) {
    let by = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(
            Instant::now() < by,
            "owned runtime fixture did not reach its barrier"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn inherited_child_lease_survives_parent_process_exit_and_is_reclaimed_after_child_exit() {
    let fixture = Fixture::new();
    let _store = fixture.store();
    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::lease_parent_process", "--nocapture"])
        .env("KHOR_RUNTIME_CHECK_ROOT", &fixture.0)
        .spawn()
        .unwrap();
    wait_for(|| fixture.0.join("child.ready").exists());
    assert!(parent.wait().unwrap().success());
    let store = fixture.store();
    let old = fs::read_to_string(fixture.0.join("selected.id")).unwrap();
    drop(image(&store, "two", b"second"));
    drop(image(&store, "three", b"third"));
    assert!(store.collect().unwrap().occupied.contains(&old));
    fs::write(fixture.0.join("child.release"), b"exit").unwrap();
    wait_for(|| {
        store.collect().unwrap();
        !fixture.0.join(&old).exists()
    });
}

#[test]
fn lease_parent_process() {
    let Some(root) = std::env::var_os("KHOR_RUNTIME_CHECK_ROOT") else {
        return;
    };
    let store = Store::open(
        root.clone().into(),
        Limits {
            cache_bytes: 512 * 1024 * 1024,
            free_bytes: 0,
        },
    )
    .unwrap();
    let current = std::env::current_exe().unwrap();
    let selected = store
        .publish(
            Role::Cli,
            "process-fixture",
            contract(),
            BTreeMap::new(),
            Source::File(&current),
        )
        .unwrap();
    fs::write(PathBuf::from(&root).join("selected.id"), id(&selected)).unwrap();
    let mut child = Command::new(selected.path());
    child
        .args(["--exact", "tests::lease_child_process", "--nocapture"])
        .env("KHOR_RUNTIME_CHECK_CHILD", &root)
        .env_remove("KHOR_RUNTIME_CHECK_ROOT");
    selected.lease().attach_host(&mut child).unwrap();
    child.spawn().unwrap();
    wait_for(|| PathBuf::from(&root).join("child.ready").exists());
    // Deliberately skip Rust destructors: occupancy must live in the child, not a parent callback.
    std::process::exit(0);
}

#[test]
fn lease_child_process() {
    let Some(root) = std::env::var_os("KHOR_RUNTIME_CHECK_CHILD") else {
        return;
    };
    let root = PathBuf::from(root);
    enter_current().unwrap();
    #[cfg(unix)]
    {
        let raw: i32 = std::env::var("KHOR_RUNTIME_LEASE_FD")
            .unwrap()
            .parse()
            .unwrap();
        let flags = unsafe { libc::fcntl(raw, libc::F_GETFD) };
        assert!(
            flags >= 0,
            "the inherited descriptor must remain open in this process"
        );
        assert_ne!(flags & libc::FD_CLOEXEC, 0);
    }
    fs::write(root.join("child.ready"), b"ready").unwrap();
    wait_for(|| root.join("child.release").exists());
}

#[cfg(unix)]
#[test]
#[ignore = "requires the real standalone Bun agent via KHOR_TEST_AGENT_BIN"]
fn actual_standalone_agent_keeps_its_image_lease_after_initialization() {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::process::CommandExt,
        process::{Child, Stdio},
        sync::mpsc,
        thread::JoinHandle,
    };
    struct OwnedAgent {
        child: Child,
        reader: Option<JoinHandle<()>>,
    }
    impl Drop for OwnedAgent {
        fn drop(&mut self) {
            // This unreaped leader owns its explicitly created process group.
            unsafe {
                libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL);
            }
            let _ = self.child.wait();
            if let Some(reader) = self.reader.take() {
                reader.join().unwrap();
            }
        }
    }
    let program = PathBuf::from(
        std::env::var_os("KHOR_TEST_AGENT_BIN").expect("real compiled agent required"),
    );
    let fixture = Fixture::new();
    let store = fixture.store();
    let credentials = Fixture::new();
    fs::create_dir(&credentials.0).unwrap();
    let image = store
        .publish(
            Role::Agent,
            "standalone-agent",
            contract(),
            BTreeMap::new(),
            Source::File(&program),
        )
        .unwrap();
    let old = id(&image);
    let mut command = Command::new(image.path());
    command
        .process_group(0)
        .env_clear()
        .env("HOME", &credentials.0)
        .env("USERPROFILE", &credentials.0)
        .current_dir(&credentials.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    image.lease().attach_unix(&mut command).unwrap();
    let mut agent = OwnedAgent {
        child: command.spawn().unwrap(),
        reader: None,
    };
    drop(command); // Only the initialized child may retain the command's inherited descriptor.
    let stdout = agent.child.stdout.take().unwrap();
    let (sent, received) = mpsc::sync_channel(1);
    agent.reader = Some(std::thread::spawn(move || {
        let mut offered = false;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else {
                break;
            };
            if line.len() > 16 * 1024 {
                break;
            }
            if !offered
                && serde_json::from_str::<serde_json::Value>(&line)
                    .is_ok_and(|frame| frame["type"] == "auth_prompt")
            {
                let _ = sent.send(());
                offered = true;
            }
        }
    }));
    let mut frame = serde_json::to_vec(&serde_json::json!({"type":"manage","operation":"login","account":{"id":"lease-fixture","provider":"anthropic","baseUrl":null},"credentialPath":credentials.0.join("auth.json"),"authType":"api_key","deviceId":"0".repeat(64)})).unwrap();
    frame.push(b'\n');
    agent
        .child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&frame)
        .unwrap();
    received
        .recv_timeout(Duration::from_secs(15))
        .expect("compiled agent must finish initialization and wait for an API key");
    drop(image);
    drop(
        store
            .publish(
                Role::Agent,
                "two",
                contract(),
                BTreeMap::new(),
                Source::Bytes(b"second"),
            )
            .unwrap(),
    );
    drop(
        store
            .publish(
                Role::Agent,
                "three",
                contract(),
                BTreeMap::new(),
                Source::Bytes(b"third"),
            )
            .unwrap(),
    );
    assert!(
        store.collect().unwrap().occupied.contains(&old),
        "initialized Bun must retain its own runtime image"
    );
    drop(agent);
    assert!(store.collect().unwrap().removed.contains(&old));
}

#[test]
fn durable_reservation_preserves_the_pending_image_and_both_existing_selections() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let previous = image(&store, "previous", b"previous");
    let previous_path = previous.path().to_path_buf();
    drop(previous);
    let current = image(&store, "current", b"current");
    let current_path = current.path().to_path_buf();
    drop(current);
    let pending = store
        .stage_checked(
            Role::Cli,
            "pending",
            contract(),
            BTreeMap::new(),
            Source::Bytes(b"pending"),
            |_| Ok(()),
        )
        .unwrap();
    let candidate = pending.path().to_path_buf();
    let key = pending.id().unwrap();
    store.reserve(&pending).unwrap();
    store.reserve(&pending).unwrap();
    let other = Fixture::new();
    assert!(other.store().reserve(&pending).is_err());
    drop(pending);
    drop(store);
    let store = fixture.store();
    store.collect().unwrap();
    assert!(candidate.exists());
    assert!(current_path.exists());
    assert!(previous_path.exists());
    assert_eq!(store.usage_all().unwrap().idle_bytes, 0);
    store.release_reservation(&key).unwrap();
    store.collect().unwrap();
    assert!(!candidate.exists());
    assert!(current_path.exists() && previous_path.exists());
}

#[test]
fn unselected_candidates_cannot_evict_current_or_rollback_and_other_stores_cannot_select_them() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let previous = image(&store, "previous", b"previous");
    let previous_path = previous.path().to_path_buf();
    drop(previous);
    let current = image(&store, "current", b"current");
    let current_path = current.path().to_path_buf();
    drop(current);
    for attempt in 0..4 {
        let candidate = store
            .stage_checked(
                Role::Cli,
                &format!("attempt-{attempt}"),
                contract(),
                BTreeMap::new(),
                Source::Bytes(b"candidate"),
                |_| Ok(()),
            )
            .unwrap();
        assert!(previous_path.exists());
        assert!(current_path.exists());
        let other = Fixture::new();
        assert!(other.store().select(&candidate).is_err());
        drop(candidate);
        store.collect().unwrap();
    }
    let ready = store
        .stage_checked(
            Role::Cli,
            "ready",
            contract(),
            BTreeMap::new(),
            Source::Bytes(b"ready"),
            |_| Ok(()),
        )
        .unwrap();
    store.select(&ready).unwrap();
    assert!(current_path.exists());
    assert!(!previous_path.exists());
    let held = Store::image_for_program(ready.path()).unwrap().unwrap();
    assert_eq!(held.path(), ready.path());
}

#[test]
fn compatibility_accounts_for_occupied_node_installations_without_treating_idle_copies_as_live() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let installation = fixture
        .0
        .join("cli")
        .join("a".repeat(64))
        .join("khor-macos-arm64");
    fs::create_dir_all(&installation).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [
            fixture.0.join("cli"),
            installation.parent().unwrap().to_path_buf(),
            installation.clone(),
        ] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let child = Store::open(
        installation.join("versions"),
        Limits {
            cache_bytes: 1024 * 1024,
            free_bytes: 0,
        },
    )
    .unwrap();
    let live = image(&child, "node-local", b"local CLI");
    assert_eq!(store.occupied_contracts().unwrap(), vec![contract()]);
    drop(live);
    assert!(store.occupied_contracts().unwrap().is_empty());
}

#[cfg(windows)]
fn resident_catalog(fixture: &Fixture, key: char) -> Store {
    let root = fixture
        .0
        .join(".residents")
        .join(key.to_string().repeat(64));
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    Store::open(
        root,
        Limits {
            cache_bytes: 512 * 1024 * 1024,
            free_bytes: 0,
        },
    )
    .unwrap()
}

#[cfg(windows)]
#[test]
fn resident_catalog_usage_collection_and_contracts_include_reserved_and_live_images() {
    let fixture = Fixture::new();
    let root = fixture.store();
    let child = resident_catalog(&fixture, 'a');
    let live = image(&child, "old-live", b"old-live");
    let live_id = id(&live);
    let reserved = image(&child, "reserved", b"reserved");
    let reserved_id = id(&reserved);
    child.reserve(&reserved).unwrap();
    drop(reserved);
    drop(image(&child, "current", b"current"));
    drop(image(&child, "newest", b"newest"));
    let idle = child
        .stage_checked(
            Role::Cli,
            "idle",
            contract(),
            BTreeMap::new(),
            Source::Bytes(b"unselected"),
            |_| Ok(()),
        )
        .unwrap();
    let idle_id = id(&idle);
    drop(idle);
    let local = child.usage_all().unwrap();
    let all = root.usage_all().unwrap();
    assert_eq!(
        (all.retained_bytes, all.active_old_bytes, all.idle_bytes),
        (
            local.retained_bytes,
            local.active_old_bytes,
            local.idle_bytes
        )
    );
    assert!(all.retained_bytes > 0);
    assert_eq!(all.active_old_bytes, b"old-live".len() as u64);
    assert_eq!(all.idle_bytes, b"unselected".len() as u64);
    assert_eq!(root.occupied_contracts().unwrap(), vec![contract()]);
    let collected = root.collect_all().unwrap();
    assert!(collected.removed.contains(&idle_id));
    assert!(collected.occupied.contains(&live_id));
    assert!(child.hold(&reserved_id).is_ok());
    drop(live);
    assert!(root.collect_all().unwrap().removed.contains(&live_id));
    assert!(root.occupied_contracts().unwrap().is_empty());
    child.release_reservation(&reserved_id).unwrap();
    assert!(root.collect_all().unwrap().removed.contains(&reserved_id));
}

#[cfg(windows)]
#[test]
fn unknown_resident_catalogs_are_reported_without_adoption_or_deletion() {
    let fixture = Fixture::new();
    let root = fixture.store();
    let container = fixture.0.join(".residents");
    fs::create_dir(&container).unwrap();
    let unowned = container.join("a".repeat(64));
    fs::create_dir(&unowned).unwrap();
    fs::write(unowned.join("keep"), b"unowned data").unwrap();
    let other = container.join("b".repeat(64));
    fs::create_dir(&other).unwrap();
    fs::write(other.join("owner"), b"different runtime owner\n").unwrap();
    fs::write(container.join("unexpected"), b"unknown file").unwrap();
    assert_eq!(root.usage_all().unwrap().unknown_items, 3);
    let result = root.collect_all().unwrap();
    assert_eq!(result.unknown.len(), 3);
    assert!(root.occupied_contracts().is_err());
    assert_eq!(fs::read(unowned.join("keep")).unwrap(), b"unowned data");
    assert_eq!(
        fs::read(other.join("owner")).unwrap(),
        b"different runtime owner\n"
    );
    assert_eq!(
        fs::read(container.join("unexpected")).unwrap(),
        b"unknown file"
    );
    assert!(!unowned.join("catalog").exists());
    assert!(!other.join("catalog").exists());
}

#[cfg(windows)]
#[test]
fn resident_catalog_junction_is_reported_without_following_its_target() {
    let outside = Fixture::new();
    let target = outside.store();
    let staged = target
        .stage_checked(
            Role::Cli,
            "outside",
            contract(),
            BTreeMap::new(),
            Source::Bytes(b"outside retained"),
            |_| Ok(()),
        )
        .unwrap();
    let program = staged.path().to_path_buf();
    drop(staged);
    let fixture = Fixture::new();
    let root = fixture.store();
    let container = fixture.0.join(".residents");
    fs::create_dir(&container).unwrap();
    let junction = container.join("c".repeat(64));
    let result = Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:KHOR_FIXTURE_JUNCTION -Target $env:KHOR_FIXTURE_TARGET | Out-Null"])
        .env("KHOR_FIXTURE_JUNCTION", &junction).env("KHOR_FIXTURE_TARGET", &outside.0).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let usage = root.usage_all().unwrap();
    assert_eq!(usage.unknown_items, 1);
    assert_eq!(
        usage.retained_bytes + usage.active_old_bytes + usage.idle_bytes,
        0
    );
    assert_eq!(
        root.collect_all().unwrap().unknown,
        vec![format!(".residents/{}", "c".repeat(64))]
    );
    assert_eq!(fs::read(&program).unwrap(), b"outside retained");
    fs::remove_dir(&junction).unwrap();
    assert!(program.exists());
    fs::remove_dir(&container).unwrap();
    let result = Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:KHOR_FIXTURE_JUNCTION -Target $env:KHOR_FIXTURE_TARGET | Out-Null"])
        .env("KHOR_FIXTURE_JUNCTION", &container).env("KHOR_FIXTURE_TARGET", &outside.0).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(root.usage_all().unwrap().unknown_items, 1);
    assert_eq!(
        root.collect_all().unwrap().unknown,
        vec![".residents".to_owned()]
    );
    assert_eq!(fs::read(&program).unwrap(), b"outside retained");
    fs::remove_dir(&container).unwrap();
    assert!(program.exists());
}

#[cfg(windows)]
#[test]
fn resident_catalog_enumeration_is_bounded_and_retains_overflow_entries() {
    let fixture = Fixture::new();
    let root = fixture.store();
    let container = fixture.0.join(".residents");
    fs::create_dir(&container).unwrap();
    for index in 0..257 {
        fs::write(container.join(format!("unknown-{index}")), b"retain").unwrap();
    }
    assert!(root.usage_all().is_err());
    assert!(root.collect_all().is_err());
    assert_eq!(fs::read_dir(&container).unwrap().count(), 257);
    for index in 0..257 {
        assert_eq!(
            fs::read(container.join(format!("unknown-{index}"))).unwrap(),
            b"retain"
        );
    }
}

#[cfg(windows)]
#[test]
fn recovery_reservation_retains_an_identity_without_trusting_or_adopting_an_image() {
    let fixture = Fixture::new();
    let root = fixture.store();
    let missing = "a".repeat(64);
    root.reserve_recorded(&missing).unwrap();
    root.reserve_recorded(&missing).unwrap();
    assert!(root.hold(&missing).is_err());
    assert!(!root.directory().join(&missing).exists());
    assert!(root.collect().unwrap().removed.is_empty());
    assert!(root.occupied_contracts().unwrap().is_empty());
    assert!(root.reserve_recorded("../another-store").is_err());
    root.release_reservation(&missing).unwrap();
    assert!(
        !root
            .directory()
            .join(format!(".reservation-{missing}"))
            .exists()
    );
}

#[cfg(windows)]
#[test]
fn an_idle_generation_missing_its_lease_does_not_block_known_live_contracts() {
    let fixture = Fixture::new();
    let root = fixture.store();
    let child = resident_catalog(&fixture, 'd');
    let orphan = image(&child, "orphan", b"orphan bytes");
    let directory = orphan.directory().to_path_buf();
    let orphan_id = id(&orphan);
    drop(orphan);
    fs::remove_file(directory.join("lease")).unwrap();
    drop(image(&child, "intermediate", b"intermediate bytes"));
    let live = image(&child, "live", b"live bytes");
    assert_eq!(root.occupied_contracts().unwrap(), vec![contract()]);
    assert_eq!(root.usage_all().unwrap().unknown_items, 1);
    assert!(root.collect_all().unwrap().unknown.contains(&orphan_id));
    assert_eq!(
        fs::read(directory.join(Role::Cli.executable())).unwrap(),
        b"orphan bytes"
    );
    drop(live);
}

#[cfg(target_os = "linux")]
#[test]
fn fresh_publication_reads_back_once_and_existing_images_are_revalidated() {
    const CHILD: &str = "KHOR_PUBLICATION_READBACK_FIXTURE";
    const NAME: &str =
        "tests::fresh_publication_reads_back_once_and_existing_images_are_revalidated";
    if std::env::var_os(CHILD).as_deref() != Some(std::ffi::OsStr::new("1")) {
        // Isolate the kernel's per-process I/O counters from the other tests.
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let child = String::from_utf8_lossy(&output.stdout);
        println!(
            "PUBLICATION_READBACK_CHILD_STDOUT={}",
            serde_json::to_string(&child).unwrap()
        );
        assert!(
            output.status.success(),
            "isolated readback fixture failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(child.contains("PUBLICATION_READBACK fresh="));
        assert!(child.contains("test result: ok. 1 passed; 0 failed; 0 ignored;"));
        return;
    }
    fn read_characters() -> u64 {
        fs::read_to_string("/proc/self/io")
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("rchar: "))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }
    let fixture = Fixture::new();
    let store = fixture.store();
    let payload = vec![37u8; 8 * 1024 * 1024];
    let before = read_characters();
    let published = image(&store, "readback", &payload);
    let fresh_read = read_characters() - before;
    assert_eq!(fs::read(published.path()).unwrap(), payload);
    let before = read_characters();
    let reopened = store.hold(&published.id().unwrap()).unwrap();
    let reopened_read = read_characters() - before;
    assert_eq!(reopened.path(), published.path());
    // Keeping an already verified image occupied never makes a later open
    // trust modified bytes, even when the replacement has the same length.
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(published.path(), fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(published.path(), vec![53u8; payload.len()]).unwrap();
    assert!(store.hold(&published.id().unwrap()).is_err());
    println!(
        "PUBLICATION_READBACK fresh={fresh_read} reopened={reopened_read} payload={} changed_payload_refused=true",
        payload.len()
    );
    let bytes = payload.len() as u64;
    assert!(
        fresh_read >= bytes,
        "publication did not read its written payload"
    );
    assert!(
        fresh_read <= bytes + 64 * 1024,
        "fresh publication reread its verified payload: {fresh_read} for {bytes} bytes"
    );
    assert!(
        reopened_read >= bytes,
        "an existing image was not fully revalidated"
    );
}
