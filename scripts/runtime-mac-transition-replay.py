"""Replay the audited Mac physical inputs through the original full transition.

Runs only on an isolated official Mac. Builds nothing and reads no signing key.
"""
from pathlib import Path
import ctypes
import datetime
import gzip
import hashlib
import json
import os
import platform
import shutil
import signal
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
PRIVATE = Path(os.environ["REPLAY_PRIVATE"]).resolve()
REPORT = Path(os.environ["REPORT_DIR"]).resolve()
SOURCE = PRIVATE / "source"
environment = None
before = None
commands = []
result = dict(ready=False, source=CONFIG["source"], tree=CONFIG["tree"],
              producerRun=CONFIG["producerRun"], frozenPhysicalInputsReplay=True, noProductBuild=True,
              formalSignedCandidateQualified=False, actualInstalledFileOpenBusyQualified=False,
              resourceQualified=False, wholeGoalComplete=False)


def sha(path):
    value = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def save(name, value):
    (REPORT / name).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def git(*args):
    return subprocess.check_output(["git", "-C", str(SOURCE), *args], env=environment)


def inventory():
    files = {}
    for row in git("ls-tree", "-rz", "HEAD").split(b"\0"):
        if not row:
            continue
        header, raw = row.split(b"\t", 1)
        mode, kind, blob = header.decode().split()
        name = Path(os.fsdecode(raw))
        assert kind == "blob" and mode in ("100644", "100755")
        assert not name.is_absolute() and ".." not in name.parts
        path = SOURCE / name
        assert not path.is_symlink()
        content = path.read_bytes()
        assert hashlib.sha1(b"blob " + str(len(content)).encode() + b"\0" + content).hexdigest() == blob
        assert ("100755" if path.stat().st_mode & 0o111 else "100644") == mode
        files[name.as_posix()] = dict(mode=mode, blob=blob, bytes=len(content), sha256=hashlib.sha256(content).hexdigest())
    assert len(files) == CONFIG["trackedFiles"] == 3576 and not git("status", "--porcelain")
    return files


def download(pin, token):
    path = PRIVATE / (pin["name"] + ".zip")
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    request = urllib.request.Request("https://api.github.com/repos/colehank/khor-build/actions/artifacts/"
                                     + str(pin["id"]) + "/zip", headers={
        "Authorization": "Bearer " + token, "Accept": "application/vnd.github+json", "User-Agent": "Khor native replay"})
    try:
        response = opener.open(request, timeout=60)
    except urllib.error.HTTPError as error:
        assert error.code in (301, 302, 303, 307, 308)
        location = error.headers["Location"]
        assert location.startswith("https://")
        # Do not forward API authorization to the artifact storage host.
        response = urllib.request.build_opener(urllib.request.ProxyHandler({})).open(location, timeout=60)
    with response, path.open("xb") as out:
        shutil.copyfileobj(response, out, 1024 * 1024)
        out.flush()
        os.fsync(out.fileno())
    assert path.stat().st_size == pin["bytes"] and sha(path) == pin["sha256"]
    archive = zipfile.ZipFile(path)
    assert archive.testzip() is None
    names = archive.namelist()
    assert len(names) == len(set(names)) and set(names) == {row["name"] for row in pin["members"]}
    for item in archive.infolist():
        name = Path(item.filename)
        assert not name.is_absolute() and ".." not in name.parts
        assert not stat.S_ISLNK(item.external_attr >> 16)
    return archive


def copy_member(archive, row, target):
    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with archive.open(row["name"]) as source, target.open("xb") as out:
        shutil.copyfileobj(source, out, 1024 * 1024)
    assert target.stat().st_size == row["bytes"] and sha(target) == row["sha256"]
    target.chmod(0o500 if target.name == "acp-stub" else 0o400)


def birth(pid):
    value = subprocess.run(["/bin/ps", "-p", str(pid), "-o", "lstart=,stat="],
                           capture_output=True, text=True, timeout=3).stdout.split()
    return " ".join(value[:-1]) if value and not value[-1].startswith("Z") else None


