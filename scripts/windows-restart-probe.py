"""Observe Restart Manager for one private child; no Khor binaries or MSI involved."""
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
parser.add_argument("--target", action="store_true")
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
    root = Path(os.environ["RUNNER_TEMP"]) / "windows-restart-mechanism-evidence"
    root.mkdir(exist_ok=False)
    nonce = uuid.uuid4().hex
    save(root / "owner.json", dict(nonce=nonce, controlCommit=os.environ["GITHUB_SHA"]))
    shutil.copy2(script, root / "windows-restart-probe.py")
    environment = {k: v for k, v in os.environ.items()
                   if not k.endswith(("_TOKEN", "_API_KEY")) and not k.startswith("KHOR_")}
    for name in ("home", "runtime", "tmp"):
        (root / name).mkdir()
    environment.update(HOME=str(root / "home"), USERPROFILE=str(root / "home"),
                       TMP=str(root / "tmp"), TEMP=str(root / "tmp"), TMPDIR=str(root / "tmp"),
                       KHOR_HOME=str(root / "home/store"), KHOR_RUNTIME_DIR=str(root / "runtime"),
                       KHOR_WEB_MODE="loopback", KHOR_WEB_PORT="49179", KHOR_NO_MDNS="1",
                       KHOR_NAME="restart-probe-" + nonce, KHOR_RESTART_PROBE_MARKER="synthetic-" + nonce)
    proc = spawn([sys.executable, "-B", "-S", str(root / script.name), "--controller",
                  "--root", str(root), "--nonce", nonce], root, "controller", environment)
    save(root / "bootstrap.json", dict(controller=identity(proc._handle, proc.pid), nonce=nonce,
                                      sourceSHA256=sha(script), controlCommit=os.environ["GITHUB_SHA"]))
    try:
        code = proc.wait(timeout=600)
    except subprocess.TimeoutExpired:
        # The controller owns cleanup. Signal it before terminating only our own direct child.
        (root / "stop").touch()
        try:
            code = proc.wait(timeout=45)
        except subprocess.TimeoutExpired:
            proc.terminate()
            proc.wait(timeout=30)
            raise
    print(json.dumps(dict(controllerExit=code, evidence=str(root))), flush=True)
    sys.exit(code)


root, nonce = args.root.resolve(), args.nonce
assert root.is_dir() and len(nonce) == 32 and root.name == "windows-restart-mechanism-evidence"
assert json.loads((root / "owner.json").read_text())["nonce"] == nonce
own = identity(kernel.GetCurrentProcess(), os.getpid())
own.update(nonce=nonce, elevated=elevated(), consolePids=console(), cwd=str(Path.cwd()),
           interpreterSHA256=sha(sys.executable), scriptSHA256=sha(script), argv=sys.argv)
assert os.getpid() in own["consolePids"]

if args.target:
    began = time.monotonic()
    command = subprocess.list2cmdline(["-B", "-S", str(script), "--target", "--root", str(root), "--nonce", nonce])
    registration = int(kernel.RegisterApplicationRestart(command, 0xB))
    own.update(registrationHRESULT=registration, restartArguments=command, flags=0xB,
               environment={key: os.environ.get(key) for key in (
                   "HOME", "USERPROFILE", "TMP", "TEMP", "TMPDIR", "KHOR_HOME", "KHOR_RUNTIME_DIR",
                   "KHOR_WEB_MODE", "KHOR_WEB_PORT", "KHOR_NO_MDNS", "KHOR_NAME", "KHOR_RESTART_PROBE_MARKER")})
    report = root / ("target-" + str(own["pid"]) + "-" + str(own["birth"]) + ".json")
    stopped = threading.Event()
    handler_type = ctypes.WINFUNCTYPE(w.BOOL, w.DWORD)

    @handler_type
    def handler(event):
        save(root / ("console-event-" + str(os.getpid()) + ".json"),
             dict(event=int(event), pid=os.getpid(), birth=own["birth"], nonce=nonce,
                  elapsed=time.monotonic() - began))
        stopped.set()
        # Keep the callback alive briefly while the main thread records a graceful exit.
        time.sleep(0.2)
        return True

    kernel.SetConsoleCtrlHandler.argtypes = [handler_type, w.BOOL]
    kernel.SetConsoleCtrlHandler.restype = w.BOOL
    assert kernel.SetConsoleCtrlHandler(handler, True)
    save(report, own)
    try:
        while not stopped.wait(0.1) and not (root / "stop").exists() and time.monotonic() - began < 420:
            pass
    finally:
        # Keep restart registration on an installer close; unregister only explicit private cleanup.
        cleanup = (root / "stop").exists()
        code = int(kernel.UnregisterApplicationRestart()) if cleanup else None
        save(root / ("target-exit-" + str(os.getpid()) + ".json"),
             dict(pid=os.getpid(), birth=own["birth"], nonce=nonce, privateCleanup=cleanup,
                  unregisterHRESULT=code, elapsed=time.monotonic() - began))
    sys.exit(0)

