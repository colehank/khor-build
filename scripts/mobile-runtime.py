"""Exercise the unchanged isolated iOS simulator resident lifecycle probe."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

from mobile_checkpoints import barrier

source = Path(sys.argv[1]).resolve(strict=True)
report = Path(sys.argv[2]).resolve(strict=True)
package = Path(os.environ["SOURCE_PACKAGE"]).resolve(strict=True)
builder = Path(os.environ["HOSTED_BUILDER_ROOT"]).resolve(strict=True)
assert platform.system() == "Darwin" and os.environ["RUNNER_ENVIRONMENT"] == "github-hosted"
assert os.environ["RUNNER_OS"] == "macOS" and os.environ["CARGO_BUILD_JOBS"] == "1"
assert Path.home().resolve() == builder / "home"
assert Path(os.environ["XDG_RUNTIME_DIR"]).resolve() == builder / "run"
assert Path(os.environ["TMPDIR"]).resolve() == builder / "tmp"
assert "RUST_MIN_STACK" not in os.environ and "TOKIO_WORKER_THREADS" not in os.environ
report.mkdir(parents=True, exist_ok=True)
environment = dict(os.environ, KHOR_LAB_CACHE_ROOT=str(builder / "ios-lab-cache"),
                   HOMEBREW_MAKE_JOBS="1", HOMEBREW_NO_AUTO_UPDATE="1",
                   PATH=str(builder / "ios-tools/xcodegen/bin") + os.pathsep + os.environ["PATH"])


def output(*args, timeout=90):
    return subprocess.check_output(args, text=True, timeout=timeout, env=environment).strip()


def state(name, require=False):
    command = [sys.executable, str(package / "portable-source-state.py"), str(source),
               str(package / "source.json"), str(report / name)]
    if require:
        command.append("--require-unchanged")
    subprocess.run(command, check=True)
    return json.loads((report / name).read_text())


results = {}


def run(name, command, timeout=None):
    started = time.monotonic()
    entry = dict(command=command)
    results[name] = entry
    try:
        with (report / (name + ".log")).open("wb") as log:
            result = subprocess.run(command, cwd=source, env=environment, stdout=log,
                                    stderr=subprocess.STDOUT, timeout=timeout)
        entry.update(exit=result.returncode, elapsedSeconds=time.monotonic()-started)
        print(json.dumps({name: entry}), flush=True)
        if result.returncode:
            raise subprocess.CalledProcessError(result.returncode, command)
    except Exception as error:
        entry.update(error=type(error).__name__, details=str(error),
                     elapsedSeconds=time.monotonic()-started)
        raise


identity = dict(source=json.loads((package / "source.json").read_text()),
                task="mobile-runtime", runId=os.environ["GITHUB_RUN_ID"],
                attempt=os.environ["GITHUB_RUN_ATTEMPT"], platform=platform.system(),
                platformMachine=platform.machine(), runnerArch=os.environ["RUNNER_ARCH"],
                runnerEnvironment=os.environ["RUNNER_ENVIRONMENT"], cargoJobs=1,
                defaultStacks=True, privateHome=str(builder / "home"),
                privateRuntime=str(builder / "run"), privateTmp=str(builder / "tmp"),
                privateLabCache=environment["KHOR_LAB_CACHE_ROOT"],
                xcode=output("xcodebuild", "-version"),
                sdkVersion=output("xcrun", "--sdk", "iphonesimulator", "--show-sdk-version"),
                rustc=output("rustc", "-vV"), cargo=output("cargo", "--version"),
                memoryBytes=int(output("sysctl", "-n", "hw.memsize")),
                vmStat=output("vm_stat"), diskAvailableBytes=shutil.disk_usage(builder).free,
                originalProbeSHA256={name: hashlib.sha256((source / name).read_bytes()).hexdigest()
                    for name in ("scripts/khor_lab/ios_probe.py", "scripts/khor_lab/ios_runtime.py",
                                 "scripts/khor_lab/hot.py", "scripts/khor_lab/workspace.py")},
                originalProbeAndAllItsTimeoutsUnmodified=True,
                simulatorOnlyNoPhysicalPhoneOrHumanAcceptance=True, wholeGoalComplete=False)
(report / "mobile-runtime-identity.json").write_text(json.dumps(identity, indent=2) + "\n")
assert identity["memoryBytes"] >= 7 * 1024 ** 3
assert identity["diskAvailableBytes"] >= 20 * 1024 ** 3
before = state("mobile-runtime-source-before.json", require=True)
exit_code = 0
try:
    for kind in ("runtimes", "devices", "devicetypes"):
        raw = output("xcrun", "simctl", "list", kind, "--json", timeout=120)
        (report / ("simulator-" + kind + "-before.json")).write_text(raw + "\n")
    runtimes = json.loads((report / "simulator-runtimes-before.json").read_text())["runtimes"]
    assert any(row.get("isAvailable") and ".iOS-" in row["identifier"] for row in runtimes), "No available iOS simulator runtime"
    target = {"x86_64": "x86_64-apple-ios", "arm64": "aarch64-apple-ios-sim"}[platform.machine()]
    run("simulator-target-install", ["rustup", "target", "add", target], 900)
    for tool, formula in (("xcodegen", "xcodegen"), ("pod", "cocoapods")):
        if tool == "xcodegen":
            run("install-xcodegen", [sys.executable, str(package / "install-xcodegen.py"),
                                    str(builder / "ios-tools"), str(report / "upstream-xcodegen.json")], 900)
        elif not shutil.which(tool, path=environment["PATH"]):
            run("install-" + tool, ["brew", "install", formula], 900)
        assert shutil.which(tool, path=environment["PATH"]), "Missing iOS development prerequisite: " + tool
    run("install-idevice-tools", [sys.executable, str(package / "install-idevice-tools.py"),
                                 str(builder / "ios-tools"), str(report / "upstream-idevice-tools.json")], 900)
    device_tools = json.loads((report / "upstream-idevice-tools.json").read_text())
    assert device_tools["exit"] == 0 and device_tools["makeJobs"] == 1
    environment["PATH"] = device_tools["binDir"] + os.pathsep + environment["PATH"]
    (report / "mobile-runtime-tools.json").write_text(json.dumps({
        "xcodegen": output("xcodegen", "--version"), "cocoapods": output("pod", "--version"),
        "libimobiledevice": output("idevicesyslog", "--version"),
        "homebrewMakeJobs": environment["HOMEBREW_MAKE_JOBS"]}, indent=2) + "\n")
    # Start the dedicated device's OS migration while the original frontend
    # builds. The original probe still selects this device and checks bootstatus
    # under its own unchanged 180-second deadline before installing the app.
    simulator_boot_preparation = r'''
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

assert os.environ["RUNNER_ENVIRONMENT"] == "github-hosted" and sys.platform == "darwin"
assert Path(os.environ["HOSTED_BUILDER_ROOT"]).resolve() / "home" == Path.home().resolve()
sys.path.insert(0, str(Path.cwd() / "scripts"))
from khor_lab.ios_probe import dedicated_simulator

started = time.monotonic()
udid = dedicated_simulator()
def device():
    rows = json.loads(subprocess.check_output(
        ["xcrun", "simctl", "list", "devices", "available", "--json"],
        text=True, timeout=120))["devices"]
    selected, = [(runtime, row) for runtime, entries in rows.items() for row in entries
                 if row["udid"] == udid]
    assert ".iOS-" in selected[0] and selected[1]["name"] == "Khor Developer Lab"
    assert selected[1].get("isAvailable") is True
    return selected
runtime, before = device()
command = ["xcrun", "simctl", "boot", udid]
requested = before["state"] != "Booted"
if requested:
    subprocess.run(command, check=True, timeout=120)
after_runtime, after = device()
assert runtime == after_runtime and before["udid"] == after["udid"]
receipt = dict(runId=os.environ["GITHUB_RUN_ID"], attempt=os.environ["GITHUB_RUN_ATTEMPT"],
    parentPid=os.getppid(), simulator=udid, runtime=runtime, before=before, after=after,
    originalSelection="khor_lab.ios_probe.dedicated_simulator",
    originalProbeSHA256=hashlib.sha256(Path("scripts/khor_lab/ios_probe.py").read_bytes()).hexdigest(),
    bootRequested=requested, command=command if requested else None,
    elapsedSeconds=time.monotonic()-started, originalBootCommandTimeoutSeconds=120,
    bootRequestOnlyNoReadinessOrApplicationClaim=True, wholeGoalComplete=False)
with Path(sys.argv[1]).open("x") as stream:
    json.dump(receipt, stream, indent=2)
    stream.write("\n")
'''
    run("simulator-boot-preparation", [sys.executable, "-c", simulator_boot_preparation,
                                      str(report / "simulator-boot-preparation.json")], 180)
    # Warm the original generator with the same frontend command used by the SDK
    # gate. hot.prepare retains its own original 1800-second generator budget.
    barrier(report, identity, results, "bootstrap")
    run("frontend-build", ["npm", "run", "build", "--prefix", "apps/gui"])
    barrier(report, identity, results, "frontend")
    run("original-simulator-runtime", [sys.executable, "scripts/khor_lab/ios_probe.py",
                                      "runtime", "--report", str(report / "ios")])
    receipt = json.loads((report / "ios/ios.json").read_text())
    assert receipt["passed"] is True and receipt["human_accepted"] is False
    assert receipt["resident_lifecycle_verified"] is True
except Exception as error:
    results["runtime-control"] = dict(error=type(error).__name__, details=str(error))
    print(str(error), file=sys.stderr)
    exit_code = 1
finally:
    try:
        after = state("mobile-runtime-source-after.json")
        changed = [name for name in before["files"] if before["files"][name] != after["files"][name]]
        assert changed in ([], ["apps/gui/dev/lab/data/world.generated.json"]), changed
        for name in before["files"]:
            assert before["files"][name]["mode"] == after["files"][name]["mode"]
        patch = subprocess.check_output(["git", "diff", "--binary", "--", "apps/gui/dev/lab/data/world.generated.json"], cwd=source)
        (report / "declared-lab-world.patch").write_bytes(patch)
        results["source-after"] = dict(changed=changed, onlyOriginalLabFixtureMayChange=True)
        for kind in ("devices", "runtimes"):
            (report / ("simulator-" + kind + "-after.json")).write_text(output("xcrun", "simctl", "list", kind, "--json", timeout=120) + "\n")
        for receipt_path in (builder / "ios-lab-cache").glob("**/.lab-source.json"):
            native = receipt_path.parent
            destination = report / "native-source" / native.name
            destination.mkdir(parents=True, exist_ok=False)
            shutil.copyfile(receipt_path, destination / "lab-source.json")
            (destination / "tracked-native.patch").write_bytes(subprocess.check_output(["git", "diff", "--binary"], cwd=native))
            (destination / "tracked-native-status.txt").write_text(output("git", "-C", str(native), "status", "--porcelain"))
    except Exception as error:
        results["post-control"] = dict(error=type(error).__name__, details=str(error))
        exit_code = 1
    (report / "mobile-runtime-results.json").write_text(json.dumps(dict(exit=exit_code, results=results,
        originalProbeAndAllItsTimeoutsUnmodified=True, simulatorOnlyNoPhysicalPhoneOrHumanAcceptance=True,
        wholeGoalComplete=False), indent=2) + "\n")
sys.exit(exit_code)
