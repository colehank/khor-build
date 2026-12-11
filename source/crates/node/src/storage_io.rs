//! Admission and file work must never borrow a network runtime worker.
//! A job retains its seat until the synchronous call actually returns.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use khor_catalog::msg;
use tokio::sync::{Semaphore, oneshot};

const CONTROL_WITHIN: Duration = Duration::from_secs(2);
const NETWORK_FILE_WITHIN: Duration = Duration::from_secs(3);
const NETWORK_FILE_WORKERS: usize = 4;
const RECEIPTS_WITHIN: Duration = Duration::from_millis(150);
const WORKER_IDLE: Duration = Duration::from_secs(10);

type Job = Box<dyn FnOnce() + Send>;

pub(crate) struct StorageIo {
    pub(crate) control: Lane,
    pub(crate) observations: Lane,
    pub(crate) routing: Lane,
    pub(crate) receipts: Lane,
    pub(crate) agent_files: Lane,
    pub(crate) transfers: Lane,
    pub(crate) pause_flags: Lane,
    local_files: Lane,
    network_files: Lane,
    network_file_slices: Arc<Semaphore>,
    mounts: Vec<Mount>,
}

impl Default for StorageIo {
    fn default() -> Self {
        Self {
            control: Lane::new("khor-storage-control", 8, Some(CONTROL_WITHIN)),
            observations: Lane::new("khor-storage-observations", 4, Some(CONTROL_WITHIN)),
            routing: Lane::new("khor-storage-routing", 4, Some(CONTROL_WITHIN)),
            receipts: Lane::new("khor-storage-receipts", 2, Some(RECEIPTS_WITHIN)),
            agent_files: Lane::new("khor-agent-files", 2, None),
            transfers: Lane::new("khor-storage-pull", 4, None),
            pause_flags: Lane::new("khor-pause-flags", 1, None),
            local_files: Lane::new("khor-storage-local", 16, None),
            network_files: Lane::new(
                "khor-storage-network",
                NETWORK_FILE_WORKERS,
                Some(NETWORK_FILE_WITHIN),
            ),
            network_file_slices: Arc::new(Semaphore::new(NETWORK_FILE_WORKERS - 1)),
            mounts: mounts(),
        }
    }
}

impl StorageIo {
    pub(crate) fn for_node(root: &Path, generation: Arc<OnceLock<u64>>) -> Self {
        let owner = Arc::new(StorageOwner {
            root: root.to_path_buf(),
            generation,
        });
        let mut io = Self::default();
        for lane in [
            &mut io.control,
            &mut io.observations,
            &mut io.routing,
            &mut io.receipts,
            &mut io.agent_files,
            &mut io.transfers,
            &mut io.pause_flags,
            &mut io.local_files,
            &mut io.network_files,
        ] {
            lane.owner = Some(owner.clone());
        }
        io
    }

    pub(crate) fn file(&self, path: &str) -> &Lane {
        let home;
        let path = if path.is_empty() {
            home = std::env::home_dir();
            home.as_deref().unwrap_or_else(|| Path::new(""))
        } else {
            Path::new(path)
        };
        if self.network_path(path) {
            &self.network_files
        } else {
            &self.local_files
        }
    }

    pub(crate) fn move_file(&self, from: &str, to: &str) -> &Lane {
        if self.network_path(Path::new(from)) || self.network_path(Path::new(to)) {
            &self.network_files
        } else {
            &self.local_files
        }
    }

    pub(crate) async fn read_slice(
        &self,
        path: String,
        offset: u64,
    ) -> Result<(u64, u64, Vec<u8>), String> {
        let network = self.network_path(Path::new(&path));
        let read = move || crate::files::read_slice(&path, offset);
        if !network {
            return self.local_files.read(read).await;
        }
        // A pull can offer eight slices at once. Wait within the existing
        // file deadline and reserve a worker for directory and metadata reads.
        let within = self.network_files.within.unwrap_or(NETWORK_FILE_WITHIN);
        let by = tokio::time::Instant::now() + within;
        crate::deadline::scope(by, async {
            let busy = || msg::storage_io_busy().to_owned();
            let seat = crate::deadline::wait(
                crate::deadline::current(),
                self.network_file_slices.clone().acquire_owned(),
            )
            .await
            .map_err(|_| busy())?
            .map_err(|_| busy())?;
            self.network_files
                .admit(move || {
                    let _seat = seat;
                    read()
                })
                .await
        })
        .await
    }

