"""Observe private process/console isolation during an actual resource-based RM shutdown."""
import argparse
import ctypes
from ctypes import wintypes as w
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time
import traceback
import uuid


def save(path, value):
    temporary = path.with_name(path.name + ".partial-" + str(os.getpid()))
    temporary.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")
    temporary.replace(path)


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


parser = argparse.ArgumentParser()
parser.add_argument("--bootstrap", action="store_true")
parser.add_argument("--controller", action="store_true")
parser.add_argument("--worker", action="store_true")
parser.add_argument("--launcher", action="store_true")
parser.add_argument("--isolate", action="store_true")
parser.add_argument("--root", type=Path)
parser.add_argument("--nonce")
args = parser.parse_args()
assert os.name == "nt"
script = Path(__file__).resolve()
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
kernel.GetCurrentProcess.restype = w.HANDLE
kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
kernel.OpenProcess.restype = w.HANDLE
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.GetProcessTimes.argtypes = [w.HANDLE] + [ctypes.POINTER(w.FILETIME)] * 4
kernel.GetProcessTimes.restype = w.BOOL
kernel.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, ctypes.POINTER(w.DWORD)]
kernel.QueryFullProcessImageNameW.restype = w.BOOL
kernel.GetConsoleProcessList.argtypes = [ctypes.POINTER(w.DWORD), w.DWORD]
kernel.GetConsoleProcessList.restype = w.DWORD
kernel.ProcessIdToSessionId.argtypes = [w.DWORD, ctypes.POINTER(w.DWORD)]
kernel.ProcessIdToSessionId.restype = w.BOOL
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.WaitForSingleObject.restype = w.DWORD
kernel.TerminateProcess.argtypes = [w.HANDLE, w.UINT]
kernel.TerminateProcess.restype = w.BOOL
kernel.RegisterApplicationRestart.argtypes = [w.LPCWSTR, w.DWORD]
kernel.RegisterApplicationRestart.restype = ctypes.c_long
kernel.UnregisterApplicationRestart.restype = ctypes.c_long


def birth(handle):
    times = [w.FILETIME() for _ in range(4)]
    assert kernel.GetProcessTimes(handle, *(ctypes.byref(t) for t in times))
    return (times[0].dwHighDateTime << 32) | times[0].dwLowDateTime


def identity(handle, pid):
    started = birth(handle)
    image = ctypes.create_unicode_buffer(32768)
    size = w.DWORD(len(image))
    assert kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size))
    session = w.DWORD()
    assert kernel.ProcessIdToSessionId(pid, ctypes.byref(session))
    return dict(pid=pid, birth=started,
                image=image.value, sessionId=session.value)


def console():
    values = (w.DWORD * 128)()
    count = kernel.GetConsoleProcessList(values, len(values))
    assert 0 < count <= len(values), dict(consoleCount=count, error=ctypes.get_last_error())
    return list(values[:count])


def elevated():
    api = ctypes.WinDLL("advapi32", use_last_error=True)
    api.OpenProcessToken.argtypes = [w.HANDLE, w.DWORD, ctypes.POINTER(w.HANDLE)]
    api.OpenProcessToken.restype = w.BOOL
    api.GetTokenInformation.argtypes = [w.HANDLE, ctypes.c_int, w.LPVOID, w.DWORD, ctypes.POINTER(w.DWORD)]
    api.GetTokenInformation.restype = w.BOOL
    token, value, length = w.HANDLE(), w.DWORD(), w.DWORD()
    assert api.OpenProcessToken(kernel.GetCurrentProcess(), 8, ctypes.byref(token))
    try:
        assert api.GetTokenInformation(token, 20, ctypes.byref(value), ctypes.sizeof(value), ctypes.byref(length))
        return bool(value.value)
    finally:
        kernel.CloseHandle(token)


def spawn(command, root, name, environment):
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    with (root / (name + ".stdout.log")).open("xb") as out, (root / (name + ".stderr.log")).open("xb") as err:
        return subprocess.Popen(command, cwd=root, env=environment, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=err, creationflags=subprocess.CREATE_NEW_CONSOLE,
                                startupinfo=startup)


