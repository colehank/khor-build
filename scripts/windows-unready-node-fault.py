"""Hold one exact newly spawned Node before readiness; never change a product reply."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
import runpy
import threading
import time
import traceback

OwnedPause = runpy.run_path(str(Path(__file__).with_name('windows-owned-process-pause.py')))['OwnedPause']


class OutputCapture:
    """Own independent read cursors before an MSI may detach the CLI client."""
    def __init__(self, fixture):
        self.kernel = ctypes.WinDLL('kernel32', use_last_error=True)
        k = self.kernel
        k.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD,
            ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
        k.CreateFileW.restype = wintypes.HANDLE
        k.CloseHandle.argtypes = [wintypes.HANDLE]
        k.CloseHandle.restype = wintypes.BOOL
        k.GetFileSizeEx.argtypes = [wintypes.HANDLE, ctypes.POINTER(ctypes.c_int64)]
        k.GetFileSizeEx.restype = wintypes.BOOL
        k.SetFilePointerEx.argtypes = [wintypes.HANDLE, ctypes.c_int64, ctypes.c_void_p, wintypes.DWORD]
        k.SetFilePointerEx.restype = wintypes.BOOL
        k.ReadFile.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD,
            ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p]
        k.ReadFile.restype = wintypes.BOOL
        runtime = (fixture.root / 'runtime').resolve(strict=True)
        self.handles = []
        try:
            paths = list(runtime.rglob('.foreground-*'))
            assert 1 <= len(paths) <= 8
            for path in paths:
                assert path.is_file() and not path.is_symlink() and path.resolve().is_relative_to(runtime)
                handle = k.CreateFileW(str(path), 0x80000000, 7, None, 3, 0x80, None)
                assert handle and handle != ctypes.c_void_p(-1).value
                self.handles.append((path, handle))
        except BaseException:
            self.close()
            raise

    def timeout_reason(self):
        reason = b'resident did not become ready within 30 seconds; restoring previous runtime'
        rows = []
        for path, handle in self.handles:
            size = ctypes.c_int64()
            assert self.kernel.GetFileSizeEx(handle, ctypes.byref(size)) and 0 <= size.value <= 4 * 1024 ** 2
            assert self.kernel.SetFilePointerEx(handle, 0, None, 0)
            body = bytearray()
            while len(body) < size.value:
                amount = min(65536, size.value - len(body))
                buffer = ctypes.create_string_buffer(amount)
                read = wintypes.DWORD()
                assert self.kernel.ReadFile(handle, buffer, amount, ctypes.byref(read), None)
                assert read.value
                body.extend(buffer.raw[:read.value])
            lines = [line for line in bytes(body).splitlines() if line == reason]
            rows.append(dict(path=str(path), snapshotBytes=len(body), snapshotSHA256=hashlib.sha256(body).hexdigest(),
                exactTimeoutReasonOccurrences=len(lines), matchedPublicReason=reason.decode() if lines else None,
                privateOtherOutputNotPublished=True, independentReadCursorOnly=True))
        assert sum(row['exactTimeoutReasonOccurrences'] for row in rows) == 1
        return rows

    def close(self):
        errors = []
        for _, handle in self.handles:
            if not self.kernel.CloseHandle(handle):
                errors.append('CloseHandle(output capture) failed')
        self.handles.clear()
        assert not errors, errors


def selection_path(fixture):
    runtime = (fixture.root / 'runtime').resolve(strict=True)
    paths = list(runtime.rglob('resident-selection.json'))
    assert len(paths) == 1
    path = paths[0]
    assert not path.is_symlink() and path.resolve().is_relative_to(runtime)
    return path


def read_selection(path):
    data = path.read_bytes()
    assert 0 < len(data) <= 256 * 1024
    value = json.loads(data)
    assert value['schema'] == 1
    assert set(value) == {'schema', 'ready', 'previous', 'pending', 'rejected'}
    return value


class UnreadyFault:
    def __init__(self, fixture, keeper, expected_node, durable_rows, report):
        self.fixture, self.keeper = fixture, keeper
        self.expected_node = expected_node
        self.durable_rows = durable_rows
        self.report = Path(report)
        self.selection = selection_path(fixture)
        fixture.same(keeper)
        initial = read_selection(self.selection)
        assert initial['pending'] is None and initial['ready']['images']['server'] is None
        self.old_ready = initial['ready']
        self.aborted, self.finished = threading.Event(), threading.Event()
        self.result = dict(exit=1, initialSelection=initial, selectionPath=str(self.selection),
            expectedStartupBudgetSeconds=30, candidateDiscoveryLimitSeconds=85,
            productionTimeoutObservationLimitSeconds=85, noTestKillOrProductReplyReplacement=True,
            validInjectionConfirmed=False, wholeGoalComplete=False, samples=[], candidateObservations=[])
        self.thread = threading.Thread(target=self._observe, name='owned-unready-node-injection')

    def arm(self):
        assert not self.thread.is_alive()
        self.thread.start()
        return self

    def _checkpoint(self):
        temporary = self.report / 'unready-fault-current.next'
        temporary.write_text(json.dumps(self.result, indent=2) + '\n', encoding='utf-8')
        temporary.replace(self.report / 'unready-fault-current.json')

    def _observe(self):
        pause = None
        fixture = self.fixture
        try:
            deadline = time.monotonic() + 85
            target = None
            protected = set(fixture.protected) | set(fixture.owned) | {os.getpid(), self.keeper['pid']}
            runtime = (fixture.root / 'runtime').resolve(strict=True)
            observed_candidates = set()
            while time.monotonic() < deadline and not self.aborted.is_set():
                fixture.same(self.keeper, physical=False)
                parents = fixture.process_parents()
                for pid, parent in parents.items():
                    if parent != self.keeper['pid'] or pid in protected:
                        continue
                    row = fixture.identity(pid, physical=False)
                    if row is None:
                        continue
                    path = Path(row['image']).resolve()
                    if path.name.lower() == 'khor-server.exe' and path.is_relative_to(runtime):
                        selection = read_selection(self.selection)
                        key = (row['pid'], row['birth'])
                        if key not in observed_candidates:
                            assert len(observed_candidates) < 64
                            observed_candidates.add(key)
                            self.result['candidateObservations'].append(dict(candidate=row,
                                selection=selection, monotonic=time.monotonic(),
                                eligiblePendingGeneration=selection['ready'] == self.old_ready
                                    and selection['pending'] is not None))
                            self._checkpoint()
                        assert selection['ready'] == self.old_ready, \
                            'Candidate readiness was committed before the injection could be established'
                        # Runtime image inspection also starts short-lived server
                        # children. Admit only the actual pending generation.
                        if selection['pending'] is None:
                            continue
                        target = dict(row, bytes=self.expected_node['bytes'], sha256=self.expected_node['sha256'])
                        break
                if target is not None:
                    break
                time.sleep(.005)
            assert target is not None and not self.aborted.is_set(), 'No eligible owned candidate observed'
            before = read_selection(self.selection)
            self.result.update(target=target, keeper=self.keeper, selectionBeforePause=before,
                protectedPids=sorted(protected), candidateFirstObservedMonotonic=time.monotonic())
            assert before['ready'] == self.old_ready and before['pending'] is not None, \
                'Injection was too late: candidate no longer pending'
            assert before['pending']['images']['server'] is not None
            pause = OwnedPause(target, self.keeper, fixture.root, protected, 'owned-khor-unready-node')
            pause.pause()
            fixture.adopt(target)
            after = read_selection(self.selection)
            assert after['ready'] == self.old_ready and after['pending'] == before['pending'], \
                'Candidate committed readiness before injection was established'
            self.result.update(selectionAfterPause=after, validInjectionConfirmed=True,
                nativePauseProof=list(pause.events), pauseEstablishedMonotonic=time.monotonic())
            cpu = pause.cpu()
            deadline = time.monotonic() + 85
            sample_at = 0
            while time.monotonic() < deadline and not self.aborted.is_set():
                fixture.same(self.keeper, physical=False)
                if fixture.identity(target['pid'], physical=False) is None:
                    ended = time.monotonic()
                    lifetime = time.time() - (target['birth'] / 10_000_000 - 11_644_473_600)
                    self.result.update(candidateExitObservedMonotonic=ended,
                        candidateLifetimeSecondsFromWindowsBirth=lifetime,
                        productionRetiredCandidateWhileTestHeldAllThreads=True)
                    assert 30 <= lifetime <= 35, 'Candidate lifetime did not match the original 30-second readiness failure'
                    break
                state = read_selection(self.selection)
                assert state['ready'] == self.old_ready and state['pending'] == before['pending'], \
                    'A paused candidate was confirmed or selection changed before termination'
                if time.monotonic() >= sample_at:
                    assert pause.threads() <= set(pause.held) and pause.cpu() == cpu
                    for row in self.durable_rows:
                        fixture.same(row, physical=False)
                    canary = fixture.canary_state()
                    assert canary['alive']
                    self.result['samples'].append(dict(monotonic=time.monotonic(), selection=state,
                        candidate=fixture.identity(target['pid'], physical=False), cpu=cpu,
                        sameKeeper=fixture.identity(self.keeper['pid'], physical=False),
                        durablePidBirthsPreserved=True, canary=canary))
                    self._checkpoint()
                    sample_at = time.monotonic() + 1
                time.sleep(.05)
            else:
                raise TimeoutError('Production did not retire the paused unready Node within the observation limit')
            assert not self.aborted.is_set()
            self.result.update(exit=0, allObservedCandidateCpuSamplesStayedFixed=True,
                noCandidateReadinessCommitBeforeProductionRetirement=True)
        except BaseException as error:
            self.result.update(exit=1, errorType=type(error).__name__, traceback=traceback.format_exc(),
                productFailureMustNotBeInferredFromInvalidInjection=not self.result['validInjectionConfirmed'])
        finally:
            if pause is not None:
                try:
                    pause.release()
                    self.result.update(nativeEvents=list(pause.events), allNativePauseHandlesReleased=True)
                except BaseException as error:
                    self.result.update(exit=1, pauseReleaseError=repr(error))
            try:
                self._checkpoint()
            finally:
                self.finished.set()

    def wait(self):
        assert self.finished.wait(timeout=170), 'Inspect the same injection thread; no product retry is authorized'
        self.thread.join(timeout=5)
        assert not self.thread.is_alive()
        assert self.result['exit'] == 0, 'Unready injection did not produce valid native timeout evidence'
        assert self.result['validInjectionConfirmed'] and self.result['allNativePauseHandlesReleased']
        return self.result

    def close(self):
        self.aborted.set()
        if self.thread.is_alive():
            self.thread.join(timeout=15)
        assert not self.thread.is_alive(), 'Owned injection thread outcome unknown; inspect the same thread/process'