    #[cfg(test)]
    pub(crate) fn test_network_mount(&mut self, target: PathBuf, within: Duration) {
        // The fixture defines its network mount independently of the host.
        self.mounts.clear();
        self.mounts.insert(
            0,
            Mount {
                target,
                network: true,
            },
        );
        let owner = self.network_files.owner.clone();
        self.network_files = Lane::new("khor-test-network-files", 1, Some(within));
        self.network_files.owner = owner;
        self.network_file_slices = Arc::new(Semaphore::new(1));
    }

    fn network_path(&self, path: &Path) -> bool {
        let path = normalize(path);
        self.mounts
            .iter()
            .find(|mount| path.starts_with(&mount.target))
            .is_some_and(|mount| mount.network)
            // Listing a mount's containing directory stats that entry too.
            || self.mounts.iter().any(|mount| {
                mount.network && mount.target.parent().is_some_and(|parent| parent == path)
            })
    }
}

#[derive(Debug)]
struct Mount {
    target: PathBuf,
    network: bool,
}

fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    normalized
}

#[cfg(target_os = "linux")]
fn mounts() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .ok()
        .map_or_else(Vec::new, |text| parse_mounts(&text))
}

#[cfg(not(target_os = "linux"))]
fn mounts() -> Vec<Mount> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn parse_mounts(text: &str) -> Vec<Mount> {
    use std::os::unix::ffi::OsStringExt;

    let mut mounts: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (mount, fs) = line.split_once(" - ")?;
            let target = mount.split_whitespace().nth(4)?;
            let kind = fs.split_whitespace().next()?;
            let mut bytes = Vec::with_capacity(target.len());
            let mut src = target.as_bytes().iter().copied();
            while let Some(byte) = src.next() {
                if byte != b'\\' {
                    bytes.push(byte);
                    continue;
                }
                let mut decoded = 0u16;
                for _ in 0..3 {
                    let digit = src.next()?.checked_sub(b'0').filter(|d| *d < 8)?;
                    decoded = decoded * 8 + u16::from(digit);
                }
                bytes.push(u8::try_from(decoded).ok()?);
            }
            Some(Mount {
                target: PathBuf::from(std::ffi::OsString::from_vec(bytes)),
                network: matches!(kind, "nfs" | "nfs4" | "cifs" | "smb3" | "fuse.sshfs" | "9p"),
            })
        })
        .collect();
    // A local bind at a deeper component can sit inside an NFS mount.
    mounts.sort_by_key(|mount| std::cmp::Reverse(mount.target.components().count()));
    mounts
}

struct StorageOwner {
    root: PathBuf,
    generation: Arc<OnceLock<u64>>,
}

#[derive(Default)]
struct WorkerState {
    jobs: VecDeque<Job>,
    workers: usize,
    idle: usize,
}

struct WorkerQueue {
    name: &'static str,
    limit: usize,
    idle: Duration,
    state: Mutex<WorkerState>,
    changed: Condvar,
}

