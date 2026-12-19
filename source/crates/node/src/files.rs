//! The files landing's serving half: what one paired machine shows
//! another of its disk. Listing only — the payload path is the
//! transfer kind's, and what 待批 guards there is bytes, not looking
//! (docs/NET.md 入网即全信).
//!
//! # The path contract
//!
//! Empty means the user's home directory — the browse has to start
//! somewhere, and home is where the things a person goes looking for
//! live. Anything else must be absolute: a relative path would be
//! relative to wherever the serve process happened to start, an answer
//! about a directory nobody named.
//!
//! # What a row says
//!
//! `metadata()` follows symlinks on purpose: browsing wants "can I
//! step in", not "how is it wired". A link whose target is gone still
//! gets a row (size 0, not a directory) — dropping it would make a
//! visible name unexplainable. Entries the walk cannot stat at all
//! keep the same shape for the same reason.

use khor_catalog::msg;

use crate::proto::DirEntry;

/// Cap per answer. A directory bigger than this answers its first cap
/// in order plus `truncated: true` — the no-silent-caps rule; the cap
/// itself exists because one answer is one frame.
pub const MOST_ENTRIES: usize = 4096;

/// The listing behind [`crate::proto::Request::Ls`]. Ordered here —
/// dot-named entries sink below everything, each half directories
/// first, each quarter by case-folded name — so every face paints the
/// same order and none re-sorts.
///
/// Dotfiles sink because a home directory leads with dozens of them
/// (`.cache/`, `.config/`…) and the things a person came to browse
/// start a screen down. Sunk, not hidden: no "show hidden" toggle —
/// a default that shows everything beats a setting (docs/UX.md 设置),
/// and hiding would make a real file unpinnable.
pub fn list_dir(path: &str) -> Result<(std::path::PathBuf, Vec<DirEntry>, bool), String> {
    // Older clients appended POSIX separators to canonical Windows paths.
    // Verbatim paths disable Win32 slash conversion; repair that spelling at
    // the serving boundary as well as preserving separators in new clients.
    #[cfg(windows)]
    let normalized = path.replace('/', "\\");
    #[cfg(windows)]
    let path = normalized.as_str();
    let dir = if path.is_empty() {
        std::env::home_dir().ok_or(msg::no_home_dir())?
    } else if std::path::Path::new(path).is_absolute() {
        std::path::PathBuf::from(path)
    } else {
        return Err(msg::path_not_absolute(path));
    };
    // **The path handed back is the physical one.** A session records
    // where it ran as `current_dir()`, which has every symlink resolved;
    // a workspace declared through a link (`target/` on this machine
    // points at another disk) would never share a prefix with the
    // sessions inside it, and its column stayed empty forever (found by
    // smoke 批⑥, 2026-09-15). Only the machine holding the directory
    // can resolve its links, and this is where every far read of a
    // directory lands, so this is where the spelling is settled.
    let dir = dir
        .canonicalize()
        .map_err(|e| msg::cant_list_dir(dir.display(), e))?;
    let rd = std::fs::read_dir(&dir).map_err(|e| msg::cant_list_dir(dir.display(), e))?;
    let mut entries: Vec<DirEntry> = Vec::new();
    for e in rd.flatten() {
        let Some(name) = e.file_name().to_str().map(String::from) else {
            // A name that is not UTF-8 cannot ride the frame as itself;
            // a lossy copy would name a file that does not exist.
            continue;
        };
        let meta = std::fs::metadata(e.path());
        let (dir, size, at_ms) = match meta {
            Ok(m) => (
                m.is_dir(),
                if m.is_dir() { 0 } else { m.len() },
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            ),
            Err(_) => (false, 0, 0),
        };
        entries.push(DirEntry {
            name,
            dir,
            size,
            at_ms,
            from: None,
            received_ms: None,
        });
    }
    entries.sort_by(|a, b| {
        a.name
            .starts_with('.')
            .cmp(&b.name.starts_with('.'))
            .then_with(|| b.dir.cmp(&a.dir))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let truncated = entries.len() > MOST_ENTRIES;
    entries.truncate(MOST_ENTRIES);
    Ok((dir, entries, truncated))
}

/// One slice of a file by absolute path, plus the change contract
/// (`proto::Response::PathSlice`): total size and mtime ride out so the
/// puller can notice the file moving under it — no digest guards this
/// path, so "did it change" is the whole of the integrity story.
pub fn read_slice(path: &str, offset: u64) -> Result<(u64, u64, Vec<u8>), String> {
    use std::io::{Read, Seek, SeekFrom};
    if !std::path::Path::new(path).is_absolute() {
        return Err(msg::path_not_absolute(path));
    }
    let meta = std::fs::metadata(path).map_err(|e| msg::cant_list_dir(path, e))?;
    if meta.is_dir() {
        return Err(msg::not_a_file_path(path));
    }
    let total = meta.len();
    if offset > total {
        return Err(msg::offset_out_of_range(offset, total));
    }
    let at_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut f = std::fs::File::open(path).map_err(|e| msg::cant_list_dir(path, e))?;
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let want = (total - offset).min(crate::proto::SLICE) as usize;
    let mut buf = vec![0u8; want];
    f.read_exact(&mut buf).map_err(msg::cant_read_slice)?;
    Ok((total, at_ms, buf))
}

/// **What a file is now, without its bytes** (round NET-4): its size,
/// its mtime, and — when it fits one slice, which is when a view holds
/// it whole and can save it — the [`digest`] of its bytes. What a face
/// asks on coming back to a window with a file open, instead of the file
/// itself: the same answer as last time means the screen is current.
/// The same refusals as [`read_slice`].
pub fn stat(path: &str) -> Result<(u64, u64, String), String> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(msg::path_not_absolute(path));
    }
    let meta = std::fs::metadata(path).map_err(|e| msg::cant_list_dir(path, e))?;
    if meta.is_dir() {
        return Err(msg::not_a_file_path(path));
    }
    let total = meta.len();
    let at_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let digest = if total <= crate::proto::SLICE {
        let (_, _, bytes) = read_slice(path, 0)?;
        digest(&bytes)
    } else {
        String::new()
    };
    Ok((total, at_ms, digest))
}

/// What a file's bytes hash to, hex. **blake3 and not the mtime**, for
/// [`write_whole`]'s benefit: a clock has a granularity (a second, on
/// some filesystems still in use) and two edits inside one tick are
/// invisible to it, while a digest is a fact about the bytes and has no
/// tick at all. It is also the answer to a question mtime cannot
/// answer — 「is this still what I read」 — where mtime only ever
/// answers 「has somebody touched it」, which is a different and
/// weaker claim.
///
/// Already in this tree (`blake3`, workspace dependency), so naming it
/// here costs no package.
pub fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Writes a whole file by absolute path, **only if it still holds what
/// the writer last read**.
///
/// `was` is [`digest`] of the bytes the writer started from; `""` means
/// 「there should be nothing here」, which is how a new file is made.
/// Anything else on disk is a refusal, not an overwrite:
///
/// | on disk | `was` | what happens |
/// |---|---|---|
/// | nothing | `""` | created |
/// | nothing | a digest | refused — it was deleted under the writer |
/// | matches `was` | that digest | replaced |
/// | anything else | anything | refused — it changed under the writer |
///
/// **The landing is the same dot-name-then-rename `landing` uses**, and
/// for the same reason: a crash leaves a dotfile beside the real one,
/// never a half-written file wearing the real name. The temporary lives
/// in the destination's own directory because `rename` is only atomic
/// inside one filesystem, and `/tmp` is very often another one.
///
/// Answers the new [`digest`] and the new mtime, so a writer can keep
/// editing without reading the file back.
///
/// # Size cap (CM-C, 2026-10-11)
///
/// Raised from 256 KiB ([`crate::proto::SLICE`]) to 64 MB: the same cap
/// the face reads to. The old comment said「this is the wire's limit worn
/// where the bytes land」— but the wire's limit is [`crate::proto::MAX_FRAME`]
/// (6 MiB), not the slice grain. A file the face can read and edit it
/// must be able to write back, or「what a save writes is what is on screen」
/// cannot be true. The cap exists because some file is too big to hold in
/// memory and write atomically; 64 MB is where that line is drawn for text.
pub fn write_whole(path: &str, bytes: &[u8], was: &str) -> Result<(u64, String), String> {
    use std::io::Write;
    const WRITE_CAP: u64 = 64 * 1024 * 1024;

    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return Err(msg::path_not_absolute(path));
    }
    let _saving = Saving::hold(p);
    if bytes.len() as u64 > WRITE_CAP {
        return Err(msg::too_big_to_write(bytes.len() as u64, WRITE_CAP));
    }
    match std::fs::read(p) {
        Ok(now) => {
            if was.is_empty() || digest(&now) != was {
                return Err(msg::file_changed_under_you(path));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !was.is_empty() {
                return Err(msg::file_changed_under_you(path));
            }
        }
        Err(e) => return Err(msg::cant_list_dir(path, e)),
    }
    let dir = p.parent().ok_or_else(|| msg::not_a_file_path(path))?;
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| msg::not_a_file_path(path))?;
    let part = dir.join(format!(
        ".khor-save-{name}.{}-{}",
        std::process::id(),
        PART.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    // Scoped so the handle is closed before the rename: on Windows a
    // rename over an open file fails, and this module is compiled for
    // five platforms.
    {
        let mut f =
            std::fs::File::create(&part).map_err(|e| msg::cant_save_file(part.display(), e))?;
        f.write_all(bytes)
            .map_err(|e| msg::cant_save_file(part.display(), e))?;
        // **Before the rename, not after.** The rename is what makes the
        // new name point at these bytes; if the bytes are not on the
        // disk yet, a power cut between the two leaves the real name
        // pointing at nothing.
        f.sync_all()
            .map_err(|e| msg::cant_save_file(part.display(), e))?;
    }
    std::fs::rename(&part, p).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        msg::cant_save_file(p.display(), e)
    })?;
    let at_ms = std::fs::metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok((at_ms, digest(bytes)))
}

