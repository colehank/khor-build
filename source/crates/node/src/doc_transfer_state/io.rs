//! Private bounded metadata publication. File sync + atomic rename supports
//! process restart; this is not a cross-platform power-loss transaction.
use super::Error;
use khor_fslock::{FileLockExt, TryLockError as FileTryLockError};
use std::{
    cell::Cell,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Condvar, Mutex, MutexGuard, TryLockError},
    thread::ThreadId,
    time::{Duration, Instant},
};

pub(super) const MAX_IMAGE: usize = 32 * 1024 * 1024;
const MAGIC: &[u8; 8] = b"khor-d01";
const HEADER: usize = 8 + 8 + 8 + 32;
static LOCAL: Mutex<()> = Mutex::new(());
const ROOT_LIMIT: usize = 64;
const WAITER_LIMIT: usize = 64;
pub(super) const OPEN_WAIT: Duration = Duration::from_secs(1);
static ROOTS: Mutex<RootAdmission> = Mutex::new(RootAdmission {
    owners: Vec::new(),
    waiters: Vec::new(),
    next_id: 0,
});
static ROOT_CHANGED: Condvar = Condvar::new();
static ROOT_NOTIFIED: tokio::sync::Notify = tokio::sync::Notify::const_new();
thread_local! {
    static METADATA_HELD: Cell<bool> = const { Cell::new(false) };
}
#[cfg(test)]
pub(super) static TEST_SERIAL: Mutex<()> = Mutex::new(());

pub(super) struct Gate {
    _local: MutexGuard<'static, ()>,
    _file: File,
    trace_owner: u64,
}
impl Drop for Gate {
    fn drop(&mut self) {
        crate::read_trace::Span::event("metadata_releasing", self.trace_owner);
        METADATA_HELD.set(false);
    }
}

struct RootOwner {
    id: u64,
    root: PathBuf,
    thread: ThreadId,
    trace: u64,
}
struct WaitingRoot {
    id: u64,
    root: PathBuf,
}
struct RootAdmission {
    owners: Vec<RootOwner>,
    waiters: Vec<WaitingRoot>,
    next_id: u64,
}
impl RootAdmission {
    fn id(&mut self) -> Result<u64, Error> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or("root admission ids exhausted")?;
        Ok(self.next_id)
    }
    fn reserve(&mut self, root: &Path, id: Option<u64>) -> Result<RootPermit, Error> {
        if self.owners.len() >= ROOT_LIMIT {
            return Err("active trust mutation quota exceeded".into());
        }
        let id = match id {
            Some(id) => id,
            None => self.id()?,
        };
        self.owners.push(RootOwner {
            id,
            root: root.into(),
            thread: std::thread::current().id(),
            trace: crate::read_trace::Span::current(),
        });
        crate::read_trace::Span::event("root_admitted", id);
        Ok(RootPermit {
            id,
            root: root.into(),
            wait_remaining: None,
            _thread: PhantomData,
        })
    }
    fn ordinary(
        &mut self,
        root: &Path,
        waiter: &mut Option<RootWaiter>,
    ) -> Result<Option<RootPermit>, Error> {
        // A metadata->root or root->root caller must never become a waiter.
        if METADATA_HELD.get()
            || self
                .owners
                .iter()
                .any(|owner| owner.thread == std::thread::current().id())
        {
            crate::read_trace::Span::event("root_order_refused", 0);
            return Err(Error::busy());
        }
        let owned = self.owners.iter().any(|owner| owner.root == root);
        if let Some(owner) = self.owners.iter().find(|owner| owner.root == root) {
            crate::read_trace::Span::event("root_wait_local_owner", owner.trace);
        }
        let first = self.waiters.iter().find(|waiting| waiting.root == root);
        let our_turn = first.is_none_or(|first| {
            waiter
                .as_ref()
                .is_some_and(|waiting| waiting.id == first.id)
        });
        if !owned && our_turn {
            let permit = self.reserve(root, waiter.as_ref().map(|waiting| waiting.id))?;
            if let Some(waiter) = waiter.as_mut() {
                self.waiters.retain(|waiting| waiting.id != waiter.id);
                waiter.registered = false;
            }
            return Ok(Some(permit));
        }
        if waiter.is_none() {
            if self.waiters.len() >= WAITER_LIMIT {
                return Err("ordinary root admission quota exceeded".into());
            }
            let id = self.id()?;
            self.waiters.push(WaitingRoot {
                id,
                root: root.into(),
            });
            *waiter = Some(RootWaiter {
                id,
                registered: true,
            });
        }
        Ok(None)
    }
}
fn roots() -> MutexGuard<'static, RootAdmission> {
    ROOTS.lock().unwrap_or_else(|error| error.into_inner())
}
fn root_changed() {
    ROOT_CHANGED.notify_all();
    ROOT_NOTIFIED.notify_waiters();
}
struct RootWaiter {
    id: u64,
    registered: bool,
}
impl Drop for RootWaiter {
    fn drop(&mut self) {
        if self.registered {
            roots().waiters.retain(|waiting| waiting.id != self.id);
            root_changed();
        }
    }
}
/// Process-local ownership before any constructor filesystem side effects.
/// This lease stays on its acquiring thread; it never lives in a returned Node.
pub(crate) struct RootPermit {
    id: u64,
    root: PathBuf,
    // Only ordinary construction can wait for the OS trust fence. Freeze the
    // allowance left after local admission: constructor CPU/filesystem work
    // between admission and attach is not lock contention.
    wait_remaining: Option<Duration>,
    _thread: PhantomData<Rc<()>>,
}
impl RootPermit {
    #[cfg(test)]
    pub(crate) fn has_waiter(&self) -> bool {
        roots()
            .waiters
            .iter()
            .any(|waiter| waiter.root == self.root)
    }
    pub(crate) fn try_acquire(root: &Path) -> Result<Self, Error> {
        let mut admission = roots();
        if admission.owners.iter().any(|owner| owner.root == root) {
            return Err(Error::busy());
        }
        admission.reserve(root, None)
    }
    pub(crate) fn acquire(root: &Path) -> Result<Self, Error> {
        Self::acquire_with_wait(root, OPEN_WAIT)
    }
    pub(crate) fn acquire_with_wait(root: &Path, wait: Duration) -> Result<Self, Error> {
        let mut trace = crate::read_trace::Span::new("root_admission_wait");
        trace.outcome("busy");
        let until = Instant::now() + wait;
        // The mutex guard drops before a registered waiter's cleanup can lock it.
        let mut waiter = None;
        let mut admission = roots();
        loop {
            if Instant::now() >= until {
                return Err(Error::busy());
            }
            if let Some(mut permit) = admission.ordinary(root, &mut waiter)? {
                permit.wait_remaining = Some(until.saturating_duration_since(Instant::now()));
                drop(admission);
                if permit.wait_remaining.is_some_and(|left| left.is_zero()) {
                    return Err(Error::busy());
                }
                trace.outcome("ok");
                return Ok(permit);
            }
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::busy());
            }
            admission = ROOT_CHANGED
                .wait_timeout(admission, remaining)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
    }
    pub(crate) async fn acquire_async(root: &Path) -> Result<Self, Error> {
        Self::acquire_async_with_wait(root, OPEN_WAIT).await
    }
    pub(crate) async fn acquire_async_with_wait(
        root: &Path,
        wait: Duration,
    ) -> Result<Self, Error> {
        let until = tokio::time::Instant::now() + wait;
        let mut waiter = None;
        loop {
            if tokio::time::Instant::now() >= until {
                return Err(Error::busy());
            }
            let notified = ROOT_NOTIFIED.notified();
            tokio::pin!(notified);
            // Register before checking the registry: release cannot be lost.
            notified.as_mut().enable();
            {
                let mut admission = roots();
                if tokio::time::Instant::now() >= until {
                    return Err(Error::busy());
                }
                let ready = admission.ordinary(root, &mut waiter)?;
                if let Some(mut permit) = ready {
                    permit.wait_remaining =
                        Some(until.saturating_duration_since(tokio::time::Instant::now()));
                    drop(admission);
                    if permit.wait_remaining.is_some_and(|left| left.is_zero()) {
                        return Err(Error::busy());
                    }
                    return Ok(permit);
                }
            }
            if tokio::time::timeout_at(until, notified).await.is_err() {
                return Err(Error::busy());
            }
        }
    }
    fn wait_for_lock(&mut self) -> Result<(), Error> {
        // Waiting while holding metadata would reverse the worker's order.
        // None belongs to control/transfer: it always remains a single try.
        if METADATA_HELD.get() {
            return Err(Error::busy());
        }
        let left = self
            .wait_remaining
            .filter(|left| !left.is_zero())
            .ok_or_else(Error::busy)?;
        let started = Instant::now();
        std::thread::sleep(left.min(Duration::from_millis(5)));
        let left = left.saturating_sub(started.elapsed());
        self.wait_remaining = Some(left);
        if left.is_zero() {
            return Err(Error::busy());
        }
        Ok(())
    }
    fn limit_wait_until(&mut self, until: Instant) -> Result<(), Error> {
        // Re-observing a publication is part of this metadata wait, not a
        // fresh constructor allowance. Include that work in the same budget.
        let left = self.wait_remaining.ok_or_else(Error::busy)?;
        let left = left.min(until.saturating_duration_since(Instant::now()));
        self.wait_remaining = Some(left);
        if left.is_zero() {
            return Err(Error::busy());
        }
        Ok(())
    }
    pub(crate) fn attach(self) -> Result<RootGate, Error> {
        let mut owned = RootGate {
            permit: self,
            file: None,
        };
        crate::read_trace::measure("trust_fence_wait", || owned.acquire_file(true))?;
        Ok(owned)
    }
}
impl Drop for RootPermit {
    fn drop(&mut self) {
        roots().owners.retain(|owner| owner.id != self.id);
        crate::read_trace::Span::event("root_released", self.id);
        root_changed();
    }
}
/// One local reservation owns bootstrap, including its metadata-lock handoff.
pub(crate) struct RootGate {
    permit: RootPermit,
    file: Option<File>,
}
impl RootGate {
    pub(crate) fn require_held(&self, root: &Path) -> Result<(), Error> {
        if self.permit.root != root || self.file.is_none() {
            return Err("trust mutation requires the matching root fence".into());
        }
        Ok(())
    }