assert args.controller
save(root / "controller.json", own)
result = dict(exit=1, scope="one owned Python console process, OS mechanism only", nonce=nonce,
              productOrMsiQualified=False, thirtySecondFallbackQualified=False,
              noProductExecution=True, noReboot=True, noPrivilegeChange=True)
proc = None
session = w.DWORD()
session_started = False
target = None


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
rm.RmRestart.argtypes = [w.DWORD, w.DWORD, ctypes.c_void_p]
rm.RmRestart.restype = w.DWORD
rm.RmEndSession.argtypes = [w.DWORD]
rm.RmEndSession.restype = w.DWORD


def affected():
    needed, count, reasons = w.UINT(), w.UINT(32), w.DWORD()
    rows = (Process * 32)()
    code = int(rm.RmGetList(session, ctypes.byref(needed), ctypes.byref(count), rows, ctypes.byref(reasons)))
    assert code == 0 and count.value <= 32, dict(code=code, needed=needed.value)
    return dict(code=code, rebootReasons=reasons.value, processes=[
        dict(pid=p.unique.pid, birth=(p.unique.started.dwHighDateTime << 32) | p.unique.started.dwLowDateTime,
             appName=p.appName, service=p.service, appType=p.appType, status=p.appStatus,
             sessionId=p.sessionId, restartable=bool(p.restartable)) for p in rows[:count.value]])


def targets():
    return [json.loads(p.read_text()) for p in root.glob("target-*.json")
            if not p.name.startswith("target-exit-")]


try:
    assert ctypes.sizeof(Unique) == 12 and ctypes.sizeof(Process) == 668
    proc = spawn([sys.executable, "-B", "-S", str(script), "--target", "--root", str(root), "--nonce", nonce],
                 root, "target", dict(os.environ))
    expected = identity(proc._handle, proc.pid)
    began = time.monotonic()
    while not targets() and time.monotonic() - began < 20:
        assert proc.poll() is None, proc.returncode
        time.sleep(0.1)
    rows = targets()
    assert len(rows) == 1
    target = rows[0]
    assert all(target[k] == expected[k] for k in ("pid", "birth", "image")) and target["nonce"] == nonce
    assert target["registrationHRESULT"] == 0
    assert not set(target["consolePids"]) & set(own["consolePids"]), (target, own)
    result.update(initialTarget=target, controller=own)
    save(root / "result.json", result)
    # Microsoft documents a minimum 60-second runtime before automatic restart is eligible.
    while time.monotonic() - began < 65:
        assert proc.poll() is None
        print(json.dumps(dict(phase="waiting-for-documented-minimum-uptime", seconds=time.monotonic() - began,
                              pid=target["pid"], birth=target["birth"])), flush=True)
        time.sleep(min(5, max(0.01, 65 - (time.monotonic() - began))))
    key = ctypes.create_unicode_buffer(33)
    code = int(rm.RmStartSession(ctypes.byref(session), 0, key))
    result["startSessionCode"] = code
    assert code == 0
    session_started = True
    unique = Unique(target["pid"], w.FILETIME(target["birth"] & 0xFFFFFFFF, target["birth"] >> 32))
    code = int(rm.RmRegisterResources(session, 0, None, 1, ctypes.byref(unique), 0, None))
    result["registerResourcesCode"] = code
    assert code == 0
    before = affected()
    result["beforeShutdown"] = before
    save(root / "result.json", result)
    # Never call shutdown if Restart Manager identifies any process beyond the exact private child.
    assert len(before["processes"]) == 1 and before["rebootReasons"] == 0
    assert all(before["processes"][0][k] == target[k] for k in ("pid", "birth"))
    assert proc.poll() is None and identity(proc._handle, proc.pid) == expected
    result["uptimeBeforeShutdownSeconds"] = time.monotonic() - began
    began_action = time.monotonic()
    result["shutdownCode"] = int(rm.RmShutdown(session, 0, None))
    result["shutdownSeconds"] = time.monotonic() - began_action
    result["afterShutdown"] = affected()
    save(root / "result.json", result)
    began_action = time.monotonic()
    result["restartCode"] = int(rm.RmRestart(session, 0, None))
    result["restartSeconds"] = time.monotonic() - began_action
    result["afterRestart"] = affected()
    save(root / "result.json", result)
    began_observe = time.monotonic()
    while len(targets()) < 2 and time.monotonic() - began_observe < 30:
        time.sleep(0.2)
    rows = targets()
    result["targetReports"] = rows
    result["originalTargetExit"] = proc.poll()
    replacements = [row for row in rows if (row["pid"], row["birth"]) != (target["pid"], target["birth"])]
    result["automaticRestartObserved"] = len(replacements) == 1
    if replacements:
        replacement = replacements[0]
        assert replacement["nonce"] == nonce and replacement["interpreterSHA256"] == target["interpreterSHA256"]
        assert replacement["scriptSHA256"] == target["scriptSHA256"]
        result["syntheticEnvironmentPreserved"] = replacement["environment"] == target["environment"]
        result["cwdPreserved"] = replacement["cwd"] == target["cwd"]
    result["controllerIdentityPreserved"] = identity(kernel.GetCurrentProcess(), os.getpid()) == {
        k: own[k] for k in ("pid", "birth", "image", "sessionId")}
    # A measured limitation is valid probe evidence, not a passing Khor acceptance result.
    result["exit"] = 0