/// Numbers each [`write_whole`] temporary in this process.
static PART: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The paths a [`write_whole`] is between its check and its rename on,
/// in this process, and the bell that rings when one is let go.
static SAVING: std::sync::LazyLock<(
    std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>,
    std::sync::Condvar,
)> = std::sync::LazyLock::new(Default::default);

/// One path held for one save; let go on drop, which is also how a
/// save that returned early or panicked lets the next one in.
struct Saving(std::path::PathBuf);

impl Saving {
    fn hold(p: &std::path::Path) -> Saving {
        let (set, bell) = &*SAVING;
        // A poisoned lock is a panic in another save; the set it guards
        // is still a set, and refusing every later save for it would be
        // worse than the panic.
        let mut held = set.lock().unwrap_or_else(|e| e.into_inner());
        while held.contains(p) {
            held = bell.wait(held).unwrap_or_else(|e| e.into_inner());
        }
        held.insert(p.to_path_buf());
        Saving(p.to_path_buf())
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        let (set, bell) = &*SAVING;
        set.lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
        bell.notify_all();
    }
}

/// Where a pulled file lands and how it gets there: written beside its
/// destination under a dot-name, renamed only when whole — a crash
/// leaves a dotfile, never a truncated file wearing a real name. An
/// existing destination refuses up front: overwriting what a person
/// already has is the one irreversible act in this module.
pub struct Landing {
    pub part: std::path::PathBuf,
    pub dest: std::path::PathBuf,
}

pub fn landing(remote_path: &str, dir: &std::path::Path) -> Result<Landing, String> {
    let name = crate::drops::name_of(remote_path)?;
    let dest = dir.join(&name);
    if dest.exists() {
        return Err(msg::dest_exists(dest.display()));
    }
    Ok(Landing {
        part: dir.join(format!(".khor-pull-{name}")),
        dest,
    })
}

/// **Whether this machine has a recycle bin to put things in.**
///
/// A compile-time fact, and it is answered here rather than guessed at
/// the screen: a face that branched on `navigator.platform` would be
/// deciding what khor's own binary can do from the outside, and it
/// would be wrong on exactly the builds where it matters (the same
/// binary runs the desktop app and the web face a phone opens).
///
/// The three desktops have one; iOS and Android do not, and khor ships
/// to all five (docs/KHOR.md).
pub const TRASH_HERE: bool = cfg!(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
));

/// Takes a path off this machine's disk: into the recycle bin when
/// `trash` is asked for and this machine has one, straight off it
/// otherwise.
///
/// # The recycle bin is a dependency, and here is what it cost
///
/// Three candidates, each measured as a `Cargo.lock` diff rather than
/// estimated (the repo's rule for a new package):
///
/// 1. **`trash` 5.2.9 (MIT) — +2 packages** (`trash`, and `urlencoding`
///    behind it; both MIT). macOS, Windows and Linux, one API.
/// 2. **`objc2-foundation`'s `NSFileManager` — +0 packages**, because
///    tauri already puts it in the tree. **macOS only**: Windows and
///    Linux would fall back to deleting outright.
/// 3. **Hand-rolled** — the freedesktop `.trashinfo` dance on Linux and
///    `IFileOperation` on Windows. Zero packages and a specification
///    implemented by hand, which is what「尽量用成熟库,不自写」(the
///    user, 2026-08-16) exists to refuse.
///
/// (1), because the criterion is covering the three desktops and two
/// small MIT crates is the cheapest way to. Saving them would mean
/// telling somebody on Windows that 删除 is 不可恢复 when it did not
/// have to be — an irreversible act is the last place to economise.
///
/// # A directory goes whole
///
/// Both kinds are taken, and a directory takes what is under it — the
/// same thing VS Code's 删除 does, and the reason the sentence a person
/// confirms says so out loud (`khor_catalog::gui::file_remove_dir`).
///
/// **A symlink is taken as itself, never followed.** `remove_file`
/// unlinks the link; walking through it would delete somebody else's
/// tree from a name that merely pointed at it.
pub fn remove(path: &str, trash: bool) -> Result<(), String> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(msg::path_not_absolute(path));
    }
    let p = std::path::Path::new(path);
    // `symlink_metadata`, not `metadata`: a link whose target is gone
    // is still a name on this disk and still removable, and a link
    // whose target is a directory must not be recursed into.
    let meta = std::fs::symlink_metadata(p).map_err(|e| msg::cant_remove(path, e))?;
    if trash && TRASH_HERE {
        return trash_it(p);
    }
    if meta.is_dir() {
        std::fs::remove_dir_all(p).map_err(|e| msg::cant_remove(path, e))
    } else {
        std::fs::remove_file(p).map_err(|e| msg::cant_remove(path, e))
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn trash_it(p: &std::path::Path) -> Result<(), String> {
    trash::delete(p).map_err(|e| msg::cant_remove(p.display(), e))
}

/// Unreachable where there is no recycle bin — [`TRASH_HERE`] is false
/// there and [`remove`] never asks. Present so the module compiles on
/// the two platforms that have none.
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn trash_it(p: &std::path::Path) -> Result<(), String> {
    Err(msg::cant_remove(&p.display(), "no trash on this platform"))
}

/// Makes one directory by absolute path.
///
/// **One, not a chain.** `create_dir_all` would turn a mistyped
/// `src/copmonents/x` into two new directories nobody asked for and
/// answer「done」, and the caller here is a person typing a name into a
/// row of a tree whose parent is on the screen in front of them. So the
/// parent must already be there, and if it is not, the operating
/// system's own sentence about that is the one shown.
///
/// **A name already taken is refused**, and refused before anything is
/// written: `create_dir` fails on an existing directory anyway, but it
/// fails with the same words for「it is a file」and for「the parent is
/// read-only」, and 「那个名字已经有了」is the one of the three the
/// person can act on by typing a different name.
pub fn mkdir(path: &str) -> Result<(), String> {
    let p = std::path::Path::new(path);
    if !p.is_absolute() {
        return Err(msg::path_not_absolute(path));
    }
    // `symlink_metadata`: a dangling link is still a name in use, and
    // `exists()` follows links and would call it free.
    if std::fs::symlink_metadata(p).is_ok() {
        return Err(msg::name_taken(path));
    }
    std::fs::create_dir(p).map_err(|e| msg::cant_mkdir(path, e))
}

/// Makes an empty file by absolute path, refusing a name already taken.
///
/// This is [`write_whole`] with no bytes and an empty expectation —
/// 「there should be nothing here」 — and it is spelled out here rather
/// than left to the caller so that `khor touch` and the tree's 新建文件
/// cannot drift into two different answers about an existing name.
pub fn touch(path: &str) -> Result<(), String> {
    write_whole(path, b"", "").map(|_| ())
}

/// Moves a name on this disk: rename inside a directory, across two of
/// them, both.
///
/// Existing names are never replaced. A case-insensitive alias is allowed
/// only when directory enumeration proves that it is the same entry, not
/// another hard link or symlink to the same content.
pub fn rename_path(from: &str, to: &str) -> Result<(), String> {
    let (a, b) = (std::path::Path::new(from), std::path::Path::new(to));
    if !a.is_absolute() {
        return Err(msg::path_not_absolute(from));
    }
    if !b.is_absolute() {
        return Err(msg::path_not_absolute(to));
    }
    if std::fs::symlink_metadata(b).is_ok() {
        if !same_directory_entry(a, b) {
            return Err(msg::name_taken(to));
        }
        // Staging avoids both case-insensitive rename no-ops and replacing a
        // new occupant. Keep the directory until rollback succeeds: dropping
        // a TempDir after a failed rollback would delete the user's source.
        let staging = tempfile::Builder::new()
            .prefix(".khor-rename-")
            .tempdir_in(a.parent().ok_or_else(|| msg::name_taken(to))?)
            .map_err(|e| msg::cant_move_name(from, e))?
            .keep();
        let parked = staging.join("entry");
        let result = crate::tree::rename_new(a, &parked).and_then(|()| {
            crate::tree::rename_new(&parked, b).map_err(|error| {
                match crate::tree::rename_new(&parked, a) {
                    Ok(()) => error,
                    Err(rollback) => format!("{error}; {rollback}; {}", parked.display()),
                }
            })
        });
        // Only remove an empty staging directory, including on failure.
        let _ = std::fs::remove_dir(&staging);
        return result.map_err(|e| msg::cant_move_name(from, e));
    }
    crate::tree::rename_new(a, b).map_err(|e| msg::cant_move_name(from, e))
}

fn same_directory_entry(a: &std::path::Path, b: &std::path::Path) -> bool {
    let (Some(parent), Some(other_parent), Some(name)) = (a.parent(), b.parent(), b.file_name())
    else {
        return false;
    };
    let (Ok(parent), Ok(other_parent)) = (parent.canonicalize(), other_parent.canonicalize())
    else {
        return false;
    };
    if parent != other_parent || a.file_name() == b.file_name() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(parent) else {
        return false;
    };
    let mut aliases = 0;
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        // An exact target spelling is a real occupied name, even when its
        // inode equals the source (two directory entries can be hard links).
        if entry.file_name() == name {
            return false;
        }
        if same_name_identity(&entry.path(), a) {
            aliases += 1;
        }
    }
    aliases == 1 && same_name_identity(a, b)
}