if args.bootstrap:
    assert os.environ.get("GITHUB_ACTIONS") == "true"
    root = Path(os.environ["RUNNER_TEMP"]) / "windows-supervisor-isolation-evidence"
    root.mkdir(exist_ok=False)
    nonce = uuid.uuid4().hex
    save(root / "owner.json", dict(nonce=nonce, controlCommit=os.environ["GITHUB_SHA"],
                                  noKhorOrMsiExecution=True))
    shutil.copy2(script, root / script.name)
    environment = {k: v for k, v in os.environ.items()
                   if not k.endswith(("_TOKEN", "_API_KEY")) and not k.startswith("KHOR_")}
    for name in ("home", "runtime", "tmp"):
        (root / name).mkdir()
    environment.update(HOME=str(root / "home"), USERPROFILE=str(root / "home"),
                       TMP=str(root / "tmp"), TEMP=str(root / "tmp"), TMPDIR=str(root / "tmp"))
    proc = spawn([sys.executable, "-B", "-S", str(root / script.name), "--controller",
                  "--root", str(root), "--nonce", nonce], root, "controller", environment)
    save(root / "bootstrap.json", dict(controller=identity(proc._handle, proc.pid), nonce=nonce,
                                      sourceSHA256=sha(script), controlCommit=os.environ["GITHUB_SHA"]))
    try:
        code = proc.wait(timeout=300)
    except subprocess.TimeoutExpired:
        (root / "stop").touch()
        try:
            code = proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait(timeout=15)
            raise
    print(json.dumps(dict(controllerExit=code, evidence=str(root))), flush=True)
    sys.exit(code)

root, nonce = args.root.resolve(), args.nonce
assert root.is_dir() and len(nonce) == 32
report = root if args.controller else root.parent
assert report.name == "windows-supervisor-isolation-evidence"
assert json.loads((report / "owner.json").read_text())["nonce"] == nonce
own = identity(kernel.GetCurrentProcess(), os.getpid())
own.update(nonce=nonce, consolePids=console(), elevated=elevated(),
           interpreterSHA256=sha(sys.executable), scriptSHA256=sha(script),
           cwd=str(Path.cwd()), argv=sys.argv)

if args.launcher or args.worker:
    stopped = threading.Event()
    kind = "launcher" if args.launcher else "worker"
    began = time.monotonic()
    handler_type = ctypes.WINFUNCTYPE(w.BOOL, w.DWORD)

    @handler_type
    def handler(event):
        save(root / (kind + "-event.json"), dict(event=int(event), pid=os.getpid(),
             birth=own["birth"], nonce=nonce, seconds=time.monotonic() - began))
        stopped.set()
        time.sleep(0.2)
        return True

    kernel.SetConsoleCtrlHandler.argtypes = [handler_type, w.BOOL]
    kernel.SetConsoleCtrlHandler.restype = w.BOOL
    assert kernel.SetConsoleCtrlHandler(handler, True)
    if args.launcher:
        environment = dict(os.environ)
        command = [str(root / "runtime image with spaces/python.exe"), "-B", "-S", str(script),
                   "--worker", "--root", str(root), "--nonce", nonce]
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        with (root / "worker.stdout.log").open("xb") as out, (root / "worker.stderr.log").open("xb") as err:
            child = subprocess.Popen(command, cwd=root, env=environment, stdin=subprocess.DEVNULL,
                                     stdout=out, stderr=err, close_fds=True,
                                     creationflags=subprocess.CREATE_NEW_CONSOLE if args.isolate else 0,
                                     startupinfo=startup)
        own.update(worker=identity(child._handle, child.pid), workerCreationFlags=
                   subprocess.CREATE_NEW_CONSOLE if args.isolate else 0)
    save(root / (kind + ".json"), own)
    tick = 0
    while not stopped.wait(0.1) and not (root / "stop").exists() and not (report / "stop").exists() and time.monotonic() - began < 240:
        tick += 1
        save(root / (kind + "-tick.json"), dict(pid=os.getpid(), birth=own["birth"], tick=tick,
                                              seconds=time.monotonic() - began))
    save(root / (kind + "-exit.json"), dict(pid=os.getpid(), birth=own["birth"], nonce=nonce,
                                           seconds=time.monotonic() - began))
    # The launcher deliberately does not terminate the worker on its own exit.
    sys.exit(0)

assert args.controller
save(root / "controller.json", own)
result = dict(exit=1, scope="two private copied-interpreter process/console mechanisms only",
              noKhorOrMsiExecution=True, noReboot=True, noPrivilegeChange=True,
              productUpgradeAndThirtySecondFallbackQualified=False, cases=[])

class Unique(ctypes.Structure):
    _fields_ = [("pid", w.DWORD), ("started", w.FILETIME)]

class Process(ctypes.Structure):
    _fields_ = [("unique", Unique), ("appName", w.WCHAR * 256), ("service", w.WCHAR * 64),
               ("appType", ctypes.c_int), ("appStatus", w.ULONG), ("sessionId", w.DWORD), ("restartable", w.BOOL)]

