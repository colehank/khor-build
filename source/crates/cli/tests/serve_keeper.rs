// The shielded keeper, in-place exec handover and inode identity are POSIX
// mechanics. Windows supervises the resident without exec (see
// `keeper_windows.rs`); its end-to-end test belongs to the Windows smoke
// slice (W3), not to this Unix one.
#![cfg(unix)]

//! The keeper through the real binary (docs/handoff 批19; 账本:
//! 网络类改动必须真连,还要有对照组). hinton's serve died by signal and
//! said nothing for eleven hours — so the assertions here are exactly
//! the three things that failure was missing: the death is **survived**
//! (a new serve stands up), the death is **named** (a line in the log
//! says signal 9), and an **intentional** stop stays stopped — a keeper
//! that resurrects what an operator just killed is a different bug
//! wearing the fix's name.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

/// A scratch tree that **takes itself away however the test leaves**
/// (`crates/node/src/tests.rs::Scratch` has the whole reasoning: a
/// cleanup written at the end of a test is skipped by the assertion
/// that fails, so a red run leaks a directory every time it is red).
/// A copy per file, which is this repo's convention for test helpers —
/// it costs no dev-dependency.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            if let Ok(log) = fs::read_to_string(self.0.join("serve.log")) {
                eprintln!("keeper stderr before fixture cleanup:\n{log}");
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