fn same_name_identity(a: &std::path::Path, b: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        // Conservatively refuse link aliases on platforms without lstat
        // identity; canonicalization of a link identifies its target instead.
        if [a, b]
            .iter()
            .any(|p| p.symlink_metadata().is_ok_and(|m| m.is_symlink()))
        {
            return false;
        }
        match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

/// What this machine opens paths and pages with, if anything.
///
/// **An environment variable wins**, and that is not a test hatch bolted
/// on: a desktop is free to have no `xdg-open`, and the person who knows
/// what their machine opens things with is the person sitting at it.
/// That it also lets the smoke run point the opener at `/usr/bin/true`
/// instead of a window appearing on somebody's screen is the same fact
/// used from the other end.
///
/// Empty means「this machine opens nothing」and is honoured: setting it
/// to nothing is how a person says so, and reading it as「fall back to
/// the platform's」would be khor overruling them.
pub fn launcher() -> Option<String> {
    if let Ok(given) = std::env::var(LAUNCHER_ENV) {
        let given = given.trim().to_owned();
        return if given.is_empty() { None } else { Some(given) };
    }
    // Windows has no command-line default here: [`launch`] uses the native
    // Shell API when no override was supplied. Explorer's process exit status
    // does not report whether a default application accepted the target.
    if cfg!(target_os = "macos") {
        Some("open".to_owned())
    } else if cfg!(target_os = "linux") {
        Some("xdg-open".to_owned())
    } else {
        None
    }
}

/// The variable that names this machine's opener.
pub const LAUNCHER_ENV: &str = "KHOR_LAUNCHER";

/// The whitelist [`launch`] applies, on its own so that **every road
/// asks it before the target leaves this machine** (`Link::launch`):
/// a satellite's opener is reached over ssh with the target quoted
/// into a script, and a quoted `-a` is still a flag to `open` at the
/// far end. One judgment, made once, ahead of the branch.
pub fn openable(target: &str) -> Result<(), String> {
    if target.starts_with('-') {
        return Err(msg::not_openable(target));
    }
    let page = target.starts_with("http://") || target.starts_with("https://");
    if !page && !std::path::Path::new(target).is_absolute() {
        return Err(msg::not_openable(target));
    }
    Ok(())
}

/// Hands one path or page to this machine's opener.
///
/// **What may be handed over is a whitelist**, because what reaches here
/// came out of a model's own words in a conversation: an absolute path
/// on this disk, or an `http(s)` address. `file:`, `mailto:`, a scheme
/// some app registered — each of those is an action rather than a page
/// (`khor_gui_core::web::open_link`, the same judgment one machine
/// closer to the screen).
///
/// **A leading `-` is refused whatever else it spells.** The opener gets
/// exactly one argument and no shell, so nothing here can become a
/// second command — but `open -a Calculator` is one argument that is
/// still a flag, and a name khor cannot vouch for must not be able to
/// become one.
///
/// Answers as soon as the opener starts. Waiting for it would be waiting
/// for a person to close a window.
pub fn launch(target: &str) -> Result<(), String> {
    openable(target)?;
    #[cfg(target_os = "windows")]
    if std::env::var_os(LAUNCHER_ENV).is_none() {
        return launch_windows(target).map_err(|e| msg::cant_launch(target, e));
    }
    let opener = launcher().ok_or_else(|| msg::no_launcher(LAUNCHER_ENV))?;
    std::process::Command::new(&opener)
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| msg::cant_launch(target, e))
}

// ShellExecuteW takes a terminated UTF-16 target, never command text. Keep
// these pure helpers testable without opening an application on the test host.
#[cfg(any(target_os = "windows", test))]
fn windows_open_target(target: &str) -> Result<Vec<u16>, String> {
    if target.contains('\0') {
        return Err("target contains a NUL character".to_owned());
    }
    Ok(target.encode_utf16().chain(Some(0)).collect())
}

#[cfg(any(target_os = "windows", test))]
fn windows_open_result(code: isize) -> Result<(), String> {
    if code > 32 {
        return Ok(());
    }
    let reason = match code {
        0 | 8 => "not enough memory",
        2 => "file not found",
        3 => "path not found",
        5 => "access denied",
        26 => "file is in use",
        27 | 31 => "no application is associated with this file",
        28 => "application did not respond in time",
        29 => "application could not accept the request",
        30 => "application is busy",
        32 => "required library was not found",
        _ => "application could not be opened",
    };
    Err(format!("Windows Shell error {code}: {reason}"))
}

#[cfg(target_os = "windows")]
fn launch_windows(target: &str) -> Result<(), String> {
    use std::{ffi::c_void, ptr};
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> *mut c_void;
    }
    let target = windows_open_target(target)?;
    // Shell verbs may be implemented by COM extensions. Balance only the
    // apartment initialized here; an existing apartment belongs to its caller.
    let initialized = unsafe { CoInitializeEx(ptr::null_mut(), 6) };
    if initialized < 0 && initialized != 0x80010106u32 as i32 {
        return Err(format!("Windows COM error 0x{:08X}", initialized as u32));
    }
    // A null verb chooses the file type's default action. No parameters are
    // supplied; spaces, commas and Unicode remain part of the same target.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        )
    };
    if initialized >= 0 {
        unsafe { CoUninitialize() };
    }
    windows_open_result(result as isize)
}

#[cfg(test)]
mod windows_open_tests {
    use super::*;

    #[test]
    fn targets_preserve_paths_and_urls_as_one_terminated_wide_string() {
        for target in [
            r"C:\Users\测试\a, b.md",
            r"\\server\share\😀.pdf",
            "https://example.test/a?q=b,c",
        ] {
            let wide = windows_open_target(target).unwrap();
            assert_eq!(wide.last(), Some(&0));
            assert_eq!(String::from_utf16(&wide[..wide.len() - 1]).unwrap(), target);
        }
        assert!(windows_open_target("C:\\a\0ignored").is_err());
    }

