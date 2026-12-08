"""Compile the exact task census module and execute its real lifecycle unit."""
from pathlib import Path
import datetime
import difflib
import hashlib
import json
import os
import shutil
import signal
import stat
import subprocess
import sys
import time
import tomllib
import traceback

PACKAGE = Path(os.environ["SOURCE_PACKAGE"]).resolve()
REPORT = Path(os.environ["REPORT_DIR"]).resolve()
PRIVATE = Path(os.environ["CENSUS_PRIVATE"]).resolve()
CONFIG = json.loads(Path(__file__).with_suffix(".json").read_text())
REPORT.mkdir(parents=True, exist_ok=False)
PRIVATE.mkdir(mode=0o700, parents=True, exist_ok=False)
SHA = lambda b: hashlib.sha256(b).hexdigest()
result = dict(source=CONFIG["source"], tree=CONFIG["tree"], schema=1,
              moduleOnly=True, nodeIntegrationQualified=False,
              productQualified=False, resourceQualified=False, wholeGoalComplete=False,
              commands=[], controlSHA256=SHA(Path(__file__).read_bytes()),
              configSHA256=SHA(Path(__file__).with_suffix(".json").read_bytes()))
source = PRIVATE / "source"
environment = None


def write(name, value):
    (REPORT / name).write_text(json.dumps(value, indent=2) + "\n")


def git(*args):
    return subprocess.check_output(["git", "-C", str(source), *args])


def inventory():
    rows = {}
    for row in git("ls-tree", "-rz", "HEAD").split(b"\0"):
        if not row:
            continue
        head, name = row.split(b"\t", 1)
        mode, kind, blob = head.decode().split()
        relative = Path(os.fsdecode(name))
        assert not relative.is_absolute() and ".." not in relative.parts
        path = source / relative
        assert kind == "blob" and mode in ("100644", "100755") and not path.is_symlink()
        content = path.read_bytes()
        assert hashlib.sha1(b"blob " + str(len(content)).encode() + b"\0" + content).hexdigest() == blob
        assert stat.S_IMODE(path.stat().st_mode) == (0o755 if mode == "100755" else 0o644)
        rows[relative.as_posix()] = dict(blob=blob, mode=mode, bytes=len(content), sha256=SHA(content))
    assert len(rows) == CONFIG["trackedFiles"]
    assert not git("status", "--porcelain")
    return rows


def interrupted(number, frame):
    raise InterruptedError("isolated census unit interrupted by signal " + str(number))


signal.signal(signal.SIGTERM, interrupted)
signal.signal(signal.SIGINT, interrupted)


def execute(args, label, timeout, *, input=None, env=None, cwd=None):
    started = time.monotonic()
    proc = subprocess.Popen(args, cwd=cwd or PRIVATE, env=env or environment,
                            stdin=subprocess.PIPE if input is not None else subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True)
    birth = Path("/proc", str(proc.pid), "stat").read_text().rsplit(")", 1)[1].split()[19]
    try:
        out, err = proc.communicate(input, timeout=timeout)
    except BaseException:
        def same_group():
            try:
                fields = Path("/proc", str(proc.pid), "stat").read_text().rsplit(")", 1)[1].split()
                return fields[19] == birth and os.getpgid(proc.pid) == proc.pid
            except (FileNotFoundError, ProcessLookupError):
                return False
        if proc.poll() is None and same_group():
            os.killpg(proc.pid, signal.SIGTERM)
        try:
            proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            if proc.poll() is None and same_group():
                os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
        raise
    (REPORT / (label + ".stdout.log")).write_bytes(out)
    (REPORT / (label + ".stderr.log")).write_bytes(err)
    result["commands"].append(dict(argv=args, exit=proc.returncode, label=label,
                                   seconds=time.monotonic() - started, pid=proc.pid, birth=birth))
    return proc.returncode, out, err


