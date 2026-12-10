"""Bounded native pause of one exact fixture-owned child, for failed-boot tests."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import os
import re
import runpy
import sys
import time
import traceback

Api = runpy.run_path(str(Path(__file__).with_name('windows-owned-console-action.py')))['Api']


class OwnedPause:
    def __init__(self, target, parent, private_root, protected, kind):
        assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
        self.api = Api()
        self.target, self.parent = dict(target), dict(parent)
        self.root = Path(private_root).resolve(strict=True)
        temporary = Path(os.environ['RUNNER_TEMP']).resolve(strict=True)
        assert self.root != temporary and self.root.is_relative_to(temporary)
        assert not Path(private_root).is_symlink()
        self.protected = set(protected)
        assert {os.getpid(), parent['pid']} <= self.protected
        assert target['pid'] not in self.protected
        assert target['bytes'] > 0 and re.fullmatch('[0-9a-f]{64}', target['sha256'])
        image = Path(target['image']).resolve(strict=True)
        if kind == 'owned-python-pause-probe':
            assert image == Path(sys.executable).resolve(strict=True)
        else:
            assert kind == 'owned-khor-unready-node'
            assert image.is_relative_to(self.root) and image.name.lower() == 'khor-server.exe'
            assert Path(parent['image']).resolve().is_relative_to(self.root)
            assert Path(parent['image']).name.lower() == 'khor.exe'
        self.kind = kind
        self.held = {}
        self.events = []
        self.process = None
        self.released = False
        self._same_owner()
        k = self.api.kernel
        k.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
        k.WaitForSingleObject.restype = wintypes.DWORD
        k.OpenThread.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        k.OpenThread.restype = wintypes.HANDLE
        k.GetProcessIdOfThread.argtypes = [wintypes.HANDLE]
        k.GetProcessIdOfThread.restype = wintypes.DWORD
        k.GetThreadTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
        k.GetThreadTimes.restype = wintypes.BOOL
        k.GetExitCodeThread.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        k.GetExitCodeThread.restype = wintypes.BOOL
        for name in ['SuspendThread', 'ResumeThread']:
            function = getattr(k, name)
            function.argtypes = [wintypes.HANDLE]
            function.restype = wintypes.DWORD

    def _same_owner(self):
        self.api.same(self.target, False)
        self.api.same(self.parent, False)
        assert self.api.parents().get(self.target['pid']) == self.parent['pid']
        assert self.target['pid'] not in self.protected

    def threads(self):
        class Entry(ctypes.Structure):
            _fields_ = [('size', wintypes.DWORD), ('usage', wintypes.DWORD),
                ('tid', wintypes.DWORD), ('pid', wintypes.DWORD), ('base', wintypes.LONG),
                ('delta', wintypes.LONG), ('flags', wintypes.DWORD)]
        k = self.api.kernel
        for name in ['Thread32First', 'Thread32Next']:
            function = getattr(k, name)
            function.argtypes = [wintypes.HANDLE, ctypes.POINTER(Entry)]
            function.restype = wintypes.BOOL
        snapshot = k.CreateToolhelp32Snapshot(4, 0)
        assert snapshot and snapshot != ctypes.c_void_p(-1).value
        rows = set()
        try:
            entry = Entry()
            entry.size = ctypes.sizeof(entry)
            assert k.Thread32First(snapshot, ctypes.byref(entry))
            while True:
                if entry.pid == self.target['pid']:
                    rows.add(int(entry.tid))
                if not k.Thread32Next(snapshot, ctypes.byref(entry)):
                    assert ctypes.get_last_error() == 18
                    break
            assert len(rows) <= 512
            return rows
        finally:
            assert k.CloseHandle(snapshot)

    def _live(self):
        assert self.process is not None
        k = self.api.kernel
        code = wintypes.DWORD()
        assert k.GetExitCodeProcess(self.process, ctypes.byref(code))
        times = [ctypes.c_uint64() for _ in range(4)]
        assert k.GetProcessTimes(self.process, *(ctypes.byref(value) for value in times))
        assert times[0].value == self.target['birth']
        return code.value == 259

    def cpu(self):
        assert self.process is not None
        values = [ctypes.c_uint64() for _ in range(4)]
        assert self.api.kernel.GetProcessTimes(self.process, *(ctypes.byref(value) for value in values))
        assert values[0].value == self.target['birth']
        return dict(kernel100ns=values[2].value, user100ns=values[3].value)

    def pause(self):
        assert self.process is None and not self.held and not self.released
        self._same_owner()
        self.process = self.api.kernel.OpenProcess(0x101000, False, self.target['pid'])
        assert self.process and self._live()
        began = time.monotonic()
        stable = 0
        try:
            while time.monotonic() - began < 5:
                self._same_owner()
                current = self.threads()
                assert current
                for tid in sorted(current - set(self.held)):
                    self._same_owner()
                    handle = self.api.kernel.OpenThread(0x0802, False, tid)
                    if not handle:
                        assert ctypes.get_last_error() == 87 and tid not in self.threads()
                        continue
                    retained = False
                    try:
                        assert self.api.kernel.GetProcessIdOfThread(handle) == self.target['pid']
                        code = wintypes.DWORD()
                        assert self.api.kernel.GetExitCodeThread(handle, ctypes.byref(code))
                        if code.value != 259:
                            continue
                        times = [ctypes.c_uint64() for _ in range(4)]
                        assert self.api.kernel.GetThreadTimes(handle, *(ctypes.byref(value) for value in times))
                        previous = self.api.kernel.SuspendThread(handle)
                        assert previous != 0xffffffff
                        row = dict(tid=tid, birth=times[0].value, ownerPid=self.target['pid'],
                                   previousSuspendCount=int(previous))
                        self.held[tid] = (handle, row)
                        retained = True
                        self.events.append(dict(event='owned_thread_paused', **row))
                        assert previous == 0, 'An independently suspended thread is not a valid injection'
                    finally:
                        if not retained:
                            assert self.api.kernel.CloseHandle(handle)
                after = self.threads()
                stable = stable + 1 if after and after <= set(self.held) else 0
                if stable >= 2:
                    # Exact path/parent/birth authorize only our child. Hashing
                    # after all threads are held minimizes the readiness race;
                    # no test observation starts until physical bytes verify.
                    self.api.same(self.target)
                    self._same_owner()
                    self.events.append(dict(event='owned_process_pause_verified', pid=self.target['pid'],
                        birth=self.target['birth'], actualLiveThreads=sorted(after),
                        allHeldThreadIdentities=[row for _, row in self.held.values()],
                        targetPhysicalBytesVerified=True, noProtectedProcessPaused=True))
                    return self
                time.sleep(.025)
            raise TimeoutError('The owned child did not reach a fully paused thread set')
        except BaseException:
            self.release()
            raise

    def release(self):
        if self.released:
            return
        errors = []
        k = self.api.kernel
        retirement_confirmed = False

        def confirm_retirement():
            nonlocal retirement_confirmed
            assert not self._live()
            if not retirement_confirmed:
                began = time.monotonic()
                result = k.WaitForSingleObject(self.process, 2000)
                self.events.append(dict(event='owned_terminated_process_waited',
                    pid=self.target['pid'], birth=self.target['birth'], waitResult=int(result),
                    elapsedSeconds=time.monotonic() - began, waitLimitMilliseconds=2000))
                assert result == 0, 'The exact owned process has not completed termination'
                assert not self._live()
                retirement_confirmed = True

        try:
            for handle, row in reversed(list(self.held.values())):
                stage = "verify_thread_owner"
                reported_owner = None
                try:
                    reported_owner = k.GetProcessIdOfThread(handle)
                    assert reported_owner == self.target['pid']
                    stage = "query_process_exit_before_release"
                    if self._live():
                        stage = "resume_original_thread"
                        previous = k.ResumeThread(handle)
                        if previous == 0xffffffff and not self._live():
                            stage = 'wait_for_terminated_process'
                            confirm_retirement()
                            self.events.append(dict(event='owned_thread_exited_before_resume', **row))
                        else:
                            assert previous == row['previousSuspendCount'] + 1
                            self.events.append(dict(event='owned_thread_resumed',
                                resumePreviousCount=int(previous), **row))
                    else:
                        stage = 'wait_for_terminated_process'
                        confirm_retirement()
                        stage = "query_terminated_thread_exit"
                        code = wintypes.DWORD()
                        assert k.GetExitCodeThread(handle, ctypes.byref(code)) and code.value != 259
                        self.events.append(dict(event='owned_thread_already_terminated', threadExit=int(code.value), **row))
                except BaseException as error:
                    errors.append(repr(error))
                    self.events.append(dict(event="owned_thread_release_error", stage=stage,
                        tid=row["tid"], birth=row["birth"], ownerPid=self.target["pid"],
                        errorType=type(error).__name__, traceback=traceback.format_exc(),
                        reportedThreadOwnerPid=reported_owner,
                        observedThreadExit=code.value if stage == "query_terminated_thread_exit" else None,
                        lastError=ctypes.get_last_error(), lastErrorMayBeUnchangedOnSuccess=True))
                finally:
                    if not k.CloseHandle(handle):
                        errors.append('CloseHandle(thread) failed')
            self.held.clear()
        finally:
            if self.process is not None:
                assert k.CloseHandle(self.process)
                self.process = None
            self.released = True
        assert not errors, errors
