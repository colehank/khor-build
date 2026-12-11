"""Run actual Windows foreground primitives, then check both integration libraries; no Khor process is started."""
from pathlib import Path
import ctypes
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import traceback
from windows_stage_common import git_map, identity

package = Path(os.environ["SOURCE_PACKAGE"])
private = Path(os.environ["RUNNER_TEMP"]) / "windows-private-keeper-check-private"
report = Path(os.environ["RUNNER_TEMP"]) / "windows-private-keeper-check-evidence"
private.mkdir(exist_ok=False)
report.mkdir(exist_ok=False)
source = private / "source"
environment = dict(os.environ)
original_home = Path.home()
for name in list(environment):
    if name.endswith("_TOKEN") or name.endswith("_API_KEY") or name.startswith("KHOR_") or name in (
            "RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
        environment.pop(name, None)
for name in ("home", "runtime", "tmp", "target"):
    (private / name).mkdir()
environment.update(HOME=str(private / "home"), USERPROFILE=str(private / "home"),
                   TMP=str(private / "tmp"), TEMP=str(private / "tmp"), TMPDIR=str(private / "tmp"),
                   KHOR_HOME=str(private / "home/store"), KHOR_RUNTIME_DIR=str(private / "runtime"),
                   CARGO_HOME=os.environ.get("CARGO_HOME", str(original_home / ".cargo")),
                   RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(original_home / ".rustup")),
                   CARGO_TARGET_DIR=str(private / "target"), CARGO_BUILD_JOBS="1", CARGO_INCREMENTAL="0",
                   CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_TEST_DEBUG="0", PYTHONDONTWRITEBYTECODE="1")
result = dict(exit=1, typecheckOnly=False, noLocalProductExecution=True, wholeGoalComplete=False,
              actualSupervisorTransitionAndThirtySecondFallbackQualified=False,
              normalMsiActivationAndPersistentRollbackQualified=False, commands=[])
before = None


def save(name, value):
    (report / name).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def sha(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def birth(handle):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.GetProcessTimes.argtypes = [ctypes.c_void_p] * 5
    kernel.GetProcessTimes.restype = ctypes.c_int
    fields = [ctypes.c_uint64() for _ in range(4)]
    assert kernel.GetProcessTimes(ctypes.c_void_p(int(handle)), *(ctypes.byref(v) for v in fields))
    return fields[0].value


def checked(args, name, seconds, cwd):
    began = time.monotonic()
    with (report / (name + ".stdout.log")).open("xb") as out, (report / (name + ".stderr.log")).open("xb") as err:
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        proc = subprocess.Popen(args, cwd=cwd, env=environment, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=err, creationflags=subprocess.CREATE_NEW_CONSOLE,
                                startupinfo=startup)
        started = birth(proc._handle)
        try:
            proc.wait(timeout=seconds)
        except BaseException:
            if proc.poll() is None and birth(proc._handle) == started:
                subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                               env=environment, capture_output=True, timeout=30)
            proc.wait(timeout=30)
            raise
        finally:
            result["commands"].append(dict(argv=args, pid=proc.pid, birth=started, exit=proc.poll(),
                                           seconds=time.monotonic() - began, timeoutSeconds=seconds,
                                           independentHiddenConsole=True))
            save("commands.json", result["commands"])
    assert proc.returncode == 0, dict(name=name, exit=proc.returncode)


def inventory():
    assert subprocess.check_output(["git", "-C", str(source), "rev-parse", "HEAD^{tree}"], env=environment, text=True).strip() == info["tree"]
    expected = git_map(source, info["build_commit"])
    assert len(expected) == 3587
    actual = {name: sha(source / name) for name in expected}
    assert actual == expected
    assert not subprocess.check_output(["git", "-C", str(source), "status", "--porcelain"], env=environment)
    return actual


