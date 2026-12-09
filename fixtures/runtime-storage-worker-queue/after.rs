use std::collections::VecDeque;
use std::sync::{Arc,Condvar,Mutex};
use std::time::Duration;
const WORKER_IDLE: Duration = Duration::from_secs(10);
type Job = Box<dyn FnOnce() + Send>;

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


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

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
}