    #[test]
    fn only_shell_results_above_32_report_success() {
        for code in 0..=32 {
            assert!(windows_open_result(code).is_err());
        }
        for code in [33, 42, 0x12345678] {
            assert!(windows_open_result(code).is_ok());
        }
        assert!(windows_open_result(31).unwrap_err().contains("associated"));
        assert!(
            windows_open_result(5)
                .unwrap_err()
                .contains("access denied")
        );
    }
}

/// One line that holds what somebody typed (工作区第六轮 第 47 条).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Hit {
    /// Absolute, in the answering machine's own spelling.
    pub path: String,
    /// 1-based, the way every line number a person reads is.
    pub line: u32,
    /// That line, with its ends trimmed of nothing but its terminator —
    /// capped at [`SEARCH_COLUMNS`] characters, because a minified
    /// bundle is one line of two megabytes and a result row has room
    /// for one line of prose.
    pub text: String,
}

/// What one search answers.
///
/// **Two lists rather than one ranked one.** A file whose *name* holds
/// the words is a different kind of answer from a line that does — the
/// first is 「that is the file I meant」 and the second is 「that is the
/// place I meant」 — and a single list ordered by some score would make
/// the face responsible for a judgment nothing here can defend.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Found {
    /// Paths whose own text holds the words, absolute.
    pub names: Vec<String>,
    pub lines: Vec<Hit>,
    /// A cap or the clock stopped the walk: there is more down there.
    /// The no-silent-caps rule [`crate::proto::Response::Dir`] already
    /// carries.
    pub more: bool,
}

/// How many name hits and line hits one answer carries.
///
/// **Caps rather than a page**, because what is being answered is a
/// person typing in a box: they are looking for one file, and the
/// answer to 「there are nine hundred」 is to type more, not to page
/// through them. The face says so out loud when `more` is set.
pub const SEARCH_NAMES: usize = 50;
pub const SEARCH_LINES: usize = 200;
/// A file this side of the line is read; anything bigger is skipped
/// whole. The same 4 MB [`crate::preview`] reads up to, and for the
/// same reason: past it a file is not a thing somebody is reading.
pub const SEARCH_FILE_MAX: u64 = 4 * 1024 * 1024;
/// How much of one line travels.
pub const SEARCH_COLUMNS: usize = 400;
/// How long a whole walk may take. **A ceiling on somebody's attention,
/// not on their disk**: five seconds is already long for a box that
/// answers while you type, and a repository that cannot be walked in
/// five is one where the answer would have arrived after the question
/// changed.
pub const SEARCH_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);
/// How much of a file is sniffed for the NUL that means binary. git's
/// own number, borrowed for `khor_gui_core::files`'s reason: 「is this
/// text」 has no true answer, only a convention, and a convention
/// people already share beats a fresh judgment call.
const SNIFF: usize = 8000;

/// Everything under `dir` that holds `query` — in its name, or in one
/// of its lines (工作区第六轮 第 47 条).
///
/// **A name hit is the path *relative to `dir`* holding the words**
/// (工作区第七轮 第 56 条), though what comes back is still absolute:
/// the directories above a project are not part of what somebody is
/// searching, and matching them made every query that happened to spell
/// one of them answer with the whole checkout.
///
/// **Case-insensitive and never a regular expression.** What is typed
/// into a box beside a tree is a fragment of a name, and a `.` or a `*`
/// in it means the character rather than the pattern — a person who
/// types `main.rs` is not asking for `mainXrs`, and a box that quietly
/// read one as the other would answer questions nobody asked.
///
/// **`.gitignore` is honoured**, which is the whole reason this walk is
/// the `ignore` crate's rather than a hand-rolled one: a project's
/// `target/` or `node_modules/` holds more text than everything a
/// person wrote, and a search that returned it would answer every query
/// with somebody else's code.
///
/// Binary files are skipped by the NUL that [`crate::preview`] sniffs
/// for, and so are files past [`SEARCH_FILE_MAX`]. The walk stops at
/// [`SEARCH_BUDGET`] or at either cap, and says so with `more`.
pub fn search(dir: &str, query: &str) -> Result<Found, String> {
    let needle = query.trim().to_lowercase();
    let root = std::path::Path::new(dir);
    if !root.is_absolute() {
        return Err(msg::path_not_absolute(dir));
    }
    if !root.is_dir() {
        return Err(msg::no_such_dir(dir));
    }
    let mut out = Found::default();
    // **Nothing typed is nothing found, and it is not a refusal.** The
    // box is emptied by backspacing, and a sentence appearing under an
    // empty field would be khor telling somebody off for undoing.
    if needle.is_empty() {
        return Ok(out);
    }
    let began = std::time::Instant::now();
    // Sorted so that two machines answering about one checkout answer
    // in one order: the walk is otherwise the directory's own, which is
    // the filesystem's and not a fact anybody chose (docs/UX.md 状态呈现
    // — the node orders, the face never re-sorts).
    let walk = ignore::WalkBuilder::new(root)
        // **`.gitignore` is read whether or not there is a `.git`**, and
        // the default is the other way round. A workspace in khor is a
        // directory somebody declared (docs/WORKSPACE.md), not
        // necessarily a checkout — and a directory with a `.gitignore`
        // in it has said what does not belong to it whichever it is.
        .require_git(false)
        // **Dotfiles are searched and `.git` is not.** The first is
        // where a project's workflows, its `.gitignore` and its
        // `.env.example` live, and a search that could not find them
        // would be wrong about files a person can see in the tree. The
        // second is a database: every object in it is bytes nobody
        // wrote by hand, and walking it is seconds of the budget spent
        // on nothing.
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .sort_by_file_path(std::path::Path::cmp)
        .build();
    for found in walk {
        if began.elapsed() >= SEARCH_BUDGET {
            out.more = true;
            break;
        }
        let Ok(entry) = found else { continue };
        if entry.file_type().is_none_or(|t| !t.is_file()) {
            continue;
        }
        let path = entry.path();
        let Some(spelled) = path.to_str() else {
            continue;
        };
        // **The name half matches the path *under* `dir`, never the
        // whole of it** (工作区第七轮 第 56 条). A person searching a
        // project is asking about the project, and the directories
        // above it are an accident of where it happens to live: with
        // the absolute path matched, somebody whose checkout sits under
        // `/home/…` had every file in it answer a search for `home`,
        // and the deeper the project the more of every query was spent
        // on words nobody typed about. The satellite road matches the
        // relative path already — it is what the far shell prints — so
        // this is also the two roads answering one table.
        let under = path
            .strip_prefix(root)
            .map_or(spelled, |r| r.to_str().unwrap_or(spelled));
        if under.to_lowercase().contains(&needle) {
            if out.names.len() < SEARCH_NAMES {
                out.names.push(spelled.to_owned());
            } else {
                out.more = true;
            }
        }
        if out.lines.len() >= SEARCH_LINES {
            out.more = true;
            continue;
        }
        if entry.metadata().is_ok_and(|m| m.len() > SEARCH_FILE_MAX) {
            continue;
        }
        let Ok(bytes) = std::fs::read(path) else {
            // A file this walk can see and cannot read is one line of
            // somebody's permissions, not an answer to give back.
            continue;
        };
        if bytes.iter().take(SNIFF).any(|b| *b == 0) {
            continue;
        }
        // Lossy on purpose: a file that is text with one bad byte in it
        // is still text, and refusing to look at it would hide the very
        // line somebody is hunting.
        for (n, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
            if !line.to_lowercase().contains(&needle) {
                continue;
            }
            if out.lines.len() >= SEARCH_LINES {
                out.more = true;
                break;
            }
            out.lines.push(Hit {
                path: spelled.to_owned(),
                line: n as u32 + 1,
                text: clip(line, SEARCH_COLUMNS),
            });
        }
    }
    Ok(out)
}

