//! `khor add` / `khor promote` against a scratch ssh world (lane join-a):
//! unprivileged sshds on loopback ports, scratch host keys and
//! authorized_keys, the client side through `KHOR_SSH_DIR`, and a
//! loopback mirror serving the binary under test. Never the user's
//! `~/.ssh`, Remote Login, the system sshd or any real machine.
//!
//! **The far side's HOME is forced**: sshd to localhost logs in as this
//! same user, so each sshd's `ForceCommand` wrapper exports a scratch
//! HOME (and refuses to run when it is anything else), and the test
//! asserts it over ssh before the first install step. Without that an
//! install would write the real `~/.local/bin/khor`.
//!
//! **The password road is tested on a key's passphrase.** An
//! unprivileged sshd checks a password against the real account, so a
//! generated test password cannot log in anywhere. ssh asks for a key's
//! passphrase through the same `SSH_ASKPASS` round trip it uses for a
//! password, so the `lock` host takes only a passphrase-protected key,
//! and khor answers its askpass from a scratch store (`KHOR_SECRET_DIR`)
//! — never the Keychain.
//!
//! **A key file of the person's choosing** (认证方式 密钥 选择密钥文件…)
//! is tested on `keyed`, which takes only keys the scratch config never
//! names: `other` (no passphrase) and the `lock` key — so the default
//! road is refused there and `--key` is what gets in.
//!
//! One test, run in order: the world is a few seconds to build and the
//! cases share it.
mod scratch;

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const SSHD: &str = "/usr/sbin/sshd";

