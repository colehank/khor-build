"""Run the original production mobile gate with the real iOS SDK."""
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import time

source = Path(sys.argv[1]).resolve(strict=True)
report = Path(sys.argv[2]).resolve(strict=True)
package = Path(os.environ["SOURCE_PACKAGE"]).resolve(strict=True)
builder = Path(os.environ["HOSTED_BUILDER_ROOT"]).resolve(strict=True)
target = "aarch64-apple-ios"
assert platform.system() == "Darwin" and os.environ["RUNNER_ENVIRONMENT"] == "github-hosted"
assert os.environ["RUNNER_OS"] == "macOS" and os.environ["CARGO_BUILD_JOBS"] == "1"
assert Path.home().resolve() == builder / "home"
assert Path(os.environ["XDG_RUNTIME_DIR"]).resolve() == builder / "run"
assert Path(os.environ["TMPDIR"]).resolve() == builder / "tmp"
assert "RUST_MIN_STACK" not in os.environ and "TOKIO_WORKER_THREADS" not in os.environ
report.mkdir(parents=True, exist_ok=True)

def output(*args):
    return subprocess.check_output(args, text=True, timeout=45).strip()

identity = dict(source=json.loads((package / "source.json").read_text()),
                task="mobile-sdk", target=target, runId=os.environ["GITHUB_RUN_ID"],
                attempt=os.environ["GITHUB_RUN_ATTEMPT"], platform=platform.system(),
                platformMachine=platform.machine(), runnerArch=os.environ["RUNNER_ARCH"],
                runnerEnvironment=os.environ["RUNNER_ENVIRONMENT"],
                sdkPath=output("xcrun", "--sdk", "iphoneos", "--show-sdk-path"),
                sdkVersion=output("xcrun", "--sdk", "iphoneos", "--show-sdk-version"),
                xcode=output("xcodebuild", "-version"), cargo=output("cargo", "--version"),
                rustc=output("rustc", "-vV"), cargoJobs=1, defaultStacks=True,
                privateHome=str(builder / "home"), privateRuntime=str(builder / "run"),
                privateTmp=str(builder / "tmp"),
                originalGateSHA256=hashlib.sha256((source / "apps/gui/scripts/check-mobile.mjs").read_bytes()).hexdigest(),
                originalStaticGateSHA256=hashlib.sha256((source / "apps/gui/scripts/check-mobile-static.mjs").read_bytes()).hexdigest(),
                memoryBytes=int(output("sysctl", "-n", "hw.memsize")),
                vmStat=output("vm_stat"), diskAvailableBytes=shutil.disk_usage(builder).free,
                originalProductionGateNotPatched=True,
                sdkTypeCheckOnlyNoPackageOrSimulatorOrDeviceQualification=True,
                wholeGoalComplete=False)
(report / "mobile-sdk-identity.json").write_text(json.dumps(identity, indent=2) + "\n")
assert identity["diskAvailableBytes"] >= 8 * 1024 ** 3, "SDK worker needs 8 GiB free build space"
assert identity["memoryBytes"] >= 7 * 1024 ** 3, "SDK worker needs 7 GiB memory"

def state(name):
    subprocess.run([sys.executable, str(package / "portable-source-state.py"), str(source),
                    str(package / "source.json"), str(report / name), "--require-unchanged"], check=True)

results = {}
state("mobile-sdk-source-before.json")
exit_code = 0
try:
    commands = [
        ("target-install", ["rustup", "target", "add", target]),
        ("frontend-build", ["npm", "run", "build", "--prefix", "apps/gui"]),
        ("original-mobile-gate", ["npm", "run", "mobile", "--prefix", "apps/gui"]),
        ("mobile-dependencies", ["cargo", "tree", "--locked", "--target", target,
                                 "-p", "khor-gui", "-e", "normal", "--prefix", "none"]),
    ]
    for name, command in commands:
        started = time.monotonic()
        with (report / (name + ".log")).open("wb") as log:
            result = subprocess.run(command, cwd=source, stdout=log, stderr=subprocess.STDOUT)
        results[name] = dict(command=command, exit=result.returncode, elapsedSeconds=time.monotonic()-started)
        print(json.dumps({name:results[name]}), flush=True)
        if result.returncode:
            exit_code = result.returncode
            break
    if exit_code == 0:
        names = {line.split()[0] for line in (report / "mobile-dependencies.log").read_text().splitlines() if line.strip()}
        assert "khor-web" not in names, "The iOS normal dependency closure includes khor-web"
except Exception as error:
    results["sdk-control"] = dict(error=type(error).__name__, details=str(error))
    print(str(error), file=sys.stderr)
    if exit_code == 0:
        exit_code = 1
finally:
    try:
        state("mobile-sdk-source-after.json")
    except Exception as error:
        results["source-after"] = dict(error=type(error).__name__, details=str(error))
        if exit_code == 0:
            exit_code = 1
    (report / "mobile-sdk-results.json").write_text(json.dumps(dict(exit=exit_code, results=results,
        actualSdkGateOnly=True, originalProductionGateNotPatched=True,
        noPackageSimulatorDeviceOrWholeGoalQualification=True, wholeGoalComplete=False), indent=2) + "\n")
sys.exit(exit_code)