/// The first `columns` characters of a line. **Characters, not bytes**:
/// cutting a UTF-8 sequence in half would put a replacement mark in
/// somebody's own words.
fn clip(line: &str, columns: usize) -> String {
    match line.char_indices().nth(columns) {
        Some((at, _)) => line[..at].to_owned(),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod remove_tests {
    use super::*;

    /// A scratch tree that takes itself away, however the test leaves
    /// (工作区批①'s `Scratch` — an assertion panics past a cleanup
    /// written at the end, a `Drop` does not).
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn tmp(tag: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("khor-rm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    /// A file goes, and a path that is not there is refused rather than
    /// reported as a success — 「it is gone either way」 is true and is
    /// not what somebody pressing 删除 asked.
    #[test]
    fn a_file_goes_and_a_path_that_is_not_there_is_refused() {
        let dir = tmp("file");
        let f = dir.join("a.rs");
        std::fs::write(&f, "x").unwrap();

        remove(f.to_str().unwrap(), false).unwrap();
        assert!(!f.exists());

        let err = remove(f.to_str().unwrap(), false).expect_err("nothing there any more");
        assert!(err.contains("a.rs"), "the refusal names the path: {err}");
        // …and a relative path is refused before anything is touched,
        // for the reason `Ls` demands an absolute one.
        assert!(
            remove("a.rs", false).is_err(),
            "a relative path names nowhere"
        );
    }

    /// **A directory goes whole**, which is the claim the confirmation
    /// sentence makes out loud. The control is the file beside it: a
    /// `remove_dir` that only took empty directories would fail here
    /// rather than take too much, and both are wrong in ways worth
    /// telling apart.
    #[test]
    fn a_directory_takes_what_is_under_it() {
        let dir = tmp("dir");
        let sub = dir.join("src/deep");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("one.rs"), "x").unwrap();
        let keep = dir.join("kept.rs");
        std::fs::write(&keep, "x").unwrap();

        remove(dir.join("src").to_str().unwrap(), false).unwrap();
        assert!(
            !dir.join("src").exists(),
            "the directory and everything under it"
        );
        assert!(keep.exists(), "and nothing beside it");
    }

    /// **A symlink is taken as itself.** Following it would delete
    /// somebody else's tree from a name that merely pointed at it —
    /// the one mistake here that cannot be undone from inside khor.
    ///
    /// **What holds each half is worth writing down, because they are
    /// not the same thing.** The first arm is std's: `remove_dir_all`
    /// refuses to walk through a symlink, so swapping this module's
    /// `symlink_metadata` for `metadata` does *not* break it — tried,
    /// and it stayed green. The second arm is this module's own: a
    /// dangling link is a name that really is on the disk and really
    /// can be removed, and `metadata` cannot even see it, so a
    /// following `stat` refuses to delete something that is plainly
    /// there. That is the arm that goes red if the call is changed.
    #[cfg(unix)]
    #[test]
    fn a_symlink_goes_and_what_it_pointed_at_stays() {
        let dir = tmp("link");
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("keep.rs"), "x").unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        remove(link.to_str().unwrap(), false).unwrap();
        assert!(!link.exists(), "the link is gone");
        assert!(
            real.join("keep.rs").exists(),
            "and what it pointed at is not"
        );

        // A link pointing at nothing: still a name, still removable.
        let dangling = dir.join("dangling");
        std::os::unix::fs::symlink(dir.join("never-existed"), &dangling).unwrap();
        remove(dangling.to_str().unwrap(), false).unwrap();
        assert!(
            std::fs::symlink_metadata(&dangling).is_err(),
            "a link with nothing behind it is a name on this disk and comes off it",
        );
    }

    /// **The recycle bin really receives it**, and the landing is what
    /// is asserted.
    ///
    /// 「It left the workspace」 alone would be true of a plain delete
    /// as well, which is the one thing this road must not turn out to
    /// be — the whole promise of 删到废纸篓 is that it can be undone.
    /// So on macOS the file is looked for in `~/.Trash` and taken back
    /// out again; this is also why the name carries the pid, so a real
    /// person's bin is never the thing being read or cleaned.
    ///
    /// Windows and Linux compile the same road and are not checked
    /// here: the shell's recycle bin has no path to look in, and the
    /// freedesktop one is under a data directory this test would have
    /// to re-derive — a second implementation of the thing being
    /// tested. They keep the weaker half (it left), said plainly rather
    /// than dressed up.
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    #[test]
    fn the_recycle_bin_is_where_a_trashed_file_goes() {
        let dir = tmp("trash");
        let name = format!("khor-trash-probe-{}.txt", std::process::id());
        let f = dir.join(&name);
        std::fs::write(&f, "x").unwrap();

        remove(f.to_str().unwrap(), true).unwrap();
        assert!(!f.exists(), "it left the workspace");
        // Asserting a constant on purpose: `TRASH_HERE` is decided by
        // `cfg`, and this line is what fails if a platform ever compiles
        // the fallback in where the bin was meant.
        #[allow(clippy::assertions_on_constants)]
        {
            assert!(
                TRASH_HERE,
                "…and this machine was asked for the bin, not the fallback"
            );
        }

        #[cfg(target_os = "macos")]
        {
            let landed = std::env::home_dir()
                .expect("a home directory")
                .join(".Trash")
                .join(&name);
            assert!(landed.is_file(), "it is in the bin at {}", landed.display());
            let _ = std::fs::remove_file(&landed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> crate::testdir::TempTree {
        crate::testdir::TempTree::fresh(&format!("files-{tag}"))
    }

    /// Dotfiles sink, then directories lead, then names fold case —
    /// asymmetric fixture on purpose: a file sorting before a
    /// directory, `B` before `a`, or a dot-*directory* floating above a
    /// plain *file* (what a plain byte sort does, and what dirs-first
    /// alone would also do) would each fail here.
    #[test]
    fn dotfiles_sink_directories_lead_and_names_fold_case() {
        let root = tmp("order");
        std::fs::write(root.join("apple"), b"x").unwrap();
        std::fs::write(root.join("Banana"), b"xy").unwrap();
        std::fs::create_dir(root.join("zoo")).unwrap();
        std::fs::create_dir(root.join(".config")).unwrap();
        std::fs::write(root.join(".env"), b"z").unwrap();
        let (_, rows, truncated) = list_dir(root.to_str().unwrap()).unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["zoo", "apple", "Banana", ".config", ".env"]);
        assert!(rows[0].dir && !rows[1].dir);
        assert!(rows[3].dir && !rows[4].dir);
        assert_eq!(rows[2].size, 2);
        assert!(!truncated);
    }

    #[cfg(windows)]
    #[test]
    fn a_mixed_separator_from_an_old_client_reopens_a_verbatim_directory() {
        let root = tmp("verbatim-list");
        let child = root.join("目录 with spaces");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(child.join("file.txt"), b"ok").unwrap();
        let (canonical, _, _) = list_dir(root.to_str().unwrap()).unwrap();
        assert!(canonical.to_str().unwrap().starts_with(r"\\?\"));
        let old_client = format!("{}/目录 with spaces", canonical.display());
        let (resolved, rows, _) = list_dir(&old_client).unwrap();
        assert_eq!(resolved, child.canonicalize().unwrap());
        assert_eq!(rows[0].name, "file.txt");
    }

    /// Relative paths are refused, not resolved: an answer about
    /// "wherever serve started" is an answer about nothing.
    #[test]
    fn a_relative_path_is_refused_by_name() {
        assert!(list_dir("some/where").is_err());
    }

    #[test]
    fn a_windows_remote_path_lands_as_its_basename() {
        let dir = tmp("win-landing");
        let fell = landing(r"C:\Users\a\real-share.txt", &dir).unwrap();
        assert_eq!(
            fell.dest.file_name().and_then(|n| n.to_str()),
            Some("real-share.txt")
        );
    }

    /// Bigger than the cap says so — the difference between "that is
    /// everything" and "that is the first page" must be on the wire.
    #[test]
    fn a_directory_over_the_cap_admits_truncation() {
        let root = tmp("cap");
        for i in 0..(MOST_ENTRIES + 3) {
            std::fs::write(root.join(format!("f{i:05}")), b"").unwrap();
        }
        let (_, rows, truncated) = list_dir(root.to_str().unwrap()).unwrap();
        assert_eq!(rows.len(), MOST_ENTRIES);
        assert!(truncated);
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;

    fn tmp(tag: &str) -> crate::testdir::TempTree {
        crate::testdir::TempTree::fresh(&format!("write-{tag}"))
    }

    #[test]
    fn an_empty_expectation_makes_a_file_and_refuses_to_clobber_one() {
        let dir = tmp("new");
        let path = dir.join("fresh.txt");
        let p = path.to_str().unwrap();
        let (_, d) = write_whole(p, b"one\n", "").expect("a new file");
        assert_eq!(std::fs::read(&path).unwrap(), b"one\n");
        assert_eq!(d, digest(b"one\n"));
        // The same call again is now a writer who thinks the path is
        // free while somebody has put a file there.
        let err = write_whole(p, b"two\n", "").expect_err("not free any more");
        assert!(
            err.contains("fresh.txt"),
            "the refusal names the path: {err}"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"one\n",
            "and nothing was written"
        );
    }

    #[test]
    fn writing_back_what_you_read_replaces_it() {
        let dir = tmp("round");
        let path = dir.join("a.rs");
        std::fs::write(&path, b"fn main() {}\n").unwrap();
        let was = digest(b"fn main() {}\n");
        let (_, now) = write_whole(path.to_str().unwrap(), b"fn main() { go(); }\n", &was).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"fn main() { go(); }\n");
        assert_eq!(
            now,
            digest(b"fn main() { go(); }\n"),
            "the answer is the new digest"
        );
    }

    #[test]
    fn a_file_that_changed_under_the_writer_is_refused_whole() {
        let dir = tmp("race");
        let path = dir.join("a.rs");
        std::fs::write(&path, b"first\n").unwrap();
        let was = digest(b"first\n");
        // Somebody else saves between the read and the write.
        std::fs::write(&path, b"theirs\n").unwrap();
        let err = write_whole(path.to_str().unwrap(), b"mine\n", &was).expect_err("refused");
        assert!(err.contains("a.rs"), "{err}");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"theirs\n",
            "the other person's work is still there — a refusal that wrote anyway is the bug",
        );
    }

    #[test]
    fn a_file_deleted_under_the_writer_is_not_quietly_recreated() {
        // The other direction of the same fact, and it is deliberately
        // not「create it then」: the writer was editing something that
        // existed, and somebody removing it is a thing to be told about
        // rather than to undo by accident.
        let dir = tmp("gone");
        let path = dir.join("a.rs");
        let err = write_whole(path.to_str().unwrap(), b"mine\n", &digest(b"first\n"))
            .expect_err("refused");
        assert!(err.contains("a.rs"), "{err}");
        assert!(!path.exists(), "and it stayed gone");
    }

    #[test]
    fn nothing_is_left_beside_the_file_when_it_worked() {
        // The dot-name is a crash artefact, not a resting state.
        let dir = tmp("clean");
        let path = dir.join("a.rs");
        write_whole(path.to_str().unwrap(), b"x\n", "").unwrap();
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, vec!["a.rs".to_owned()], "one file, no dotfile");
    }

    /// WRITE_CAP was raised to 64 MB (CM-C, 2026-10-11). A file that is
    /// one byte over SLICE but well under 64 MB must now succeed.
    /// The old test name said「one frame」— the frame limit is MAX_FRAME
    /// (6 MiB), not the slice grain; the ceiling and its name are both fixed.
    #[test]
    fn over_slice_but_under_write_cap_is_accepted() {
        let dir = tmp("over-slice");
        let path = dir.join("a.txt");
        let over_slice = vec![b'x'; crate::proto::SLICE as usize + 1];
        write_whole(path.to_str().unwrap(), &over_slice, "")
            .expect("SLICE+1 must succeed now that WRITE_CAP is 64 MB");
        assert_eq!(std::fs::read(&path).unwrap(), over_slice);
    }

    /// Past 64 MB the write is still refused — the cap exists.
    #[test]
    fn over_write_cap_is_refused() {
        let dir = tmp("over-cap");
        let path = dir.join("a.bin");
        const WRITE_CAP: u64 = 64 * 1024 * 1024;
        let big = vec![b'x'; WRITE_CAP as usize + 1];
        let err = write_whole(path.to_str().unwrap(), &big, "").expect_err("over the ceiling");
        assert!(err.contains(&WRITE_CAP.to_string()), "{err}");
        assert!(!path.exists(), "and no file was started");
    }

    /// **Many writers, one digest, one path, all at once** (save-a): the
    /// editor saves on its own now, so two saves of one file meeting is
    /// an ordinary day. Every writer read the same file; exactly one may
    /// land, the rest are refused, and what is on the disk is that one
    /// writer's bytes whole — never a mix, never a truncated temporary
    /// renamed into place, and nothing left beside it.
    ///
    /// The bodies are large (a few hundred KB, under one frame) so a
    /// write takes long enough for the threads to overlap.
    #[test]
    fn writers_racing_on_one_digest_land_exactly_one_whole() {
        let dir = tmp("racing");
        let path = dir.join("a.txt");
        std::fs::write(&path, b"start\n").unwrap();
        let was = digest(b"start\n");
        let p = path.to_str().unwrap().to_owned();
        let n = 8;
        let size = (crate::proto::SLICE as usize / 2).min(200_000);
        let bodies: Vec<Vec<u8>> = (0..n).map(|i| vec![b'a' + i as u8; size]).collect();
        let start = std::sync::Arc::new(std::sync::Barrier::new(n));
        let runs: Vec<_> = bodies
            .iter()
            .cloned()
            .map(|body| {
                let (p, was, start) = (p.clone(), was.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    write_whole(&p, &body, &was)
                })
            })
            .collect();
        let outs: Vec<_> = runs.into_iter().map(|t| t.join().unwrap()).collect();
        let landed: Vec<usize> = (0..n).filter(|&i| outs[i].is_ok()).collect();
        assert_eq!(landed.len(), 1, "exactly one writer lands: {outs:?}");
        let on_disk = std::fs::read(&path).unwrap();
        assert_eq!(
            on_disk, bodies[landed[0]],
            "and the file is that writer's bytes, whole"
        );
        assert_eq!(outs[landed[0]].as_ref().unwrap().1, digest(&on_disk));
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            left,
            vec!["a.txt".to_owned()],
            "no temporary left beside it"
        );
    }

    /// The editor's own road: each save pins to the digest the last one
    /// answered, so a run of saves of one buffer all land, in order, and
    /// a save pinned to a digest two saves back is refused rather than
    /// winding the file back.
    #[test]
    fn a_chain_of_saves_lands_and_a_stale_link_is_refused() {
        let dir = tmp("chain");
        let path = dir.join("a.txt");
        let p = path.to_str().unwrap();
        std::fs::write(&path, b"0\n").unwrap();
        let d0 = digest(b"0\n");
        let (_, d1) = write_whole(p, b"0\n1\n", &d0).expect("first save");
        let (_, d2) = write_whole(p, b"0\n1\n2\n", &d1).expect("second save");
        assert_eq!(std::fs::read(&path).unwrap(), b"0\n1\n2\n");
        write_whole(p, b"0\nstale\n", &d1).expect_err("pinned to a digest the file left behind");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"0\n1\n2\n",
            "and nothing moved"
        );
        write_whole(p, b"0\n1\n2\n3\n", &d2).expect("the current link still lands");
    }

    /// **Two editors of one file, each saving its own edits on its own
    /// clock**: the second to save after the first has landed is
    /// refused, every time, however the saves interleave — that refusal
    /// is what lets the face stop and ask instead of overwriting.
    #[test]
    fn two_editors_saving_in_turn_never_overwrite_each_other() {
        let dir = tmp("two");
        let path = dir.join("a.txt");
        let p = path.to_str().unwrap().to_owned();
        std::fs::write(&path, b"base\n").unwrap();
        let base = digest(b"base\n");
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let run = |who: u8| {
            let (p, base, start) = (p.clone(), base.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                // Each editor saves five times, pinned to its own last
                // answer — the face's chain.
                let mut was = base;
                let mut landed = Vec::new();
                for i in 0..5u8 {
                    let body = vec![who, i, b'\n'];
                    match write_whole(&p, &body, &was) {
                        Ok((_, d)) => {
                            was = d;
                            landed.push(body);
                        }
                        Err(_) => break,
                    }
                }
                landed
            })
        };
        let (a, b) = (run(b'a'), run(b'b'));
        let (a, b) = (a.join().unwrap(), b.join().unwrap());
        // One of the two got the file first; the other was refused on
        // its first save and wrote nothing at all.
        assert!(
            a.is_empty() != b.is_empty(),
            "exactly one editor's chain lands: a {a:?}, b {b:?}"
        );
        let won = if a.is_empty() { &b } else { &a };
        assert_eq!(won.len(), 5, "and that one's whole chain lands");
        assert_eq!(&std::fs::read(&path).unwrap(), won.last().unwrap());
    }
}

