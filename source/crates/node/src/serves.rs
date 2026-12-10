//! Every `khor serve` this user is running on this machine, whichever
//! store it serves (SHELL.md 第五轮 第 0 条).
//!
//! Everything else in khor asks about *one* store — `endpoint.json`,
//! `serve.pid`, the socket — and that is exactly how turing ran two
//! residents for five days without one row of `khor doctor` going
//! amber: a keeper from 9 月 17 日 serving `.khor-hosts/turing` (a
//! second identity for the same machine, left over from the `.profile`
//! line of 9 月 11 日, restarted by a stale `khor-serve-up` on every
//! login), and the resident the installer had just restarted serving
//! `$HOME`. The old one held port 5467; the new one's web face never
//! came up. Each store's own serve was healthy. Only the process table
//! knows about both.
//!
//! **One resident is a keeper and its child**, not two: `ps` shows both
//! as `khor serve` by design (the keeper module has why), and a doctor
//! that counted processes would cry wolf on every healthy machine. A
//! kept serve whose keeper is gone counts on its own — that is a
//! squatter, and exactly the kind of thing this is here to name.

use std::path::{Path, PathBuf};

/// One `khor serve` process, as read out of the process table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Carries [`crate::keeper::INNER_ENV`]: the kept serve, not the
    /// keeper.
    pub inner: bool,
    /// Its explicit console root or `KHOR_HOME`, when supplied.
    pub home: Option<PathBuf>,
}

/// One resident: the pid a person would stop (the keeper's, or the lone
/// serve's), and the store it is serving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resident {
    pub pid: u32,
    pub root: PathBuf,
}

/// Folds processes into residents. `default_root` is the store a serve
/// without `KHOR_HOME` works out for itself — the same rule for every
/// process of one user on one machine, so the reader's own answer is
/// theirs too.
///
/// Sorted by pid, so two runs print the same line.
pub fn residents(seen: &[Seen], default_root: &Path) -> Vec<Resident> {
    let keepers: std::collections::HashSet<u32> =
        seen.iter().filter(|s| !s.inner).map(|s| s.pid).collect();
    let mut out: Vec<Resident> = seen
        .iter()
        .filter(|s| !(s.inner && s.parent.is_some_and(|p| keepers.contains(&p))))
        .map(|s| Resident {
            pid: s.pid,
            root: s.home.clone().unwrap_or_else(|| default_root.to_path_buf()),
        })
        .collect();
    out.sort_by_key(|r| r.pid);
    out
}

/// The residents that are **this machine's own**: serving a store khor's
/// own rule could hand this user on this machine — the home itself, or a
/// side room `home/.khor-hosts/<name>` (`Node::store_under`). Only those
/// can be the turing shape: two identities for one machine.
///
/// **Everything else is left out on purpose**: a test's scratch store, a
/// smoke run's, a second instance somebody started with `KHOR_HOME` on
/// purpose. Counting those made the doctor amber on every machine where
/// anything else was running — measured the day this shipped: smoke's
/// own doctor row went red over two stray probe serves in a scratchpad
/// (SHELL.md 第五轮 第 0 条, sidebar-builder's report).
pub fn own(residents: Vec<Resident>, home: &Path) -> Vec<Resident> {
    let rooms = home.join(".khor-hosts");
    residents
        .into_iter()
        .filter(|r| r.root == home || r.root.parent() == Some(rooms.as_path()))
        .collect()
}

/// **The resident already serving `root`**, other than `me` — what a
/// second `khor serve` on the same store must stop at (round NET-10).
///
/// Two residents on one store are two endpoints on one key, which knock
/// each other off the relay, and two writers of one `serve.pid`: the
/// owner's fleet had a serve started by hand beside the kept one, its
/// pid written over the keeper's, and once it was stopped the file
/// named a dead process while the keeper ran on, so `khor quit` and the
/// app's hand-over both looked in the wrong place. The process table is
/// the truth here; the file is only where a stop looks first.
///
/// `me` is this process: a keeper that re-executes itself (off a network
/// disk, or onto a new generation) keeps its pid and has already reaped
/// its child, so it never finds itself.
pub fn beside(residents: &[Resident], root: &Path, me: u32) -> Option<u32> {
    residents
        .iter()
        .find(|r| r.pid != me && same_store(&r.root, root))
        .map(|r| r.pid)
}

