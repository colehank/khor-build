"""Exercise only the observer with real private Python process chains on Windows.

These are OS/fixture boundaries, never Khor, MSI or lifecycle qualification.
"""
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import time
import traceback
import uuid

CONTROL = Path(__file__).resolve().parent
ROOT = Path(os.environ["RUNNER_TEMP"]) / "resident-role-boundaries-private"
REPORT = Path(os.environ["RUNNER_TEMP"]) / "resident-role-boundaries-evidence"
ROOT.mkdir(mode=0o700)
REPORT.mkdir(mode=0o700)
Fixture = runpy.run_path(str(CONTROL / "runtime-windows-live-fixture.py"))["Fixture"]
observe = runpy.run_path(str(CONTROL / "windows-resident-roles.py"))["observe"]
digest = lambda path: hashlib.sha256(Path(path).read_bytes()).hexdigest()
result = dict(exit=1, osObserverOnly=True, noKhorOrMsiExecuted=True,
              noProductRuntimeQualification=True, wholeGoalComplete=False, cases=[])


def wait_for(predicate, label, seconds=10):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = predicate()
        if value is not None:
            return value
        time.sleep(0.05)
    raise TimeoutError(label)


class Native(Fixture):
    """Use the unchanged fixture's actual native identity and ownership methods."""
    def __init__(self, root, program, sha):
        self.root, self.program = root, program
        self.store = root / ".khor"
        self.store.mkdir()
        self.report = REPORT / root.name
        self.report.mkdir()
        self.canary = None
        self.result = dict(events=[])
        self.config = dict(oldCliSHA256=sha, currentCliSHA256=sha, permittedResidentSHA256=[sha])
        self.owned, self.keepers, self.protected = {}, [], {}
        self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        self.kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        self.kernel.OpenProcess.restype = wintypes.HANDLE
        self.kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        self.kernel.CloseHandle.restype = wintypes.BOOL
        self.kernel.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.c_void_p] * 4
        self.kernel.GetProcessTimes.restype = wintypes.BOOL
        self.kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        self.kernel.GetExitCodeProcess.restype = wintypes.BOOL
        self.kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                                         wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
        self.kernel.QueryFullProcessImageNameW.restype = wintypes.BOOL
        self.kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
        self.kernel.TerminateProcess.restype = wintypes.BOOL
        self.kernel.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
        self.kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        parents = self.process_parents()
        pid = os.getpid()
        while pid and pid not in self.protected:
            self.protected[pid] = dict(pid=pid)
            pid = parents.get(pid, 0)


WORKER = r'''
import json,os,subprocess,sys,time
from pathlib import Path
root=Path(sys.argv[1]);role=sys.argv[2];mode=sys.argv[3];nonce=sys.argv[4]
(root/(role+'.json')).write_text(json.dumps(dict(pid=os.getpid(),nonce=nonce)))
child=None
if role=='entry':
 target=root/('outside/khor.exe' if mode=='outside' else 'runtime/cli/khor.exe') if mode!='legacy' else root/'runtime/node/khor-server.exe'
 nextrole='keeper' if mode!='legacy' else 'node'
 child=subprocess.Popen([str(target),'-B','-S',__file__,str(root),nextrole,mode,nonce],cwd=root,
  stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,
  creationflags=subprocess.DETACHED_PROCESS|subprocess.CREATE_NEW_PROCESS_GROUP)
elif role=='keeper':
 child=subprocess.Popen([str(root/'runtime/node/khor-server.exe'),'-B','-S',__file__,str(root),'node',mode,nonce],cwd=root,
  stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
while not(root/'stop').exists():
 if role=='entry'and mode!='legacy'and(root/'detach-entry').exists():sys.exit(0)
 time.sleep(.05)
if child is not None:child.wait(timeout=10)
'''


def rejected(fixture, node, name):
    before = dict(fixture.owned)
    entries = list(fixture.keepers)
    try:
        observe(fixture, node)
    except AssertionError as error:
        assert fixture.owned == before and fixture.keepers == entries
        fixture.same(node)
        return dict(name=name, rejected=True, reason=str(error), noOwnershipMutation=True)
    raise AssertionError("Invalid role observation was accepted: " + name)