except BaseException:
    result["error"] = traceback.format_exc()
finally:
    # Preserve the observation and any original error before cleanup can itself fail.
    save(root / "result.json", result)
    if session_started:
        result["endSessionCode"] = int(rm.RmEndSession(session))
    (root / "stop").touch()
    cleanup = []
    for row in targets():
        assert row["nonce"] == nonce
        handle = kernel.OpenProcess(0x1000 | 0x100000 | 1, False, row["pid"])
        if not handle:
            code = ctypes.get_last_error()
            assert code == 87, dict(pid=row["pid"], openProcessError=code)
            cleanup.append(dict(pid=row["pid"], alreadyExited=True, openProcessError=code))
            continue
        try:
            actual_birth = birth(handle)
            if actual_birth != row["birth"]:
                cleanup.append(dict(pid=row["pid"], alreadyExited=True, pidReusedWithoutMutation=True,
                                    originalBirth=row["birth"], currentBirth=actual_birth))
                continue
            state = int(kernel.WaitForSingleObject(handle, 0))
            if state == 0:
                # QueryFullProcessImageNameW can fail after exit. A signaled handle needs no action.
                cleanup.append(dict(pid=row["pid"], birth=actual_birth, alreadyExited=True,
                                    exactOwnedBirthVerified=True))
                continue
            assert state == 258
            actual = identity(handle, row["pid"])
            assert actual["birth"] == row["birth"] and Path(actual["image"]).resolve() == Path(sys.executable).resolve()
            waited = int(kernel.WaitForSingleObject(handle, 5000))
            terminated = False
            if waited == 258:
                assert kernel.TerminateProcess(handle, 1)
                assert kernel.WaitForSingleObject(handle, 10000) == 0
                terminated = True
            else:
                assert waited == 0
            cleanup.append(dict(pid=row["pid"], birth=row["birth"], stopped=True,
                                exactOwnedIdentityVerified=True, forcedAfterPrivateStop=terminated))
        finally:
            kernel.CloseHandle(handle)
    if proc is not None and proc.poll() is None:
        proc.wait(timeout=15)
    result["cleanup"] = cleanup
    result["cleanupComplete"] = all(row.get("stopped") or row.get("alreadyExited") for row in cleanup)
    save(root / "result.json", result)
    print(json.dumps({key: result.get(key) for key in ("exit", "automaticRestartObserved", "shutdownCode", "restartCode", "cleanupComplete", "error")}), flush=True)
sys.exit(result["exit"])
