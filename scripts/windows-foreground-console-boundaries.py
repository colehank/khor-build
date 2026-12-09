"""Prove console delivery on owned Python children before using it on Khor.

This probe runs no Khor code, MSI transaction, Rust build, or product test.
"""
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
HELPER = CONTROL / 'windows-owned-console-action.py'
API = runpy.run_path(str(HELPER))
Api, digest = API['Api'], API['digest']
ROOT = Path(os.environ['RUNNER_TEMP']) / 'foreground-console-private'
REPORT = Path(os.environ['RUNNER_TEMP']) / 'foreground-console-evidence'

WORKER = r'''
from pathlib import Path
import ctypes,json,os,runpy,sys,threading,time
from ctypes import wintypes
root,helper,nonce,mode=Path(sys.argv[1]),Path(sys.argv[2]),sys.argv[3],sys.argv[4]
api=runpy.run_path(str(helper))['Api']()
stop=threading.Event()
def control(event):
    with (root/'events.jsonl').open('a',encoding='utf-8') as stream:
        stream.write(json.dumps(dict(event=int(event),pid=os.getpid(),nonce=nonce,time=time.time()))+'\n')
        stream.flush();os.fsync(stream.fileno())
    if event in (0,1):stop.set()
    return True
callback_type=ctypes.WINFUNCTYPE(wintypes.BOOL,wintypes.DWORD)
callback=callback_type(control)
assert api.kernel.SetConsoleCtrlHandler(None,False)
assert api.kernel.SetConsoleCtrlHandler(ctypes.cast(callback,ctypes.c_void_p),True)
ready=dict(identity=api.identity(os.getpid(),False),nonce=nonce,mode=mode,
           window=int(api.kernel.GetConsoleWindow() or 0),consoleMembers=api.console())
with (root/'ready.json').open('x',encoding='utf-8') as stream:
    json.dump(ready,stream);stream.flush();os.fsync(stream.fileno())
sequence=0
while not stop.is_set() and not(root/'stop').exists():
    sequence+=1
    value=dict(sequence=sequence,nonce=nonce,pid=os.getpid(),time=time.time())
    temporary=root/'heartbeat.next';temporary.write_text(json.dumps(value));temporary.replace(root/'heartbeat.json')
    time.sleep(.05)
sys.exit(0)
'''


def write(path, value):
    with Path(path).open('x', encoding='utf-8') as stream:
        json.dump(value, stream, indent=2)
        stream.write('\n')
        stream.flush()
        os.fsync(stream.fileno())