try:
    assert os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
    assert environment["CARGO_BUILD_JOBS"] == "1"
    assert shutil.disk_usage(private).free >= 15 * 1024**3
    class Memory(ctypes.Structure):
        _fields_ = [("length", ctypes.c_uint32), ("load", ctypes.c_uint32)] + [
            (name, ctypes.c_uint64) for name in ("totalPhysical", "availablePhysical", "totalPage",
                                               "availablePage", "totalVirtual", "availableVirtual", "availableExtended")]
    memory = Memory()
    memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory)) and memory.availablePhysical >= 2 * 1024**3
    result["admission"] = dict(diskFreeBytes=shutil.disk_usage(private).free, memoryAvailableBytes=memory.availablePhysical)
    info = json.loads((package / "source.json").read_text())
    assert info["base_commit"] == "f71f53dac274caaac0d76cc88567f0658bf4179e"
    assert info["tree"] == "8480ee962b92685c227353a59b4fc603e2c20a7a" and not info["dirty"]
    result["identity"] = identity(info)
    save("source.json", info)
    subprocess.run(["git", "--git-dir=" + str(package / "source.git"), "fsck", "--strict"],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-c", "core.longpaths=true", "clone", "--config", "core.autocrlf=false",
                    "--config", "core.longpaths=true", "--no-hardlinks", str(package / "source.git"), str(source)],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-C", str(source), "remote", "remove", "origin"], env=environment, check=True)
    before = inventory()
    save("source-before.json", before)
    build = ["cargo", "test", "--locked", "--release", "--target", "x86_64-pc-windows-msvc", "-j1",
             "-p", "khor-runtime", "--lib", "--no-run", "--message-format=json"]
    checked(build, "runtime-build", 10800, source)
    rows = [json.loads(line) for line in (report / "runtime-build.stdout.log").read_text().splitlines()]
    assert rows[-1] == {"reason": "build-finished", "success": True}
    artifacts = [row for row in rows if row.get("reason") == "compiler-artifact"
                 and row.get("target", {}).get("name") == "khor_runtime" and row.get("profile", {}).get("test")]
    assert len(artifacts) == 1
    artifact = artifacts[0]
    assert Path(artifact["manifest_path"]).resolve() == (source / "crates/runtime/Cargo.toml").resolve()
    assert artifact["profile"]["opt_level"] == "3" and not artifact["profile"]["debug_assertions"]
    executable = Path(artifact["executable"])
    assert executable.is_file() and executable.resolve().is_relative_to((private / "target").resolve())
    shutil.copyfile(executable, report / "runtime-unit.exe")
    save("runtime-artifact.json", dict(artifact=artifact, exeSHA256=sha(executable), exeBytes=executable.stat().st_size))
    names = ["windows_foreground::tests::" + name for name in [
        "windows_foreground_stop_is_explicit_and_survives_client_handle_close",
        "windows_foreground_stop_reaches_only_its_event_and_remains_signalled",
        "windows_foreground_client_can_disappear_before_keeper_opens_event",
        "windows_foreground_output_appends_after_partial_reads_and_closes_cleanly"]]
    checked([str(executable), "--list"], "runtime-list", 300, source)
    actual = {line.removesuffix(": test") for line in (report / "runtime-list.stdout.log").read_text().splitlines()
              if line.startswith("windows_foreground::tests::") and line.endswith(": test")}
    assert actual == set(names)
    for i, name in enumerate(names):
        label = "runtime-case-" + str(i)
        checked([str(executable), "--exact", name, "--test-threads=1", "--nocapture"], label, 300, source)
        log = (report / (label + ".stdout.log")).read_text()
        assert "test " + name + " ... ok" in log
        assert "test result: ok. 1 passed; 0 failed; 0 ignored;" in log
    assert sha(report / "runtime-unit.exe") == sha(executable)
    result["actualFourWindowsForegroundHelperTestsPassed"] = True
    save("runtime-case-names.json", names)
    command = ["cargo", "check", "--locked", "--release", "--target", "x86_64-pc-windows-msvc", "-j1",
               "-p", "khor-node", "-p", "khor-commands", "--lib", "--message-format=json"]
    checked(command, "check", 10800, source)
    rows = [json.loads(line) for line in (report / "check.stdout.log").read_text().splitlines()]
    assert rows[-1] == {"reason": "build-finished", "success": True}
    checked_libraries = {}
    for crate in ("node", "commands"):
        artifacts = [row for row in rows if row.get("reason") == "compiler-artifact"
                     and row.get("target", {}).get("name") == "khor_" + crate and not row.get("profile", {}).get("test")]
        assert len(artifacts) == 1
        artifact = artifacts[0]
        assert Path(artifact["manifest_path"]).resolve() == (source / "crates" / crate / "Cargo.toml").resolve()
        assert artifact["profile"]["opt_level"] == "3" and not artifact["profile"]["debug_assertions"]
        assert artifact["executable"] is None
        metadata = [Path(p) for p in artifact["filenames"] if p.endswith(".rmeta")]
        assert len(metadata) == 1 and metadata[0].is_file() and metadata[0].stat().st_size > 0
        assert metadata[0].resolve().is_relative_to((private / "target").resolve())
        checked_libraries[crate] = dict(artifact=artifact, metadataSHA256=sha(metadata[0]),
                                       metadataBytes=metadata[0].stat().st_size)
    assert set(checked_libraries) == {"node", "commands"}
    save("checked-libraries.json", checked_libraries)
    result.update(exit=0, actualWindowsNodeLibraryTypecheckPassed=True, actualWindowsCommandsLibraryTypecheckPassed=True, defaultThreadStacks=True,
                  noKhorBinaryExecuted=True, nativeHelperUnitsExecuted=True, completeProductRuntimeStillUnqualified=True)
except BaseException as error:
    result.update(error=repr(error), traceback=traceback.format_exc())
finally:
    if before is not None:
        try:
            after = inventory()
            save("source-after.json", after)
            result["allTracked3587SourceBytesBeforeAfterUnchanged"] = after == before
        except BaseException as error:
            result.update(exit=1, sourceAfterError=repr(error))
    save("unit-result.json", result)
    print(json.dumps({k:v for k,v in result.items() if k in ["exit", "actualWindowsNodeLibraryTypecheckPassed", "wholeGoalComplete"]}), flush=True)
sys.exit(result["exit"])
