"""Native pause/release boundaries on newly owned Python processes only."""
from pathlib import Path
import ctypes
from ctypes import wintypes
import datetime
import json
import os
import runpy
import shutil
import subprocess
import sys
import time
import traceback
import uuid

CONTROL = Path(__file__).resolve().parent
MODULE = CONTROL / 'windows-owned-process-pause.py'
api_module = runpy.run_path(str(CONTROL / 'windows-owned-console-action.py'))
Api, digest = api_module['Api'], api_module['digest']
OwnedPause = runpy.run_path(str(MODULE))['OwnedPause']
ROOT = Path(os.environ['RUNNER_TEMP']) / 'owned-pause-retirement-private'
REPORT = Path(os.environ['RUNNER_TEMP']) / 'owned-pause-retirement-evidence'

WORKER = r'''
from pathlib import Path
import json,os,sys,threading,time
root,nonce=Path(sys.argv[1]),sys.argv[2]
stop=threading.Event();values=[0]*8;native=[0]*8
def worker(index):
 native[index]=threading.get_native_id()
 while not stop.is_set():
  values[index]+=sum(range(4000))
  time.sleep(.001)
threads=[threading.Thread(target=worker,args=(i,))for i in range(8)]
for thread in threads:thread.start()
while not all(native):time.sleep(.001)
(root/'ready.json').write_text(json.dumps(dict(pid=os.getpid(),nonce=nonce,workerThreads=native,mainThread=threading.get_native_id())))
sequence=0
while not(root/'stop').exists():
 sequence+=1
 target=root/'heartbeat.next';target.write_text(json.dumps(dict(pid=os.getpid(),nonce=nonce,sequence=sequence,counters=values,time=time.time())));target.replace(root/'heartbeat.json')
 time.sleep(.025)
stop.set()
for thread in threads:thread.join(timeout=5)
assert not any(thread.is_alive()for thread in threads)
'''


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')


def ready_json(path):
    if not path.exists():
        return None
    try:
        return json.loads(path.read_text())
    except ValueError:
        return None


def wait_for(predicate, label, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = predicate()
        if value is not None:
            return value
        time.sleep(.025)
    raise TimeoutError(label)


def floors():
    class Memory(ctypes.Structure):
        _fields_ = [('length', wintypes.DWORD), ('load', wintypes.DWORD)] + [
            (name, ctypes.c_uint64) for name in ['totalPhysical', 'availablePhysical',
                'totalPage', 'availablePage', 'totalVirtual', 'availableVirtual', 'extended']]
    value = Memory()
    value.length = ctypes.sizeof(value)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(value))
    disk = shutil.disk_usage(ROOT).free
    assert disk >= 15 * 2 ** 30 and value.availablePhysical >= 2 * 2 ** 30
    return dict(diskAvailable=disk, memoryAvailable=value.availablePhysical,
                diskFloorGiB=15, memoryFloorGiB=2)