code = 1
try:
    assert sys.version_info >= (3, 11)
    assert shutil.disk_usage(PRIVATE).free >= CONFIG["minimumDiskBytes"]
    available = int(next(s.split()[1] for s in Path("/proc/meminfo").read_text().splitlines()
                         if s.startswith("MemAvailable:"))) * 1024
    limit = Path("/sys/fs/cgroup/memory.max")
    used = Path("/sys/fs/cgroup/memory.current")
    if limit.is_file() and used.is_file() and limit.read_text().strip().isdigit():
        available = min(available, max(0, int(limit.read_text()) - int(used.read_text())))
    assert available >= CONFIG["minimumMemoryBytes"]
    result["admission"] = dict(memoryAvailableBytes=available,
                               diskFreeBytes=shutil.disk_usage(PRIVATE).free)
    info = json.loads((PACKAGE / "source.json").read_text())
    assert info["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
    assert info["base_commit"] == CONFIG["source"] and info["tree"] == CONFIG["tree"] and not info["dirty"]
    subprocess.run(["git", "--git-dir=" + str(PACKAGE / "source.git"), "fsck", "--strict"],
                   check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "clone", "--no-hardlinks", str(PACKAGE / "source.git"), str(source)],
                   check=True, capture_output=True, timeout=60)
    subprocess.run(["git", "-C", str(source), "remote", "remove", "origin"], check=True)
    assert git("rev-parse", "HEAD").decode().strip() == info["build_commit"]
    assert git("rev-parse", "HEAD^{tree}").decode().strip() == CONFIG["tree"]
    before = inventory()
    write("source.json", info)
    write("source-before.json", before)
    content = (source / CONFIG["module"]).read_bytes()
    assert SHA(content) == CONFIG["moduleSHA256"]
    assert SHA((source / "Cargo.lock").read_bytes()) == CONFIG["lockSHA256"]
    lock = tomllib.loads((source / "Cargo.lock").read_text())
    pins = {(p["name"], p["version"], p.get("source")): p.get("checksum") for p in lock["package"]}
    versions = {p["name"]: p["version"] for p in lock["package"] if p["name"] in ("tokio", "serde")}
    assert versions["tokio"] == "1.54.1"
    rustup = shutil.which("rustup")
    cargo = subprocess.check_output([rustup, "which", "--toolchain", "1.95.0", "cargo"], text=True).strip()
    rustc = subprocess.check_output([rustup, "which", "--toolchain", "1.95.0", "rustc"], text=True).strip()
    formatter = subprocess.check_output([rustup, "which", "--toolchain", "1.95.0", "rustfmt"], text=True).strip()
    for name in ("home", "tmp", "runtime", "cargo-home", "target", "unit"):
        (PRIVATE / name).mkdir(mode=0o700)
    environment = dict(HOME=str(PRIVATE / "home"), TMPDIR=str(PRIVATE / "tmp"),
                       XDG_RUNTIME_DIR=str(PRIVATE / "runtime"), KHOR_RUNTIME_DIR=str(PRIVATE / "runtime"),
                       CARGO_HOME=str(PRIVATE / "cargo-home"), CARGO_TARGET_DIR=str(PRIVATE / "target"),
                       PATH=str(Path(rustc).parent) + ":/usr/bin:/bin", RUSTC=rustc,
                       RUSTFLAGS="--cfg tokio_unstable", CARGO_BUILD_JOBS="1",
                       CARGO_INCREMENTAL="0", CARGO_PROFILE_DEV_DEBUG="0",
                       CARGO_PROFILE_TEST_DEBUG="0", LC_ALL="C", RUSTUP_AUTO_INSTALL="0")
    result["environment"] = environment
    result["compiler"] = subprocess.check_output([rustc, "--version"], text=True).strip()
    assert result["compiler"].startswith("rustc 1.95.0")
    fmt_version = subprocess.check_output([formatter, "--version"], text=True).split()
    assert fmt_version[:2] == ["rustfmt", "1.9.0-stable"]
    result["formatterVersion"] = " ".join(fmt_version)
    rc, formatted, _ = execute([formatter, "--emit", "stdout", "--edition", "2024",
                               "--config", "style_edition=2024", "--config-path", str(source / "rustfmt.toml")],
                              "format", 30, input=content)
    result["formatPassed"] = rc == 0 and formatted == content
    (REPORT / "runtime_task_census.formatted.rs").write_bytes(formatted)
    (REPORT / "format.patch").write_text("".join(difflib.unified_diff(
        content.decode().splitlines(True), formatted.decode().splitlines(True),
        fromfile=CONFIG["module"], tofile=CONFIG["module"])))
    unit = PRIVATE / "unit"
    (unit / "runtime_task_census.rs").write_bytes(content)
    cargo_manifest = ('[package]\nname="runtime-task-census-lab"\nversion="0.0.0"\nedition="2024"\n'
                      '[workspace]\n[lib]\npath="runtime_task_census.rs"\n[dependencies]\n'
                      'serde={version="=' + versions["serde"] + '",features=["derive"]}\n'
                      'tokio={version="=' + versions["tokio"] + '",features=["rt-multi-thread","sync","time"]}\n')
    (unit / "Cargo.toml").write_text(cargo_manifest)
    shutil.copyfile(source / "Cargo.lock", unit / "Cargo.lock")
    (REPORT / "unit-Cargo.toml").write_text(cargo_manifest)
    # Normal dependency resolution retains valid pins from the copied full lock.
    # generate-lockfile would deliberately refresh every transitive dependency.
    rc, _, _ = execute([cargo, "fetch"], "lock", 300, cwd=unit)
    assert rc == 0
    generated = tomllib.loads((unit / "Cargo.lock").read_text())
    for package in generated["package"]:
        if package["name"] == "runtime-task-census-lab":
            continue
        key = (package["name"], package["version"], package.get("source"))
        assert key in pins and package.get("checksum") == pins[key], key
    shutil.copyfile(unit / "Cargo.lock", REPORT / "unit-Cargo.lock")
    result["allUnitRegistryPackagesMatchFrozenLock"] = True
    rc, build, _ = execute([cargo, "test", "--no-run", "--locked", "-j1",
                           "--message-format=json-render-diagnostics"], "compile", CONFIG["buildTimeoutSeconds"], cwd=unit)
    assert rc == 0
    messages = [json.loads(line) for line in build.splitlines() if line.startswith(b"{")]
    tests = [m["executable"] for m in messages if m.get("reason") == "compiler-artifact"
             and m.get("profile", {}).get("test") and m.get("executable")]
    assert len(tests) == 1
    result["compiledPackageIds"] = sorted({m["package_id"] for m in messages
                                         if m.get("reason") == "compiler-artifact"})
    assert not any("#khor-" in p for p in result["compiledPackageIds"])
    executable = Path(tests[0])
    binary = executable.read_bytes()
    assert binary[:4] == b"\x7fELF" and binary[4:6] == b"\x02\x01" and int.from_bytes(binary[18:20], "little") == 62
    result.update(moduleSHA256=SHA(content), testExecutableSHA256=SHA(binary), testExecutableBytes=len(binary))
    (REPORT / "physical").mkdir()
    shutil.copyfile(executable, REPORT / "physical/unit-test")
    (REPORT / "physical/unit-test").chmod(0o400)
    rc, log, _ = execute([str(executable), "--exact", CONFIG["testName"], "--nocapture"],
                         "unit", CONFIG["testTimeoutSeconds"], cwd=unit)
    result["unitPassed"] = rc == 0 and b"test result: ok. 1 passed;" in log
    assert SHA((unit / "runtime_task_census.rs").read_bytes()) == CONFIG["moduleSHA256"]
    after = inventory()
    write("source-after.json", after)
    assert before == after
    result["allPhysicalTrackedSourceBeforeAfterEqual"] = True
    code = 0 if result["unitPassed"] and result["formatPassed"] else 1
except BaseException as error:
    result.update(error=repr(error), traceback=traceback.format_exc())
finally:
    if source.is_dir() and (REPORT / "source-before.json").is_file():
        try:
            after = inventory()
            write("source-after.json", after)
            result["allPhysicalTrackedSourceBeforeAfterEqual"] = after == json.loads((REPORT / "source-before.json").read_text())
        except BaseException as error:
            result["sourceAfterError"] = repr(error)
            code = 1
    result.update(exit=code, hostEndedUtc=datetime.datetime.now(datetime.timezone.utc).isoformat())
    write("unit-result.json", result)
sys.exit(code)