    fn acquire_file(&mut self, wait: bool) -> Result<(), Error> {
        debug_assert!(self.file.is_none());
        if self
            .permit
            .wait_remaining
            .is_some_and(|left| left.is_zero() || (wait && METADATA_HELD.get()))
        {
            return Err(Error::busy());
        }
        let directory = self.permit.root.join(".khor/trust-mutation");
        private_dir(&directory)?;
        for (count, entry) in fs::read_dir(&directory).map_err(error)?.enumerate() {
            let entry = entry.map_err(error)?;
            if count >= 2 || !matches!(entry.file_name().to_str(), Some("gate" | "anchor.next")) {
                return Err("unknown trust mutation entry; reconciliation required".into());
            }
            check_file(&entry.path())?;
        }
        let file = open(&directory.join("gate"), true)?;
        if file.metadata().map_err(error)?.len() != 0 {
            return Err("unexpected trust mutation gate bytes".into());
        }
        loop {
            match file.khor_try_lock() {
                Ok(()) => {
                    self.file = Some(file);
                    return Ok(());
                }
                Err(FileTryLockError::WouldBlock) if wait => {
                    crate::read_trace::Span::event("trust_wait_external_or_unknown", 0);
                    self.permit.wait_for_lock()?;
                }
                Err(FileTryLockError::WouldBlock) => return Err(Error::busy()),
                Err(FileTryLockError::Error(why)) => return Err(error(why).into()),
            }
        }
    }
    pub(super) fn bootstrap_metadata(
        &mut self,
        root: &Path,
        mut needs_recovery: impl FnMut() -> Result<bool, Error>,
    ) -> Result<Option<Gate>, Error> {
        if self.permit.root != root || self.file.is_none() {
            return Err("bootstrap metadata needs its held root fence".into());
        }
        if METADATA_HELD.get() {
            return Err(Error::busy());
        }
        // The same owner keeps local admission and the cumulative allowance.
        // Never sleep for metadata while holding the physical root fence.
        let until = self.permit.wait_remaining.map(|left| Instant::now() + left);
        let mut waiting = false;
        self.file.take();
        let directory = root.join(".khor/doc-transfer-state");
        loop {
            if waiting {
                self.permit
                    .limit_wait_until(until.ok_or_else(Error::busy)?)?;
            }
            if let Some(metadata) = try_gate(&directory)? {
                // Workers use metadata -> root try0 too. Only the two leases
                // together admit journal loading or any recovery side effects.
                match self.acquire_file(false) {
                    Ok(()) => {
                        if waiting {
                            self.permit
                                .limit_wait_until(until.ok_or_else(Error::busy)?)?;
                        }
                        return Ok(Some(metadata));
                    }
                    Err(why) if why.kind == crate::proto::DocTransferFailure::Busy => {
                        drop(metadata);
                    }
                    Err(why) => return Err(why),
                }
            }
            let until = until.ok_or_else(Error::busy)?;
            waiting = true;
            self.permit.limit_wait_until(until)?;
            self.permit.wait_for_lock()?;
            self.acquire_file(true)?;
            self.permit.limit_wait_until(until)?;
            // A partial/renamed ordinary image can have settled while its
            // original metadata owner continues other work. Reuse the existing
            // conservative classifier, and only inspect it under the root fence.
            let pending = needs_recovery()?;
            self.permit.limit_wait_until(until)?;
            if !pending {
                return Ok(None);
            }
            self.file.take();
        }
    }
}
impl Drop for RootGate {
    fn drop(&mut self) {
        // Drop the OS lease before the permit retires its owner and wakes waiters.
        self.file.take();
    }
}
pub(crate) fn root_gate(root: &Path) -> Result<RootGate, Error> {
    RootPermit::try_acquire(root)?.attach()
}

/// The public anchor is old or new after process interruption, never a
/// truncated identity. The private next file is recovered only for this exact
/// requested value; unknown bytes are preserved for explicit reconciliation.
pub(crate) fn publish_anchor(root: &Path, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != 65 || bytes.last() != Some(&b'\n') {
        return Err("invalid public anchor publication".into());
    }
    let directory = root.join(".khor/trust-mutation");
    private_dir(&directory)?;
    let next = directory.join("anchor.next");
    let prefix = read_optional(&next)?;
    if let Some(prefix) = &prefix {
        if prefix.len() > bytes.len() || prefix.as_slice() != &bytes[..prefix.len()] {
            return Err("unknown anchor publication; reconciliation required".into());
        }
    }
    let mut file = if prefix.is_some() {
        open(&next, false)?
    } else {
        options().create_new(true).open(&next).map_err(error)?
    };
    file.write_all(bytes).map_err(error)?;
    file.sync_all().map_err(error)?;
    drop(file);
    check_file(&next)?;
    let target = root.join(".khor/root.pub");
    match fs::symlink_metadata(&target) {
        Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
            return Err("unsafe public anchor target".into());
        }
        Ok(_) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(error(e)),
    }
    fs::rename(next, target).map_err(error)
}

pub(super) enum BootstrapView {
    Images(Vec<Vec<u8>>),
    Recover,
}

pub(super) type ReaderDirectoryObject = Option<(u64, u64)>;

/// A physical directory proof for one bounded read-only resample. No gate or
/// writer is acquired; a missing/replaced/reparse directory cannot be followed.
pub(super) fn reader_directory_object(root: &Path) -> Result<ReaderDirectoryObject, String> {
    let metadata = match fs::symlink_metadata(root) {
        Ok(metadata) => metadata,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(error(why)),
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("unsafe transfer metadata directory".into());
    }
    private(&metadata)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Some((metadata.dev(), metadata.ino())))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
        };
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root)
            .map_err(error)?;
        let opened = file.metadata().map_err(error)?;
        if !opened.is_dir() || opened.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("unsafe transfer metadata directory".into());
        }
        private(&opened)?;
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 {
            return Err(error(std::io::Error::last_os_error()));
        }
        Ok(Some((
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        )))
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err("transfer metadata directory identity is unsupported".into())
    }
}