/// A child killed by its own pid when the test ends.
struct Kept(Child);
impl Drop for Kept {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_serve(dir: &Path, name: &str, keeper: &mut Kept) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let started = Instant::now();
    let endpoint = dir.join(name).join(".khor/endpoint.json");
    loop {
        let exited = keeper.0.try_wait().unwrap();
        let file = fs::read(&endpoint)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        if exited.is_none()
            && let Some(file) = file
            && file["addrs"]
                .as_array()
                .is_some_and(|addrs| !addrs.is_empty())
            && let Some(port) = file["ipc_port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
            && let Some(cookie) = file["ipc_cookie"].as_str()
        {
            let reply = runtime.block_on(async {
                tokio::time::timeout(
                    Duration::from_millis(300),
                    khor_node::ipc::call(port, cookie, khor_node::ipc::Op::Hops),
                )
                .await
            });
            if matches!(reply, Ok(Ok(khor_node::ipc::Reply::Hops { .. }))) {
                eprintln!("[SSH-READY] {name}: {}ms", started.elapsed().as_millis());
                return;
            }
        }
        if exited.is_some() || started.elapsed() >= Duration::from_secs(20) {
            panic!(
                "{name} did not become ready ({exited:?}): {}",
                fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct World {
    dir: PathBuf,
    kept: Vec<Kept>,
    relay: Option<scratch::Reaped>,
    ports: Vec<(&'static str, u16)>,
    /// The `lock` key's passphrase: generated, never printed.
    phrase: String,
}

impl World {
    fn port(&self, host: &str) -> u16 {
        self.ports.iter().find(|(h, _)| *h == host).unwrap().1
    }

    fn retain_owner_diagnostics(&self) {
        let Some(output) = std::env::var_os("KHOR_TEST_SSH_OWNER_EVIDENCE") else {
            return;
        };
        let output = PathBuf::from(output);
        if fs::create_dir_all(&output).is_err() {
            return;
        }
        for name in ["origin.log", "sponsor.log"] {
            let Ok(mut file) = fs::File::open(self.dir.join(name)) else {
                continue;
            };
            let Ok(metadata) = file.metadata() else {
                continue;
            };
            const LIMIT: u64 = 4 * 1024 * 1024;
            if file
                .seek(SeekFrom::Start(metadata.len().saturating_sub(LIMIT)))
                .is_err()
            {
                continue;
            }
            let mut bytes = Vec::new();
            if file.take(LIMIT).read_to_end(&mut bytes).is_err() {
                continue;
            }
            // Retain only existing numeric process-owner observations. Never
            // archive the scratch HOME, SSH keys, password, argv or full logs.
            let public = String::from_utf8_lossy(&bytes)
                .lines()
                .filter(|line| {
                    [
                        "SSH_OWNER_TERMINATE_ERROR pid=",
                        "SSH_OWNER_EXITED_GROUP pid=",
                        "SSH_OWNER_EXIT_QUERY_ERROR pid=",
                        "SSH_OWNER_EXIT_EVIDENCE_DEADLINE pid=",
                    ]
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
                })
                .map(|line| format!("{line}\n"))
                .collect::<String>();
            let count = public.lines().count();
            if fs::write(output.join(format!("{name}.owner.log")), public).is_ok() {
                eprintln!(
                    "[SSH-OWNER-EVIDENCE] source={name} lines={count} tail_truncated={}",
                    metadata.len() > LIMIT
                );
            }
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.retain_owner_diagnostics();
        // Every far khor this test started, by the pid it wrote.
        for host in HOSTS {
            stop_far(&self.dir, host.0);
        }
        self.kept.clear();
        drop(self.relay.take());
        if std::env::var_os("KHOR_TEST_KEEP").is_none() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

/// (alias, takes our key, fails detached launch): `target` is an ordinary host,
/// `jump` a jump, `pw` takes only a password, `fragile` cannot keep a
/// resident (its `setsid` fails, so install.sh reports the serve dead
/// and the add falls back), `lock` takes only the
/// passphrase-protected key (the module head), `keyed` only `other` and
/// the `lock` key, neither of them in the scratch config.
const HOSTS: &[(&str, bool, bool)] = &[
    ("target", true, false),
    ("jump", true, false),
    ("pw", false, false),
    ("fragile", true, true),
    ("lock", true, false),
    ("keyed", true, false),
];

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn far_home(dir: &Path, host: &str) -> PathBuf {
    dir.join(host).join("home")
}

/// Ordinary membership must not depend on a public relay being reachable.
/// Local clients use this world's relay. Far commands receive it through
/// their environment so `--no-install` can leave the far home empty.
fn configure_home(dir: &Path, home: &Path) {
    assert!(home.starts_with(dir), "only a scratch home is configured");
    let settings = fs::read(dir.join("relay-settings.json")).unwrap();
    let store = home.join(".khor");
    fs::create_dir_all(&store).unwrap();
    let file = store.join("relays.json");
    if fs::read(&file).ok().as_deref() != Some(settings.as_slice()) {
        fs::write(file, settings).unwrap();
    }
}

fn stop_far(dir: &Path, host: &str) {
    let pid = far_home(dir, host).join(".khor").join("serve.pid");
    if let Ok(p) = fs::read_to_string(pid) {
        let p = p.trim();
        if !p.is_empty() {
            let _ = Command::new("kill").arg(p).stderr(Stdio::null()).status();
            std::thread::sleep(Duration::from_millis(500));
            let _ = Command::new("kill")
                .args(["-9", p])
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn reset_far(dir: &Path, host: &str) {
    stop_far(dir, host);
    let home = far_home(dir, host);
    assert!(home.starts_with(dir), "only a scratch home is emptied");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
}

fn sh(cmd: &mut Command) {
    let st = cmd.status().unwrap();
    assert!(st.success(), "{cmd:?}");
}

/// The same signed release and original archive used by both download paths.
fn mirror(file: PathBuf) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let directory = file.parent().unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("khor-release.json")).unwrap()).unwrap();
    let tag = manifest["identity"]["tag"].as_str().unwrap();
    let want = file.file_name().unwrap().to_string_lossy().into_owned();
    let mut routes = std::collections::BTreeMap::new();
    for name in [
        want.clone(),
        format!("{want}.sha256"),
        "khor-release.json".into(),
        "khor-release.json.sig".into(),
    ] {
        routes.insert(
            format!("/releases/{tag}/{name}"),
            fs::read(directory.join(name)).unwrap(),
        );
    }
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = req
                .split_whitespace()
                .nth(1)
                .and_then(|path| routes.get(path));
            if let Some(body) = body {
                let _ = write!(
                    s,
                    "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            } else {
                let _ = s.write_all(b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            }
        }
    });
    port
}

fn build() -> Option<World> {
    if !Path::new(SSHD).exists() || !cfg!(target_os = "macos") && !cfg!(target_os = "linux") {
        return None;
    }
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("add-ssh-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let client = dir.join("client");
    fs::create_dir_all(&client).unwrap();
    let mut b = [0u8; 16];
    fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut b)
        .unwrap();
    let phrase: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let mut w = World {
        dir: dir.clone(),
        kept: vec![],
        relay: None,
        ports: vec![],
        phrase,
    };
    let relay_home = dir.join("relay");
    fs::create_dir_all(&relay_home).unwrap();
    let (relay, url) = scratch::local_relay(&relay_home);
    w.relay = Some(relay);
    fs::write(
        dir.join("relay-settings.json"),
        serde_json::to_vec(&serde_json::json!({
            "relays": [{ "url": url.clone() }], "only_mine": true
        }))
        .unwrap(),
    )
    .unwrap();
    sh(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "add-ssh", "-f"])
        .arg(client.join("id")));
    sh(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-C", "add-ssh-lock", "-N"])
        .arg(&w.phrase)
        .arg("-f")
        .arg(client.join("lock")));
    sh(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "add-ssh-other", "-f"])
        .arg(client.join("other")));
    let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
    let mut config = String::new();
    let mut known = String::new();
    for &(host, takes_key, fragile) in HOSTS {
        let d = dir.join(host);
        let fake = d.join("fakebin");
        fs::create_dir_all(&fake).unwrap();
        fs::create_dir_all(d.join("home")).unwrap();
        sh(Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", host, "-f"])
            .arg(d.join("hostkey")));
        let keys = d.join("authorized_keys");
        let takes: &[&str] = match host {
            "lock" => &["lock.pub"],
            "keyed" => &["other.pub", "lock.pub"],
            _ if takes_key => &["id.pub"],
            _ => &[],
        };
        let takes: Vec<u8> = takes
            .iter()
            .flat_map(|k| fs::read(client.join(k)).unwrap())
            .collect();
        fs::write(&keys, takes).unwrap();
        // No keeper on the far side reaches the real launchd or systemd.
        let mut fakes = vec![
            ("launchctl", "exit 1".to_owned()),
            ("systemctl", "exit 1".into()),
            ("loginctl", "exit 1".into()),
            (
                "curl",
                "[ ! -f \"$HOME/no-download\" ] || exit 7\nexec /usr/bin/curl \"$@\"".into(),
            ),
        ];
        if fragile {
            fakes.push(("setsid", "exit 71".into()));
        }
        for (name, body) in fakes {
            let p = fake.join(name);
            fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            sh(Command::new("chmod").arg("+x").arg(&p));
        }
        let home = d.join("home");
        let wrap = d.join("wrap.sh");
        let w_dir = dir.display();
        fs::write(
            &wrap,
            format!(
                "#!/bin/sh\nexport HOME='{h}' KHOR_HOME='{h}' KHOR_NO_MDNS=1 KHOR_WEB_PORT=0 KHOR_NAME='{host}-box' KHOR_RELAY='{relay}' TMUX_TMPDIR='{d}/tmux' KHOR_TMUX_SOCKET=khor-add-{host} LC_ALL=C\n\
                 export PATH='{f}':\"$PATH\"\n\
                 case \"$HOME\" in '{w_dir}'/*) ;; *) echo 'scratch HOME not set' >&2; exit 97 ;; esac\n\
                 mkdir -p \"$TMUX_TMPDIR\"; cd \"$HOME\" || exit 97\n\
                 if [ -n \"${{SSH_ORIGINAL_COMMAND:-}}\" ]; then exec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"; else exec /bin/sh; fi\n",
                h = home.display(),
                d = d.display(),
                f = fake.display(),
                relay = url,
            ),
        )
        .unwrap();
        sh(Command::new("chmod").arg("+x").arg(&wrap));
        let port = free_port();
        fs::write(
            d.join("sshd_config"),
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hostkey\nPidFile {d}/sshd.pid\nAuthorizedKeysFile {keys}\n\
                 StrictModes no\nUsePAM no\nPasswordAuthentication {pw}\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\n\
                 AllowTcpForwarding yes\nForceCommand {wrap}\n",
                d = d.display(),
                keys = keys.display(),
                pw = if takes_key { "no" } else { "yes" },
                wrap = wrap.display(),
            ),
        )
        .unwrap();
        w.kept.push(Kept(
            Command::new(SSHD)
                .arg("-D")
                .arg("-f")
                .arg(d.join("sshd_config"))
                .arg("-E")
                .arg(d.join("sshd.log"))
                .spawn()
                .unwrap(),
        ));
        config.push_str(&format!(
            "Host {host}\n  HostName 127.0.0.1\n  Port {port}\n  HostKeyAlias {host}\n"
        ));
        if host == "lock" {
            config.push_str(&format!(
                "  IdentityFile {}\n",
                client.join("lock").display()
            ));
        }
        let pubkey = fs::read_to_string(d.join("hostkey.pub")).unwrap();
        let pubkey: Vec<&str> = pubkey.split_whitespace().take(2).collect();
        known.push_str(&format!("{host} {}\n", pubkey.join(" ")));
        // `target` by address and port too, the way ssh keys a port
        // that is not 22.
        if host == "target" {
            known.push_str(&format!("[127.0.0.1]:{port} {}\n", pubkey.join(" ")));
        }
        w.ports.push((host, port));
    }
    // A host nothing listens for.
    config.push_str(&format!(
        "Host dead\n  HostName 127.0.0.1\n  Port {}\n  HostKeyAlias dead\n",
        free_port()
    ));
    config.push_str(&format!(
        "Host *\n  User {}\n  IdentityFile {}\n  IdentitiesOnly yes\n  UserKnownHostsFile {}\n  StrictHostKeyChecking yes\n",
        user.trim(),
        client.join("id").display(),
        client.join("known_hosts").display(),
    ));
    fs::write(client.join("config"), config).unwrap();
    fs::write(client.join("known_hosts"), known).unwrap();
    std::thread::sleep(Duration::from_millis(800));
    Some(w)
}

/// `khor` as the scratch sponsor.
fn khor(w: &World, mirror: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_khor"))
        .args(args)
        .envs(sponsor_env(w, mirror))
        .env_remove("KHOR_SESSION")
        .output()
        .unwrap()
}

fn sponsor_env(w: &World, mirror: &str) -> Vec<(String, String)> {
    node_env(w, mirror, "sponsor")
}

/// A scratch khor node's environment: its own home, name and tmux
/// socket, the scratch ssh world, mirror and secret store.
fn node_env(w: &World, mirror: &str, who: &str) -> Vec<(String, String)> {
    let d = &w.dir;
    configure_home(d, &d.join(who));
    [
        ("KHOR_HOME", d.join(who).display().to_string()),
        ("KHOR_NAME", who.to_owned()),
        ("KHOR_NO_MDNS", "1".into()),
        ("KHOR_WEB_PORT", "0".into()),
        (
            "TMUX_TMPDIR",
            d.join(format!("{who}-tmux")).display().to_string(),
        ),
        ("KHOR_TMUX_SOCKET", format!("khor-add-{who}")),
        ("KHOR_SSH_DIR", d.join("client").display().to_string()),
        ("KHOR_SECRET_DIR", d.join("secrets").display().to_string()),
        ("KHOR_MIRROR", mirror.into()),
        ("LC_ALL", "C".into()),
        ("no_proxy", "*".into()),
        ("NO_PROXY", "*".into()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// `khor` with `input` on its standard input.
fn khor_in(w: &World, mirror: &str, args: &[&str], input: &str) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_khor"))
        .args(args)
        .envs(sponsor_env(w, mirror))
        .env_remove("KHOR_SESSION")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    c.wait_with_output().unwrap()
}

/// How many passwords the scratch store holds.
fn kept(w: &World) -> usize {
    fs::read_dir(w.dir.join("secrets"))
        .map(|d| d.count())
        .unwrap_or(0)
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// What the sponsor's table says, one `(name, road)` per row.
fn rows(w: &World, mirror: &str) -> BTreeSet<(String, String)> {
    let out = khor(w, mirror, &["devices"]);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some((f.next()?.to_owned(), f.nth(1)?.to_owned()))
        })
        .collect()
}

/// Everything under a scratch home, as relative paths.
fn tree(home: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![home.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            out.insert(p.strip_prefix(home).unwrap().display().to_string());
            if p.is_dir() && !p.is_symlink() {
                stack.push(p);
            }
        }
    }
    out
}

#[test]
#[ignore = "requires a temporary signing root; run scripts/check-ssh-install.py"]
fn add_over_ssh_in_a_scratch_world() {
    let Some(w) = build() else {
        eprintln!("no {SSHD}: skipped");
        return;
    };
    let dir = w.dir.clone();
    // The driver built this CLI with a temporary root and signed this exact package.
    let asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "khor-macos-arm64",
        ("macos", _) => "khor-macos-x86_64",
        ("linux", "aarch64") => "khor-linux-aarch64",
        _ => "khor-linux-x86_64",
    };
    let gz = dir.join(format!("{asset}.gz"));
    let package = PathBuf::from(
        std::env::var_os("KHOR_TEST_SSH_RELEASE_DIR").expect("signed SSH fixture directory"),
    );
    for name in [
        format!("{asset}.gz"),
        format!("{asset}.gz.sha256"),
        "khor-release.json".into(),
        "khor-release.json.sig".into(),
    ] {
        fs::copy(package.join(&name), dir.join(name)).unwrap();
    }
    let m = format!("http://127.0.0.1:{}", mirror(gz));

    // **The far HOME is scratch, through the jump too, or nothing runs.**
    for (via, host) in [
        (None, "target"),
        (Some("jump"), "target"),
        (None, "fragile"),
    ] {
        let mut c = Command::new("ssh");
        c.args(["-F"])
            .arg(dir.join("client").join("config"))
            .args(["-o", "BatchMode=yes"]);
        if let Some(j) = via {
            c.args(["-J", j]);
        }
        let home = c.arg(host).arg("echo $HOME").output().unwrap();
        let home = String::from_utf8_lossy(&home.stdout).trim().to_owned();
        assert_eq!(
            Path::new(&home),
            far_home(&dir, host),
            "the far HOME must be the scratch one; refusing to install"
        );
    }
    // …and `lock`'s, through a test askpass that knows the passphrase.
    let ask = dir.join("ask.sh");
    fs::write(&ask, format!("#!/bin/sh\necho '{}'\n", w.phrase)).unwrap();
    sh(Command::new("chmod").arg("700").arg(&ask));
    let home = Command::new("ssh")
        .arg("-F")
        .arg(dir.join("client").join("config"))
        .args(["-o", "BatchMode=no", "lock", "echo $HOME"])
        .env("SSH_ASKPASS", &ask)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let home = String::from_utf8_lossy(&home.stdout).trim().to_owned();
    assert_eq!(
        Path::new(&home),
        far_home(&dir, "lock"),
        "the far HOME must be the scratch one; refusing to install"
    );
    fs::remove_file(&ask).unwrap();

    // The sponsor: a resident on a scratch home.
    fs::create_dir_all(dir.join("sponsor")).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_khor"));
    serve
        .arg("serve")
        .envs(sponsor_env(&w, &m))
        .env_remove("KHOR_SESSION")
        .stdout(Stdio::null())
        .stderr(fs::File::create(dir.join("sponsor.log")).unwrap());
    let mut sponsor = Kept(serve.spawn().unwrap());
    wait_for_serve(&dir, "sponsor", &mut sponsor);

    // 1. A member, through a jump: fetched from the mirror over there.
    let out = khor(&w, &m, &["add", "target", "box1", "--via", "jump"]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(
        said.contains("downloaded by the target host") && said.contains("Added box1"),
        "{said}"
    );
    assert!(far_home(&dir, "target").join(".local/bin/khor").exists());
    assert!(
        rows(&w, &m)
            .iter()
            .any(|(n, road)| n == "box1" && !road.contains("sponsor")),
        "{:?}",
        rows(&w, &m)
    );

    // 2. A satellite through the jump, then 转正: one row by that name,
    //    a member now.
    let _ = khor(&w, &m, &["forget", "box1"]);
    reset_far(&dir, "target");
    let out = khor(
        &w,
        &m,
        &["add", "target", "box2", "--via", "jump", "--no-install"],
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        tree(&far_home(&dir, "target")).is_empty(),
        "a satellite is left nothing"
    );
    assert!(
        rows(&w, &m)
            .iter()
            .any(|(n, road)| n == "box2" && road.contains("sponsor"))
    );
    let out = khor(&w, &m, &["promote", "box2"]);
    assert!(out.status.success(), "{}", text(&out));
    let named: Vec<_> = rows(&w, &m)
        .into_iter()
        .filter(|(n, _)| n == "box2")
        .collect();
    assert_eq!(named.len(), 1, "the satellite row went: {named:?}");
    assert!(
        !named[0].1.contains("sponsor"),
        "box2 speaks for itself now: {named:?}"
    );

    // 3. Only the remote download fails; the client fetches the same release.
    let _ = khor(&w, &m, &["forget", "box2"]);
    reset_far(&dir, "target");
    fs::write(far_home(&dir, "target").join("no-download"), "").unwrap();
    let out = khor(&w, &m, &["add", "target", "box3"]);
    let said = text(&out);
    assert!(
        out.status.success()
            && said.contains("uploaded from this machine")
            && said.contains("Added box3"),
        "{said}"
    );

    // 4. A failed start can use SSH without deleting a potentially shared
    //    installation or destroying the remote node's persistent identity.
    let archive = far_home(&dir, "fragile").join("keep-me");
    fs::write(&archive, "user content").unwrap();
    let out = khor(&w, &m, &["add", "fragile", "box4"]);
    let said = text(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("connected over SSH instead"), "{said}");
    assert_eq!(fs::read_to_string(archive).unwrap(), "user content");
    assert!(
        far_home(&dir, "fragile").join(".local/bin/khor").is_file(),
        "the installed launcher must remain available after a failed start: {said}"
    );
    let retained = Command::new("ssh")
        .arg("-F")
        .arg(dir.join("client/config"))
        .args([
            "-o",
            "BatchMode=yes",
            "fragile",
            "\"$HOME/.local/bin/khor\" _release_info",
        ])
        .output()
        .unwrap();
    assert!(
        retained.status.success(),
        "retained installation: {retained:?}"
    );
    let actual: serde_json::Value = serde_json::from_slice(&retained.stdout).unwrap();
    let signed: serde_json::Value =
        serde_json::from_slice(&fs::read(package.join("khor-release.json")).unwrap()).unwrap();
    assert_eq!(actual["build"]["release"], signed["identity"]);
    assert!(
        rows(&w, &m)
            .iter()
            .any(|(n, road)| n == "box4" && road.contains("sponsor"))
    );

    // 5. The key is refused: said so, with the command that fixes it.
    let out = khor(&w, &m, &["add", "pw"]);
    let said = text(&out);
    assert!(
        !out.status.success()
            && said.contains("did not accept this machine's key")
            && said.contains("ssh-copy-id pw"),
        "{said}"
    );
    let out = khor(&w, &m, &["add", "pw", "--via", "jump"]);
    assert!(
        text(&out).contains("ssh-copy-id -o ProxyJump=jump pw"),
        "{}",
        text(&out)
    );

    // 6. The broken segment, named.
    let out = khor(&w, &m, &["add", "target", "--via", "dead"]);
    assert!(
        text(&out).contains("This machine can't connect to the jump host dead"),
        "{}",
        text(&out)
    );
    let out = khor(&w, &m, &["add", "dead", "--via", "jump"]);
    assert!(
        text(&out).contains(
            "The jump host jump can't connect to the target host dead: channel 0: open failed"
        ),
        "{}",
        text(&out)
    );
    let out = khor(&w, &m, &["add", "target", "--via", "pw"]);
    assert!(
        text(&out).contains("This machine can't connect to the jump host pw"),
        "a jump that refuses the key: {}",
        text(&out)
    );

    // 7. A port: the address and port alone, no ssh config entry; the
    //    id comes from known_hosts' `[127.0.0.1]:port` line.
    let _ = khor(&w, &m, &["forget", "box3"]);
    reset_far(&dir, "target");
    let port = w.port("target").to_string();
    let out = khor(
        &w,
        &m,
        &["add", "127.0.0.1", "box7", "--port", &port, "--no-install"],
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        rows(&w, &m)
            .iter()
            .any(|(n, road)| n == "box7" && road.contains("sponsor"))
    );
    let _ = khor(&w, &m, &["forget", "box7"]);

    // 8. The password road. Keys alone are refused…
    let out = khor(&w, &m, &["add", "lock"]);
    assert!(
        text(&out).contains("did not accept this machine's key"),
        "{}",
        text(&out)
    );
    // …a wrong password is said to be wrong, and is not kept…
    let out = khor_in(
        &w,
        &m,
        &["add", "lock", "box8", "--password", "--no-install"],
        "not-it\n",
    );
    assert!(
        !out.status.success() && text(&out).contains("did not accept the saved password"),
        "{}",
        text(&out)
    );
    assert_eq!(kept(&w), 0, "a password that failed is not kept");
    // …the right one makes a satellite, kept while the row is…
    let out = khor_in(
        &w,
        &m,
        &["add", "lock", "box8", "--password", "--no-install"],
        &format!("{}\n", w.phrase),
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        rows(&w, &m)
            .iter()
            .any(|(n, road)| n == "box8" && road.contains("sponsor"))
    );
    assert_eq!(kept(&w), 1, "a satellite's password is kept");
    assert!(
        !text(&out).contains(&w.phrase),
        "the password is never printed"
    );
    let out = khor(&w, &m, &["forget", "box8"]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(kept(&w), 0, "forgetting the machine forgets its password");
    // …and a member installed over it, which no longer needs it.
    reset_far(&dir, "lock");
    let out = khor_in(
        &w,
        &m,
        &["add", "lock", "box9", "--password"],
        &format!("{}\n", w.phrase),
    );
    let said = text(&out);
    assert!(
        out.status.success() && said.contains("Added box9"),
        "{said}"
    );
    assert_eq!(
        kept(&w),
        0,
        "a member's password is dropped once it is in: {}",
        said.replace(&w.phrase, "<password>")
    );
    // Every far host is this one machine, and a far serve runs without
    // KHOR_HOME, so the next far khor would take box9's serve for one on
    // its own store (`serves::beside`): one far resident at a time.
    reset_far(&dir, "lock");

    // 11. A key file: the default road is refused at `keyed`…
    let client = dir.join("client");
    let other = client.join("other").display().to_string();
    let lock = client.join("lock").display().to_string();
    let out = khor(&w, &m, &["add", "keyed", "--no-install"]);
    assert!(
        text(&out).contains("did not accept this machine's key"),
        "{}",
        text(&out)
    );
    // …`--key` gets in, and only its path is on the row…
    let out = khor(
        &w,
        &m,
        &["add", "keyed", "box11", "--key", &other, "--no-install"],
    );
    assert!(out.status.success(), "{}", text(&out));
    // The row kept the road: a later look at the satellite rides it.
    fs::write(far_home(&dir, "keyed").join("marker"), "x").unwrap();
    let out = khor(&w, &m, &["ls", "box11"]);
    assert!(
        out.status.success() && text(&out).contains("marker"),
        "ls over the kept key: {}",
        text(&out)
    );
    assert_eq!(kept(&w), 0, "a key without a passphrase keeps nothing");
    let _ = khor(&w, &m, &["forget", "box11"]);
    // …a locked key with no passphrase given is said to be locked…
    let out = khor(
        &w,
        &m,
        &["add", "keyed", "box12", "--key", &lock, "--no-install"],
    );
    assert!(
        !out.status.success() && text(&out).contains("has a passphrase"),
        "{}",
        text(&out)
    );
    // …a wrong passphrase is not kept…
    let out = khor_in(
        &w,
        &m,
        &[
            "add",
            "keyed",
            "box12",
            "--key",
            &lock,
            "--passphrase",
            "--no-install",
        ],
        "not-it\n",
    );
    assert!(
        !out.status.success() && text(&out).contains("or the saved passphrase is wrong"),
        "{}",
        text(&out)
    );
    assert_eq!(kept(&w), 0, "a passphrase that failed is not kept");
    // …the right one is kept while the row is, and goes with it.
    let out = khor_in(
        &w,
        &m,
        &[
            "add",
            "keyed",
            "box12",
            "--key",
            &lock,
            "--passphrase",
            "--no-install",
        ],
        &format!("{}\n", w.phrase),
    );
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        !text(&out).contains(&w.phrase),
        "the passphrase is never printed"
    );
    assert_eq!(kept(&w), 1, "a satellite's passphrase is kept");
    let out = khor(&w, &m, &["ls", "box12"]);
    assert!(
        out.status.success() && text(&out).contains("marker"),
        "ls over the kept passphrase: {}",
        text(&out)
    );
    let ledger = fs::read_to_string(dir.join("sponsor").join("ssh-secrets")).unwrap_or_default();
    assert!(
        ledger.contains("keyed") && !ledger.contains(&w.phrase),
        "the ledger names it, never the secret"
    );
    let out = khor(&w, &m, &["forget", "box12"]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(kept(&w), 0, "forgetting the machine forgets its passphrase");
    assert!(
        !fs::read_to_string(dir.join("sponsor").join("ssh-secrets"))
            .unwrap_or_default()
            .contains("keyed")
    );

    // 9. From another khor machine: `origin`, paired with the sponsor,
    //    runs the add over its own ssh road and is the sponsor; this
    //    machine watches its steps.
    fs::create_dir_all(dir.join("origin")).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_khor"));
    serve
        .arg("serve")
        .envs(node_env(&w, &m, "origin"))
        .env_remove("KHOR_SESSION")
        .stdout(Stdio::null())
        .stderr(fs::File::create(dir.join("origin.log")).unwrap());
    let mut origin = Kept(serve.spawn().unwrap());
    wait_for_serve(&dir, "origin", &mut origin);
    let ticket = khor(&w, &m, &["invite"]);
    assert!(
        ticket.status.success(),
        "invite: {}",
        String::from_utf8_lossy(&ticket.stderr)
    );
    let ticket = String::from_utf8_lossy(&ticket.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .to_owned();
    let paired = Command::new(env!("CARGO_BIN_EXE_khor"))
        .args(["pair", "-"])
        .envs(node_env(&w, &m, "origin"))
        .env_remove("KHOR_SESSION")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin
                .take()
                .unwrap()
                .write_all(format!("{ticket}\n").as_bytes())?;
            c.wait_with_output()
        })
        .unwrap();
    drop(ticket);
    assert!(
        paired.status.success(),
        "origin pairs: {}",
        String::from_utf8_lossy(&paired.stderr)
    );
    let out = khor_in(
        &w,
        &m,
        &["add", "lock", "-m", "origin", "--password"],
        "x\n",
    );
    assert!(
        !out.status.success() && text(&out).contains("key login only"),
        "{}",
        text(&out)
    );
    let out = khor_in(
        &w,
        &m,
        &[
            "add",
            "keyed",
            "-m",
            "origin",
            "--key",
            &lock,
            "--passphrase",
        ],
        "x\n",
    );
    assert!(
        !out.status.success() && text(&out).contains("can't use a key with a passphrase"),
        "{}",
        text(&out)
    );
    // A key file's path rides the wire and is a path on `origin`.
    let out = khor(
        &w,
        &m,
        &[
            "add",
            "keyed",
            "box13",
            "-m",
            "origin",
            "--key",
            &other,
            "--no-install",
        ],
    );
    assert!(out.status.success(), "{}", text(&out));
    reset_far(&dir, "target");
    eprintln!("[SSH-CASE] origin-via-jump: starting final add");
    let out = khor(
        &w,
        &m,
        &["add", "target", "box10", "--via", "jump", "-m", "origin"],
    );
    let said = text(&out);
    assert!(
        out.status.success() && said.contains("Added box10"),
        "{said}"
    );
    assert!(
        said.contains("Install khor") && said.contains("Pair"),
        "the steps came back: {said}"
    );
    assert!(far_home(&dir, "target").join(".local/bin/khor").exists());
}