fn same_store(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Competing supervisors serialize their choice and publish the winner
/// before leaving the local admission lock. The record stays valid when
/// a keeper re-executes with the same PID.
pub fn register_keeper(root: &Path) -> Result<Option<u32>, String> {
    use std::io::Write;

    crate::claim_store_stamp(root)?;
    let dot = root.join(".khor");
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    let _startup = crate::resident_owner::keeper_start(
        &root.canonicalize().map_err(|error| error.to_string())?,
    )?;
    let pid_file = dot.join("serve.pid");
    let recorded = std::fs::read_to_string(&pid_file)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok());
    let ready = crate::link::resident_pid_at(root);
    let me = std::process::id();
    // The local-image exec keeps the original PID and registration. With
    // no ready resident, neither record can identify a competing process.
    if recorded == Some(me) && ready.is_none() {
        return Ok(None);
    }
    if recorded.is_some() || ready.is_some() {
        let seen = here();
        let ready_parent = seen
            .iter()
            .find(|process| process.inner && Some(process.pid) == ready)
            .and_then(|process| process.parent);
        let visible = residents(&seen, &crate::Node::root_from_env_default());
        if let Some(other) = visible.iter().find(|other| {
            other.pid != me
                && [recorded, ready, ready_parent].contains(&Some(other.pid))
                && same_store(&other.root, root)
        }) {
            return Ok(Some(other.pid));
        }
    }
    let mut receipt = tempfile::NamedTempFile::new_in(&dot).map_err(|error| error.to_string())?;
    write!(receipt, "{me}").map_err(|error| error.to_string())?;
    receipt
        .persist(pid_file)
        .map_err(|error| error.to_string())?;
    Ok(None)
}

#[cfg(any(unix, test))]
#[derive(Debug, PartialEq, Eq)]
enum ServeHome<'a> {
    Environment,
    Console(&'a Path),
}

#[cfg(any(unix, test))]
fn serve_home(cmd: &[std::ffi::OsString]) -> Option<ServeHome<'_>> {
    let [program, verb, rest @ ..] = cmd else {
        return None;
    };
    let name = Path::new(program).file_name()?.to_str()?;
    match (verb.to_str()?, rest) {
        ("serve", _) if name.starts_with("khor") && !name.starts_with("khor-gui") => {
            Some(ServeHome::Environment)
        }
        ("_console", [root, command])
            if (name.starts_with("khor") || matches!(name, "bridge" | "bridge.exe"))
                && command == "serve"
                && Path::new(root).is_absolute() =>
        {
            Some(ServeHome::Console(Path::new(root)))
        }
        _ => None,
    }
}

/// Every `khor serve` of this user on this machine, right now.
///
/// **Only this user's**: another account's serve on a shared box is
/// theirs, and its environment is not ours to read anyway.
#[cfg(unix)]
pub fn here() -> Vec<Seen> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let mut sys = crate::top::process_system();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cmd(UpdateKind::Always)
            .with_environ(UpdateKind::Always)
            .with_user(UpdateKind::Always),
    );
    let me = unsafe { libc::getuid() };
    let inner_key = format!("{}=", crate::keeper::INNER_ENV);
    let mut out = Vec::new();
    for (pid, p) in sys.processes() {
        // A thread shows up as a process on Linux; its parent's row is
        // the one that counts.
        if p.thread_kind()
            .is_some_and(|k| k == sysinfo::ThreadKind::Userland)
        {
            continue;
        }
        if p.user_id().map(|u| **u) != Some(me) {
            continue;
        }
        let Some(source) = serve_home(p.cmd()) else {
            continue;
        };
        let mut inner = false;
        let mut home = None;
        for kv in p.environ() {
            let kv = kv.to_string_lossy();
            if kv.starts_with(&inner_key) {
                inner = true;
            } else if let Some(v) = kv.strip_prefix("KHOR_HOME=") {
                home = Some(PathBuf::from(v));
            }
        }
        out.push(Seen {
            pid: pid.as_u32(),
            parent: p.parent().map(|p| p.as_u32()),
            inner,
            home: match source {
                ServeHome::Environment => home,
                ServeHome::Console(root) => Some(root.to_owned()),
            },
        });
    }
    out
}