/// Read-only publication selector. `None` means a writer/recovery is in flight.
/// This does not authorize bootstrap or recovery and never acquires a lease.
/// A new selector is only reusable after its complete image has been validated.
pub(super) fn reader_stamp(root: &Path) -> Result<Option<[u8; 32]>, String> {
    match fs::symlink_metadata(root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Some(*blake3::hash(b"absent transfer journal").as_bytes()));
        }
        Err(why) => return Err(error(why)),
        Ok(metadata) => {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err("unsafe transfer metadata directory".into());
            }
            private(&metadata)?;
        }
    }
    for (count, entry) in fs::read_dir(root).map_err(error)?.enumerate() {
        let entry = entry.map_err(error)?;
        if count >= 3
            || !matches!(
                entry.file_name().to_str(),
                Some("gate" | "registry" | "registry.next")
            )
        {
            return Err("unrecognized transfer metadata file; reconciliation required".into());
        }
        if entry.file_name().to_str() == Some("registry.next") {
            return Ok(None);
        }
        let metadata = fs::symlink_metadata(entry.path()).map_err(error)?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err("unsafe transfer metadata file".into());
        }
        if entry.file_name().to_str() == Some("gate") {
            private(&metadata)?;
        } else {
            private_snapshot(&metadata)?;
        }
    }
    let path = root.join("registry");
    let mut options = options();
    options.write(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Some(*blake3::hash(b"absent transfer journal").as_bytes()));
        }
        Err(why) => return Err(error(why)),
    };
    let metadata = file.metadata().map_err(error)?;
    if !metadata.is_file() {
        return Err("transfer metadata control is not a file".into());
    }
    private_snapshot(&metadata)?;
    let mut header = [0; HEADER];
    (&mut file)
        .take(HEADER as u64)
        .read_exact(&mut header)
        .map_err(error)?;
    let length = u64::from_be_bytes(header[16..24].try_into().unwrap());
    if &header[..8] != MAGIC
        || u64::from_be_bytes(header[8..16].try_into().unwrap()) == 0
        || length > MAX_IMAGE as u64
        || metadata.len() != HEADER as u64 + length
    {
        return Err("invalid transfer metadata publication selector".into());
    }
    if root.join("registry.next").try_exists().map_err(error)? {
        return Ok(None);
    }
    let mut stamp = blake3::Hasher::new();
    stamp.update(&header);
    // The immutable-publication contract gives the header its meaning. Also
    // detect replacement/in-place corruption that retained an old header.
    for time in [metadata.modified(), metadata.created()] {
        if let Ok(time) = time {
            if let Ok(age) = time.duration_since(std::time::UNIX_EPOCH) {
                stamp.update(&age.as_nanos().to_be_bytes());
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        stamp.update(&metadata.dev().to_be_bytes());
        stamp.update(&metadata.ino().to_be_bytes());
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut information) } == 0 {
            return Err(error(std::io::Error::last_os_error()));
        }
        stamp.update(&information.dwVolumeSerialNumber.to_be_bytes());
        stamp.update(&information.nFileIndexHigh.to_be_bytes());
        stamp.update(&information.nFileIndexLow.to_be_bytes());
    }
    Ok(Some(*stamp.finalize().as_bytes()))
}

/// Atomic registry reads do not acquire/mutate a transfer owner. Before any
/// trust bootstrap, a critical intent must be recovered under both leases.
/// The caller holds the root fence: Ready writers need that same fence, while
/// ordinary receipt writers may still publish under their metadata lease.
pub(super) fn bootstrap_view(root: &Path) -> Result<BootstrapView, String> {
    match fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BootstrapView::Images(Vec::new()));
        }
        Err(e) => return Err(error(e)),
        Ok(metadata) => {
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err("unsafe transfer metadata directory".into());
            }
            private(&metadata)?;
        }
    }
    for (count, entry) in fs::read_dir(root).map_err(error)?.enumerate() {
        let entry = entry.map_err(error)?;
        if count >= 3
            || !matches!(
                entry.file_name().to_str(),
                Some("gate" | "registry" | "registry.next")
            )
        {
            return Err("unrecognized transfer metadata file; reconciliation required".into());
        }
        let metadata = match fs::symlink_metadata(entry.path()) {
            Ok(metadata) => metadata,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BootstrapView::Recover);
            }
            Err(why) => return Err(error(why)),
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err("unsafe transfer metadata file".into());
        }
        if entry.file_name().to_str() == Some("gate") {
            private(&metadata)?;
        } else {
            private_snapshot(&metadata)?;
        }
    }
    // Read next first. Reading only the committed image could miss the first
    // Ready intent left there by a dead writer. A rename between these reads
    // is deliberately ambiguous and goes through the locked recovery path.
    let next = read_snapshot(&root.join("registry.next"))?;
    #[cfg(test)]
    tests::publication_snapshot_read(root, next.as_deref());
    let current = read_snapshot(&root.join("registry"))?;
    let mut images = Vec::new();
    let generation = if let Some(bytes) = current {
        let (generation, body) = decode(&bytes)?;
        images.push(body.to_vec());
        generation
    } else {
        0
    };
    if let Some(bytes) = next {
        let Ok((next_generation, body)) = decode(&bytes) else {
            // Partial/unknown/corrupt publications keep Journal::load's exact
            // recovery and preservation rules; this view never removes them.
            return Ok(BootstrapView::Recover);
        };
        if generation.checked_add(1) != Some(next_generation) {
            return Ok(BootstrapView::Recover);
        }
        images.push(body.to_vec());
    }
    Ok(BootstrapView::Images(images))
}

#[cfg(test)]
pub(super) fn gate(root: &Path) -> Result<Gate, Error> {
    try_gate(root)?.ok_or_else(Error::busy)
}
pub(super) fn try_gate(root: &Path) -> Result<Option<Gate>, Error> {
    let local = match LOCAL.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(error)) => error.into_inner(),
        Err(TryLockError::WouldBlock) => {
            crate::read_trace::Span::event("metadata_wait_local_owner", 0);
            return Ok(None);
        }
    };
    private_dir(root)?;
    let file = open(root.join("gate").as_path(), true)?;
    if file.metadata().map_err(error)?.len() != 0 {
        return Err("unexpected transfer metadata gate bytes".to_owned().into());
    }
    match file.khor_try_lock() {
        Ok(()) => (),
        Err(FileTryLockError::WouldBlock) => {
            crate::read_trace::Span::event("metadata_wait_external_or_unknown", 0);
            return Ok(None);
        }
        Err(FileTryLockError::Error(why)) => return Err(error(why).into()),
    }
    METADATA_HELD.set(true);
    crate::read_trace::Span::event("metadata_acquired", crate::read_trace::Span::current());
    Ok(Some(Gate {
        _local: local,
        _file: file,
        trace_owner: crate::read_trace::Span::current(),
    }))
}

pub(super) struct Journal {
    root: PathBuf,
    generation: u64,
}

impl Journal {
    pub(super) fn load(
        root: &Path,
        validate: impl Fn(&[u8]) -> Result<(), String>,
    ) -> Result<(Self, Option<Vec<u8>>), String> {
        // Only three recognized controls; unknown files are never GC targets.
        for (count, entry) in fs::read_dir(root).map_err(error)?.enumerate() {
            if count >= 3 {
                return Err("transfer metadata has unexpected entries".into());
            }
            let entry = entry.map_err(error)?;
            if !matches!(
                entry.file_name().to_str(),
                Some("gate" | "registry" | "registry.next")
            ) {
                return Err("unrecognized transfer metadata file; reconciliation required".into());
            }
            check_file(&entry.path())?;
        }
        let current = read_optional(&root.join("registry"))?;
        let (mut generation, mut body) = match current {
            None => (0, None),
            Some(bytes) => {
                let (generation, body) = decode(&bytes)?;
                validate(body)?;
                (generation, Some(body.to_vec()))
            }
        };
        let next = root.join("registry.next");
        if let Some(bytes) = read_optional(&next)? {
            let expected = generation
                .checked_add(1)
                .ok_or("metadata generation overflow")?;
            let mut prefix = Vec::from(MAGIC.as_slice());
            prefix.extend_from_slice(&expected.to_be_bytes());
            if bytes[..bytes.len().min(prefix.len())] != prefix[..bytes.len().min(prefix.len())] {
                return Err(
                    "unrecognized metadata publication; preserve for reconciliation".into(),
                );
            }
            let partial = if bytes.len() < 24 {
                if bytes.len() > 16 {
                    let mut partial_length = [0u8; 8];
                    partial_length[..bytes.len() - 16].copy_from_slice(&bytes[16..]);
                    if u64::from_be_bytes(partial_length) > MAX_IMAGE as u64 {
                        return Err(
                            "invalid partial metadata length; preserve for reconciliation".into(),
                        );
                    }
                }
                true
            } else {
                let length = u64::from_be_bytes(bytes[16..24].try_into().unwrap());
                if length > MAX_IMAGE as u64 {
                    return Err("metadata publication exceeds budget".into());
                }
                bytes.len() < HEADER + length as usize
            };
            if partial {
                // This exact, private, unpublished next-generation control has
                // never returned success. Keep the previously committed image.
                // Bad complete checksums/unknown generations are NOT removed.
                check_file(&next)?;
                fs::remove_file(&next).map_err(error)?;
            } else {
                let (next_generation, next_body) = decode(&bytes)?;
                if next_generation != expected {
                    return Err("unexpected metadata generation".into());
                }
                validate(next_body)?;
                open(&next, false)?.sync_all().map_err(error)?;
                fs::rename(&next, root.join("registry")).map_err(error)?;
                generation = next_generation;
                body = Some(next_body.to_vec());
            }
        }
        Ok((
            Self {
                root: root.to_path_buf(),
                generation,
            },
            body,
        ))
    }

