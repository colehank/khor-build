//! POSIX child ownership for a supervisor that keeps one resident at a time.
use std::{
    io,
    process::{Child, ExitStatus},
    sync::atomic::{AtomicI32, Ordering},
    time::{Duration, Instant},
};

static CHILD: AtomicI32 = AtomicI32::new(0);

/// Forward TERM and INT to the active child and terminate by the same signal.
pub fn forward_stop_signals() -> io::Result<()> {
    let handler = forward as *const () as libc::sighandler_t;
    let previous_term = unsafe { libc::signal(libc::SIGTERM, handler) };
    if previous_term == libc::SIG_ERR {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::signal(libc::SIGINT, handler) } == libc::SIG_ERR {
        let error = io::Error::last_os_error();
        unsafe { libc::signal(libc::SIGTERM, previous_term) };
        return Err(error);
    }
    Ok(())
}

extern "C" fn forward(signal: libc::c_int) {
    let child = CHILD.load(Ordering::SeqCst);
    unsafe {
        if child > 0 {
            libc::kill(child, signal);
        }
        // The signal stays pending until this handler returns.
        if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR || libc::raise(signal) != 0 {
            libc::_exit(128 + signal);
        }
    }
}

/// Check for exit while retaining the PID reservation in the kernel.
pub fn child_exited(child: &Child) -> io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let status = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id(),
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if status < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.si_signo == libc::SIGCHLD)
}

/// Keep signal forwarding attached to a child until it is ready to be reaped.
pub struct ResidentChild {
    child: Child,
    signal_target: Option<i32>,
    stop_requested: Option<(Instant, Duration)>,
}

impl ResidentChild {
    pub fn track(mut child: Child) -> io::Result<Self> {
        let pid = child.id() as i32;
        if CHILD
            .compare_exchange(0, pid, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("a resident child is already supervised"));
        }
        Ok(Self {
            child,
            signal_target: Some(pid),
            stop_requested: None,
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.signal_target.is_none() {
            return self.child.try_wait();
        }
        match child_exited(&self.child) {
            Ok(false) => Ok(None),
            Ok(true) => {
                self.clear_signal_target();
                self.child.wait().map(Some)
            }
            Err(error) => {
                self.clear_signal_target();
                Err(error)
            }
        }
    }

    pub fn request_stop(&mut self, grace: Duration) {
        self.stop_requested = Some((Instant::now(), grace));
        // The child is unreaped, so its PID cannot have been reassigned.
        if let Some(pid) = self.signal_target {
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }

    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }

    pub fn enforce_stop_deadline(&mut self) {
        if self
            .stop_requested
            .is_some_and(|(requested, grace)| requested.elapsed() >= grace)
        {
            let _ = self.kill();
        }
    }

    fn clear_signal_target(&mut self) {
        if let Some(pid) = self.signal_target.take() {
            let _ = CHILD.compare_exchange(pid, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
    }
}

impl Drop for ResidentChild {
    fn drop(&mut self) {
        self.clear_signal_target();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Read,
        os::unix::process::ExitStatusExt,
        process::{Command, Stdio},
    };

    #[test]
    fn a_child_that_ignores_term_is_reaped_after_the_grace_period() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "trap '' TERM; printf r; read line"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0];
        child.stdout.take().unwrap().read_exact(&mut ready).unwrap();
        assert_eq!(ready, [b'r']);
        let mut child = ResidentChild::track(child).unwrap();
        child.request_stop(Duration::ZERO);
        child.enforce_stop_deadline();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        assert_eq!(child.try_wait().unwrap(), Some(status));
    }
}