fn root(tag: &str) -> Scratch {
    khor_catalog::lang::set(khor_catalog::lang::from_env());
    let p = std::env::temp_dir().join(format!("khor-keeper-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    Scratch(p)
}

/// The pid the *inner* serve wrote about itself — endpoint.json is the
/// serve's own voice, so this is how the test tells the lives apart.
fn inner_pid(home: &Path) -> Option<u32> {
    let text = fs::read_to_string(home.join(".khor").join("endpoint.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("pid")?.as_u64().map(|p| p as u32)
}

fn wait_for(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("timed out waiting for {what}");
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// The inode of the image `pid` is running — not the path it was
/// started from, which an upgrade renames over. Linux reads it through
/// `/proc/<pid>/exe` (which follows to the open image even after an
/// unlink); macOS has no such link, and `lsof`'s `txt` row for the
/// program is the same fact.
fn running_inode(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(format!("/proc/{pid}/exe"))
            .ok()
            .map(|m| m.ino())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let out = Command::new("lsof")
            .args(["-a", "-p", &pid.to_string(), "-d", "txt", "-Fi"])
            .output()
            .ok()?;
        // The first `i` row is the program itself; later ones are the
        // dynamic loader and libraries.
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|l| l.strip_prefix('i'))
            .and_then(|n| n.parse().ok())
    }
}

fn inode(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).unwrap().ino()
}

fn copy_generation(path: &Path, tag: &str) {
    fs::copy(env!("CARGO_BIN_EXE_khor"), path).unwrap();
    #[cfg(target_os = "macos")]
    {
        // A different ad-hoc signature changes the digest without invalidating Mach-O execution.
        let output = Command::new("codesign")
            .args(["--force", "--sign", "-", "--identifier", tag])
            .arg(path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    #[cfg(not(target_os = "macos"))]
    {
        use std::io::Write;
        fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(tag.as_bytes())
            .unwrap();
    }
}

/// An assertion that panics must not leak a serve tree.
struct Reaper(std::process::Child);
impl std::ops::Deref for Reaper {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Reaper {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl Drop for Reaper {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn a_keeper_cannot_replace_another_machines_pid_record() {
    let home = root("foreign-store");
    let dot = home.join(".khor");
    fs::create_dir_all(&dot).unwrap();
    let records = [
        (
            "owner",
            "machine fixture-other-machine\nname fixture-host\n",
        ),
        ("serve.pid", "123456\n"),
        ("endpoint.json", "{\"fixture\":\"published endpoint\"}\n"),
        ("session-proof", "session kept by the other machine\n"),
    ];
    for (name, value) in records {
        fs::write(dot.join(name), value).unwrap();
    }
    let mut keeper = Reaper(
        Command::new(env!("CARGO_BIN_EXE_khor"))
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("LC_ALL", "C")
            .env_remove(khor_node::keeper::INNER_ENV)
            .env_remove("KHOR_SESSION")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    wait_for("the keeper to refuse a foreign store", 12, || {
        keeper.try_wait().unwrap().is_some()
    });
    assert!(!keeper.wait().unwrap().success());
    let mut notice = String::new();
    keeper
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut notice)
        .unwrap();
    assert!(notice.contains("fixture-host"), "{notice}");
    for (name, value) in records {
        assert_eq!(fs::read_to_string(dot.join(name)).unwrap(), value);
    }
    assert_eq!(fs::read_dir(&dot).unwrap().count(), records.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keeper_defers_to_the_app_while_node_initialization_is_locked() {
    let home = root("app-already-serving");
    let dot = home.join(".khor");
    fs::create_dir_all(&dot).unwrap();
    fs::write(
        dot.join("relays.json"),
        r#"{"relays":[{"url":"http://127.0.0.1:1"}],"only_mine":true}"#,
    )
    .unwrap();
    let node = khor_node::Node::open_as(home.to_path_buf(), "app").unwrap();
    let app = tokio::spawn(node.serve_resumable());
    wait_for("the embedded app's endpoint", 30, || {
        inner_pid(&home) == Some(std::process::id())
    });
    let gate = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dot.join("trust-mutation/gate"))
        .unwrap();
    wait_for("the node's initialization lock", 5, || {
        gate.try_lock().is_ok()
    });
    let mut keeper = Reaper(
        Command::new(env!("CARGO_BIN_EXE_khor"))
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("LC_ALL", "C")
            .env_remove(khor_node::keeper::INNER_ENV)
            .env_remove("KHOR_SESSION")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    wait_for("the keeper to defer to the app", 12, || {
        keeper.try_wait().unwrap().is_some()
    });
    assert!(keeper.wait().unwrap().success());
    let mut notice = String::new();
    keeper
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut notice)
        .unwrap();
    assert!(notice.contains(&std::process::id().to_string()), "{notice}");
    assert!(!dot.join("serve.pid").exists());
    assert_eq!(inner_pid(&home), Some(std::process::id()));
    assert!(!app.is_finished());
    app.abort();
}

#[test]
fn simultaneous_launchers_publish_one_keeper() {
    use std::io::Write;
    use std::process::Stdio;

    let home = root("simultaneous-start");
    let dot = home.join(".khor");
    fs::create_dir_all(&dot).unwrap();
    fs::write(
        dot.join("relays.json"),
        r#"{"relays":[{"url":"http://127.0.0.1:1"}],"only_mine":true}"#,
    )
    .unwrap();
    let start = || {
        Reaper(
            Command::new("/bin/sh")
                .args([
                    "-c",
                    r#"read -r start && exec "$1" serve"#,
                    "keeper-start",
                    env!("CARGO_BIN_EXE_khor"),
                ])
                .env("KHOR_HOME", &*home)
                .env("KHOR_WEB_PORT", "0")
                .env("KHOR_NO_MDNS", "1")
                .env_remove(khor_node::keeper::INNER_ENV)
                .env_remove("KHOR_SESSION")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    };
    let mut keepers = [start(), start()];
    for keeper in &mut keepers {
        keeper.stdin.take().unwrap().write_all(b"go\n").unwrap();
    }
    wait_for("one ready keeper", 35, || {
        let running = keepers
            .iter_mut()
            .filter_map(|keeper| keeper.try_wait().unwrap().is_none().then(|| keeper.id()))
            .collect::<Vec<_>>();
        assert!(!running.is_empty(), "both keepers exited");
        let [winner] = running.as_slice() else {
            return false;
        };
        let recorded = fs::read_to_string(dot.join("serve.pid"))
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        assert_eq!(recorded, Some(*winner));
        inner_pid(&home).is_some_and(alive)
    });
    for keeper in &mut keepers {
        if keeper.try_wait().unwrap().is_none() {
            let _ = Command::new("kill")
                .args(["-TERM", &keeper.id().to_string()])
                .status();
            keeper.wait().unwrap();
        }
    }
}

#[test]
fn a_killed_serve_comes_back_named_and_a_stopped_one_stays_stopped() {
    let home = root("main");
    let log = home.join("serve.log");
    let mut keeper = Reaper(
        Command::new(env!("CARGO_BIN_EXE_khor"))
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("KHOR_NAME", "box")
            .env("KHOR_WEB_PORT", "0")
            .env_remove("KHOR_SESSION")
            .stderr(fs::File::create(&log).unwrap())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let keeper_pid = keeper.id();

    wait_for("the first serve to stand up", 20, || {
        inner_pid(&home).is_some()
    });
    let first = inner_pid(&home).unwrap();
    assert_ne!(
        first, keeper_pid,
        "the serve must be a child, or nothing is keeping it"
    );

    // The failure being reproduced: a death by signal, which writes
    // nothing of its own.
    Command::new("kill")
        .args(["-9", &first.to_string()])
        .status()
        .unwrap();

    wait_for("a new serve to stand up in the old one's place", 20, || {
        inner_pid(&home).is_some_and(|pid| pid != first && alive(pid))
    });
    let second = inner_pid(&home).unwrap();

    // The death is named, from outside — the vantage point hinton's log
    // did not have.
    let mut said = String::new();
    fs::File::open(&log)
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(
        said.contains(&khor_catalog::msg::died_by_signal(9)),
        "the log must say how it died: {said}"
    );

    // Control: an intentional stop stays stopped. TERM lands on the
    // keeper — the pid the installer's pid file would hold — and both
    // lives must end, with no third.
    Command::new("kill")
        .args(["-TERM", &keeper_pid.to_string()])
        .status()
        .unwrap();
    // The keeper is this test's own child, so a bare `kill -0` would say
    // "alive" about its zombie forever (账本: 判 agent 死活要证据 —
    // pid_alive can't tell a zombie from a process). `try_wait` reaps.
    wait_for("the keeper and its serve to leave", 10, || {
        keeper.try_wait().map(|s| s.is_some()).unwrap_or(false) && !alive(second)
    });
    std::thread::sleep(Duration::from_secs(2));
    let after = inner_pid(&home).unwrap();
    assert!(
        after == second && !alive(after),
        "an operator's kill must not be repaired: a new life after TERM is a keeper gone rogue"
    );
}

/// Everything after the stamp is stable; the stamp is not — so grep the
/// log for the tail. Built from the catalog message itself (no words
/// spelled here) by formatting with sentinels and slicing them off.
fn after_stamp(with_sentinel: &str, sentinel: char) -> String {
    let tail = with_sentinel.split(sentinel).next_back().unwrap();
    tail.trim_start_matches(']').trim_start().to_owned()
}

#[test]
fn a_new_binary_on_disk_takes_over_and_a_broken_one_is_refused() {
    let home = root("swap");
    // The keeper runs from a copy it owns, so replacing "the binary on
    // disk" replaces the very path its self_exe resolves to — the shape
    // of a real upgrade — without touching the shared cargo artifact.
    let bin = home.join("khor-copy");
    fs::copy(env!("CARGO_BIN_EXE_khor"), &bin).unwrap();
    let log = home.join("serve.log");
    let mut keeper = Reaper(
        Command::new(&bin)
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("KHOR_NAME", "box")
            .env("KHOR_WEB_PORT", "0")
            .env_remove("KHOR_SESSION")
            .stderr(fs::File::create(&log).unwrap())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_for("the first serve to stand up", 20, || {
        inner_pid(&home).is_some()
    });
    let first = inner_pid(&home).unwrap();
    let runtime_inode = running_inode(keeper.id()).unwrap();
    assert_ne!(runtime_inode, inode(&bin), "execute an owned local image");

    let identical = home.join("identical");
    fs::copy(env!("CARGO_BIN_EXE_khor"), &identical).unwrap();
    fs::rename(&identical, &bin).unwrap();
    // Allow both stable fingerprint observations; identical bytes are not an upgrade.
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(inner_pid(&home), Some(first));
    assert!(alive(first));
    assert_eq!(running_inode(keeper.id()), Some(runtime_inode));

    let read_log = || {
        let mut said = String::new();
        fs::File::open(&log)
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        said
    };

    // Control first: a broken new generation must be refused, and the
    // running serve must not pay for it. Rename in, like an installer's
    // `mv` — same inode dance, wrong contents (and not executable,
    // which is one of the ways a broken install is broken).
    let junk = home.join("junk");
    fs::write(&junk, b"not a binary\n").unwrap();
    fs::rename(&junk, &bin).unwrap();
    let refused_line = {
        let m = khor_catalog::msg::serve_swap_refused("\u{1}", "\u{2}");
        after_stamp(m.split('\u{2}').next().unwrap(), '\u{1}')
    };
    wait_for("the refusal to be written down", 20, || {
        read_log().contains(&refused_line)
    });
    assert_eq!(
        inner_pid(&home),
        Some(first),
        "a refused generation must not cost the running serve its life"
    );
    assert!(
        alive(first),
        "the old serve must still be there after a refusal"
    );

    // The real thing: a healthy binary lands, the serve hands over.
    let next = home.join("next");
    copy_generation(&next, "khor-keeper-generation-2");
    fs::rename(&next, &bin).unwrap();
    wait_for("the new generation to stand up", 30, || {
        inner_pid(&home).is_some_and(|pid| pid != first && alive(pid))
    });
    let second = inner_pid(&home).unwrap();
    assert!(
        !alive(first),
        "the old generation must be gone, not doubled"
    );
    // **And the keeper moved too** (SHELL.md 第五轮 第 0 条). On
    // 2026-09-22 hinton and lecun each showed two `khor serve`s, one of
    // them the previous build: the keeper, which used to stay on the
    // code it was started with until its own next start — and a keeper
    // that is never restarted never gets there. A handover that leaves
    // the parent on the old image is half an upgrade.
    wait_for("the keeper to be on the new image", 10, || {
        running_inode(second).is_some_and(|next_inode| {
            next_inode != runtime_inode && running_inode(keeper.id()) == Some(next_inode)
        })
    });
    let second_inode = running_inode(second).unwrap();
    let v = env!("CARGO_PKG_VERSION");
    let swap_line = after_stamp(&khor_catalog::msg::serve_swapping("\u{1}", v, v), '\u{1}');
    assert!(
        read_log().contains(&swap_line),
        "the handover must be named in the log: {}",
        read_log()
    );
    // A handover is not a death: the keeper's own TERM must not be
    // written down as one, or every upgrade reads like a crash.
    assert!(
        !read_log().contains(&khor_catalog::msg::died_by_signal(15)),
        "the keeper's own TERM dressed as a death: {}",
        read_log()
    );

    // A second upgrade, from the keeper that the first one re-made:
    // the gate SHELL.md names is「同一个 KHOR_HOME 换两次二进制，只剩一个
    // serve」, and a keeper that swapped itself once must still be
    // watching the install path afterwards.
    let again = home.join("again");
    copy_generation(&again, "khor-keeper-generation-3");
    fs::rename(&again, &bin).unwrap();
    wait_for("the third generation to stand up", 30, || {
        inner_pid(&home).is_some_and(|pid| pid != second && alive(pid))
    });
    let third = inner_pid(&home).unwrap();
    wait_for("the keeper to be on the newest image", 10, || {
        running_inode(third).is_some_and(|next_inode| {
            next_inode != second_inode && running_inode(keeper.id()) == Some(next_inode)
        })
    });
    assert!(
        !alive(first) && !alive(second),
        "after two upgrades exactly one serve is left: the first two lives are gone"
    );

    Command::new("kill")
        .args(["-TERM", &keeper.id().to_string()])
        .status()
        .unwrap();
    wait_for("the keeper and its serve to leave", 10, || {
        keeper.try_wait().map(|s| s.is_some()).unwrap_or(false) && !alive(third)
    });
}

#[test]
fn a_shielded_keeper_serves_from_a_local_copy_and_still_swaps() {
    // #76: on an NFS home, replacing the binary killed the RUNNING
    // keeper on another machine — silently, twice. The medicine: a
    // keeper whose binary sits on a network disk re-execs from a local
    // copy, so the install path can be replaced without touching any
    // running image. KHOR_SHIELD=1 forces that verdict on a local disk;
    // everything downstream must keep working through the exec — the
    // pid (TERM below lands on the pre-exec id, which is what serve.pid
    // holds), the disk watch, and the handover.
    let home = root("shield");
    let runtime = home.join("runtime-images");
    let bin = home.join("khor-copy");
    let original = home.join("generation-1");
    fs::copy(env!("CARGO_BIN_EXE_khor"), &original).unwrap();
    std::os::unix::fs::symlink(&original, &bin).unwrap();
    let log = home.join("serve.log");
    let trace = home.join("startup.tsv");
    let mut keeper = Reaper(
        Command::new(&bin)
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("KHOR_NAME", "box")
            .env("KHOR_WEB_PORT", "0")
            .env("KHOR_SHIELD", "1")
            .env("KHOR_RUNTIME_DIR", &runtime)
            .env("KHOR_INSTALL_SOURCE", &bin)
            .env("KHOR_STARTUP_TRACE", &trace)
            .env_remove("KHOR_SESSION")
            .stderr(fs::File::create(&log).unwrap())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_for("the serve to stand up", 20, || inner_pid(&home).is_some());
    let first = inner_pid(&home).unwrap();

    let startup = fs::read_to_string(&trace).unwrap();
    let pid = keeper.id().to_string();
    let keeper_stages: Vec<_> = startup
        .lines()
        .filter_map(|line| {
            let (owner, mark) = line.split_once('\t')?;
            let (_, stage) = mark.split_once('\t')?;
            (owner == pid).then_some(stage)
        })
        .collect();
    assert_eq!(
        keeper_stages
            .iter()
            .copied()
            .filter(|stage| matches!(
                *stage,
                "contracts-checked" | "image-inspected" | "image-running"
            ))
            .collect::<Vec<_>>(),
        [
            "contracts-checked",
            "image-inspected",
            "contracts-checked",
            "image-running",
        ],
        "the keeper must check contracts on each exec and inspect only the source image"
    );

    let read_log = || {
        let mut said = String::new();
        fs::File::open(&log)
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        said
    };
    // The shield names itself before the exec; the stable text is what
    // follows the path argument.
    let shield_line = khor_catalog::msg::serve_shielding("\u{1}", "\u{2}")
        .split('\u{2}')
        .next_back()
        .unwrap()
        .to_owned();
    assert!(
        read_log().contains(&shield_line),
        "KHOR_SHIELD=1 must be heard and named: {}",
        read_log()
    );

    // The handover still works from behind the shield: replace the
    // watched install path, and the new generation must stand up —
    // proof the keeper kept watching the install path rather than the
    // copy it runs from.
    let generation = home.join("generation-2");
    copy_generation(&generation, "khor-keeper-shield-generation-2");
    let next = home.join("next");
    std::os::unix::fs::symlink(&generation, &next).unwrap();
    fs::rename(&next, &bin).unwrap();
    wait_for("the new generation to stand up", 30, || {
        inner_pid(&home).is_some_and(|pid| pid != first && alive(pid))
    });
    let second = inner_pid(&home).unwrap();
    assert!(
        original.is_file(),
        "updating the pointer retains old running images"
    );
    assert!(
        !alive(first),
        "the old generation must be gone, not doubled"
    );
    assert!(
        !read_log().contains(&khor_catalog::msg::died_by_signal(15)),
        "a shielded handover is still a handover, not a death: {}",
        read_log()
    );

    // The exec kept the pid: TERM at the pre-exec id must still stop
    // everything — serve.pid, `khor quit` and systemd's PIDFile all
    // point there.
    Command::new("kill")
        .args(["-TERM", &keeper.id().to_string()])
        .status()
        .unwrap();
    wait_for("the keeper and its serve to leave", 10, || {
        keeper.try_wait().map(|s| s.is_some()).unwrap_or(false) && !alive(second)
    });
    let store = khor_runtime::Store::open(runtime, Default::default())
        .unwrap()
        .contracts()
        .unwrap();
    assert!(
        !store.is_empty(),
        "the keeper and serve used recognized immutable runtime images"
    );
}

#[test]
#[cfg(target_os = "linux")]
fn a_console_keeper_starts_the_split_node_in_its_selected_store() {
    let scratch = root("split-console");
    let chosen = scratch.join("selected store");
    let environment = scratch.join("environment");
    let runtime = scratch.join("runtime");
    let bin = scratch.join("khor");
    let server = scratch.join("khor-server");
    fs::create_dir_all(chosen.join(".khor")).unwrap();
    fs::write(
        chosen.join(".khor/relays.json"),
        r#"{"relays":[{"url":"http://127.0.0.1:1"}],"only_mine":true}"#,
    )
    .unwrap();
    for (source, target) in [
        (env!("CARGO_BIN_EXE_khor"), &bin),
        (env!("CARGO_BIN_EXE_khor-server"), &server),
    ] {
        if fs::hard_link(source, target).is_err() {
            fs::copy(source, target).unwrap();
        }
    }
    let command = || {
        let mut command = Command::new(&bin);
        command
            .env("KHOR_RUNTIME_DIR", &runtime)
            .env("KHOR_WEB_MODE", "off")
            .env("KHOR_NO_MDNS", "1")
            .env_remove("KHOR_SESSION")
            .env_remove("KHOR_RUNTIME_INSTALL_SOURCE")
            .env_remove("KHOR_INSTALL_SOURCE")
            .env_remove("KHOR_SHIELD_FROM")
            .env_remove("KHOR_SHIELD");
        command
    };
    let keeper = Reaper(
        command()
            .arg("_console")
            .arg(&chosen)
            .arg("serve")
            .env("KHOR_HOME", &environment)
            .stderr(fs::File::create(scratch.join("serve.log")).unwrap())
            .spawn()
            .unwrap(),
    );
    wait_for("the split console resident", 20, || {
        inner_pid(&chosen).is_some()
    });
    let resident = inner_pid(&chosen).unwrap();
    assert!(
        fs::read_link(format!("/proc/{resident}/exe"))
            .unwrap()
            .ends_with("khor-server")
    );
    assert!(!environment.exists());
    let receipt = chosen.join(".khor/serve.pid");
    assert_eq!(
        fs::read_to_string(&receipt).unwrap(),
        keeper.id().to_string()
    );

    let mut duplicate = Reaper(
        command()
            .arg("serve")
            .env("KHOR_HOME", &chosen)
            .spawn()
            .unwrap(),
    );
    let mut status = None;
    wait_for("the duplicate keeper to leave", 10, || {
        status = duplicate.try_wait().unwrap();
        status.is_some()
    });
    assert!(status.unwrap().success());
    assert_eq!(
        fs::read_to_string(receipt).unwrap(),
        keeper.id().to_string()
    );
    assert_eq!(inner_pid(&chosen), Some(resident));
}

#[test]
fn an_inner_whose_keeper_died_leaves_instead_of_squatting() {
    // 2026-08-20 (#76): a keeper died silently on an NFS binary swap
    // and its inner squatted for an hour — healthy-looking, holding
    // the endpoint key, in the way of every next serve. The inner must
    // notice it was orphaned (ppid becomes 1) and leave on its own.
    let home = root("orphan");
    let mut keeper = Reaper(
        Command::new(env!("CARGO_BIN_EXE_khor"))
            .arg("serve")
            .env("KHOR_HOME", &*home)
            .env("KHOR_NAME", "box")
            .env("KHOR_WEB_PORT", "0")
            .env_remove("KHOR_SESSION")
            .stderr(fs::File::create(home.join("serve.log")).unwrap())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_for("the serve to stand up", 20, || inner_pid(&home).is_some());
    let inner = inner_pid(&home).unwrap();

    // The keeper dies the way it did in the field: no forwarding, no
    // last words — straight to KILL.
    Command::new("kill")
        .args(["-9", &keeper.id().to_string()])
        .status()
        .unwrap();
    keeper.wait().unwrap();

    // The inner notices on its own tick and leaves — nobody signals it.
    wait_for("the orphaned inner to leave by itself", 15, || {
        !alive(inner)
    });
    let mut said = String::new();
    fs::File::open(home.join("serve.log"))
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    let expected = {
        let m = khor_catalog::msg::serve_orphaned("\u{1}");
        m.split('\u{1}')
            .next_back()
            .unwrap()
            .trim_start_matches(']')
            .trim_start()
            .to_owned()
    };
    assert!(
        said.contains(&expected),
        "the departure must be named: {said}"
    );
}

#[cfg(target_os = "linux")]
mod published_upgrade {
    use super::*;
    use khor_node::host::{ClientOp, HostFile, write_frame};
    use std::io::Write;
    use std::net::TcpStream;
    use std::path::PathBuf;
    use std::process::Stdio;

    struct Installation {
        home: Scratch,
        bin: PathBuf,
        runtime: PathBuf,
    }

    impl Installation {
        fn command(&self, program: &Path) -> Command {
            let mut command = Command::new(program);
            command
                .current_dir(&*self.home)
                .env("HOME", &*self.home)
                .env("KHOR_HOME", &*self.home)
                .env("KHOR_RUNTIME_DIR", &self.runtime)
                .env("KHOR_NAME", "upgrade-fixture")
                .env("KHOR_WEB_PORT", "0")
                .env("KHOR_NO_MDNS", "1")
                .env("KHOR_RELAY", "http://127.0.0.1:9")
                .env("KHOR_RELAY_ONLY", "1")
                .env("SHELL", "/bin/sh")
                .env_remove("KHOR_SESSION")
                .env_remove("KHOR_SHIELD")
                .env_remove("KHOR_SHIELD_FROM")
                .env_remove("KHOR_RUNTIME_INSTALL_SOURCE")
                .env_remove("KHOR_INSTALL_SOURCE");
            command
        }

        // This fixture switches a legacy shared pointer. Signed installation is checked separately.
        fn point_legacy_installation(&self, program: &Path, tag: &str) {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let root = self.bin.join(".khor/khor-linux-x86_64");
            let relative = PathBuf::from("versions").join(tag).join("khor");
            let target = root.join(&relative);
            if target.is_file() {
                assert_eq!(digest(&target), digest(program));
            } else {
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::copy(program, &target).unwrap();
                fs::set_permissions(&target, fs::Permissions::from_mode(0o555)).unwrap();
            }
            let next = root.join("next");
            symlink(&relative, &next).unwrap();
            fs::rename(next, self.pointer()).unwrap();
            if self.bin.join("khor").is_file() {
                return;
            }
            let mut command = self.command(Path::new("/bin/sh"));
            command
                .arg("-s")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn().unwrap();
            let mut input = child.stdin.take().unwrap();
            input
                .write_all(include_bytes!("../../../scripts/install-components.sh"))
                .unwrap();
            input.write_all(b"\nkhor_launcher\n").unwrap();
            drop(input);
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "legacy launcher: {output:?}");
            fs::write(self.bin.join("khor"), output.stdout).unwrap();
            fs::set_permissions(self.bin.join("khor"), fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn pointer(&self) -> PathBuf {
            self.bin.join(".khor/khor-linux-x86_64/current")
        }

        fn shell(&self) -> Terminal {
            let output = self
                .command(&self.bin.join("khor"))
                .args(["open", "-d", "--", "/bin/sh"])
                .output()
                .unwrap();
            assert!(output.status.success(), "open shell: {output:?}");
            let id = khor_core::SessionId(String::from_utf8(output.stdout).unwrap().trim().into());
            let dir =
                khor_node::live::LiveKind::new(self.home.0.clone(), khor_core::DeviceId([1; 32]))
                    .dir_of(&id)
                    .expect("the actual CLI created a terminal row");
            let host = khor_node::host::read_host_file(&dir).unwrap();
            let mut terminal = Terminal {
                home: self.home.0.clone(),
                id,
                stream: khor_node::host::connect(&dir, 80, 24).unwrap(),
                host,
            };
            terminal
                .stream
                .set_read_timeout(Some(Duration::from_millis(200)))
                .unwrap();
            write_frame(&mut terminal.stream, &ClientOp::Ready).unwrap();
            terminal
        }
    }

    struct Terminal {
        home: PathBuf,
        id: khor_core::SessionId,
        stream: TcpStream,
        host: HostFile,
    }

    impl Terminal {
        fn round_trip(&mut self, value: &str) {
            let command = format!("printf '__R5_%s__\\n' {value}\r");
            write_frame(&mut self.stream, &ClientOp::Input(command.into_bytes())).unwrap();
            let wanted = format!("__R5_{value}__");
            let mut received = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline && received.len() < 64 * 1024 {
                let mut bytes = [0; 4096];
                match self.stream.read(&mut bytes) {
                    Ok(0) => panic!("terminal disconnected"),
                    Ok(count) => received.extend_from_slice(&bytes[..count]),
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(error) => panic!("terminal read: {error}"),
                }
                if received
                    .windows(wanted.len())
                    .any(|window| window == wanted.as_bytes())
                {
                    return;
                }
            }
            panic!("shell did not execute {value}");
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            if let Ok(node) = khor_node::Node::open(self.home.clone()) {
                let _ = node.close(&self.id);
            }
        }
    }

    fn birth(pid: u32) -> String {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .unwrap()
            .rsplit_once(')')
            .unwrap()
            .1
            .split_whitespace()
            .nth(19)
            .unwrap()
            .into()
    }

    fn digest(program: &Path) -> String {
        let output = Command::new("sha256sum").arg(program).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .into()
    }

    #[test]
    #[ignore = "requires the exact published v0.1.15-rc.3 CLI supplied by native CI"]
    fn an_actual_published_release_upgrades_and_rolls_back_without_replacing_shells() {
        let old = PathBuf::from(
            std::env::var_os("KHOR_TEST_PREVIOUS_BIN").expect("verified old release"),
        );
        assert_eq!(
            digest(&old),
            "499dec3513b3af917be3dc866950081a09224880591f1e6950a0524ef8a8a709"
        );
        let new = Path::new(env!("CARGO_BIN_EXE_khor"));
        assert_ne!(
            digest(new),
            digest(&old),
            "two actual different Khor builds"
        );
        let home = root("published-upgrade");
        let bin = home.join("shared-installation");
        let runtime = home.join("node-local-runtime");
        fs::create_dir(&bin).unwrap();
        let installation = Installation { home, bin, runtime };
        installation.point_legacy_installation(&old, "v0.1.15-rc.3");
        let previous_package = fs::canonicalize(installation.pointer()).unwrap();
        let mut keeper = Reaper(
            installation
                .command(&installation.bin.join("khor"))
                .arg("serve")
                .stdout(Stdio::null())
                .stderr(fs::File::create(installation.home.join("serve.log")).unwrap())
                .spawn()
                .unwrap(),
        );
        wait_for("published resident", 30, || {
            inner_pid(&installation.home).is_some()
        });
        let first = inner_pid(&installation.home).unwrap();
        let mut existing = installation.shell();
        let host_birth = birth(existing.host.host_pid);
        let shell_birth = birth(existing.host.child_pid);
        existing.round_trip("BEFORE");

        installation.point_legacy_installation(new, &format!("v{}-rc.1", khor_node::VERSION));
        wait_for("new resident", 30, || {
            inner_pid(&installation.home).is_some_and(|pid| pid != first && alive(pid))
        });
        let new_program = fs::read_link(format!("/proc/{}/exe", keeper.id())).unwrap();
        assert!(
            new_program.starts_with(&installation.runtime),
            "keeper executes its local immutable image"
        );
        assert_eq!(digest(&new_program), digest(new));
        existing.round_trip("AFTER");
        assert_eq!(birth(existing.host.host_pid), host_birth);
        assert_eq!(birth(existing.host.child_pid), shell_birth);
        let mut created = installation.shell();
        let created_program =
            fs::read_link(format!("/proc/{}/exe", created.host.host_pid)).unwrap();
        assert_eq!(
            created_program, new_program,
            "new terminals use the new runtime"
        );
        created.round_trip("NEW");

        let second = inner_pid(&installation.home).unwrap();
        installation.point_legacy_installation(&old, "v0.1.15-rc.3");
        wait_for("compatible rollback", 30, || {
            inner_pid(&installation.home).is_some_and(|pid| pid != second && alive(pid))
        });
        assert_eq!(
            digest(&fs::read_link(format!("/proc/{}/exe", keeper.id())).unwrap()),
            digest(&old)
        );
        existing.round_trip("ROLLBACK");
        created.round_trip("RETAINED");

        Command::new("kill")
            .args(["-TERM", &keeper.id().to_string()])
            .status()
            .unwrap();
        wait_for("own keeper to stop", 15, || {
            keeper.try_wait().unwrap().is_some()
        });
        existing.round_trip("AFTER_STOP");
        created.round_trip("AFTER_STOP");
        let probe = installation
            .command(new)
            .arg("_runtime_info")
            .output()
            .unwrap();
        assert!(probe.status.success());
        let info: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
        let contract: khor_runtime::Contract =
            serde_json::from_value(info["release"]["contract"].clone()).unwrap();
        let store =
            khor_runtime::Store::open(installation.runtime.clone(), Default::default()).unwrap();
        for value in [b"gc-sentinel-1", b"gc-sentinel-2"] {
            drop(
                store
                    .publish(
                        khor_runtime::Role::Cli,
                        "gc-test-only",
                        contract.clone(),
                        Default::default(),
                        khor_runtime::Source::Bytes(value),
                    )
                    .unwrap(),
            );
        }
        let id = new_program
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(
            store.collect().unwrap().occupied.contains(&id),
            "a live terminal retains the new generation after serve stops"
        );
        drop(created);
        wait_for("unoccupied new generation to be collected", 15, || {
            store.collect().unwrap().removed.contains(&id)
        });
        assert!(
            previous_package.is_file(),
            "local GC never deletes shared release packages"
        );
        existing.round_trip("SHARED_RETAINED");
        assert_eq!(birth(existing.host.host_pid), host_birth);
        assert_eq!(birth(existing.host.child_pid), shell_birth);
    }
}