    pub(super) fn save(&mut self, body: &[u8]) -> Result<(), String> {
        if body.len() > MAX_IMAGE {
            return Err("document transfer metadata exceeds 32 MiB".into());
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("metadata generation overflow")?;
        let next = self.root.join("registry.next");
        let mut options = options();
        let mut file = options.create_new(true).open(&next).map_err(error)?;
        let mut header = Vec::from(MAGIC.as_slice());
        header.extend_from_slice(&generation.to_be_bytes());
        header.extend_from_slice(&(body.len() as u64).to_be_bytes());
        let mut checksum = blake3::Hasher::new();
        checksum.update(&header);
        checksum.update(body);
        header.extend_from_slice(checksum.finalize().as_bytes());
        file.write_all(&header).map_err(error)?;
        #[cfg(test)]
        tests::publication_header_written(&self.root);
        file.write_all(body).map_err(error)?;
        file.sync_all().map_err(error)?;
        drop(file);
        check_file(&next)?;
        #[cfg(all(test, unix))]
        crate::link::documents::query_concurrency_tests::publication_ready(
            &self.root,
            METADATA_HELD.get(),
            OPEN_WAIT,
            (&header, body),
        );
        #[cfg(test)]
        tests::publication_before_rename(&self.root);
        fs::rename(&next, self.root.join("registry")).map_err(error)?;
        self.generation = generation;
        Ok(())
    }
}

fn decode(bytes: &[u8]) -> Result<(u64, &[u8]), String> {
    if bytes.len() < HEADER || &bytes[..8] != MAGIC {
        return Err("invalid transfer metadata header".into());
    }
    let generation = u64::from_be_bytes(bytes[8..16].try_into().unwrap());
    let length = u64::from_be_bytes(bytes[16..24].try_into().unwrap());
    if generation == 0 || length > MAX_IMAGE as u64 || bytes.len() != HEADER + length as usize {
        return Err("invalid transfer metadata length or generation".into());
    }
    let body = &bytes[HEADER..];
    let mut checksum = blake3::Hasher::new();
    checksum.update(&bytes[..24]);
    checksum.update(body);
    if checksum.finalize().as_bytes() != &bytes[24..56] {
        return Err("transfer metadata checksum mismatch; preserve for reconciliation".into());
    }
    Ok((generation, body))
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::symlink_metadata(path) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(error(why)),
        Ok(_) => {}
    }
    let file = open(path, false)?;
    read_image(file).map(Some)
}

fn read_snapshot(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let mut options = options();
    options.write(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A replaced special file must not block before its type is checked.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(error(why)),
    };
    let metadata = file.metadata().map_err(error)?;
    if !metadata.is_file() {
        return Err("transfer metadata control is not a file".into());
    }
    private_snapshot(&metadata)?;
    read_image(file).map(Some)
}

fn read_image(file: File) -> Result<Vec<u8>, String> {
    if file.metadata().map_err(error)?.len() > (MAX_IMAGE + HEADER) as u64 {
        return Err("transfer metadata file exceeds budget".into());
    }
    let mut bytes = Vec::new();
    file.take((MAX_IMAGE + HEADER + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() > MAX_IMAGE + HEADER {
        return Err("transfer metadata file grew past budget".into());
    }
    Ok(bytes)
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    options
}

fn open(path: &Path, create: bool) -> Result<File, String> {
    let file = options().create(create).open(path).map_err(error)?;
    let metadata = file.metadata().map_err(error)?;
    private(&metadata)?;
    if !metadata.is_file() {
        return Err("transfer metadata control is not a file".into());
    }
    check_file(path)?;
    Ok(file)
}

fn check_file(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(error)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("unsafe transfer metadata file".into());
    }
    private(&metadata)
}

fn private_dir(path: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {}
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(why) => return Err(error(why)),
    }
    let metadata = fs::symlink_metadata(path).map_err(error)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("unsafe transfer metadata directory".into());
    }
    private(&metadata)
}

fn private_snapshot(metadata: &fs::Metadata) -> Result<(), String> {
    // Atomic registry replacement can unlink a read-only observer's inode.
    // Zero links is safe for this snapshot; extra links, owner/mode changes,
    // writers and lockfiles retain the original strict checks.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.is_file()
            && metadata.nlink() == 0
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o077 == 0
        {
            return Ok(());
        }
    }
    private(metadata)
}