def wait_for(predicate, label, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = predicate()
        if value is not None:
            return value
        time.sleep(.025)
    raise TimeoutError(label)


def read_if_ready(path):
    if not path.exists():
        return None
    try:
        return json.loads(path.read_text())
    except ValueError:
        return None


def events(path):
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def native_floors():
    class Memory(ctypes.Structure):
        _fields_ = [('length', wintypes.DWORD), ('load', wintypes.DWORD)] + [
            (name, ctypes.c_uint64) for name in ['totalPhysical', 'availablePhysical',
                'totalPage', 'availablePage', 'totalVirtual', 'availableVirtual', 'extended']]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    function = ctypes.WinDLL('kernel32', use_last_error=True).GlobalMemoryStatusEx
    function.argtypes = [ctypes.POINTER(Memory)]
    function.restype = wintypes.BOOL
    assert function(ctypes.byref(memory))
    disk = shutil.disk_usage(os.environ['RUNNER_TEMP']).free
    assert disk >= 15 * 1024 ** 3 and memory.availablePhysical >= 2 * 1024 ** 3
    return dict(diskAvailable=disk, memoryAvailable=memory.availablePhysical,
                diskFloorGiB=15, memoryFloorGiB=2)


def main(result):
    assert os.name == 'nt' and os.environ.get('GITHUB_ACTIONS') == 'true'
    assert not any(name in os.environ for name in ['RUST_MIN_STACK', 'TOKIO_WORKER_THREADS'])
    result['resourcesBefore'] = native_floors()
    inputs = {str(path.name): dict(bytes=path.stat().st_size, sha256=digest(path))
              for path in [Path(__file__), HELPER]}
    result['consumedControlsBefore'] = inputs
    ROOT.mkdir(mode=0o700)
    REPORT.mkdir(mode=0o700)
    script = ROOT / 'owned-console-worker.py'
    script.write_text(WORKER, encoding='utf-8')
    api = Api()
    spawner = api.identity(os.getpid(), False)
    parents = api.parents()
    protected = set()
    ancestor = os.getpid()
    while ancestor and ancestor not in protected:
        protected.add(ancestor)
        ancestor = parents.get(ancestor, 0)
    environment = dict(os.environ)
    for key in list(environment):
        if key.endswith('_TOKEN') or key.endswith('_API_KEY') or key.startswith('KHOR_'):
            environment.pop(key, None)
    for name in ['home', 'tmp']:
        (ROOT / name).mkdir()
    environment.update(HOME=str(ROOT / 'home'), USERPROFILE=str(ROOT / 'home'),
        TMP=str(ROOT / 'tmp'), TEMP=str(ROOT / 'tmp'), TMPDIR=str(ROOT / 'tmp'),
        PYTHONDONTWRITEBYTECODE='1')
    live = []
    logs = []

    def launch(name, console):
        root = REPORT / name
        root.mkdir()
        nonce = uuid.uuid4().hex
        command = [sys.executable, '-B', '-S', str(script), str(root), str(HELPER), nonce, name]
        log = (root / 'process.log').open('xb')
        logs.append(log)
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 0
        process = subprocess.Popen(command, cwd=ROOT, env=environment,
            stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
            startupinfo=startup, creationflags=subprocess.CREATE_NEW_CONSOLE if console else 0)
        entry = api.identity(process.pid)
        assert entry is not None and api.parents().get(entry['pid']) == spawner['pid']
        live.append((process, entry))
        ready = wait_for(lambda: read_if_ready(root / 'ready.json'), name + ' readiness')
        assert ready['nonce'] == nonce and ready['mode'] == name
        assert ready['identity'] == api.identity(entry['pid'], False)
        api.same(entry)
        if console:
            assert ready['window'] and ready['consoleMembers'] == [entry['pid']]
        write(root / 'launch.json', dict(command=command, nonce=nonce, identity=entry,
            ready=ready, creationflags=subprocess.CREATE_NEW_CONSOLE if console else 0))
        return process, entry, root, nonce

    def stop(process, entry):
        if process.poll() is None:
            api.same(entry)
            assert entry['pid'] not in protected
            assert api.parents().get(entry['pid']) == spawner['pid']
            process.kill()
        process.wait(timeout=10)
        assert api.identity(entry['pid'], False) is None

    try:
        canary, canary_entry, canary_root, _ = launch('canary', False)
        protected.add(canary_entry['pid'])
        result['spawner'] = spawner
        result['protectedPids'] = sorted(protected)
        result['canary'] = canary_entry
        for action in ['ctrl_c', 'ctrl_break', 'console_close', 'client_exit']:
            row = dict(action=action, exit=1)
            result['cases'].append(row)
            before = wait_for(lambda: read_if_ready(canary_root / 'heartbeat.json'), 'canary heartbeat')
            process, entry, root, nonce = launch(action, True)
            started = time.monotonic()
            row.update(target=entry, nonce=nonce)
            if action == 'client_exit':
                stop(process, entry)
                row['onlyOwnedClientTerminated'] = True
            else:
                plan = dict(schema=1, nonce=nonce, action=action,
                    privateRoot=str(REPORT), kind='owned-python-console-probe', target=entry,
                    spawner=spawner, protectedPids=sorted(protected), helperSHA256=digest(HELPER))
                plan_path, output = root / 'action-plan.json', root / 'action-result.json'
                write(plan_path, plan)
                log = (root / 'helper.log').open('xb')
                logs.append(log)
                command = [sys.executable, '-B', '-S', str(HELPER), str(plan_path), str(output)]
                helper = subprocess.Popen(command, cwd=ROOT, env=environment,
                    stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT,
                    creationflags=subprocess.DETACHED_PROCESS | subprocess.CREATE_NEW_PROCESS_GROUP)
                helper_entry = api.identity(helper.pid)
                assert helper_entry is not None
                live.append((helper, helper_entry))
                row['helper'] = helper_entry
                row['helperCommand'] = command
                assert helper.wait(timeout=20) == 0
                delivery = json.loads(output.read_text())
                assert delivery['exit'] == 0 and delivery['nonce'] == nonce
                assert delivery['helperPid'] == helper.pid
                assert delivery['targetBefore'] == entry
                assert delivery['consoleWindow'] == json.loads((root / 'ready.json').read_text())['window']
                assert delivery['helperStartedDetached'] and delivery['helperEndedDetached']
                assert delivery['noProtectedProcessAttached'] and delivery['actionActuallyRequested']
                assert set(delivery['consoleMembersBefore']) == {entry['pid'], helper.pid}
                row['delivery'] = delivery
                process.wait(timeout=15)
            received = events(root / 'events.jsonl')
            expected = {'ctrl_c': 0, 'ctrl_break': 1, 'console_close': 2}.get(action)
            if expected is None:
                assert not received
            else:
                assert len(received) == 1 and received[0]['event'] == expected
                assert received[0]['nonce'] == nonce and received[0]['pid'] == entry['pid']
                if action in ['ctrl_c', 'ctrl_break']:
                    assert process.returncode == 0
                else:
                    assert row['delivery']['helperDetachedBeforeWindowClose']
            api.same(canary_entry)
            api.same(spawner, False)
            assert not events(canary_root / 'events.jsonl')
            def advancing():
                value = read_if_ready(canary_root / 'heartbeat.json')
                return value if value and value['sequence'] > before['sequence'] else None
            after = wait_for(advancing, 'protected canary progress')
            assert api.identity(entry['pid'], False) is None
            row.update(exit=0, events=received, targetExit=process.returncode,
                elapsedSeconds=time.monotonic() - started, canaryBefore=before, canaryAfter=after,
                protectedSpawnerAndCanaryUnchanged=True, targetNoLongerLive=True)
        (canary_root / 'stop').touch(exist_ok=False)
        assert canary.wait(timeout=10) == 0
        assert api.identity(canary_entry['pid'], False) is None
        result['canaryNaturallyRetired'] = True
        result['resourcesAfter'] = native_floors()
        result['consumedControlsAfter'] = {str(path.name): dict(bytes=path.stat().st_size, sha256=digest(path))
                                          for path in [Path(__file__), HELPER]}
        assert result['consumedControlsAfter'] == inputs
        result.update(exit=0, actualFourConsoleMechanismsQualified=True)
    finally:
        for process, entry in reversed(live):
            if process.poll() is None:
                # The canary is deliberately protected during all actions. Its
                # cleanup uses its exact retained handle/birth, only at the end.
                if entry['pid'] == result.get('canary', {}).get('pid'):
                    protected.remove(entry['pid'])
                stop(process, entry)
        for log in logs:
            log.close()


if __name__ == '__main__':
    value = dict(exit=1, nativeConsoleMechanismsOnly=True, noKhorOrMsiExecuted=True,
        noProductRuntimeOrResourceQualification=True, defaultStacksUnchanged=True,
        wholeGoalComplete=False, cases=[], localUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    try:
        main(value)
    except BaseException as error:
        value.update(exit=1, error=repr(error), traceback=traceback.format_exc())
    REPORT.mkdir(exist_ok=True)
    write(REPORT / 'console-boundaries.json', value)
    print(json.dumps(dict(exit=value['exit'], nativeConsoleMechanismsOnly=True,
                         cases=len(value['cases']))), flush=True)
    raise SystemExit(value['exit'])
