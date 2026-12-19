//! Only the current host and its direct, Job-owned CreateProcessW child
//! can become registered owners. No process enumeration or PID-only fallback.
use super::{Context, Namespace, ProcessStamp, ProcessStart, Unknown};
use std::mem::size_of_val;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows_sys::{
    Wdk::System::{
        SystemInformation::NtQuerySystemInformation,
        Threading::{NtQueryInformationProcess, ProcessBasicInformation},
    },
    Win32::{
        Foundation::{FILETIME, WAIT_TIMEOUT},
        System::{
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{
                GetProcessTimes, OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_INFORMATION,
                PROCESS_SYNCHRONIZE, WaitForSingleObject,
            },
        },
    },
};

fn session(pid: u32) -> Result<u32, Unknown> {
    let mut id = u32::MAX;
    // SAFETY: the output is one writable DWORD.
    let ok = unsafe { ProcessIdToSessionId(pid, &mut id) };
    (ok != 0 && id != u32::MAX).then_some(id).ok_or(Unknown)
}

pub(super) fn context() -> Result<Context, Unknown> {
    // SystemBootEnvironmentInformation starts with the kernel's BootIdentifier
    // GUID. Unlike computing boot time from two clocks it survives clock changes.
    // The WDK binding does not expose this class by name. Refuse any unknown
    // layout, failed query or nil identifier instead of guessing a boot epoch.
    const SYSTEM_BOOT_ENVIRONMENT_INFORMATION: i32 = 90;
    let mut info = [0u64; 4];
    let mut written = 0;
    // SAFETY: the aligned output buffer is exactly the advertised byte count.
    let status = unsafe {
        NtQuerySystemInformation(
            SYSTEM_BOOT_ENVIRONMENT_INFORMATION,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut written,
        )
    };
    if status != 0 || written != 32 || (info[0] == 0 && info[1] == 0) {
        return Err(Unknown);
    }
    Ok(Context {
        boot: format!("{:016x}{:016x}", info[0], info[1]),
        namespace: Namespace::Windows {
            session: session(std::process::id())?,
        },
    })
}

pub(super) fn process(pid: u32, context: &Context) -> Result<Option<ProcessStamp>, Unknown> {
    // SAFETY: request only query and wait, never signal or duplicate a handle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err(Unknown);
    }
    // SAFETY: successful OpenProcess returns a newly owned handle. Holding it
    // pins the process object across the parent, creation and session queries.
    let _handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut basic = PROCESS_BASIC_INFORMATION::default();
    let mut written = 0;
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let sid = session(pid)?;
    // SAFETY: handle is live and both queries receive correctly sized, disjoint
    // writable outputs. The zero-time wait observes only the process handle.
    let valid = unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessBasicInformation,
            (&mut basic as *mut PROCESS_BASIC_INFORMATION).cast(),
            size_of_val(&basic) as u32,
            &mut written,
        ) == 0
            && written as usize == size_of_val(&basic)
            && basic.UniqueProcessId == pid as usize
            && GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0
            && WaitForSingleObject(handle, 0) == WAIT_TIMEOUT
    };
    if !valid || context.namespace != (Namespace::Windows { session: sid }) {
        return Err(Unknown);
    }
    Ok(Some(ProcessStamp {
        pid,
        parent: u32::try_from(basic.InheritedFromUniqueProcessId).map_err(|_| Unknown)?,
        // The transport creates one private Job per child, with the child as
        // its leader. This tag is not a Windows console PGID or proof of exit.
        // Only the supervisor's Job-empty receipt can clear it this boot.
        group: pid,
        boot: context.boot.clone(),
        start: ProcessStart::Windows {
            creation_time: (u64::from(created.dwHighDateTime) << 32)
                | u64::from(created.dwLowDateTime),
            session: sid,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agent_process::{Control, Session, SpawnProfile},
        live::proc_identity,
    };
    use std::{path::PathBuf, process::Command, sync::Arc};

    #[test]
    fn actual_host_and_job_child_have_distinct_windows_births() {
        let host = proc_identity::current_host().unwrap();
        assert!(matches!(
            proc_identity::foreground(&host),
            proc_identity::Foreground::Present
        ));
        let mut command = Command::new(
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe"),
        );
        command.args(["/d", "/q"]);
        let (mut child, pipes, (pid, stamp)) = Session::spawn_with_profile_observed(
            command,
            Arc::new(Control::default()),
            SpawnProfile::Contained,
            |pid| (pid, proc_identity::child(pid, &host)),
        )
        .unwrap();
        let stamp = stamp.unwrap();
        assert!(pid == Some(child.pid()) && stamp.pid == child.pid());
        assert_eq!(stamp.parent, host.pid);
        assert!(matches!(
            proc_identity::foreground(&stamp),
            proc_identity::Foreground::Present
        ));
        let mut changed = stamp.clone();
        if let ProcessStart::Windows { creation_time, .. } = &mut changed.start {
            *creation_time += 1;
        }
        assert!(matches!(
            proc_identity::foreground(&changed),
            proc_identity::Foreground::Unknown
        ));
        assert!(proc_identity::child(None, &host).is_err());
        assert!(proc_identity::child(Some(host.pid), &host).is_err());
        drop(pipes);
        child.finish(true).unwrap();
        assert!(matches!(
            proc_identity::foreground(&stamp),
            proc_identity::Foreground::Unknown
        ));
    }
}