#[cfg(not(unix))]
pub fn here() -> Vec<Seen> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(pid: u32, parent: u32, inner: bool, home: Option<&str>) -> Seen {
        Seen {
            pid,
            parent: Some(parent),
            inner,
            home: home.map(PathBuf::from),
        }
    }

    /// turing, 2026-09-22, as `ps` and `/proc/<pid>/environ` read it:
    /// four processes, two residents.
    #[test]
    fn turing_reads_as_two_residents_not_four_processes() {
        let side = "/nfs/home/.khor-hosts/turing";
        let front = "/nfs/home";
        let ps = [
            seen(259652, 1, false, Some(side)),
            seen(2387480, 259652, true, Some(side)),
            seen(2387159, 1, false, Some(front)),
            seen(2387167, 2387159, true, Some(front)),
        ];
        assert_eq!(
            residents(&ps, Path::new("/unused")),
            vec![
                Resident {
                    pid: 259652,
                    root: side.into()
                },
                Resident {
                    pid: 2387159,
                    root: front.into()
                },
            ]
        );
    }

    /// A second serve on a store finds the first, whether it is the
    /// keeper or a lone serve; a serve on another store, or this very
    /// process re-executed, is not in the way.
    #[test]
    fn a_second_serve_on_one_store_finds_the_first() {
        let side = "/nfs/home/.khor-hosts/hinton";
        let ps = [
            seen(833241, 1, false, Some(side)),
            seen(833250, 833241, true, Some(side)),
            seen(900001, 1, false, Some("/nfs/home/.khor-hosts/lecun")),
        ];
        let rs = residents(&ps, Path::new("/unused"));
        assert_eq!(
            beside(&rs, Path::new(side), 999),
            Some(833241),
            "the keeper, not its child"
        );
        assert_eq!(
            beside(&rs, Path::new(side), 833241),
            None,
            "a keeper re-executed is itself"
        );
        assert_eq!(
            beside(&rs, Path::new("/nfs/home"), 999),
            None,
            "another store is not in the way"
        );
    }

    /// hinton the same morning: a keeper and its child, one resident —
    /// the shape every healthy machine has, and the one a count of
    /// processes would have called two.
    #[test]
    fn a_keeper_and_its_child_are_one_resident() {
        let ps = [
            seen(833241, 1, false, None),
            seen(1228765, 833241, true, None),
        ];
        assert_eq!(
            residents(&ps, Path::new("/home/x")),
            vec![Resident {
                pid: 833241,
                root: "/home/x".into()
            }]
        );
    }

    /// A kept serve whose keeper died is a resident of its own: nobody
    /// stands behind it, and it is holding a store.
    #[test]
    fn an_orphaned_inner_counts() {
        let ps = [seen(10, 1, true, Some("/s"))];
        assert_eq!(residents(&ps, Path::new("/d")).len(), 1);
    }

    /// turing's two count; a test's and a smoke run's stores beside them
    /// do not.
    #[test]
    fn only_the_stores_this_machine_could_own_count() {
        let home = Path::new("/nfs/home");
        let r = |pid, root: &str| Resident {
            pid,
            root: root.into(),
        };
        let kept = own(
            vec![
                r(1, "/nfs/home"),
                r(2, "/nfs/home/.khor-hosts/turing"),
                r(3, "/tmp/khor-two-a-123"),
                r(4, "/repo/target/gui-smoke/alpha"),
                r(5, "/nfs/home/.khor-hosts/turing/deeper"),
            ],
            home,
        );
        assert_eq!(kept.iter().map(|r| r.pid).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn serve_identity_follows_the_command_and_its_selected_store() {
        let c = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let explicit_root = if cfg!(windows) {
            r"C:\scratch"
        } else {
            "/scratch"
        };
        assert_eq!(
            serve_home(&c(&["/home/x/.local/bin/khor", "serve"])),
            Some(ServeHome::Environment)
        );
        assert_eq!(
            serve_home(&c(&[
                "/tmp/khor-shield-1110-28ed/khor-21aaba0-6ab16313-3b7cbf8",
                "serve"
            ])),
            Some(ServeHome::Environment)
        );
        assert_eq!(
            serve_home(&c(&["khor-gui", "_console", explicit_root, "serve"])),
            Some(ServeHome::Console(Path::new(explicit_root)))
        );
        assert_eq!(
            serve_home(&c(&["khor", "_console", "relative", "serve"])),
            None
        );
        assert_eq!(serve_home(&c(&["/usr/bin/khor", "devices"])), None);
        assert_eq!(
            serve_home(&c(&["/Applications/khor.app/khor-gui", "serve"])),
            None
        );
        assert_eq!(serve_home(&c(&["/usr/bin/vim", "serve"])), None);
    }
}