def checked(name, argv, seconds):
    assert shutil.disk_usage(PRIVATE).free >= CONFIG["runningMinimumDiskBytes"]
    started = time.monotonic()
    with (PRIVATE / (name + ".stdout.log")).open("xb") as out, (PRIVATE / (name + ".stderr.log")).open("xb") as err:
        proc = subprocess.Popen(argv, cwd=SOURCE, env=environment, stdin=subprocess.DEVNULL,
                                stdout=out, stderr=err, start_new_session=True)
        owner_birth = birth(proc.pid)
        assert owner_birth
        timeout = False
        try:
            proc.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            timeout = True
            if birth(proc.pid) == owner_birth:
                # The wrapper raises in Python, allowing the original finally
                # block to close and retire its recorded PID/birth owners.
                os.kill(proc.pid, signal.SIGTERM)
            try:
                proc.wait(timeout=CONFIG["cleanupGraceSeconds"])
            except subprocess.TimeoutExpired:
                assert birth(proc.pid) == owner_birth
                os.kill(proc.pid, signal.SIGKILL)
                proc.wait(timeout=15)
        finally:
            commands.append(dict(name=name, argv=[str(value) for value in argv], exit=proc.poll(),
                                 elapsedSeconds=time.monotonic() - started, timeoutSeconds=seconds,
                                 timedOut=timeout, pid=proc.pid, birth=owner_birth))
            save("commands.json", commands)
    assert not timeout and proc.returncode == 0, name


def remaining_private_processes():
    libproc = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    libproc.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    libproc.proc_pidpath.restype = ctypes.c_int
    rows = subprocess.check_output(["/bin/ps", "-axo", "pid="], text=True, timeout=3)
    found = []
    for value in rows.split():
        pid = int(value)
        image = ctypes.create_string_buffer(4096)
        if libproc.proc_pidpath(pid, image, len(image)) <= 0:
            continue
        path = Path(os.fsdecode(image.value)).resolve()
        if PRIVATE in path.parents:
            born = birth(pid)
            if born:
                found.append(dict(pid=pid, birth=born, image=str(path)))
    return found


OBSERVER = r'''import base64,json,os,re,runpy,signal,sys,time
from pathlib import Path
driver=Path(sys.argv[1]).resolve()
headless=Path(os.environ["KHOR_TRANSITION_SOURCE"])/"scripts/check-headless-install.py"
trace=Path(os.environ["REPLAY_EVENT_TRACE"])
def stop(signum,frame):
 raise TimeoutError("original transition command budget expired")
def record(event,**values):
 row=dict(event=event,monotonic=time.monotonic(),**values)
 with trace.open("a",encoding="utf-8")as out:out.write(json.dumps(row)+"\n")
def profile(frame,event,value):
 if event!="return":return
 name=frame.f_code.co_name
 if frame.f_code.co_filename==str(driver):
  local=frame.f_locals
  if name=="host_info"and isinstance(value,list):
   record("host_identity",session=local["session"],identity=value)
  elif name=="wait_resident"and isinstance(value,tuple):
   record("resident_identity",identity=value)
  elif name=="generation"and value is not None:
   record("pty_generation",session=local["session"],generation=value)
  elif name=="wait_tick"and isinstance(value,int):
   record("pty_tick",session=local["view"]["id"],minimum=local["minimum"],latest=value)
  elif name=="pending"and isinstance(value,int):
   record("pending_approval",session=local["view"]["id"],label=local["label"],ask=value)
  elif name=="chat"and isinstance(value,dict):
   record("chat_view_ready",session=value["id"],created=local["opened"],gone=local["state"]["gone"])
  elif name=="finish":
   record("approval_finish_return",session=local["view"]["id"],ask=local["ask"])
  elif name=="install":
   record("install_return",label=local["label"],bundle=str(local["bundle"]))
  elif name=="proc_start"and value is not None:
   caller=frame.f_back
   keeper=caller.f_locals.get("keeper")if caller else None
   if keeper is not None and local["pid"]==keeper.pid:
    record("keeper_identity",pid=local["pid"],birth=value)
 elif frame.f_code.co_filename==str(headless)and name=="api":
  operation=frame.f_locals["operation"]
  arguments=frame.f_locals["arguments"]
  session=arguments.get("id")
  if operation=="chat_respond":
   record("approval_response_return",session=session,ask=arguments["ask"])
  elif operation=="chat_poll"and isinstance(value,dict):
   frames=[dict(index=i,kind=row["kind"],ask=row.get("ask"),stop=row.get("stop"))
           for i,row in enumerate(value["frames"])if row["kind"]in["elicit","elicit_answered","turn"]]
   if frames:record("approval_frames",session=session,since=arguments.get("since"),next=value["next"],gone=value["gone"],frameCount=len(value["frames"]),frames=frames)
  elif operation=="term_stream"and isinstance(value,dict):
   raw=base64.b64decode(value["bytes"])
   ticks=sorted(set(int(v)for v in re.findall(rb"signed-tick:(\d+)",raw)))
   if ticks:record("observed_output_ticks",session=session,since=arguments.get("since"),seq=value["seq"],gone=value["gone"],ticks=ticks)
signal.signal(signal.SIGTERM,stop)
sys.argv=sys.argv[1:]
sys.setprofile(profile)
try:
 runpy.run_path(str(driver),run_name="__main__")
finally:
 sys.setprofile(None)
'''


