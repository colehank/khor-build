"""Replay the same MSI with real live work and the unchanged complete installed gate."""
from pathlib import Path
import ctypes
import datetime
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import time
import traceback
import urllib.error
import urllib.request
import zipfile

CONFIG = json.loads(Path(__file__).with_suffix(".json").read_text())
PACKAGE = Path(os.environ["SOURCE_PACKAGE"]).resolve()
PRIVATE = Path(os.environ["UPGRADE_PRIVATE"]).resolve()
REPORT = Path(os.environ["REPORT_DIR"]).resolve()
PRIVATE.mkdir(mode=0o700, parents=True, exist_ok=False)
REPORT.mkdir(parents=True, exist_ok=False)
SOURCE = PRIVATE / "source"
SHA = lambda data: hashlib.sha256(data).hexdigest()
result = dict(source=CONFIG["source"], tree=CONFIG["tree"], producerRun=CONFIG["producerRun"],
              frozenMsiReplay=True, noProductBuild=True, commands=[],
              livePtyAcrossUpgradeQualified=False, automaticRollbackQualified=False,
              actualInstalledFileOpenBusyQualified=False, formalSignedCandidateQualified=False,
              wholeGoalComplete=False, controlSHA256=SHA(Path(__file__).read_bytes()),
              configSHA256=SHA(Path(__file__).with_suffix(".json").read_bytes()))
environment = None


def write(name, value):
    (REPORT / name).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def digest(path):
    value = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def git(*args):
    return subprocess.check_output(["git", "-C", str(SOURCE), *args], env=environment)


def inventory():
    observed = {}
    for row in git("ls-tree", "-rz", "HEAD").split(b"\0"):
        if not row:
            continue
        head, name = row.split(b"\t", 1)
        mode, kind, oid = head.decode().split()
        relative = Path(os.fsdecode(name))
        assert kind == "blob" and mode in ("100644", "100755")
        assert not relative.is_absolute() and ".." not in relative.parts
        file = SOURCE / relative
        assert not file.is_symlink()
        content = file.read_bytes()
        assert hashlib.sha1(b"blob " + str(len(content)).encode() + b"\0" + content).hexdigest() == oid
        observed[relative.as_posix()] = dict(blob=oid, mode=mode, bytes=len(content), sha256=SHA(content))
    assert len(observed) == CONFIG["trackedFiles"] == 3576
    assert not git("status", "--porcelain")
    return observed


def process_birth(handle):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    get_times = kernel.GetProcessTimes
    get_times.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
    get_times.restype = ctypes.c_int
    times = [ctypes.c_uint64() for _ in range(4)]
    assert get_times(ctypes.c_void_p(int(handle)), *(ctypes.byref(t) for t in times))
    return times[0].value


def progress(event, **values):
    row = dict(event=event, monotonic=time.monotonic(),
               utc=datetime.datetime.now(datetime.timezone.utc).isoformat(),
               diskFreeBytes=shutil.disk_usage(PRIVATE).free)
    row.update(values)
    try:
        ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
        row["memoryAvailableBytes"] = memory.availablePhysical
        live = json.loads((REPORT / "live-transition.json").read_text())
        row["lastLiveEvent"] = live["events"][-1]["event"]
    except (NameError, OSError, ValueError, IndexError, KeyError):
        pass
    with (REPORT / "phase-progress.jsonl").open("a", encoding="utf-8") as stream:
        stream.write(json.dumps(row) + "\n")
    # Only controlled metadata is sent to Actions; never URLs, auth or product output.
    print("WINDOWS_REPLAY_PROGRESS " + json.dumps(row), flush=True)