fn private(metadata: &fs::Metadata) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
            || (metadata.is_file() && metadata.nlink() != 1)
        {
            return Err("transfer metadata must be owner-only without hard links".into());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("transfer metadata reparse point".into());
        }
    }
    Ok(())
}
fn error(why: std::io::Error) -> String {
    format!("document transfer metadata: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Outside(PathBuf);
    impl Drop for Outside {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "khor-doc-journal-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn image(generation: u64, body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::from(MAGIC.as_slice());
        bytes.extend_from_slice(&generation.to_be_bytes());
        bytes.extend_from_slice(&(body.len() as u64).to_be_bytes());
        let mut hash = blake3::Hasher::new();
        hash.update(&bytes);
        hash.update(body);
        bytes.extend_from_slice(hash.finalize().as_bytes());
        bytes.extend_from_slice(body);
        bytes
    }
    fn next(root: &Path, bytes: &[u8]) {
        let mut f = options()
            .create_new(true)
            .open(root.join("registry.next"))
            .unwrap();
        f.write_all(bytes).unwrap();
        f.sync_all().unwrap();
    }

    #[derive(Clone)]
    struct PublicationWindow {
        directory: PathBuf,
        partial: bool,
        finishes: bool,
        prepared: PathBuf,
        observed: PathBuf,
        committed: PathBuf,
        release: PathBuf,
    }
    static PUBLICATION_WINDOW: Mutex<Option<PublicationWindow>> = Mutex::new(None);

    fn signal(path: &Path) {
        match options().create_new(true).open(path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => panic!("owned publication signal: {error}"),
        }
    }

    fn await_signal(path: &Path) {
        let until = Instant::now() + Duration::from_secs(3);
        while !path.is_file() {
            assert!(
                Instant::now() < until,
                "owned publication checkpoint: {}",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pause_publication(directory: &Path, partial: bool) {
        let window = PUBLICATION_WINDOW
            .lock()
            .unwrap()
            .as_ref()
            .filter(|window| window.directory == directory && window.partial == partial)
            .cloned();
        if let Some(window) = window {
            signal(&window.prepared);
            await_signal(&window.observed);
        }
    }

    pub(super) fn publication_header_written(directory: &Path) {
        pause_publication(directory, true);
    }

    pub(super) fn publication_before_rename(directory: &Path) {
        pause_publication(directory, false);
    }

    pub(super) fn publication_snapshot_read(directory: &Path, bytes: Option<&[u8]>) {
        let window = {
            let mut slot = PUBLICATION_WINDOW.lock().unwrap();
            if !slot
                .as_ref()
                .is_some_and(|window| window.directory == directory)
            {
                return;
            }
            slot.take().unwrap()
        };
        let bytes = bytes.expect("reader must observe the actual pending publication");
        if window.partial {
            assert_eq!(
                bytes.len(),
                HEADER,
                "actual writer is between header and body writes"
            );
            assert!(u64::from_be_bytes(bytes[16..24].try_into().unwrap()) > 0);
        } else {
            decode(bytes).expect("reader captures a complete, checksum-valid next image");
        }
        if !window.finishes {
            return;
        }
        signal(&window.observed);
        await_signal(&window.committed);
    }

    struct HeldPublication {
        window: PublicationWindow,
        worker: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for HeldPublication {
        fn drop(&mut self) {
            PUBLICATION_WINDOW
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
            signal(&self.window.observed);
            signal(&self.window.release);
            if let Some(worker) = self.worker.take() {
                let result = worker.join();
                assert!(
                    result.is_ok() || std::thread::panicking(),
                    "publication owner panicked"
                );
            }
        }
    }

    fn query_rechecks_a_finished_publication(partial: bool) {
        query_during_publication(partial, true);
    }

    #[test]
    fn ordinary_publication_busy_does_not_retire_a_live_reader() {
        let _serial = TEST_SERIAL
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let fixture = Fixture::new();
        let node = std::sync::Arc::new(
            crate::Node::open_hosting(fixture.0.clone(), "reader-publication", false).unwrap(),
        );
        let context = crate::doc_transfer_state::Context {
            root: fixture.0.clone(),
            writer: 90001,
            local: node.device().0,
        };
        let mut initial = crate::doc_transfer_state::State::open(&context).unwrap();
        initial.save().unwrap();
        drop(initial);
        let _registration = crate::read_service::register(&node).unwrap();
        let reader = crate::read_service::open(&fixture.0).unwrap();
        assert_eq!(reader.finish(Ok(42)).unwrap(), 42);
        let directory = fixture.0.join(".khor/doc-transfer-state");
        let window = PublicationWindow {
            directory: directory.clone(),
            partial: false,
            finishes: false,
            prepared: fixture.0.join("ordinary-prepared"),
            observed: fixture.0.join("ordinary-observed"),
            committed: fixture.0.join("ordinary-committed"),
            release: fixture.0.join("ordinary-release"),
        };
        *PUBLICATION_WINDOW.lock().unwrap() = Some(window.clone());
        let worker_window = window.clone();
        let worker = std::thread::spawn(move || {
            let owner = open(&worker_window.directory.join("gate"), false).unwrap();
            owner.khor_try_lock().unwrap();
            let (mut journal, body) = Journal::load(&worker_window.directory, |bytes| {
                crate::doc_transfer_state::validate_records(bytes, context.local)
                    .map_err(String::from)
            })
            .unwrap();
            journal.save(&body.unwrap()).unwrap();
            signal(&worker_window.committed);
            await_signal(&worker_window.release);
            drop(owner);
        });
        let held = HeldPublication {
            window,
            worker: Some(worker),
        };
        await_signal(&held.window.prepared);
        // The real writer has a complete, valid ordinary publication pending.
        // It changes no owner, key, grant or signed roster, and still owns gate.
        let pending = reader.finish(Ok(42));
        signal(&held.window.observed);
        await_signal(&held.window.committed);
        let recovered = reader.finish(Ok(42));
        drop(held);
        assert!(
            pending.is_err(),
            "an unvalidated publication cannot return query data"
        );
        assert_eq!(pending.unwrap_err(), "document transfer state busy");
        assert_eq!(
            recovered.unwrap(),
            42,
            "ordinary publication cannot permanently revoke a reader"
        );
    }

    fn query_during_publication(partial: bool, finishes: bool) {
        let _serial = TEST_SERIAL
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let fixture = Fixture::new();
        let node =
            crate::Node::open_hosting(fixture.0.clone(), "publication-query", false).unwrap();
        let own_id = node.device_str().to_owned();
        let context = crate::doc_transfer_state::Context {
            root: fixture.0.clone(),
            // This fixture publishes empty, canonical transfer records only;
            // it never opens or changes a writer's CRDT document.
            writer: 90001,
            local: std::array::from_fn(|index| {
                u8::from_str_radix(&own_id[index * 2..index * 2 + 2], 16).unwrap()
            }),
        };
        let mut initial = crate::doc_transfer_state::State::open(&context).unwrap();
        initial.save().unwrap();
        drop(initial);
        let local = context.local;
        let anchor = fs::read(fixture.0.join(".khor/root.pub")).unwrap();
        let identity = fs::read(fixture.0.join(".khor/identity.key")).unwrap();
        drop(node);

        let directory = fixture.0.join(".khor/doc-transfer-state");
        let window = PublicationWindow {
            directory: directory.clone(),
            partial,
            finishes,
            prepared: fixture.0.join("writer-prepared"),
            observed: fixture.0.join("reader-observed"),
            committed: fixture.0.join("writer-committed"),
            release: fixture.0.join("release-writer"),
        };
        *PUBLICATION_WINDOW.lock().unwrap() = Some(window.clone());
        let worker_window = window.clone();
        let worker = std::thread::spawn(move || {
            // Separate file descriptions exercise the actual OS metadata lock,
            // as with a different process; no LOCAL mutex is held by this owner.
            let held = open(&worker_window.directory.join("gate"), false).unwrap();
            held.khor_try_lock().unwrap();
            let (mut journal, body) = Journal::load(&worker_window.directory, |bytes| {
                crate::doc_transfer_state::validate_records(bytes, local).map_err(String::from)
            })
            .unwrap();
            journal.save(&body.unwrap()).unwrap();
            signal(&worker_window.committed);
            await_signal(&worker_window.release);
            drop(held);
        });
        let held = HeldPublication {
            window,
            worker: Some(worker),
        };
        await_signal(&held.window.prepared);
        let started = Instant::now();
        let query = crate::Node::open_hosting(fixture.0.clone(), "publication-query", false);
        let elapsed = started.elapsed();
        let still_owned = open(&directory.join("gate"), false).unwrap();
        let writer_still_holds_metadata = matches!(
            still_owned.khor_try_lock(),
            Err(FileTryLockError::WouldBlock)
        );
        drop(still_owned);
        let pending_before_release = if finishes {
            None
        } else {
            Some(fs::read(directory.join("registry.next")).unwrap())
        };
        // Reap the real owner before any result assertion can unwind.
        drop(held);
        assert!(
            writer_still_holds_metadata,
            "query must finish before the original metadata owner exits"
        );
        if finishes {
            let query =
                query.expect("finished ordinary publication must not force metadata recovery");
            assert!(
                elapsed < OPEN_WAIT,
                "query spent the lock budget after publication finished"
            );
            assert_eq!(query.device_str(), own_id);
        } else {
            let error = query
                .err()
                .expect("an unpublished image still requires recovery");
            assert!(error.contains("document transfer state busy"));
            assert!(elapsed >= OPEN_WAIT && elapsed < OPEN_WAIT + Duration::from_millis(500));
            assert_eq!(
                pending_before_release.unwrap().len(),
                HEADER,
                "query must not discard or publish the held partial image"
            );
        }
        assert_eq!(fs::read(fixture.0.join(".khor/root.pub")).unwrap(), anchor);
        assert_eq!(
            fs::read(fixture.0.join(".khor/identity.key")).unwrap(),
            identity
        );
        assert!(!directory.join("registry.next").exists());
        eprintln!(
            "[N-PUBLICATION-RECHECK] partial={partial} finishes={finishes} elapsed_ms={} writer_still_owned=true identity_and_anchor_unchanged=true",
            elapsed.as_millis()
        );
    }

    #[test]
    fn query_rechecks_a_next_image_renamed_between_snapshot_reads() {
        query_rechecks_a_finished_publication(false);
    }

    #[test]
    fn query_rechecks_a_partial_publication_that_finishes_while_metadata_is_owned() {
        query_rechecks_a_finished_publication(true);
    }

    #[test]
    fn query_still_refuses_an_unfinished_publication_within_the_original_budget() {
        query_during_publication(true, false);
    }

    #[test]
    fn metadata_rechecks_charge_the_remaining_budget_and_never_delay_control() {
        let _serial = TEST_SERIAL
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let fixture = Fixture::new();
        private_trust_root(&fixture.0);
        let directory = fixture.0.join(".khor/doc-transfer-state");
        private_dir(&directory).unwrap();
        for settled in [false, true] {
            let mut held = Some(open(&directory.join("gate"), true).unwrap());
            held.as_ref().unwrap().khor_try_lock().unwrap();
            let mut root = RootPermit::acquire(&fixture.0).unwrap().attach().unwrap();
            let mut observations = 0;
            let started = Instant::now();
            let result = root.bootstrap_metadata(&fixture.0, || {
                assert!(!METADATA_HELD.get());
                let fence = open(&fixture.0.join(".khor/trust-mutation/gate"), false).unwrap();
                assert!(
                    matches!(fence.khor_try_lock(), Err(FileTryLockError::WouldBlock)),
                    "every recheck requires its real root fence"
                );
                observations += 1;
                if observations > 1 {
                    return Err("expired metadata observation was retried".into());
                }
                // Exceed the actual allowance inside one observation. The
                // next result must reject expiry, even if publication settles
                // and the metadata lease becomes free before that result.
                // A scheduler or filesystem stall may delay returning from
                // this work; it must never admit another observation/success.
                std::thread::sleep(OPEN_WAIT);
                if settled {
                    drop(held.take());
                }
                Ok(!settled)
            });
            let why = result.err().map(|error| error.kind);
            let remaining = root.permit.wait_remaining;
            drop(root);
            drop(held);
            assert_eq!(why, Some(crate::proto::DocTransferFailure::Busy));
            assert_eq!(observations, 1, "expiry cannot replenish the allowance");
            assert_eq!(remaining, Some(Duration::ZERO));
            eprintln!(
                "[N-METADATA-DEADLINE] settled={settled} observations={observations} elapsed_ms={} remaining_zero=true",
                started.elapsed().as_millis()
            );
        }
        let held = open(&directory.join("gate"), false).unwrap();
        held.khor_try_lock().unwrap();
        let mut control = root_gate(&fixture.0).unwrap();
        assert!(control.permit.wait_remaining.is_none());
        let mut called = false;
        let started = Instant::now();
        let result = control.bootstrap_metadata(&fixture.0, || {
            called = true;
            Ok(false)
        });
        assert_eq!(
            result.err().unwrap().kind,
            crate::proto::DocTransferFailure::Busy
        );
        assert!(!called, "try0 control must not become a snapshot waiter");
        assert!(control.permit.wait_remaining.is_none());
        eprintln!(
            "[N-METADATA-CONTROL] observations=0 no_wait_allowance=true elapsed_ms={}",
            started.elapsed().as_millis()
        );
        drop(control);
        drop(held);
    }
    #[test]
    fn a_complete_unpublished_image_recovers_and_every_partial_prefix_keeps_the_committed_image() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for length in 0..HEADER + 7 {
            let fixture = Fixture::new();
            let _gate = gate(&fixture.0).unwrap();
            let (mut journal, _) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
            journal.save(b"previous").unwrap();
            let candidate = image(2, b"current");
            next(&fixture.0, &candidate[..length]);
            let (_, body) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
            assert_eq!(body.as_deref(), Some(b"previous".as_slice()));
            assert!(!fixture.0.join("registry.next").exists());
        }
        let fixture = Fixture::new();
        let _gate = gate(&fixture.0).unwrap();
        let (mut journal, _) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
        journal.save(b"previous").unwrap();
        next(&fixture.0, &image(2, b"current"));
        let (_, body) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
        assert_eq!(body.as_deref(), Some(b"current".as_slice()));
    }
    #[test]
    fn complete_corruption_unknown_files_and_semantically_bad_publications_are_preserved() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for case in 0..3 {
            let fixture = Fixture::new();
            let _gate = gate(&fixture.0).unwrap();
            let (mut journal, _) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
            journal.save(b"previous").unwrap();
            let previous = fs::read(fixture.0.join("registry")).unwrap();
            let mut bytes = image(2, b"current");
            match case {
                0 => bytes[24] ^= 1,
                1 => {
                    fs::write(fixture.0.join("unknown"), b"keep").unwrap();
                }
                _ => {}
            }
            next(&fixture.0, &bytes);
            assert!(
                Journal::load(&fixture.0, |body| if case == 2 && body == b"current" {
                    Err("semantic rejection".into())
                } else {
                    Ok(())
                })
                .is_err()
            );
            assert_eq!(fs::read(fixture.0.join("registry.next")).unwrap(), bytes);
            assert_eq!(fs::read(fixture.0.join("registry")).unwrap(), previous);
        }
    }
    #[cfg(unix)]
    #[test]
    fn an_atomic_registry_replacement_keeps_the_opened_read_snapshot_valid() {
        use std::os::unix::fs::MetadataExt;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let _gate = gate(&fixture.0).unwrap();
        let (mut journal, _) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
        journal.save(b"previous").unwrap();
        let opened = options().open(fixture.0.join("registry")).unwrap();
        journal.save(b"current").unwrap();
        let metadata = opened.metadata().unwrap();
        assert_eq!(
            metadata.nlink(),
            0,
            "real atomic replacement unlinked the old inode"
        );
        assert_eq!(metadata.mode() & 0o077, 0);
        assert_eq!(metadata.uid(), unsafe { libc::geteuid() });
        assert_ne!(
            metadata.ino(),
            fs::metadata(fixture.0.join("registry")).unwrap().ino()
        );
        assert!(
            private_snapshot(&metadata).is_ok(),
            "a private opened read snapshot is still valid after replacement"
        );
        assert!(
            private(&metadata).is_err(),
            "writers must still require exactly one live pathname link"
        );
        let mut bytes = Vec::new();
        (&opened).read_to_end(&mut bytes).unwrap();
        assert_eq!(decode(&bytes).unwrap(), (1, b"previous".as_slice()));
    }
    #[cfg(unix)]
    #[test]
    fn read_snapshots_still_refuse_hard_links_symlinks_and_public_files() {
        use std::os::unix::{
            ffi::OsStrExt,
            fs::{PermissionsExt, symlink},
        };
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let _gate = gate(&fixture.0).unwrap();
        let (mut journal, _) = Journal::load(&fixture.0, |_| Ok(())).unwrap();
        journal.save(b"private").unwrap();
        let registry = fixture.0.join("registry");
        let original = fs::read(&registry).unwrap();
        let linked = fixture.0.join("registry.next");
        fs::hard_link(&registry, &linked).unwrap();
        assert!(read_snapshot(&registry).is_err());
        fs::remove_file(&linked).unwrap();
        symlink(&registry, &linked).unwrap();
        assert!(read_snapshot(&linked).is_err());
        fs::remove_file(&linked).unwrap();
        fs::set_permissions(&registry, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_snapshot(&registry).is_err());
        fs::set_permissions(&registry, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_snapshot(&registry).unwrap(), Some(original.clone()));
        let fifo = fixture.0.join("registry.next");
        let path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        assert!(
            read_snapshot(&fifo).is_err(),
            "a FIFO must fail without waiting for a writer"
        );
        fs::remove_file(&fifo).unwrap();
        assert_eq!(fs::read(&registry).unwrap(), original);
    }
    #[cfg(unix)]
    #[test]
    fn metadata_links_never_touch_their_targets() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        use std::os::unix::fs::symlink;
        for hard in [false, true] {
            let fixture = Fixture::new();
            let _gate = gate(&fixture.0).unwrap();
            let target = fixture.0.with_extension("outside");
            let mut file = options().create_new(true).open(&target).unwrap();
            let _outside = Outside(target.clone());
            file.write_all(b"preserve outside target").unwrap();
            drop(file);
            let linked = fixture.0.join("registry.next");
            if hard {
                fs::hard_link(&target, &linked).unwrap();
            } else {
                symlink(&target, &linked).unwrap();
            }
            assert!(Journal::load(&fixture.0, |_| Ok(())).is_err());
            assert_eq!(fs::read(&target).unwrap(), b"preserve outside target");
            assert!(fs::symlink_metadata(&linked).is_ok());
            fs::remove_file(&linked).unwrap();
            fs::remove_file(&target).unwrap();
        }
    }
    #[test]
    fn read_trace_identifies_local_holder_timeout_and_recovery() {
        let _trace_serial = crate::read_trace::TEST_TRACE_SERIAL
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _capture = crate::read_trace::test_trace();
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let mut owner = crate::read_trace::Span::new("fixture_sync_owner");
        let owner_id = crate::read_trace::Span::current();
        let held = RootPermit::acquire(&fixture.0).unwrap();
        let root = fixture.0.clone();
        let (failed, waiter_id) = std::thread::spawn(move || {
            let _capture = crate::read_trace::test_trace();
            let mut waiter = crate::read_trace::Span::new("fixture_list_waiter");
            let id = crate::read_trace::Span::current();
            let failed = RootPermit::acquire_with_wait(&root, Duration::from_millis(30))
                .err()
                .is_some_and(|error| error.kind == crate::proto::DocTransferFailure::Busy);
            waiter.outcome(if failed { "busy" } else { "unexpected" });
            (failed, id)
        })
        .join()
        .unwrap();
        drop(held);
        owner.outcome("ok");
        drop(owner);
        let recovered = RootPermit::acquire(&fixture.0).unwrap();
        drop(recovered);
        assert!(failed);
        let rows = crate::read_trace::snapshot();
        let admission = rows
            .iter()
            .find(|row| row.parent == owner_id && row.stage == "root_admission_wait")
            .unwrap();
        assert!(
            rows.iter()
                .any(|row| row.stage == "root_wait_local_owner" && row.related == admission.id)
        );
        assert!(
            rows.iter()
                .any(|row| row.id == waiter_id && row.event == "busy")
        );
        // Export only this fixture's anonymous records, never the temp path.
        for row in rows.into_iter().filter(|row| row.id >= owner_id) {
            eprintln!("KHOR_READ_TRACE {}", serde_json::to_string(&row).unwrap());
        }
    }

    #[test]
    fn ordinary_open_waits_for_a_same_root_control_lease_then_reuses_its_anchor() {
        use std::sync::mpsc;
        use std::time::Duration;

        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let first = crate::Node::open_hosting(fixture.0.clone(), "ordinary-open", false).unwrap();
        assert!(first.root_born());
        let anchor = fs::read(fixture.0.join(".khor/root.pub")).unwrap();
        assert!(!anchor.is_empty());
        drop(first);

        let control = root_gate(&fixture.0).unwrap();
        let root = fixture.0.clone();
        let (started_tx, started_rx) = mpsc::channel();
        let (proceed_tx, proceed_rx) = mpsc::channel();
        let (attempting_tx, attempting_rx) = mpsc::channel();
        let (returned_tx, returned_rx) = mpsc::channel();
        let handshake = Duration::from_secs(2);
        let worker = std::thread::spawn(move || {
            let _ = started_tx.send(());
            if proceed_rx.recv_timeout(handshake).is_err() {
                return Err("ordinary-open worker did not receive its start handshake".to_owned());
            }
            let _ = attempting_tx.send(());
            let opened =
                crate::Node::open_hosting(root.clone(), "ordinary-open", false).and_then(|node| {
                    let anchor =
                        fs::read(root.join(".khor/root.pub")).map_err(|error| error.to_string())?;
                    Ok((node.root_born(), anchor))
                });
            let _ = returned_tx.send(opened.clone());
            opened
        });

        let started = started_rx.recv_timeout(handshake).is_ok();
        let proceeded = started && proceed_tx.send(()).is_ok();
        drop(proceed_tx);
        let attempting = proceeded && attempting_rx.recv_timeout(handshake).is_ok();
        let early = if attempting {
            Some(returned_rx.recv_timeout(Duration::from_millis(100)))
        } else {
            None
        };
        // Always release the actual owner and join before any assertion can unwind.
        drop(control);
        let joined = worker.join();
        match &early {
            Some(Ok(Err(error))) => eprintln!("Q039_EARLY_OPEN_ERROR: {error}"),
            Some(Ok(Ok(_))) => eprintln!("Q039_EARLY_OPEN_RETURNED_OK"),
            Some(Err(mpsc::RecvTimeoutError::Timeout)) => {
                eprintln!("Q039_HELD_WINDOW_TIMEOUT_AFTER_ATTEMPT_HANDSHAKE");
            }
            Some(Err(mpsc::RecvTimeoutError::Disconnected)) => {
                eprintln!("Q039_OPEN_WORKER_DISCONNECTED");
            }
            None => eprintln!("Q039_OPEN_ATTEMPT_HANDSHAKE_MISSING"),
        }
        assert!(
            started && proceeded && attempting,
            "ordinary-open handshake did not complete"
        );
        assert!(
            matches!(early, Some(Err(mpsc::RecvTimeoutError::Timeout))),
            "ordinary Node open returned while the same-root control lease was held: {early:?}"
        );
        let (born, reopened_anchor) = joined
            .expect("ordinary-open worker panicked")
            .expect("ordinary Node open failed after the control lease was released");
        assert!(!born, "ordinary reopening must not create another root");
        assert_eq!(
            reopened_anchor, anchor,
            "ordinary reopening changed the trust anchor"
        );
    }

    fn private_trust_root(root: &Path) {
        private_dir(root).unwrap();
        private_dir(&root.join(".khor")).unwrap();
    }

    struct HeldRoot {
        release: Option<std::sync::mpsc::Sender<()>>,
        worker: Option<std::thread::JoinHandle<()>>,
    }
    impl HeldRoot {
        fn new(root: PathBuf) -> Self {
            private_trust_root(&root);
            let (held_tx, held_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let worker = std::thread::spawn(move || {
                let _gate = root_gate(&root).unwrap();
                let _ = held_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(10));
            });
            let held = Self {
                release: Some(release_tx),
                worker: Some(worker),
            };
            assert!(held_rx.recv_timeout(Duration::from_secs(2)).is_ok());
            held
        }
    }
    impl Drop for HeldRoot {
        fn drop(&mut self) {
            if let Some(release) = self.release.take() {
                let _ = release.send(());
            }
            if let Some(worker) = self.worker.take() {
                let joined = worker.join();
                assert!(
                    joined.is_ok() || std::thread::panicking(),
                    "root owner panicked"
                );
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_async_open_retires_its_waiter_and_a_late_notification_cannot_construct() {
        use std::task::Poll;
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let held = HeldRoot::new(fixture.0.clone());
        let mut cancelled = Box::pin(crate::Node::open_hosting_async(
            fixture.0.clone(),
            "cancelled-open".into(),
            false,
        ));
        fn require_send<T: Send>(_: &T) {}
        require_send(&cancelled);
        assert!(matches!(futures::poll!(cancelled.as_mut()), Poll::Pending));
        drop(cancelled);
        assert!(!fixture.0.join(".khor/identity.key").exists());
        // The canceled request must not consume one of the fixed64 waiter slots.
        let mut pending = Vec::new();
        for _ in 0..64 {
            let mut opening = Box::pin(crate::Node::open_hosting_async(
                fixture.0.clone(),
                "queued-open".into(),
                false,
            ));
            assert!(matches!(futures::poll!(opening.as_mut()), Poll::Pending));
            pending.push(opening);
        }
        let overflow =
            crate::Node::open_hosting_async(fixture.0.clone(), "over-quota".into(), false).await;
        assert!(
            overflow
                .err()
                .expect("the65th waiter must be refused")
                .contains("quota")
        );
        drop(pending);
        assert!(!fixture.0.join(".khor/identity.key").exists());
        drop(held);
        let reopened =
            crate::Node::open_hosting_async(fixture.0.clone(), "admitted-open".into(), false)
                .await
                .unwrap();
        assert!(reopened.root_born());
        assert!(
            reopened
                .devices()
                .unwrap()
                .iter()
                .any(|device| device.id == reopened.device_str())
        );
        drop(reopened);

        let expired = Fixture::new();
        let held = HeldRoot::new(expired.0.clone());
        let mut opening = Box::pin(crate::Node::open_hosting_async(
            expired.0.clone(),
            "expired-open".into(),
            false,
        ));
        assert!(matches!(futures::poll!(opening.as_mut()), Poll::Pending));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        // Notify after the fixed deadline, before polling the waiting future again.
        drop(held);
        assert!(
            opening.await.is_err(),
            "a late free root extended the admission deadline"
        );
        assert!(!expired.0.join(".khor/identity.key").exists());
    }

    #[test]
    fn ordinary_admission_does_not_charge_nonwaiting_constructor_work() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        private_trust_root(&fixture.0);
        let directory = fixture.0.join(".khor/trust-mutation");
        private_dir(&directory).unwrap();
        let path = directory.join("gate");
        // Physical lock proof, not a warmed constructor or a Node retry.
        let free = open(&path, true).unwrap();
        free.khor_try_lock()
            .expect("new private OS gate is unowned");
        drop(free);
        let admitted = RootPermit::acquire(&fixture.0).unwrap();
        let started = Instant::now();
        // Deliberately model slow CPU/filesystem initialization between the
        // actual admission and attach. Nobody contends or waits for any lock.
        std::thread::sleep(OPEN_WAIT + Duration::from_millis(50));
        assert!(started.elapsed() >= OPEN_WAIT);
        assert!(!METADATA_HELD.get());
        let free = open(&path, false).unwrap();
        free.khor_try_lock()
            .expect("the same physical gate remains unowned");
        drop(free);
        let attached = admitted.attach();
        eprintln!(
            "[N-NONWAIT] physical_gate_free=true metadata_held=false delay_ms={} attached={}",
            started.elapsed().as_millis(),
            attached.is_ok()
        );
        assert!(
            attached.is_ok(),
            "nonwaiting constructor work consumed the lock waiting allowance: {:?}",
            attached.err()
        );
    }

    #[test]
    fn ordinary_attach_spends_only_remaining_wait_and_control_never_waits() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        private_trust_root(&fixture.0);
        drop(root_gate(&fixture.0).unwrap());
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(fixture.0.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.khor_try_lock().unwrap();

        let mut expired = RootPermit::acquire(&fixture.0).unwrap();
        assert!(
            expired.wait_remaining.is_some(),
            "ordinary admission must retain its remaining allowance"
        );
        // An actually exhausted local-admission allowance may not be restarted
        // by attach. Constructor elapsed time alone does not exhaust it.
        expired.wait_remaining = Some(Duration::ZERO);
        let started = Instant::now();
        let error = expired
            .attach()
            .err()
            .expect("held OS fence with exhausted budget");
        assert_eq!(error.kind, crate::proto::DocTransferFailure::Busy);
        assert!(
            started.elapsed() < OPEN_WAIT,
            "attach reset the admission budget"
        );

        // OS contention receives only what local admission left, not a fresh
        // OPEN_WAIT. A held physical file makes the timeout decision exact.
        let mut partly_spent = RootPermit::acquire(&fixture.0).unwrap();
        let remaining = Duration::from_millis(20);
        partly_spent.wait_remaining = Some(remaining);
        let started = Instant::now();
        assert_eq!(
            partly_spent.attach().err().unwrap().kind,
            crate::proto::DocTransferFailure::Busy
        );
        assert!(started.elapsed() >= remaining);
        assert!(started.elapsed() < OPEN_WAIT, "OS wait reset the allowance");

        let control = RootPermit::try_acquire(&fixture.0).unwrap();
        assert!(control.wait_remaining.is_none());
        let started = Instant::now();
        assert_eq!(
            control.attach().err().unwrap().kind,
            crate::proto::DocTransferFailure::Busy
        );
        assert!(
            started.elapsed() < OPEN_WAIT,
            "control waited for the OS gate"
        );

        let ordinary = RootPermit::acquire(&fixture.0).unwrap();
        let metadata = gate(&fixture.0.join("metadata")).unwrap();
        let started = Instant::now();
        assert_eq!(
            ordinary.attach().err().unwrap().kind,
            crate::proto::DocTransferFailure::Busy
        );
        assert!(
            started.elapsed() < OPEN_WAIT,
            "metadata -> root waited after admission"
        );
        drop(metadata);
        drop(file);

        // Exhaustion is checked even for a free gate. This is spent lock wait,
        // not the old absolute idle-deadline premise corrected by the gap test.
        let mut expired_free = RootPermit::acquire(&fixture.0).unwrap();
        expired_free.wait_remaining = Some(Duration::ZERO);
        assert_eq!(
            expired_free
                .attach()
                .err()
                .expect("expired even when free")
                .kind,
            crate::proto::DocTransferFailure::Busy
        );
        drop(root_gate(&fixture.0).unwrap());

        let mut joint = root_gate(&fixture.0).unwrap();
        let other = fixture.0.join("different-root");
        assert!(joint.bootstrap_metadata(&other, || Ok(true)).is_err());
        assert!(!other.exists(), "mismatched root created metadata");
        let metadata = joint
            .bootstrap_metadata(&fixture.0, || Ok(true))
            .unwrap()
            .unwrap();
        assert!(METADATA_HELD.get());
        let same_file = open(&fixture.0.join(".khor/trust-mutation/gate"), false).unwrap();
        assert!(matches!(
            same_file.khor_try_lock(),
            Err(FileTryLockError::WouldBlock)
        ));
        drop(metadata);
        assert!(!METADATA_HELD.get());
        assert!(matches!(
            same_file.khor_try_lock(),
            Err(FileTryLockError::WouldBlock)
        ));
        drop(joint);
        same_file
            .khor_try_lock()
            .expect("joint owner released the OS fence");
    }

    #[test]
    fn ordinary_reentry_and_deadline_preserve_control_and_external_try_leases() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        private_trust_root(&fixture.0);
        let nested = fixture.0.join("nested");
        {
            let _owner = root_gate(&fixture.0).unwrap();
            assert!(crate::Node::open_hosting(fixture.0.clone(), "reentry", false).is_err());
            assert!(crate::Node::open_hosting(nested.clone(), "other-root", false).is_err());
            assert!(!nested.exists());
        }
        {
            let _metadata = gate(&fixture.0.join("metadata")).unwrap();
            assert!(crate::Node::open_hosting(nested.clone(), "metadata-owner", false).is_err());
            assert!(!nested.exists());
        }
        let without_runtime = fixture.0.join("without-runtime");
        let missing = futures::executor::block_on(crate::Node::open_async(without_runtime.clone()));
        assert!(
            missing
                .err()
                .expect("async opening requires an existing runtime")
                .contains("Tokio runtime")
        );
        assert!(!without_runtime.exists());

        let held = HeldRoot::new(fixture.0.clone());
        let started = Instant::now();
        assert!(crate::Node::try_open(fixture.0.clone()).is_err());
        assert!(
            started.elapsed() < OPEN_WAIT,
            "control construction entered the ordinary queue"
        );
        let root = fixture.0.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let started = Instant::now();
            let opened = crate::Node::open_hosting(root, "deadline-open", false).map(drop);
            let _ = done_tx.send((opened.clone(), started.elapsed()));
            opened
        });
        let timed = done_rx.recv_timeout(Duration::from_secs(3));
        drop(held);
        let joined = worker.join();
        let (opened, elapsed) =
            timed.expect("ordinary admission did not reach its finite deadline");
        assert!(opened.is_err());
        assert!(
            elapsed >= OPEN_WAIT,
            "ordinary construction failed instead of waiting"
        );
        assert!(joined.expect("ordinary worker panicked").is_err());
        assert!(!fixture.0.join(".khor/identity.key").exists());

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(fixture.0.join(".khor/trust-mutation/gate"))
            .unwrap();
        file.khor_try_lock().unwrap();
        let permit = RootPermit::acquire(&fixture.0).unwrap();
        let error = permit
            .attach()
            .err()
            .expect("an unknown OS owner remains fail-closed");
        assert_eq!(error.kind, crate::proto::DocTransferFailure::Busy);
        drop(file);
        drop(root_gate(&fixture.0).unwrap());
    }

    #[test]
    fn node_opening_on_a_multithread_localset_keeps_sync_async_and_try_as_results() {
        let _serial = TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let fixture = Fixture::new();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(tokio::task::LocalSet::new().run_until(async {
            let first = crate::Node::open_hosting(fixture.0.clone(), "local-open", false).unwrap();
            assert!(first.root_born());
            let anchor = fs::read(fixture.0.join(".khor/root.pub")).unwrap();
            drop(first);
            let reopened =
                crate::Node::open_hosting_async(fixture.0.clone(), "local-open".into(), false)
                    .await
                    .unwrap();
            assert!(!reopened.root_born());
            assert_eq!(fs::read(fixture.0.join(".khor/root.pub")).unwrap(), anchor);
            drop(reopened);
            let _control = root_gate(&fixture.0).unwrap();
            assert!(crate::Node::try_open(fixture.0.clone()).is_err());
        }));
    }
}