/// 新建 / 改名 / 打开 (工作区第五轮). `remove_tests`' `Scratch` for the
/// same reason it exists there: an assertion panics past a cleanup
/// written at the end, a `Drop` does not.
#[cfg(test)]
mod make_tests {
    use super::*;

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn tmp(tag: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("khor-make-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    /// **One directory, and only one.** The control is the second
    /// assertion: a `create_dir_all` would pass the first line and then
    /// quietly build a chain nobody typed, which is the mistake this
    /// verb refuses rather than the one it makes.
    #[test]
    fn one_directory_is_made_and_never_a_chain() {
        let dir = tmp("mkdir");
        let one = dir.join("src");
        mkdir(one.to_str().unwrap()).unwrap();
        assert!(one.is_dir(), "the directory a person typed");

        let deep = dir.join("a/b/c");
        let err = mkdir(deep.to_str().unwrap()).expect_err("the parent is not there");
        assert!(err.contains("a/b/c"), "the refusal names the path: {err}");
        assert!(
            !dir.join("a").exists(),
            "and nothing on the way to it was made either"
        );
    }

    /// A name already taken is refused **by the sentence a person can
    /// act on** — 「换一个名字」 — rather than by the operating system's
    /// three different words for it. Both kinds of name count: a file
    /// occupies the name just as a directory does.
    #[test]
    fn a_name_already_taken_is_refused_whatever_wears_it() {
        let dir = tmp("taken");
        let d = dir.join("src");
        std::fs::create_dir(&d).unwrap();
        let f = dir.join("a.rs");
        std::fs::write(&f, "x").unwrap();

        for taken in [&d, &f] {
            let err = mkdir(taken.to_str().unwrap()).expect_err("the name is taken");
            assert!(
                err.contains(&msg::name_taken(taken.display().to_string())),
                "one sentence for both kinds: {err}",
            );
        }
        assert_eq!(
            std::fs::read(&f).unwrap(),
            b"x",
            "and the file that wore the name is untouched"
        );
    }

    /// `touch` is a write of no bytes, so the promise it inherits is
    /// `write_whole`'s: it makes the name and it refuses one already
    /// there **without emptying it**. That last clause is the whole
    /// reason this is a test — `: > f` in a shell would have passed
    /// every other line here.
    #[test]
    fn touch_makes_an_empty_file_and_never_empties_one() {
        let dir = tmp("touch");
        let f = dir.join("x.md");
        touch(f.to_str().unwrap()).unwrap();
        assert_eq!(
            std::fs::read(&f).unwrap(),
            b"",
            "zero bytes, and the name exists"
        );

        std::fs::write(&f, "words\n").unwrap();
        let err = touch(f.to_str().unwrap()).expect_err("the name is taken");
        assert!(err.contains("x.md"), "the refusal names the path: {err}");
        assert_eq!(
            std::fs::read(&f).unwrap(),
            b"words\n",
            "a refusal that emptied the file anyway is the bug",
        );
    }

    /// **Across directories is the same verb**, which is why it is
    /// spelled `mv`: a rename inside one directory and a move into
    /// another are one thing to the person doing it.
    #[test]
    fn a_name_moves_inside_a_directory_and_across_two() {
        let dir = tmp("mv");
        let a = dir.join("one.rs");
        std::fs::write(&a, "x").unwrap();
        let b = dir.join("two.rs");
        rename_path(a.to_str().unwrap(), b.to_str().unwrap()).unwrap();
        assert!(!a.exists() && b.exists(), "the name moved, not copied");

        let sub = dir.join("src");
        std::fs::create_dir(&sub).unwrap();
        let c = sub.join("two.rs");
        rename_path(b.to_str().unwrap(), c.to_str().unwrap()).unwrap();
        assert!(
            !b.exists() && c.exists(),
            "crossing a directory is the same verb"
        );
    }

    /// **The target is never overwritten**, and this is the assertion
    /// the whole check exists for: `std::fs::rename` replaces a file on
    /// unix without a word, so without the test in front of it one
    /// mistyped name eats another file and answers 好了.
    #[test]
    fn a_taken_target_is_refused_and_what_wore_the_name_survives() {
        let dir = tmp("clobber");
        let a = dir.join("mine.rs");
        std::fs::write(&a, "mine\n").unwrap();
        let b = dir.join("theirs.rs");
        std::fs::write(&b, "theirs\n").unwrap();

        let err =
            rename_path(a.to_str().unwrap(), b.to_str().unwrap()).expect_err("that name is taken");
        assert!(
            err.contains("theirs.rs"),
            "the refusal names the taken name: {err}"
        );
        assert_eq!(
            std::fs::read(&b).unwrap(),
            b"theirs\n",
            "the other file is still there — a refusal that moved anyway is the bug",
        );
        assert_eq!(
            std::fs::read(&a).unwrap(),
            b"mine\n",
            "and so is the one being moved"
        );
    }

    /// Relative paths name nowhere, for the reason `Ls` demands an
    /// absolute one. Both arguments are asked, because a relative
    /// *target* is the half that would otherwise resolve against
    /// whatever directory the serve process happened to start in.
    #[test]
    fn a_relative_path_names_nowhere_on_either_side() {
        let dir = tmp("rel");
        let a = dir.join("one.rs");
        std::fs::write(&a, "x").unwrap();
        assert!(mkdir("src").is_err(), "a relative path names nowhere");
        assert!(
            rename_path("one.rs", a.to_str().unwrap()).is_err(),
            "nor as a source"
        );
        assert!(
            rename_path(a.to_str().unwrap(), "two.rs").is_err(),
            "nor as a target"
        );
        assert!(a.exists(), "and nothing moved while it was being refused");
    }

    /// **The whitelist is the point**, and it is the same judgment
    /// `khor_gui_core::web::open_link` makes one machine closer to the
    /// screen: what reaches `launch` came out of a model's own words.
    /// Only the refusals are asserted — the allowed side would open
    /// something on whoever ran the tests.
    #[test]
    fn only_an_absolute_path_or_a_page_is_openable() {
        for target in [
            "src/main.rs",
            "./notes.md",
            "",
            "file:///etc/passwd",
            "mailto:someone@example.test",
            "javascript:alert(1)",
            "vscode://file/etc/passwd",
            "-a",
            "-a Calculator",
        ] {
            let err = launch(target).expect_err("must refuse");
            assert!(
                err.contains(&msg::not_openable(target)),
                "refused for being unopenable, not for something else: {target} -> {err}",
            );
        }
    }

    /// **A machine that opens nothing says so by name**, and the name
    /// it says is the variable — the one thing a person can do about it.
    /// Set to nothing is honoured as 「this machine opens nothing」
    /// rather than read as 「fall back to the platform's」, which would
    /// be khor overruling somebody who told it the answer.
    #[cfg(unix)]
    #[test]
    fn a_machine_with_no_opener_refuses_by_naming_the_variable() {
        // Serialised against the test below by running in one test:
        // `set_var` is process-wide, and two tests reading it at once
        // would each see the other's value.
        let before = std::env::var(LAUNCHER_ENV).ok();
        unsafe { std::env::set_var(LAUNCHER_ENV, "") };
        assert_eq!(launcher(), None, "empty means this machine opens nothing");
        let err = launch("/etc/hosts").expect_err("no opener");
        assert!(
            err.contains(LAUNCHER_ENV),
            "the refusal names the variable: {err}"
        );

        unsafe { std::env::set_var(LAUNCHER_ENV, "/usr/bin/true") };
        assert_eq!(
            launcher().as_deref(),
            Some("/usr/bin/true"),
            "and a named one wins"
        );
        launch("/etc/hosts").expect("the opener khor was told to use");

        match before {
            Some(v) => unsafe { std::env::set_var(LAUNCHER_ENV, v) },
            None => unsafe { std::env::remove_var(LAUNCHER_ENV) },
        }
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    /// Search answers with the path the platform spells; the expectations
    /// below are written with '/' so they read the same on every platform.
    fn slashed(path: &str) -> String {
        path.replace('\\', "/")
    }

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    /// A little project: a readme, a source file, one build output that
    /// `.gitignore` covers, and one file of bytes.
    fn project(tag: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("khor-search-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::create_dir_all(p.join("target")).unwrap();
        std::fs::write(p.join(".gitignore"), "target\n").unwrap();
        std::fs::write(p.join("README.md"), "# a project\nit has a keeper in it\n").unwrap();
        std::fs::write(
            p.join("src/one.rs"),
            "fn main() {\n    let keeper = 1;\n}\n",
        )
        .unwrap();
        std::fs::write(p.join("target/built.rs"), "let keeper = 2;\n").unwrap();
        std::fs::write(p.join("src/shot.png"), [0x89, b'P', 0, b'N', b'G']).unwrap();
        Scratch(p)
    }

    /// The two halves of one answer, and the two things that must stay
    /// out of it: **the ignored directory and the binary file**.
    #[test]
    fn names_and_lines_are_two_lists_and_gitignore_is_honoured() {
        let dir = project("both");
        let found = search(dir.to_str().unwrap(), "keeper").unwrap();
        assert!(
            found.names.is_empty(),
            "no path here has the word in it: {:?}",
            found.names
        );
        let lines: Vec<(String, u32)> = found
            .lines
            .iter()
            .map(|h| {
                (
                    slashed(
                        h.path
                            .trim_start_matches(dir.to_str().unwrap())
                            .trim_start_matches(['/', '\\']),
                    ),
                    h.line,
                )
            })
            .collect();
        assert_eq!(
            lines,
            vec![("README.md".to_owned(), 2), ("src/one.rs".to_owned(), 2)],
            "the ignored copy under target/ is the one that must not be here"
        );
        assert!(!found.more, "nothing was cut");

        // …and a name hit is the other list, with no line in it.
        let named = search(dir.to_str().unwrap(), "one.rs").unwrap();
        assert_eq!(named.names.len(), 1, "{:?}", named.names);
        assert!(slashed(&named.names[0]).ends_with("src/one.rs"));
    }

    /// **Case-insensitive and a plain substring**, both halves: `README`
    /// is found by `readme`, and a `.` means the character rather than
    ///「any character」.
    #[test]
    fn case_is_ignored_and_a_dot_is_a_dot() {
        let dir = project("case");
        let hit = search(dir.to_str().unwrap(), "README").unwrap();
        assert_eq!(hit.names.len(), 1, "{:?}", hit.names);
        let dotted = search(dir.to_str().unwrap(), "one.rs").unwrap();
        let regexy = search(dir.to_str().unwrap(), "oneXrs").unwrap();
        assert_eq!(dotted.names.len(), 1);
        assert!(
            regexy.names.is_empty(),
            "a pattern was read where a name was typed: {:?}",
            regexy.names
        );
    }

    /// **The name half is the path under `dir`, not the whole of it**
    /// (工作区第七轮 第 56 条). The scratch directory below is built
    /// out of the word being searched for, and nothing inside the
    /// project holds it — so a walk that matched the absolute path
    /// answers with every file there is.
    #[test]
    fn a_name_hit_is_matched_under_the_directory() {
        let p = std::env::temp_dir().join(format!("khor-search-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("src/one.rs"), "fn main() {}\n").unwrap();
        std::fs::write(p.join("README.md"), "# a project\n").unwrap();
        let dir = Scratch(p);
        let found = search(dir.to_str().unwrap(), "khor-search-home").unwrap();
        assert!(
            found.names.is_empty(),
            "the directories above a project are not part of what is being searched: {:?}",
            found.names
        );
        // …and a name that really is under it still answers, so the
        // claim above is not「it stopped answering」.
        let real = search(dir.to_str().unwrap(), "one.rs").unwrap();
        assert_eq!(real.names.len(), 1, "{:?}", real.names);
        assert!(
            slashed(&real.names[0]).ends_with("src/one.rs"),
            "absolute, as before"
        );
    }

    /// An empty box is not a refusal and not the whole project: it is
    /// nothing found, which is what the face paints as「back to the
    /// tree」.
    #[test]
    fn nothing_typed_finds_nothing() {
        let dir = project("empty");
        let found = search(dir.to_str().unwrap(), "   ").unwrap();
        assert!(found.names.is_empty() && found.lines.is_empty() && !found.more);
    }

    /// A directory that is not there is refused out loud, and a
    /// relative path names nowhere — `Ls`'s rule, which this walk is
    /// the deep version of.
    #[test]
    fn a_path_that_names_nowhere_is_refused() {
        let dir = project("refuse");
        assert!(search("src", "x").is_err(), "relative names nowhere");
        let gone = dir.join("nope");
        assert!(search(gone.to_str().unwrap(), "x").is_err());
    }

    /// The cap is said out loud. **A list that was cut and a list that
    /// is short look exactly alike**, which is why `more` exists at all
    /// (`Response::Dir::truncated`'s rule).
    #[test]
    fn a_cut_list_says_so() {
        let p = std::env::temp_dir().join(format!("khor-search-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        let dir = Scratch(p);
        let mut line = String::new();
        for n in 0..(SEARCH_LINES + 10) {
            line.push_str(&format!("keeper {n}\n"));
        }
        std::fs::write(dir.join("many.txt"), line).unwrap();
        let found = search(dir.to_str().unwrap(), "keeper").unwrap();
        assert_eq!(found.lines.len(), SEARCH_LINES);
        assert!(found.more, "the cap cut it and nothing said so");
    }
}

#[cfg(test)]
mod rename_tests {
    use super::rename_path;
    use std::fs;

    #[test]
    fn case_changes_files_and_directories_without_replacing_names() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Methods.md");
        let new = dir.path().join("methods.md");
        fs::write(&old, "keeper").unwrap();
        rename_path(old.to_str().unwrap(), new.to_str().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "keeper");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("methods.md")]);
        let old_dir = dir.path().join("Source");
        let new_dir = dir.path().join("source");
        fs::create_dir(&old_dir).unwrap();
        fs::write(old_dir.join("draft"), "draft").unwrap();
        rename_path(old_dir.to_str().unwrap(), new_dir.to_str().unwrap()).unwrap();
        assert_eq!(fs::read_to_string(new_dir.join("draft")).unwrap(), "draft");
        fs::write(&old, "other").unwrap();
        // On insensitive filesystems this writes the same name; use an
        // unrelated name for the conflict assertion on every filesystem.
        let occupied = dir.path().join("occupied");
        fs::write(&occupied, "untouched").unwrap();
        assert!(rename_path(new.to_str().unwrap(), occupied.to_str().unwrap()).is_err());
        assert_eq!(fs::read_to_string(&occupied).unwrap(), "untouched");
        assert!(rename_path(new.to_str().unwrap(), new.to_str().unwrap()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn hardlinks_symlinks_and_parent_aliases_are_directory_entries() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("Methods.md");
        let new = dir.path().join("methods.md");
        fs::write(&old, "keeper").unwrap();
        if !new.exists() {
            fs::hard_link(&old, &new).unwrap();
            assert!(rename_path(old.to_str().unwrap(), new.to_str().unwrap()).is_err());
            assert_eq!(fs::read_to_string(&old).unwrap(), "keeper");
            fs::remove_file(&new).unwrap();
        }
        let alias = dir.path().join("alias");
        symlink(dir.path(), &alias).unwrap();
        rename_path(
            old.to_str().unwrap(),
            alias.join("methods.md").to_str().unwrap(),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&new).unwrap(), "keeper");
        let link = dir.path().join("Link");
        let renamed = dir.path().join("link");
        symlink("missing-target", &link).unwrap();
        rename_path(link.to_str().unwrap(), renamed.to_str().unwrap()).unwrap();
        assert_eq!(
            fs::read_link(&renamed).unwrap(),
            std::path::Path::new("missing-target")
        );
        assert!(rename_path(new.to_str().unwrap(), renamed.to_str().unwrap()).is_err());
        assert_eq!(fs::read_to_string(&new).unwrap(), "keeper");
    }

    #[test]
    fn exclusive_rename_never_replaces_an_occupied_name() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        fs::write(&source, "source").unwrap();
        fs::write(&target, "target").unwrap();
        assert!(crate::tree::rename_new(&source, &target).is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), "source");
        assert_eq!(fs::read_to_string(&target).unwrap(), "target");
        fs::remove_file(&target).unwrap();
        fs::hard_link(&source, &target).unwrap();
        assert!(rename_path(source.to_str().unwrap(), target.to_str().unwrap()).is_err());
        assert!(source.exists() && target.exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), "source");
    }

    #[test]
    fn moves_subtrees_and_refuses_descendants_and_existing_directories() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(source.join("draft"), "keeper").unwrap();
        assert!(
            rename_path(
                source.to_str().unwrap(),
                source.join("child").to_str().unwrap()
            )
            .is_err()
        );
        assert!(rename_path(source.to_str().unwrap(), target.to_str().unwrap()).is_err());
        let moved = target.join("source");
        rename_path(source.to_str().unwrap(), moved.to_str().unwrap()).unwrap();
        assert!(!source.exists());
        assert_eq!(fs::read_to_string(moved.join("draft")).unwrap(), "keeper");
    }
}