def case(mode):
    root = ROOT / mode
    root.mkdir()
    for directory in ["home", "tmp", "runtime/cli", "runtime/node", "selected", "outside"]:
        (root / directory).mkdir(parents=True, exist_ok=True)
    for name in ["selected/khor.exe", "runtime/cli/khor.exe", "runtime/node/khor-server.exe", "outside/khor.exe"]:
        shutil.copy2(sys.executable, root / name)
    script = root / "process-chain.py"
    script.write_text(WORKER, encoding="utf-8")
    nonce = uuid.uuid4().hex
    environment = dict(os.environ)
    for key in list(environment):
        if key.endswith("_TOKEN") or key.endswith("_API_KEY") or key.startswith("KHOR_"):
            environment.pop(key, None)
    environment.update(HOME=str(root / "home"), USERPROFILE=str(root / "home"),
                       TMP=str(root / "tmp"), TEMP=str(root / "tmp"), TMPDIR=str(root / "tmp"),
                       PYTHONHOME=sys.base_prefix, PYTHONDONTWRITEBYTECODE="1")
    environment["PATH"] = str(Path(sys.executable).parent) + os.pathsep + environment["PATH"]
    fixture = Native(root, root / "selected/khor.exe", digest(sys.executable))
    row = dict(mode=mode, exit=1, rejections=[], noKhorOrMsiExecuted=True)
    launcher = None
    try:
        launcher = subprocess.Popen([str(fixture.program), "-B", "-S", str(script), str(root), "entry", mode, nonce],
            cwd=root, env=environment, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NEW_CONSOLE)
        entry = fixture.adopt(fixture.identity(launcher.pid, physical=False))
        fixture.keepers.append((launcher, entry))
        def process(role):
            path = root / (role + ".json")
            if not path.exists():
                return None
            try:
                data = json.loads(path.read_text())
            except ValueError:
                return None
            assert data["nonce"] == nonce
            value = fixture.identity(data["pid"])
            assert value is not None
            assert Path(value["image"]).resolve().is_relative_to(root.resolve())
            assert value["sha256"] == digest(sys.executable)
            return value
        node = wait_for(lambda: process("node"), "actual private node process")
        fixture.adopt(node)
        keeper = entry if mode == "legacy" else wait_for(lambda: process("keeper"), "actual private keeper process")
        receipt = fixture.store / "serve.pid"
        receipt.write_text(str(keeper["pid"]))
        if mode == "outside":
            row["rejections"].append(rejected(fixture, node, "private keeper outside runtime"))
            fixture.adopt(keeper)
        else:
            receipt.write_text(str(os.getpid()))
            row["rejections"].append(rejected(fixture, node, "wrong receipt"))
            receipt.write_text(str(keeper["pid"]))
            fixture.config.update(oldCliSHA256="0" * 64, currentCliSHA256="0" * 64)
            row["rejections"].append(rejected(fixture, node, "wrong physical CLI binding"))
            fixture.config.update(oldCliSHA256=digest(sys.executable), currentCliSHA256=digest(sys.executable))
            original = fixture.owned[entry["pid"]]
            fixture.owned[entry["pid"]] = dict(original, birth=original["birth"] + 1)
            row["rejections"].append(rejected(fixture, node, "wrong foreground birth"))
            fixture.owned[entry["pid"]] = original
            fixture.protected[keeper["pid"]] = keeper
            row["rejections"].append(rejected(fixture, node, "protected parent"))
            del fixture.protected[keeper["pid"]]
            proved = observe(fixture, node)
            assert proved["keeper"]["pid"] == keeper["pid"]
            assert proved["detachedPrivateKeeper"] == (mode == "private")
            assert fixture.keepers[0][0] is launcher and fixture.keepers[0][1] == proved["keeper"]
            row["before"] = proved
            if mode == "private":
                (root / "detach-entry").write_text("detach\n")
                launcher.wait(timeout=10)
                assert launcher.returncode == 0
                after = observe(fixture, node)
                assert after["keeper"] == proved["keeper"] and after["resident"] == proved["resident"]
                assert after["foregroundEntryState"] is None and after["foregroundEntryExit"] == 0
                row["afterClientExit"] = after
        row["exit"] = 0
    except BaseException as error:
        row.update(error=repr(error), traceback=traceback.format_exc())
    finally:
        (root / "stop").write_text("stop\n")
        try:
            if launcher is not None:
                launcher.wait(timeout=15)
            for identity in fixture.owned.values():
                wait_for(lambda identity=identity: True if fixture.identity(identity["pid"], physical=False) is None else None,
                         "owned native helper process exit", 15)
            row["allOwnedProcessesExited"] = True
        except BaseException as error:
            row.update(exit=1, cleanupError=repr(error))
            for identity in reversed(list(fixture.owned.values())):
                fixture.stop(identity)
        (REPORT / (mode + ".json")).write_text(json.dumps(row, indent=2) + "\n", encoding="utf-8")
    return row


try:
    assert os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
    assert shutil.disk_usage(ROOT).free >= 15 * 1024**3
    class Memory(ctypes.Structure):
        _fields_ = [("length", wintypes.DWORD), ("load", wintypes.DWORD)] + [
            (name, ctypes.c_uint64) for name in ["totalPhysical", "availablePhysical", "totalPage",
                                               "availablePage", "totalVirtual", "availableVirtual", "availableExtended"]]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
    assert memory.availablePhysical >= 2 * 1024**3
    result["admission"] = dict(diskFreeBytes=shutil.disk_usage(ROOT).free,
                               memoryAvailableBytes=memory.availablePhysical)
    result["scriptsSHA256"] = {name: digest(CONTROL / name) for name in [
        "runtime-windows-live-fixture.py", "windows-resident-roles.py", Path(__file__).name]}
    result["nativePythonImageSHA256"] = digest(sys.executable)
    result["cases"] = [case(mode) for mode in ["private", "legacy", "outside"]]
    assert all(row["exit"] == 0 and row["allOwnedProcessesExited"] for row in result["cases"])
    assert sum(len(row["rejections"]) for row in result["cases"]) == 9
    result.update(exit=0, onlyNativeObserverBoundariesPassed=True)
except BaseException as error:
    result.update(error=repr(error), traceback=traceback.format_exc())
finally:
    (REPORT / "result.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: result[k] for k in ["exit", "osObserverOnly", "noProductRuntimeQualification", "wholeGoalComplete"]}), flush=True)
sys.exit(result["exit"])