def checked(args, label, seconds):
    start = time.monotonic()
    with (REPORT / (label + ".stdout.log")).open("xb") as out, (REPORT / (label + ".stderr.log")).open("xb") as err:
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = subprocess.SW_HIDE
        proc = subprocess.Popen(args, cwd=SOURCE, env=environment, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=err, creationflags=subprocess.CREATE_NEW_CONSOLE,
                                startupinfo=startup)
        birth = process_birth(proc._handle)
        progress("owned_command_started", label=label, pid=proc.pid, birth=birth,
                 timeoutSeconds=seconds, independentHiddenConsole=True)
        try:
            while proc.poll() is None:
                remaining = seconds - (time.monotonic() - start)
                if remaining <= 0:
                    raise subprocess.TimeoutExpired(args, seconds)
                try:
                    proc.wait(timeout=min(10, remaining))
                except subprocess.TimeoutExpired:
                    progress("owned_command_running", label=label, pid=proc.pid, birth=birth,
                             elapsedSeconds=time.monotonic() - start)
        except BaseException:
            # Only the newly owned root and its descendants may be retired.
            if proc.poll() is None and process_birth(proc._handle) == birth:
                subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"],
                               env=environment, capture_output=True, timeout=30)
            proc.wait(timeout=30)
            raise
        finally:
            result["commands"].append(dict(argv=args, label=label, exit=proc.poll(),
                                           seconds=time.monotonic() - start, pid=proc.pid, birth=birth,
                                           timeoutSeconds=seconds))
            write("commands.json", result["commands"])
            progress("owned_command_finished", label=label, pid=proc.pid, birth=birth,
                     exit=proc.poll(), elapsedSeconds=time.monotonic() - start)
    assert proc.returncode == 0, dict(label=label, exit=proc.returncode)


def download(url, target, size, expected, *, token=None):
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "Khor frozen MSI replay"}
    if token:
        headers["Authorization"] = "Bearer " + token
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, response_headers, newurl):
            return None
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    try:
        response = opener.open(urllib.request.Request(url, headers=headers), timeout=60)
    except urllib.error.HTTPError as error:
        assert error.code in (301, 302, 303, 307, 308)
        location = error.headers["Location"]
        assert location.startswith("https://")
        # A fresh request drops the API authorization before following the signed redirect.
        response = urllib.request.build_opener(urllib.request.ProxyHandler({})).open(location, timeout=60)
    progress("frozen_download_started", file=target.name, expectedBytes=size)
    with response, target.open("xb") as stream:
        received = 0
        announced = 0
        while True:
            block = response.read(1024 * 1024)
            if not block:
                break
            stream.write(block)
            received += len(block)
            if received - announced >= 16 * 1024 * 1024:
                progress("frozen_download_progress", file=target.name, receivedBytes=received,
                         expectedBytes=size)
                announced = received
        stream.flush()
        os.fsync(stream.fileno())
    assert target.stat().st_size == size and digest(target) == expected
    progress("frozen_download_verified", file=target.name, bytes=size, sha256=expected)
    return dict(bytes=size, sha256=expected)