def main(result):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    assert not any(name in os.environ for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS'])
    ROOT.mkdir(mode=0o700)
    REPORT.mkdir(mode=0o700)
    result['resourcesBefore'] = floors()
    consumed = [Path(__file__), MODULE, CONTROL / 'windows-owned-console-action.py']
    result['controlsBefore'] = {path.name: dict(bytes=path.stat().st_size, sha256=digest(path)) for path in consumed}
    script = ROOT / 'pause-worker.py'
    script.write_text(WORKER, encoding='utf-8')
    environment = dict(os.environ)
    for key in list(environment):
        if key.endswith('_TOKEN') or key.endswith('_API_KEY') or key.startswith('KHOR_'):
            environment.pop(key, None)
    for name in ['home', 'tmp']:
        (ROOT / name).mkdir()
    environment.update(HOME=str(ROOT / 'home'), USERPROFILE=str(ROOT / 'home'),
        TMP=str(ROOT / 'tmp'), TEMP=str(ROOT / 'tmp'), TMPDIR=str(ROOT / 'tmp'))
    api = Api()
    parent = api.identity(os.getpid(), False)
    protected, parents = set(), api.parents()
    pid = os.getpid()
    while pid and pid not in protected:
        protected.add(pid)
        pid = parents.get(pid, 0)
    owned, logs = [], []
    protected_handles = []

    def pin_protected_identities():
        for pid in sorted(protected):
            entry = api.identity(pid, False)
            assert entry is not None
            handle = api.kernel.OpenProcess(0x1000, False, pid)
            assert handle
            protected_handles.append((handle, entry))
            values = [ctypes.c_uint64() for _ in range(4)]
            assert api.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in values))
            assert values[0].value == entry['birth']
        result['protectedIdentityPins'] = [entry for _, entry in protected_handles]

    def launch(name):
        root = REPORT / name
        root.mkdir()
        nonce = uuid.uuid4().hex
        log = (root / 'worker.log').open('xb')
        logs.append(log)
        process = subprocess.Popen([sys.executable, '-B', '-S', str(script), str(root), nonce],
            cwd=ROOT, env=environment, stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        entry = api.identity(process.pid)
        assert entry is not None and api.parents().get(process.pid) == parent['pid']
        owned.append((process, entry))
        ready = wait_for(lambda: ready_json(root / 'ready.json'), name + ' readiness')
        assert ready['pid'] == process.pid and ready['nonce'] == nonce
        assert len(set(ready['workerThreads'] + [ready['mainThread']])) == 9
        write(root / 'launch.json', dict(identity=entry, nonce=nonce, ready=ready))
        return process, entry, root, nonce

    def stop(process, entry):
        if process.poll() is None:
            assert entry['pid'] not in protected
            api.same(entry)
            process.kill()
        process.wait(timeout=10)
        assert api.identity(entry['pid'], False) is None

    try:
        pin_protected_identities()
        canary, canary_entry, canary_root, canary_nonce = launch('canary')
        protected.add(canary_entry['pid'])
        result.update(parent=parent, canary=canary_entry, protectedPids=sorted(protected))
        actions = ['resume-live-child', 'close-handles-after-owned-child-exit'] + ['exit-code-before-wait-' + str(i) for i in range(24)]
        for action in actions:
            process, entry, root, nonce = launch(action)
            row = dict(action=action, exit=1, target=entry, nonce=nonce, rejections=[])
            result['cases'].append(row)
            before = wait_for(lambda: ready_json(root / 'heartbeat.json'), 'target heartbeat')
            for label, target, selected_parent, guarded in [
                ('protected-target', entry, parent, protected | {entry['pid']}),
                ('wrong-target-birth', dict(entry, birth=entry['birth'] + 1), parent, protected),
                ('wrong-parent', entry, dict(canary_entry), protected)]:
                try:
                    OwnedPause(target, selected_parent, ROOT, guarded, 'owned-python-pause-probe')
                except AssertionError:
                    row['rejections'].append(dict(label=label, rejectedBeforeNativePause=True))
                else:
                    raise AssertionError('Invalid pause ownership accepted')
            api.same(entry)
            pause = OwnedPause(entry, parent, ROOT, protected, 'owned-python-pause-probe')
            try:
                pause.pause()
                assert len(pause.held) >= 9
                frozen = wait_for(lambda: ready_json(root / 'heartbeat.json'), 'paused target heartbeat')
                cpu = pause.cpu()
                canary_before = wait_for(lambda: ready_json(canary_root / 'heartbeat.json'), 'canary heartbeat')
                samples = []
                for _ in range(5):
                    time.sleep(.1)
                    assert ready_json(root / 'heartbeat.json') == frozen
                    assert pause.cpu() == cpu
                    api.same(entry)
                    api.same(canary_entry)
                    api.same(parent, False)
                    samples.append(dict(targetHeartbeat=ready_json(root / 'heartbeat.json'), cpu=pause.cpu()))
                canary_after = wait_for(lambda: ready_json(canary_root / 'heartbeat.json'), 'canary progress')
                assert canary_after['sequence'] > canary_before['sequence']
                assert canary_after['nonce'] == canary_before['nonce'] == canary_nonce
                row.update(beforePause=before, pausedHeartbeat=frozen, pausedSamples=samples,
                    canaryBefore=canary_before, canaryAfter=canary_after,
                    liveThreadIds=sorted(pause.threads()), targetCpuStayedFixed=True,
                    protectedCanaryAndParentProgressed=True)
                if action == 'close-handles-after-owned-child-exit':
                    stop(process, entry)
                    row['onlyExactOwnedPausedChildTerminated'] = True
                elif action.startswith('exit-code-before-wait-'):
                    api.same(entry, False)
                    handle = api.kernel.OpenProcess(0x1001, False, entry['pid'])
                    assert handle
                    try:
                        times = [ctypes.c_uint64() for _ in range(4)]
                        assert api.kernel.GetProcessTimes(handle, *(ctypes.byref(value) for value in times))
                        assert times[0].value == entry['birth'] and entry['pid'] not in protected
                        assert api.kernel.TerminateProcess(handle, 1)
                    finally:
                        assert api.kernel.CloseHandle(handle)
                    until = time.monotonic() + 15
                    while api.identity(entry['pid'], False) is not None:
                        assert time.monotonic() < until
                        time.sleep(.0005)
                    row['originalExitCodeObservationOnlyNoWaitBeforeRelease'] = True
            finally:
                try:
                    pause.release()
                finally:
                    row['nativeEvents'] = pause.events
                    row['allPauseHandlesReleased'] = pause.released and not pause.held and pause.process is None
                    if action.startswith('exit-code-before-wait-'):
                        process.wait(timeout=10)
            if action == 'resume-live-child':
                def advanced():
                    value = ready_json(root / 'heartbeat.json')
                    return value if (value and value['sequence'] > frozen['sequence']
                        and len(value['counters']) == len(frozen['counters']) == 8
                        and all(a > b for a, b in zip(value['counters'], frozen['counters']))) else None
                after = wait_for(advanced, 'same target resumed')
                assert all(a > b for a, b in zip(after['counters'], frozen['counters']))
                api.same(entry)
                row['afterResume'] = after
                (root / 'stop').touch(exist_ok=False)
                assert process.wait(timeout=10) == 0
            row.update(exit=0, targetExit=process.returncode, targetNoLongerLive=api.identity(entry['pid'], False) is None)
            assert row['targetNoLongerLive'] and row['allPauseHandlesReleased']
            api.same(canary_entry)
            write(root / 'case-result.json', row)
        (canary_root / 'stop').touch(exist_ok=False)
        assert canary.wait(timeout=10) == 0
        result.update(exit=0, canaryNaturallyRetired=True, actualOwnedPauseAndBothReleasePathsQualified=True)
        result['resourcesAfter'] = floors()
        result['controlsAfter'] = {path.name: dict(bytes=path.stat().st_size, sha256=digest(path)) for path in consumed}
        assert result['controlsAfter'] == result['controlsBefore']
    finally:
        try:
            for process, entry in reversed(owned):
                if process.poll() is None:
                    if entry['pid'] == result.get('canary', {}).get('pid'):
                        protected.remove(entry['pid'])
                    stop(process, entry)
        finally:
            for log in logs:
                log.close()
            closed = []
            for handle, entry in reversed(protected_handles):
                ok = bool(api.kernel.CloseHandle(handle))
                closed.append(dict(pid=entry['pid'], birth=entry['birth'], closed=ok))
            result['protectedIdentityPinsClosed'] = closed
            assert all(row['closed'] for row in closed)


if __name__ == '__main__':
    result = dict(exit=1, cases=[], nativeOwnedPauseMechanismOnly=True,
        noKhorOrMsiOrProductBuild=True, actualKhorThirtySecondFallbackStillUnqualified=True,
        wholeGoalComplete=False, localUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    try:
        main(result)
    except BaseException as error:
        result.update(exit=1, error=repr(error), traceback=traceback.format_exc())
    REPORT.mkdir(exist_ok=True)
    write(REPORT / 'pause-boundaries.json', result)
    print(json.dumps(dict(exit=result['exit'], nativeOwnedPauseMechanismOnly=True)), flush=True)
    raise SystemExit(result['exit'])