rm = ctypes.WinDLL("Rstrtmgr", use_last_error=True)
rm.RmStartSession.argtypes = [ctypes.POINTER(w.DWORD), w.DWORD, w.LPWSTR]
rm.RmStartSession.restype = w.DWORD
rm.RmRegisterResources.argtypes = [w.DWORD, w.UINT, ctypes.c_void_p, w.UINT, ctypes.POINTER(Unique), w.UINT, ctypes.c_void_p]
rm.RmRegisterResources.restype = w.DWORD
rm.RmGetList.argtypes = [w.DWORD, ctypes.POINTER(w.UINT), ctypes.POINTER(w.UINT), ctypes.POINTER(Process), ctypes.POINTER(w.DWORD)]
rm.RmGetList.restype = w.DWORD
rm.RmShutdown.argtypes = [w.DWORD, w.ULONG, ctypes.c_void_p]
rm.RmShutdown.restype = w.DWORD
rm.RmEndSession.argtypes = [w.DWORD]
rm.RmEndSession.restype = w.DWORD

def affected(session):
    needed, count, reasons = w.UINT(), w.UINT(32), w.DWORD()
    rows = (Process * 32)()
    code = int(rm.RmGetList(session, ctypes.byref(needed), ctypes.byref(count), rows, ctypes.byref(reasons)))
    assert code == 0 and count.value <= 32, dict(code=code, needed=needed.value)
    return dict(code=code, rebootReasons=reasons.value, processes=[dict(pid=p.unique.pid,
        birth=(p.unique.started.dwHighDateTime << 32) | p.unique.started.dwLowDateTime,
        appType=p.appType, sessionId=p.sessionId, restartable=bool(p.restartable)) for p in rows[:count.value]])

def copy_interpreter(target):
    target.mkdir()
    source = Path(sys.executable)
    files = [source, *Path(sys.base_prefix).glob("*.dll")]
    assert any(p.name.lower().startswith("python3") and p.suffix.lower() == ".dll" for p in files)
    rows = {}
    for path in files:
        destination = target / ("python.exe" if path == source else path.name)
        shutil.copy2(path, destination)
        assert sha(destination) == sha(path)
        rows[destination.name] = dict(bytes=destination.stat().st_size, sha256=sha(destination))
    return rows