# The original CLI parser and functions execute unchanged. The observer records
# actual metadata return values and MSI outcomes without replacing any function.
OBSERVER = r'''from pathlib import Path
import hashlib,importlib.util,json,os,runpy,sys,traceback
checker=Path(sys.argv[1]).resolve()
trace=Path(os.environ["MSI_SOURCE_TRACE"])
sys.path.insert(0,str(checker.parent))
helper=Path(os.environ["SOURCE_PACKAGE"])/"runtime-windows-live-fixture.py"
spec=importlib.util.spec_from_file_location("windows_live_fixture",helper)
module=importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
live=module.Fixture(checker)
def file_digest(p):
 h=hashlib.sha256()
 with p.open("rb")as f:
  for block in iter(lambda:f.read(1024*1024),b""):h.update(block)
 return h.hexdigest()
def profile(frame,event,value):
 if event!="return"or frame.f_code.co_filename!=str(checker):return
 if frame.f_code.co_name=="same_programs"and isinstance(value,dict):
  folder=Path(frame.f_locals["directory"])
  programs={p.name:dict(bytes=p.stat().st_size,sha256=file_digest(p))
            for name in ["khor.exe","khor-gui.exe","khor-server.exe","khor-session-host.exe"]
            if(p:=folder/name).is_file()}
  row=dict(event="installed_programs_checked",directory=str(folder),
           expectedSource=frame.f_locals["expected_source"],
           requireServer=frame.f_locals.get("require_server",True),actual=value,physicalPrograms=programs)
 elif frame.f_code.co_name=="windows_file_association":
  reader=Path(frame.f_locals["reader"]).resolve()
  receipt=Path(frame.f_locals["receipt"]).resolve()
  private=Path(os.environ["UPGRADE_PRIVATE"]).resolve()
  assert private in reader.parents and private in receipt.parents and reader.name=="FileReceipt.exe"
  assert file_digest(Path(frame.f_locals["reader_source"]))=="7b5bc9826fc0d2bfcb23cc59686dd6d0016c4336e83367d58f0379274d0cfc66"
  configuration=reader.with_name(reader.name+".config")
  if isinstance(value,str)and value.startswith("--desktop-parity="):
   import winreg
   with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full")as key:
    framework_release=winreg.QueryValueEx(key,"Release")[0]
   assert framework_release>=394802,"The private viewer needs installed .NET Framework 4.6.2 or later"
   contents=b'<?xml version="1.0" encoding="utf-8"?><configuration><runtime><AppContextSwitchOverrides value="Switch.System.IO.UseLegacyPathHandling=false;Switch.System.IO.BlockLongPaths=false" /></runtime></configuration>'
   with configuration.open("xb")as out:out.write(contents)
   row=dict(event="private_associated_viewer_long_path_configured",reader=str(reader),
            readerSHA256=file_digest(reader),generatedCSharpSHA256="7b5bc9826fc0d2bfcb23cc59686dd6d0016c4336e83367d58f0379274d0cfc66",
            configSHA256=file_digest(configuration),frameworkRelease=framework_release,
            originalProductPathAndPayloadUnchanged=True,systemWideConfigurationUnchanged=True)
  elif value is None:
   row=dict(event="private_associated_viewer_scope_finished",receiptPresent=receipt.is_file())
   if receipt.is_file():
    raw=receipt.read_bytes();received_path,separator,contents=raw.decode("utf-8-sig").partition("\n")
    assert separator
    received_path=received_path.rstrip("\r")
    row.update(receivedPath=received_path,pathUtf16CodeUnits=len(received_path.encode("utf-16-le"))//2,
               dataSHA256=hashlib.sha256(contents.encode()).hexdigest(),receiptSHA256=hashlib.sha256(raw).hexdigest(),
               readerError=contents if contents.startswith("KHOR_READER_ERROR:")else None)
   configuration.unlink(missing_ok=True)
  else:return
 elif frame.f_code.co_name=="invoke_msi"and hasattr(value,"returncode"):
  row=dict(event="msi_transaction",argv=value.args,exit=value.returncode)
 else:return
 with trace.open("a",encoding="utf-8")as out:out.write(json.dumps(row)+"\n")
 if row["event"]=="installed_programs_checked":
  try:
   config=live.config
   if row["expectedSource"]==config["baselineSource"]:live.before_upgrade(folder,value)
   elif row["expectedSource"]==config["packageBuildSource"]:
    live.native_invoke_msi=frame.f_globals["invoke_msi"]
    live.native_same_programs=frame.f_globals["same_programs"]
    assert live.native_invoke_msi.__code__.co_filename==str(checker)
    assert live.native_same_programs.__code__.co_filename==str(checker)
    live.after_upgrade(folder,value)
   else:raise AssertionError("Unrecognized installed source")
  except BaseException as error:
   live.record("live_fixture_failed",errorType=type(error).__name__,stack=traceback.format_tb(error.__traceback__))
   raise RuntimeError("Live MSI fixture failed; inspect live-transition.json")from None
sys.argv=sys.argv[1:]
sys.setprofile(profile)
try:
 runpy.run_path(str(checker),run_name="__main__")
finally:
 sys.setprofile(None)
 live.close()
'''
code = 1
before = None
try:
    assert os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
    assert sys.version_info >= (3, 12)
    assert shutil.disk_usage(PRIVATE).free >= CONFIG["minimumDiskBytes"]
    class MemoryStatus(ctypes.Structure):
        _fields_ = [("length", ctypes.c_uint32), ("load", ctypes.c_uint32)] + [
            (name, ctypes.c_uint64) for name in ("totalPhysical", "availablePhysical", "totalPage",
                                               "availablePage", "totalVirtual", "availableVirtual", "availableExtended")]
    memory = MemoryStatus()
    memory.length = ctypes.sizeof(memory)
    assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(memory))
    assert memory.availablePhysical >= CONFIG["minimumMemoryBytes"]
    result["admission"] = dict(diskFreeBytes=shutil.disk_usage(PRIVATE).free,
                               memoryAvailableBytes=memory.availablePhysical)
    progress("admission_passed", **result["admission"])
    environment = dict(os.environ)
    for key in list(environment):
        if key.endswith("_TOKEN") or key.endswith("_API_KEY") or key in (
                "RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS",
                "KHOR_HOME", "KHOR_RUNTIME_DIR", "KHOR_SESSION", "KHOR_INSTALL_SOURCE",
                "KHOR_RUNTIME_INSTALL_SOURCE", "KHOR_AGENT_BUNDLE", "KHOR_NODE_SERVER_BINARY",
                "KHOR_SESSION_HOST_BINARY", "KHOR_KEEPER_BINARY"):
            environment.pop(key, None)
    for name in ("home", "tmp", "runtime", "npm-cache", "baseline", "candidate"):
        (PRIVATE / name).mkdir(mode=0o700)
    environment.update(HOME=str(PRIVATE / "home"), USERPROFILE=str(PRIVATE / "home"),
                       TMPDIR=str(PRIVATE / "tmp"), TMP=str(PRIVATE / "tmp"), TEMP=str(PRIVATE / "tmp"),
                       KHOR_HOME=str(PRIVATE / "home" / "store"), KHOR_RUNTIME_DIR=str(PRIVATE / "runtime"),
                       npm_config_cache=str(PRIVATE / "npm-cache"), npm_config_update_notifier="false",
                       PYTHONDONTWRITEBYTECODE="1", PYTHONUTF8="1", PYTHONIOENCODING="utf-8",
                       MSI_SOURCE_TRACE=str(REPORT / "installed-source-trace.jsonl"))
    for name in ("user.npmrc", "global.npmrc"):
        (PRIVATE / name).write_text("", encoding="utf-8")
    environment.update(npm_config_userconfig=str(PRIVATE / "user.npmrc"),
                       npm_config_globalconfig=str(PRIVATE / "global.npmrc"))
    result["privateEnvironment"] = {k:environment[k] for k in (
        "HOME", "USERPROFILE", "TMPDIR", "TMP", "TEMP", "KHOR_HOME", "KHOR_RUNTIME_DIR",
        "npm_config_cache", "npm_config_userconfig", "npm_config_globalconfig")}
    info = json.loads((PACKAGE / "source.json").read_text())
    assert info["base_commit"] == CONFIG["source"] and info["tree"] == CONFIG["tree"] and not info["dirty"]
    assert info["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
    subprocess.run(["git", "--git-dir=" + str(PACKAGE / "source.git"), "fsck", "--strict"],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-c", "core.longpaths=true", "clone", "--config", "core.autocrlf=false",
                    "--config", "core.longpaths=true", "--no-hardlinks", str(PACKAGE / "source.git"), str(SOURCE)],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-C", str(SOURCE), "remote", "remove", "origin"], env=environment, check=True)
    assert git("rev-parse", "HEAD").decode().strip() == info["build_commit"]
    assert git("rev-parse", "HEAD^{tree}").decode().strip() == CONFIG["tree"]
    before = inventory()
    write("source.json", info)
    write("source-before.json", before)
    for name, expected in CONFIG["canonicalSourceSHA256"].items():
        assert digest(SOURCE / name) == expected
    artifact = CONFIG["artifact"]
    current_zip = PRIVATE / "candidate-original.zip"
    token = os.environ.pop("ARTIFACT_READ_TOKEN")
    download("https://api.github.com/repos/colehank/khor-build/actions/artifacts/" + str(artifact["id"]) + "/zip",
             current_zip, artifact["bytes"], artifact["sha256"], token=token)
    del token
    with zipfile.ZipFile(current_zip) as archive:
        assert archive.testzip() is None
        assert sorted(archive.namelist()) == sorted(row["name"] for row in CONFIG["members"])
        for row in CONFIG["members"]:
            member = Path(row["name"])
            assert not member.is_absolute() and ".." not in member.parts
            data = archive.read(row["name"])
            assert len(data) == row["bytes"] and SHA(data) == row["sha256"]
            target = PRIVATE / "candidate" / member
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
    candidate = PRIVATE / "candidate" / CONFIG["members"][0]["name"]
    stub = PRIVATE / "candidate" / CONFIG["members"][2]["name"]
    assert candidate.read_bytes()[:8] == bytes.fromhex("d0cf11e0a1b11ae1")
    assert stub.read_bytes()[:2] == b"MZ"
    receipt = json.loads((PRIVATE / "candidate/desktop-product/receipt.json").read_text())
    assert receipt["source_sha"] == CONFIG["packageBuildSource"]
    assert receipt["files"][candidate.name] == {k:CONFIG["members"][0][k] for k in ("sha256", "bytes")}
    write("original-candidate-package.json", receipt)
    for pin in CONFIG["baselineAssets"]:
        download(pin["url"], PRIVATE / "baseline" / pin["name"], pin["bytes"], pin["sha256"])
    write("frozen-inputs.json", dict(
        currentArtifact=artifact, currentMembers=CONFIG["members"],
        officialBaselineTag=CONFIG["baselineTag"], officialBaselineSource=CONFIG["baselineSource"],
        baselineAssets=CONFIG["baselineAssets"], producerRun=CONFIG["producerRun"],
        producerBuilder=CONFIG["producerBuilder"], producerSnapshot=CONFIG["producerSnapshot"],
        newMsiRebuilt=False, baselineDetachedSignaturePreservedButNoNewSignatureVerificationClaim=True))
    node = Path(shutil.which("node.exe"))
    npm_cli = node.parent / "node_modules/npm/bin/npm-cli.js"
    assert node.is_file() and npm_cli.is_file()
    checked([str(node), str(npm_cli), "ci", "--prefix", "apps/gui", "--no-audit", "--no-fund"],
            "gui-test-dependencies", CONFIG["npmTimeoutSeconds"])
    observer = PRIVATE / "record-installed-metadata.py"
    observer.write_text(OBSERVER, encoding="utf-8")
    result["observerSHA256"] = digest(observer)
    environment["MSI_LIVE_STUB"] = str(stub)
    baseline = PRIVATE / "baseline" / "khor-windows-x86_64.msi"
    command = [sys.executable, "-B", "-S", str(observer),
               str(SOURCE / "scripts/check-desktop-installer.py"),
               "--package", str(candidate), "--expected-source", CONFIG["packageBuildSource"],
               "--upgrade-from", str(baseline), "--upgrade-source", CONFIG["baselineSource"],
               "--acp-fixture", str(stub), "--native-drag", "--desktop-parity",
               "--output", str(REPORT / "installation.json")]
    try:
        checked(command, "actual-original-msi-upgrade-and-all-installed-scenarios", CONFIG["installerTimeoutSeconds"])
    finally:
        # Preserve the original gate's failure while independently reaching the
        # diagnostic whenever its real installed inputs were actually captured.
        if (PRIVATE / "activation-inputs/manifest.json").is_file():
            checked([sys.executable, "-B", "-S", str(PACKAGE / "runtime-windows-activation-coherence.py"),
                     str(SOURCE / "scripts/check-desktop-installer.py")],
                    "separate-incomplete-selected-bundle-diagnostic", CONFIG["installerTimeoutSeconds"])
            selection = json.loads((REPORT / "activation-coherence/selection-result.json").read_text())
            assert selection["exit"] == 0 and selection["originalNodeAndKeeperAndReadinessPreserved"]
            result["incompleteSelectedBundleRejectedWithoutInterruptingOriginalReadyNode"] = True
    installation = json.loads((REPORT / "installation.json").read_text())
    assert all(installation[name] is True for name in CONFIG["requiredScenarioKeys"])
    assert installation["installed_windows_shell_selection"] == ["cmd", "powershell"]
    assert installation["installed_windows_msi_upgrade"] == dict(previous_source=CONFIG["baselineSource"])
    assert installation["validation"]["package_source"] == CONFIG["packageBuildSource"]
    trace = [json.loads(line) for line in (REPORT / "installed-source-trace.jsonl").read_text().splitlines()]
    programs = [row for row in trace if row["event"] == "installed_programs_checked"]
    assert len(programs) == 2
    assert [row["expectedSource"] for row in programs] == [CONFIG["baselineSource"], CONFIG["packageBuildSource"]]
    assert [row["requireServer"] for row in programs] == [False, True]
    assert programs[0]["directory"] == programs[1]["directory"]
    for row in programs:
        assert row["actual"]["cli"]["build"]["source"] == row["actual"]["app"]["build"]["source"] == row["expectedSource"]
    assert len(programs[1]["physicalPrograms"]) == 4
    transactions = [row for row in trace if row["event"] == "msi_transaction"]
    assert len(transactions) == 3 and all(row["exit"] in (0, 3010) for row in transactions)
    result.update(msiInPlaceUpgradePassed=True, allOriginalInstalledScenariosPassed=True,
                  allThirteenOriginalScenarioKeys=CONFIG["requiredScenarioKeys"],
                  sameCustomInstallDirectory=programs[0]["directory"],
                  oldAndCurrentInstalledSourceAndPhysicalProgramsRecorded=True,
                  installOldThenUpgradeThenUninstallTransactions=transactions)
    live = json.loads((REPORT / "live-transition.json").read_text())
    required = ["msiBoundaryOriginalWorkAlive", "controlledNativeRestartRejoinedOriginalWork",
                "originalPtyProducerAndPendingAcpPassed", "freshCurrentRoleSessionsPassed"]
    assert all(live[name] is True for name in required)
    assert live["consoleCanarySurvivedAllProductCleanup"] is True
    assert live["runnerAncestorsNeverAdoptedOrStopped"] is True
    assert live["nativeDowngradeRejoinedOriginalAndCurrentHosts"] is True
    assert live["previousVersionFreshPtyAndAcpPassed"] is True
    assert live["restoredCurrentRejoinedAllHostGenerations"] is True
    assert live["automaticCurrentNodeCrashRecoveryPassed"] is True
    assert live["sameKeeperAcrossOwnedNodeCrash"] is True
    assert live["bothHostGenerationsAndOnceOnlyApprovalsAcrossCrashPassed"] is True
    assert live["controlledNativeRestartDeclared"]
    assert all(not live[name] for name in ["automaticNativeHandoverQualified", "automaticRollbackQualified",
                                         "formalSignedCandidateQualified", "actualInstalledFileOpenBusyQualified"])
    assert live["events"][-1]["event"] == "owned_fixture_cleaned" and live["events"][-1]["cleanupPassed"]
    result.update(liveMsiBoundaryWorkPreserved=True, controlledWindowsRestartLivePtyAndAcpPassed=True,
                  actualNativeDowngradeAndCurrentRestorationLiveWorkPassed=True,
                  actualAutomaticCurrentNodeCrashRecoveryWithBothHostGenerationsPassed=True,
                  nativeDowngradeUsesUninstallCurrentThenInstallOfficialPrevious=True,
                  automaticNativeHandoverQualified=False, controlledNativeRestartDeclared=True)
    after = inventory()
    write("source-after.json", after)
    assert before == after
    for row in CONFIG["members"]:
        assert digest(PRIVATE / "candidate" / row["name"]) == row["sha256"]
    for pin in CONFIG["baselineAssets"]:
        assert digest(PRIVATE / "baseline" / pin["name"]) == pin["sha256"]
    assert digest(current_zip) == artifact["sha256"]
    result["allFrozenProductAndSourceBytesUnchanged"] = True
    code = 0
except BaseException as error:
    result.update(error=repr(error), traceback=traceback.format_exc())
finally:
    if before is not None:
        try:
            after = inventory()
            write("source-after.json", after)
            result["allPhysicalTrackedSourceBeforeAfterEqual"] = before == after
            if before != after:
                code = 1
        except BaseException as error:
            result["sourceAfterError"] = repr(error)
            code = 1
    result.update(exit=code, hostEndedUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    write("upgrade-result.json", result)
sys.exit(code)