code = 1
os.umask(0o077)
assert platform.system() == "Darwin" and platform.machine() == "x86_64"
assert os.environ.get("GITHUB_ACTIONS") == "true"
assert PRIVATE.parent == Path(os.environ["RUNNER_TEMP"]).resolve() and not PRIVATE.exists()
PRIVATE.mkdir(mode=0o700)
REPORT.mkdir(mode=0o700, parents=True, exist_ok=False)
try:
    assert shutil.disk_usage(PRIVATE).free >= CONFIG["minimumDiskBytes"]
    environment = {key: value for key, value in os.environ.items()
                   if not key.endswith(("_TOKEN", "_API_KEY"))
                   and not key.startswith(("KHOR_", "TAURI_SIGNING_", "APPLE_", "IOS_CERTIFICATE", "MAC_CERTIFICATE"))
                   and key not in ("SSH_AUTH_SOCK", "RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES",
                                   "MALLOC_CONF", "MALLOC_ARENA_MAX", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")}
    for name in ("home", "runtime", "tmp", "images"):
        (PRIVATE / name).mkdir(mode=0o700)
    environment.update(HOME=str(PRIVATE / "home"), KHOR_HOME=str(PRIVATE / "home/store"),
                       KHOR_RUNTIME_DIR=str(PRIVATE / "runtime"), TMPDIR=str(PRIVATE / "tmp"),
                       PYTHONDONTWRITEBYTECODE="1", GIT_CONFIG_GLOBAL="/dev/null")
    hardware = subprocess.check_output(["/usr/sbin/sysctl", "-n", "hw.memsize"], text=True).strip()
    vm = subprocess.check_output(["/usr/bin/vm_stat"], text=True)
    available_pages = sum(int(line.split(":", 1)[1].strip().rstrip(".")) for line in vm.splitlines()
                          if line.startswith(("Pages free:", "Pages inactive:", "Pages speculative:")))
    memory = available_pages * os.sysconf("SC_PAGE_SIZE")
    assert memory >= CONFIG["minimumAvailableMemoryBytes"]
    save("environment.json", dict(kernel=platform.platform(), machine=platform.machine(), hardwareMemoryBytes=int(hardware),
                                 availableMemoryBytes=memory, diskFreeBytes=shutil.disk_usage(PRIVATE).free,
                                 defaultThreadStacks=True, noProductBuild=True, privateHome=environment["HOME"],
                                 privateRuntime=environment["KHOR_RUNTIME_DIR"], privateTmp=environment["TMPDIR"]))
    source = json.loads((PACKAGE / "source.json").read_text())
    assert source["base_commit"] == CONFIG["source"] and source["tree"] == CONFIG["tree"] and not source["dirty"]
    assert source["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
    subprocess.run(["git", "--git-dir=" + str(PACKAGE / "source.git"), "fsck", "--strict"],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "clone", "--no-hardlinks", str(PACKAGE / "source.git"), str(SOURCE)],
                   env=environment, check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-C", str(SOURCE), "remote", "remove", "origin"], env=environment, check=True)
    assert git("rev-parse", "HEAD").decode().strip() == source["build_commit"]
    assert git("rev-parse", "HEAD^{tree}").decode().strip() == CONFIG["tree"]
    before = inventory()
    save("source.json", source)
    save("source-before.json", before)
    for name, expected in CONFIG["canonicalSourceSHA256"].items():
        assert sha(SOURCE / name) == expected
    driver = PACKAGE / "runtime-mac-live-transition-v2.py"
    assert sha(driver) == CONFIG["liveDriverSHA256"]
    result.update(controlSHA256=sha(__file__), configSHA256=sha(Path(__file__).with_suffix(".json")),
                  liveDriverSHA256=sha(driver), producerBuilder=CONFIG["producerBuilder"], producerSnapshot=CONFIG["producerSnapshot"])
    token = os.environ.pop("ARTIFACT_READ_TOKEN")
    physical_pin = CONFIG["artifacts"]["runtime-mac-transition-fixture-physical-inputs-not-release"]
    evidence_pin = CONFIG["artifacts"]["runtime-mac-transition-evidence"]
    with download(physical_pin, token) as physical:
        for row in physical_pin["members"]:
            copy_member(physical, row, PRIVATE / "inputs" / row["name"])
    with download(evidence_pin, token) as evidence:
        original = {name: json.loads(evidence.read(name)) for name in ["source-before.json", "source-after.json", "candidate-family.json",
                    "fixture-trust.json", "environment.json", "physical-inputs.json", "commands.json", "result.json"]}
        for name, data in original.items():
            save("original-producer-" + name, data)
    del token
    assert not original["result.json"]["ready"]
    native_before, native_after = original["source-before.json"], original["source-after.json"]
    assert native_before["source"]["snapshot_commit"] == CONFIG["producerSnapshot"]
    assert native_before["source"]["base_commit"] == CONFIG["source"]
    assert native_after["allOriginalTrackedBytesAndModesRestored"] and native_before["files"] == native_after["files"]
    assert set(native_before["files"]) == set(before)
    for name, row in native_before["files"].items():
        assert row["expectedBlob"] == row["actualBlob"] == before[name]["blob"]
        assert row["mode"] == before[name]["mode"] and row["sha256"] == before[name]["sha256"]
    family, trust = original["candidate-family.json"], original["fixture-trust.json"]
    manifest = json.loads((PRIVATE / "inputs/candidate/khor-release.json").read_text())
    assert manifest["identity"] == family["cli"]["build"]["release"]
    assert manifest["identity"]["source"] == CONFIG["source"]
    assert manifest["identity"]["tag"] == CONFIG["producerConfig"]["candidateTag"]
    asset, = manifest["artifacts"]
    packed = PRIVATE / "inputs/candidate" / asset["file"]
    assert packed.name == "khor-macos-x86_64.gz" and sha(packed) == asset["sha256"]
    assert packed.stat().st_size == asset["bytes"]
    assert Path(str(packed) + ".sig").read_text().strip() == asset["signature"]
    cli = PRIVATE / "images/khor"
    with gzip.open(packed, "rb") as compressed, cli.open("xb") as out:
        shutil.copyfileobj(compressed, out, 1024 * 1024)
    assert cli.stat().st_size == asset["unpacked_bytes"] and sha(cli) == family["cliSHA256"] == CONFIG["candidateImageSHA256"]
    cli.chmod(0o500)
    with cli.open("rb") as stream:
        assert stream.read(8) == b"\xcf\xfa\xed\xfe\x07\x00\x00\x01"
    for name in ("khor-server", "khor-session-host"):
        row = family["embedded"][name]
        assert 0 <= row["offset"] < cli.stat().st_size and row["offset"] + row["bytes"] <= cli.stat().st_size
        path = PRIVATE / "images" / name
        with cli.open("rb") as source_stream, path.open("xb") as out:
            source_stream.seek(row["offset"])
            left = row["bytes"]
            while left:
                block = source_stream.read(min(left, 1024 * 1024))
                assert block
                out.write(block)
                left -= len(block)
        assert sha(path) == row["sha256"] == family["images"][name]["sha256"]
        path.chmod(0o500)
    for name in ("khor", "khor-server", "khor-session-host"):
        profile = family["images"][name]["compilerArtifact"]["profile"]
        assert profile["opt_level"] == "3" and not profile["test"] and not profile["debug_assertions"]
        path = PRIVATE / "images" / name
        checked("inspect-" + name, [str(path), "_runtime_info"], 20)
        actual = json.loads((PRIVATE / ("inspect-" + name + ".stdout.log")).read_text())
        save("actual-runtime-info-" + name + ".json", actual)
        assert set(actual) == {"release", "executable"}
        assert actual["release"] == family["images"][name]["runtime"]["release"]
        assert Path(actual["executable"]).resolve() == path.resolve()
    assert sha(PRIVATE / "inputs/trust/original.pub") == trust["originalPublicKeySHA256"] == before["crates/update/updater.pub"]["sha256"]
    assert sha(PRIVATE / "inputs/trust/fixture.pub") == trust["fixturePublicKeySHA256"]
    for pin in CONFIG["producerConfig"]["baselineAssets"]:
        path = PRIVATE / "inputs/baseline" / pin["name"]
        if path.exists():
            assert path.stat().st_size == pin["size"] and "sha256:" + sha(path) == pin["digest"]
    save("frozen-inputs.json", dict(producerRun=CONFIG["producerRun"], producerBuilder=CONFIG["producerBuilder"],
                                  originalArtifacts=CONFIG["artifacts"], candidateFamily=family, fixtureTrust=trust,
                                  exactOldAndCurrentInputsReused=True, noProductBuild=True, noPrivateSigningKeyRead=True))
    wrapper = PRIVATE / "run-original-transition.py"
    wrapper.write_text(OBSERVER, encoding="utf-8")
    result["observerSHA256"] = sha(wrapper)
    environment.update(KHOR_TRANSITION_SOURCE=str(SOURCE), KHOR_LAB_FAILED_BOOT="1", PYTHONPATH=str(SOURCE / "scripts"),
                       REPLAY_EVENT_TRACE=str(REPORT / "observed-live-events.jsonl"))
    checked("actual-original-three-transitions", [sys.executable, "-B", "-S", str(wrapper), str(driver),
            str(PRIVATE / "inputs/baseline"), str(PRIVATE / "inputs/candidate"), str(PRIVATE / "inputs/acp-stub"),
            str(PRIVATE / "transition")], CONFIG["transitionTimeoutSeconds"])
    transition = json.loads((PRIVATE / "transition/result.json").read_text())
    for key in ("same_keeper", "same_pty_host", "same_pty_generation", "same_acp_host", "automatic_rollback",
                "actualPreviousOfficialReleaseAndFixtureTrustedCandidate", "freshCandidateHostSurvivesOldCollectorAndRollback",
                "rollbackVersionCreatesNewPtyAndAcp"):
        assert transition[key] is True
    assert transition["recovered_approvals"] == 3 and transition["signed_boot_receipt"] == "rolled-back"
    ticks = transition["pty_ticks_at_each_selection"]
    assert len(ticks) == 4 and all(a < b for a, b in zip(ticks, ticks[1:]))
    cleanup = json.loads((PRIVATE / "transition/owned-cleanup.json").read_text())
    assert not cleanup["remaining"] and cleanup["onlyPidBirthChecked"]
    save("transition.json", transition)
    save("owned-cleanup.json", cleanup)
    result["ready"] = True
    code = 0
except BaseException as error:
    result["error"] = dict(type=type(error).__name__, stack=traceback.format_tb(error.__traceback__))
finally:
    if before is not None:
        try:
            after = inventory()
            save("source-after.json", after)
            assert after == before
            result["allPhysicalTrackedSourceBeforeAfterEqual"] = True
        except BaseException as error:
            result["sourceAfterErrorType"] = type(error).__name__
            result["ready"], code = False, 1
    remaining = remaining_private_processes()
    save("remaining-private-processes.json", remaining)
    if remaining:
        # Any timeout fallback is limited to the unique private native images,
        # with the birth and image checked again immediately before signalling.
        result["ready"], code = False, 1
        for row in remaining:
            current = {value["pid"]: value for value in remaining_private_processes()}
            if current.get(row["pid"]) == row:
                try:
                    os.kill(row["pid"], signal.SIGTERM)
                except ProcessLookupError:
                    pass
        deadline = time.monotonic() + 10
        while remaining_private_processes() and time.monotonic() < deadline:
            time.sleep(0.1)
        for row in remaining:
            current = {value["pid"]: value for value in remaining_private_processes()}
            if current.get(row["pid"]) == row:
                try:
                    os.kill(row["pid"], signal.SIGKILL)
                except ProcessLookupError:
                    pass
        save("private-cleanup-fallback.json", dict(original=remaining, remaining=remaining_private_processes(),
                                                  onlyPrivateImagePidBirthChecked=True))
    redactions = PRIVATE / "transition/private-redactions.json"
    if redactions.is_file():
        secrets = json.loads(redactions.read_text())
        for path in list(PRIVATE.glob("*.log")) + list((PRIVATE / "transition").glob("*.log")):
            text = path.read_text(errors="replace")
            for secret in secrets:
                text = text.replace(secret, "[isolated authentication value redacted]")
            (REPORT / (path.parent.name + "-" + path.name)).write_text(text, encoding="utf-8")
    result.update(exit=code, hostEndedUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    save("result.json", result)
sys.exit(code)