def run_case(isolate):
    case = root / ("isolated-console" if isolate else "shared-console")
    case.mkdir()
    row = dict(isolatedConsole=isolate, exit=1, restartRegistrationNotUsed=True)
    result["cases"].append(row)
    session, started = w.DWORD(), False
    proc, worker = None, None
    cleanup = []
    try:
        row["installedCopies"] = copy_interpreter(case / "installer path with spaces")
        row["runtimeCopies"] = copy_interpreter(case / "runtime image with spaces")
        installed = case / "installer path with spaces/python.exe"
        runtime = case / "runtime image with spaces/python.exe"
        assert installed.stat().st_ino != runtime.stat().st_ino
        environment = dict(os.environ, PYTHONHOME=sys.base_prefix)
        command = [str(installed), "-B", "-S", str(script), "--launcher", "--root", str(case), "--nonce", nonce]
        if isolate:
            command.append("--isolate")
        proc = spawn(command, case, "launcher", environment)
        expected = identity(proc._handle, proc.pid)
        began = time.monotonic()
        while not all((case / n).exists() for n in ("launcher.json", "worker.json", "worker-tick.json")):
            assert proc.poll() is None and time.monotonic() - began < 20
            assert not (root / "stop").exists()
            time.sleep(0.05)
        launcher = json.loads((case / "launcher.json").read_text())
        child = json.loads((case / "worker.json").read_text())
        assert all(launcher[k] == expected[k] for k in ("pid", "birth", "image"))
        assert all(child[k] == launcher["worker"][k] for k in ("pid", "birth", "image"))
        assert Path(launcher["image"]).resolve() == installed.resolve()
        assert Path(child["image"]).resolve() == runtime.resolve()
        assert child["nonce"] == launcher["nonce"] == nonce
        shared = set(launcher["consolePids"]) & set(child["consolePids"])
        # Each process records its console before or after the child attach;
        # the child must see its parent exactly in the shared variant.
        assert (launcher["pid"] in child["consolePids"]) == (not isolate)
        assert not set(own["consolePids"]) & set(child["consolePids"])
        assert not set(own["consolePids"]) & set(launcher["consolePids"])
        worker = kernel.OpenProcess(0x1000 | 0x100000 | 1, False, child["pid"])
        assert worker and identity(worker, child["pid"]) == {k:child[k] for k in ("pid", "birth", "image", "sessionId")}
        row.update(launcher=launcher, worker=child, consoleOverlap=sorted(shared),
                   initialWorkerTick=json.loads((case / "worker-tick.json").read_text()))
        key = ctypes.create_unicode_buffer(33)
        assert rm.RmStartSession(ctypes.byref(session), 0, key) == 0
        started = True
        files = (w.LPCWSTR * 1)(str(installed))
        assert rm.RmRegisterResources(session, 1, ctypes.cast(files, ctypes.c_void_p), 0, None, 0, None) == 0
        before = affected(session)
        row["beforeShutdown"] = before
        save(root / "result.json", result)
        assert before["rebootReasons"] == 0 and len(before["processes"]) == 1
        assert all(before["processes"][0][k] == launcher[k] for k in ("pid", "birth"))
        assert not before["processes"][0]["restartable"]
        action = time.monotonic()
        row["shutdownCode"] = int(rm.RmShutdown(session, 0, None))
        row["shutdownSeconds"] = time.monotonic() - action
        row["afterShutdown"] = affected(session)
        row["launcherExit"] = proc.wait(timeout=10)
        assert row["shutdownCode"] == 0
        observation = time.monotonic()
        while time.monotonic() - observation < 2:
            time.sleep(0.1)
        alive = kernel.WaitForSingleObject(worker, 0) == 258
        row["workerSurvived"] = alive
        row["lastWorkerTick"] = json.loads((case / "worker-tick.json").read_text())
        if alive:
            row["sameWorkerIdentity"] = identity(worker, child["pid"])
            assert row["sameWorkerIdentity"] == {k:child[k] for k in ("pid", "birth", "image", "sessionId")}
            assert row["lastWorkerTick"]["tick"] > row["initialWorkerTick"]["tick"]
        if isolate:
            assert alive, "A runtime worker with its own console must survive shutdown of the installed launcher"
        row["exit"] = 0
    except BaseException:
        row["error"] = traceback.format_exc()
        raise
    finally:
        save(root / "result.json", result)
        if started:
            row["endSessionCode"] = int(rm.RmEndSession(session))
        (case / "stop").touch()
        for handle, expected_pid in [(worker, row.get("worker", {}).get("pid")),
                                     (proc._handle if proc else None, proc.pid if proc else None)]:
            if not handle:
                continue
            if kernel.WaitForSingleObject(handle, 5000) == 258:
                assert kernel.TerminateProcess(handle, 1)
                assert kernel.WaitForSingleObject(handle, 10000) == 0
                cleanup.append(dict(pid=expected_pid, forcedAfterPrivateStop=True))
            else:
                assert kernel.WaitForSingleObject(handle, 0) == 0
                cleanup.append(dict(pid=expected_pid, alreadyExited=True))
        if worker:
            kernel.CloseHandle(worker)
        if proc:
            proc.wait(timeout=10)
        row["cleanup"] = cleanup
        row["cleanupComplete"] = len(cleanup) == 2
        save(root / "result.json", result)

try:
    assert shutil.disk_usage(root).free >= 15 * 1024**3
    class Memory(ctypes.Structure):
        _fields_ = [("length", w.DWORD), ("load", w.DWORD)] + [(name, ctypes.c_ulonglong) for name in (
            "totalPhysical", "availablePhysical", "totalPage", "availablePage", "totalVirtual", "availableVirtual", "availableExtended")]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    assert kernel.GlobalMemoryStatusEx(ctypes.byref(memory)) and memory.availablePhysical >= 2 * 1024**3
    result["admission"] = dict(diskFreeBytes=shutil.disk_usage(root).free, memoryAvailableBytes=memory.availablePhysical)
    assert ctypes.sizeof(Unique) == 12 and ctypes.sizeof(Process) == 668
    run_case(False)
    run_case(True)
    assert len(result["cases"]) == 2 and all(c["exit"] == 0 and c["cleanupComplete"] for c in result["cases"])
    result.update(exit=0, isolatedWorkerSurvivedActualRmResourceShutdown=True,
                  sharedConsoleWorkerSurvived=result["cases"][0]["workerSurvived"])
except BaseException:
    result["error"] = traceback.format_exc()
finally:
    save(root / "result.json", result)
print(json.dumps({k:result[k] for k in ("exit", "scope", "noKhorOrMsiExecution")}), flush=True)
sys.exit(result["exit"])