impl WorkerQueue {
    fn new(name: &'static str, limit: usize) -> Self {
        Self {
            name,
            limit,
            idle: WORKER_IDLE,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    fn send(self: &Arc<Self>, job: Job) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.jobs.len() >= state.idle && state.workers < self.limit {
            let queue = self.clone();
            std::thread::Builder::new()
                .name(self.name.into())
                .spawn(move || queue.run())
                .map_err(|error| error.to_string())?;
            state.workers += 1;
        }
        // Admission and the last idle worker's retirement share this lock.
        // An accepted job always has a worker, including after a completely
        // idle pool. The job, rather than the queue, owns its physical seat.
        state.jobs.push_back(job);
        self.changed.notify_one();
        Ok(())
    }

    fn run(&self) {
        loop {
            let job = {
                let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
                loop {
                    if let Some(job) = state.jobs.pop_front() {
                        break job;
                    }
                    // Keep one waiter between bursts. Periodic light work can
                    // otherwise refresh every worker's idle timer in turn.
                    if state.idle > 0 {
                        state.workers -= 1;
                        return;
                    }
                    state.idle += 1;
                    let (next, timeout) = self
                        .changed
                        .wait_timeout(state, self.idle)
                        .unwrap_or_else(|p| p.into_inner());
                    state = next;
                    state.idle -= 1;
                    if timeout.timed_out() && state.jobs.is_empty() {
                        state.workers -= 1;
                        return;
                    }
                }
            };
            // No pool lock is held during physical work. A timeout or an
            // abandoned caller cannot retire a worker that is still busy.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        }
    }
}

pub(crate) struct Lane {
    name: &'static str,
    workers: usize,
    within: Option<Duration>,
    seats: Arc<Semaphore>,
    worker_queue: OnceLock<Arc<WorkerQueue>>,
    owner: Option<Arc<StorageOwner>>,
}

impl Lane {
    fn new(name: &'static str, workers: usize, within: Option<Duration>) -> Self {
        Self {
            name,
            workers,
            within,
            seats: Arc::new(Semaphore::new(workers)),
            worker_queue: OnceLock::new(),
            owner: None,
        }
    }

    fn workers(&self) -> &Arc<WorkerQueue> {
        self.worker_queue
            .get_or_init(|| Arc::new(WorkerQueue::new(self.name, self.workers)))
    }

    pub(crate) async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.run(work, || msg::storage_io_busy().to_owned(), false)
            .await
    }

    /// Allow brief bursts of authenticated requests to share these workers.
    /// Even once the authority stalls, an admission waits only to its deadline.
    pub(crate) async fn admit<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.run(work, || msg::storage_io_busy().to_owned(), true)
            .await
    }

    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.write_with_result(work, || msg::storage_io_write_pending().to_owned())
            .await
    }

    /// A caller with a typed result can distinguish admission refusal
    /// from loss of the result after a worker has received the job.
    pub(crate) async fn write_with_result<T, E>(
        &self,
        work: impl FnOnce() -> Result<T, E> + Send + 'static,
        lost_result: impl Fn() -> E,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<String> + Send + 'static,
    {
        self.run(work, lost_result, false).await
    }

    async fn run<T, E>(
        &self,
        work: impl FnOnce() -> Result<T, E> + Send + 'static,
        after_deadline: impl Fn() -> E,
        wait_for_seat: bool,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<String> + Send + 'static,
    {
        let deadline = crate::deadline::earlier(
            self.within
                .map(|within| tokio::time::Instant::now() + within),
        );
        let busy = || E::from(msg::storage_io_busy().to_owned());
        if crate::deadline::expired(deadline) {
            return Err(busy());
        }
        let seats = self.seats.clone();
        let seat = if wait_for_seat {
            crate::deadline::wait(deadline, seats.acquire_owned())
                .await
                .map_err(|_| busy())?
                .map_err(|_| busy())?
        } else {
            seats.try_acquire_owned().map_err(|_| busy())?
        };
        let call = self
            .owner
            .as_ref()
            .map(|owner| {
                crate::khor_agent::runtime::enter_observer_for(&owner.root, &owner.generation)
            })
            .transpose()
            .map_err(E::from)?;
        let (reply, receive) = oneshot::channel();
        let runtime = tokio::runtime::Handle::try_current().ok();
        self.workers()
            .send(Box::new(move || {
                let _seat = seat;
                // The real job owns admission through completion or discard,
                // even after its async caller stops waiting.
                let _call = call;
                let _runtime = runtime.as_ref().map(|runtime| runtime.enter());
                if !reply.is_closed() && !crate::deadline::expired(deadline) {
                    let outcome = work();
                    let _ = reply.send(outcome);
                }
            }))
            .map_err(E::from)?;
        crate::deadline::wait(deadline, receive)
            .await
            .map_err(|_| after_deadline())?
            .map_err(|_| after_deadline())?
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn longest_mount_prefix_and_mount_entry_are_classified() {
        let mounts = parse_mounts(
            r"22 1 8:1 / / rw - ext4 /dev/sda1 rw
24 22 0:34 / /nfs/team\040data rw - nfs4 server:/team-data rw
25 24 8:2 / /nfs/team\040data/local rw - ext4 /dev/sda2 rw",
        );
        let io = StorageIo {
            mounts,
            ..StorageIo::default()
        };
        assert!(io.network_path(Path::new("/nfs/team data/a/../b")));
        assert!(io.network_path(Path::new("/nfs")));
        assert!(!io.network_path(Path::new("/nfs/team data/local/hello")));
        assert!(!io.network_path(Path::new("/nfs/team database")));
        assert!(!io.network_path(Path::new("/tmp/file")));
    }

    fn wait_for_idle(queue: &WorkerQueue, within: Duration) {
        let until = std::time::Instant::now() + within;
        loop {
            let state = queue.state.lock().unwrap();
            if state.workers == 0 {
                assert!(state.jobs.is_empty());
                return;
            }
            drop(state);
            assert!(std::time::Instant::now() < until, "workers did not retire");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn idle_file_workers_retire_and_the_next_request_still_completes() {
        let queue = Arc::new(WorkerQueue::new("test-idle-files", 16));
        let (reply, receive) = mpsc::channel();
        queue
            .send(Box::new(move || {
                reply.send(std::thread::current().id()).unwrap();
            }))
            .unwrap();
        let first = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        wait_for_idle(&queue, WORKER_IDLE + Duration::from_secs(2));
        let (reply, receive) = mpsc::channel();
        queue
            .send(Box::new(move || {
                reply.send(std::thread::current().id()).unwrap();
            }))
            .unwrap();
        let next = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_ne!(first, next, "the next job must start a new physical worker");
    }

    #[test]
    fn finished_burst_returns_to_warmed_worker_count_during_periodic_work() {
        let queue = Arc::new(WorkerQueue {
            idle: Duration::from_millis(250),
            ..WorkerQueue::new("test-periodic-files", 2)
        });
        let (reply, receive) = mpsc::channel();
        queue
            .send(Box::new(move || reply.send(()).unwrap()))
            .unwrap();
        receive.recv_timeout(Duration::from_secs(2)).unwrap();
        let warmed_workers = queue.state.lock().unwrap().workers;
        assert_eq!(warmed_workers, 1);

        let entered = Arc::new(std::sync::Barrier::new(3));
        let release = Arc::new(std::sync::Barrier::new(3));
        for _ in 0..2 {
            let entered = entered.clone();
            let release = release.clone();
            queue
                .send(Box::new(move || {
                    entered.wait();
                    release.wait();
                }))
                .unwrap();
        }
        entered.wait();
        assert_eq!(queue.state.lock().unwrap().workers, 2);
        release.wait();

        // This load fits one worker but continues beyond the idle timeout.
        // Empty condition-variable wakes are allowed too; neither should
        // preserve the completed burst's extra physical thread.
        for index in 0..100 {
            let (reply, receive) = mpsc::channel();
            queue
                .send(Box::new(move || reply.send(index).unwrap()))
                .unwrap();
            queue.changed.notify_all();
            assert_eq!(receive.recv_timeout(Duration::from_secs(2)).unwrap(), index);
            std::thread::sleep(Duration::from_millis(5));
        }
        let until = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if queue.state.lock().unwrap().workers <= warmed_workers {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "completed burst workers stayed alive during light periodic work"
            );
            queue.changed.notify_all();
            std::thread::sleep(Duration::from_millis(5));
        }
        wait_for_idle(&queue, Duration::from_secs(2));
    }

    #[test]
    fn submissions_racing_with_idle_retirement_are_not_lost_or_duplicated() {
        const PRODUCERS: usize = 8;
        const JOBS: usize = 128;
        let queue = Arc::new(WorkerQueue {
            idle: Duration::from_millis(2),
            ..WorkerQueue::new("test-idle-race", 4)
        });
        let barrier = Arc::new(std::sync::Barrier::new(PRODUCERS));
        let (reply, receive) = mpsc::channel();
        let producers: Vec<_> = (0..PRODUCERS)
            .map(|producer| {
                let queue = queue.clone();
                let barrier = barrier.clone();
                let reply = reply.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    for job in 0..JOBS {
                        let reply = reply.clone();
                        queue
                            .send(Box::new(move || {
                                reply.send(producer * JOBS + job).unwrap();
                            }))
                            .unwrap();
                        std::thread::sleep(Duration::from_millis(3));
                    }
                })
            })
            .collect();
        drop(reply);
        for producer in producers {
            producer.join().unwrap();
        }
        let mut seen = vec![false; PRODUCERS * JOBS];
        for _ in 0..seen.len() {
            let job = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(!seen[job], "one accepted job executed twice");
            seen[job] = true;
        }
        assert!(seen.into_iter().all(|executed| executed));
        wait_for_idle(&queue, Duration::from_secs(2));
    }

    #[test]
    fn dropping_the_queue_owner_does_not_discard_running_or_accepted_work() {
        let queue = Arc::new(WorkerQueue {
            idle: Duration::from_millis(20),
            ..WorkerQueue::new("test-idle-owner", 1)
        });
        let weak = Arc::downgrade(&queue);
        let (started, running) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (reply, receive) = mpsc::channel();
        queue
            .send(Box::new(move || {
                started.send(()).unwrap();
                blocked.recv().unwrap();
                reply.send(1).unwrap();
            }))
            .unwrap();
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        let (reply, accepted) = mpsc::channel();
        queue
            .send(Box::new(move || reply.send(2).unwrap()))
            .unwrap();
        drop(queue);
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            weak.upgrade().is_some(),
            "physical work must retain its queue"
        );
        assert!(
            accepted.try_recv().is_err(),
            "one worker cannot run two jobs at once"
        );
        release.send(()).unwrap();
        assert_eq!(receive.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        assert_eq!(accepted.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while weak.upgrade().is_some() {
            assert!(
                std::time::Instant::now() < until,
                "idle queue is still retained"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_panicking_job_does_not_drop_the_next_accepted_job() {
        let queue = Arc::new(WorkerQueue::new("test-idle-panic", 1));
        queue
            .send(Box::new(|| panic!("controlled file job panic")))
            .unwrap();
        let (reply, receive) = mpsc::channel();
        queue
            .send(Box::new(move || reply.send(42).unwrap()))
            .unwrap();
        assert_eq!(receive.recv_timeout(Duration::from_secs(2)).unwrap(), 42);
    }

    #[tokio::test]
    async fn a_timed_out_write_keeps_its_worker_and_reports_an_unknown_result() {
        use crate::files::SaveError;

        let lane = Arc::new(Lane::new("test-write", 1, Some(Duration::from_millis(200))));
        let worker = lane.clone();
        let (started, running) = oneshot::channel();
        let (release, blocked) = mpsc::channel();
        let save = tokio::spawn(async move {
            worker
                .write_with_result(
                    move || {
                        started.send(()).unwrap();
                        blocked.recv().unwrap();
                        Ok(())
                    },
                    || SaveError::Unconfirmed("deadline".into()),
                )
                .await
        });
        running.await.unwrap();
        assert!(matches!(
            save.await.unwrap(),
            Err(SaveError::Unconfirmed(_))
        ));
        let still_busy = lane
            .write_with_result(|| Ok(()), || SaveError::Unconfirmed("deadline".into()))
            .await;
        assert!(matches!(still_busy, Err(SaveError::Refused(_))));
        release.send(()).unwrap();
    }
}
