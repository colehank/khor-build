"""Observe the original installed handoff check using one exact frozen package."""
import datetime
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys

assert sys.platform == "darwin" and os.environ.get("GITHUB_ACTIONS") == "true"
os.umask(0o077)
temporary = Path(os.environ["RUNNER_TEMP"])
control = temporary / "source-package"
evidence = temporary / "mac-recheck-evidence"
evidence.mkdir(mode=0o700)
source = json.loads((control / "source.json").read_text())
assert source["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
assert source["base_commit"] == "a0eeec42f230a7e521f6e50492dc2edec7a1a3cf"
assert source["tree"] == "e5543718abd5bdc643efaffbe6947114d5ebca55" and not source["dirty"]
product = Path.cwd() / "product"
subprocess.run(["git", "clone", "--quiet", "--no-hardlinks", str(control / "source.git"), str(product)], check=True)
for revision, field in [("HEAD", "build_commit"), ("HEAD^{tree}", "tree")]:
    assert subprocess.check_output(["git", "-C", str(product), "rev-parse", revision], text=True).strip() == source[field]
os.chdir(product)
sys.path.insert(0, str(product / "scripts"))

def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()

original = temporary / "original-package"
identity = json.loads((original / "source.json").read_text())
receipt = json.loads((original / "receipt.json").read_text())
expected_program = "6d981594a763125edbe7cdc2cc821f838c8777d1"
assert identity["base_commit"] == source["base_commit"] and identity["tree"] == source["tree"]
assert identity["build_commit"] == receipt["source_sha"] == expected_program
assert identity["snapshot_commit"] == "da48a6d44061ef6b6e3166adeea79077aeddea41"
assert (original / "signed.txt").read_text().strip() == "false"
package, = original.glob("*.pkg")
expected_package = "5c964a2620c32e31f3badeba653a63af1b443ab62b6f38d40a81e16945c97521"
assert digest(package) == expected_package and package.stat().st_size == 286302167
for name in ("source.json", "receipt.json", "signed.txt"):
    shutil.copyfile(original / name, evidence / ("original-" + name))
shutil.copyfile(control / "source.json", evidence / "control-source.json")
home = temporary / "mac-frozen-handoff-home"
home.mkdir(mode=0o700)
runtime = home / "runtime"
runtime.mkdir(mode=0o700)
os.environ.update(HOME=str(home), KHOR_HOME=str(home / "store"), KHOR_RUNTIME_DIR=str(runtime),
                  KHOR_STARTUP_TRACE=str(evidence / "startup.tsv"))
for key in ("RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "KHOR_SESSION", "KHOR_AGENT_BUNDLE",
            "KHOR_NODE_SERVER_BINARY", "KHOR_SESSION_HOST_BINARY", "KHOR_KEEPER_BINARY",
            "SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN", "OPENAI_API_KEY", "ANTHROPIC_API_KEY"):
    os.environ.pop(key, None)
names = subprocess.check_output(["git", "ls-files", "-z"]).split(b"\0")
before = {os.fsdecode(name): digest(product / os.fsdecode(name)) for name in names if name}
script = product / "scripts/check-desktop-installer.py"
spec = importlib.util.spec_from_file_location("original_installer_handoff", script)
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)
original_handoff = installer.check_desktop_handoff

def observed_handoff(cli, environment, processes, boot_app, quit_app):
    # Observe before launch_installed's original finally retires private processes
    # and TemporaryDirectory removes its fixture. No probe or deadline changes.
    try:
        return original_handoff(cli, environment, processes, boot_app, quit_app)
    except BaseException as error:
        root = Path(environment["KHOR_HOME"])
        assert root.parent.name.startswith("khor-install-home-")
        observation = {"utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                       "exception": type(error).__name__, "reason": str(error),
                       "environment": {key: environment.get(key) for key in (
                           "HOME", "KHOR_HOME", "KHOR_RUNTIME_DIR", "KHOR_WEB_MODE",
                           "KHOR_WEB_PORT", "KHOR_NO_MDNS", "KHOR_SHELL")}}
        try:
            rows = processes()
            observation["ownedProcesses"] = [{"pid": pid, "path": str(path)} for pid, path in rows]
            if rows:
                observation["ownedBirthAndCommand"] = subprocess.check_output(
                    ["ps", "-ww", "-p", ",".join(str(pid) for pid, _ in rows), "-o", "pid=,lstart=,comm="],
                    text=True, timeout=10)
            for name in ("endpoint.json", "app.json"):
                path = root / ".khor" / name
                if path.is_file():
                    value = json.loads(path.read_text())
                    observation[name] = {key: value[key] for key in ("pid", "id", "web", "source", "started") if key in value}
                else:
                    observation[name] = {"absent": True}
            for name in ("serve.log", "node.log"):
                path = root / ".khor" / name
                if path.is_file():
                    with path.open("rb") as stream:
                        stream.seek(max(0, path.stat().st_size - 262144))
                        (evidence / ("handoff-" + name)).write_bytes(stream.read())
            observation["privateMetadataFiles"] = [str(path.relative_to(root)) for path in sorted((root / ".khor").iterdir())]
        except Exception as capture_error:
            observation["captureError"] = repr(capture_error)
        (evidence / "handoff-failure.json").write_text(json.dumps(observation, indent=2) + "\n")
        raise

installer.check_desktop_handoff = observed_handoff
proof = {"originalRun": 47107653113, "originalPackageSHA256": expected_package,
         "originalBinarySource": expected_program, "controlSource": source,
         "originalInstallerScriptSHA256": digest(script), "rustBuildPerformed": False,
         "productBytesChanged": False, "originalAssertionsAndDeadlinesRetained": True,
         "signed": False, "qualifiedInstalledPass": False}
try:
    result = installer.macos(package, expected_program)
    (evidence / "installation.json").write_text(json.dumps(result, indent=2) + "\n")
    proof["qualifiedInstalledPass"] = True
except BaseException as error:
    proof["error"] = {"type": type(error).__name__, "message": str(error)}
    raise
finally:
    after = {name: digest(product / name) for name in before}
    proof.update(sourceFilesUnchanged=before == after, verifiedSourceFiles=len(before),
                 frozenPackageUnchanged=digest(package) == expected_package,
                 privateModes={str(path): oct(stat.S_IMODE(path.stat().st_mode)) for path in (home, runtime)})
    (evidence / "recheck.json").write_text(json.dumps(proof, indent=2) + "\n")
    assert proof["sourceFilesUnchanged"] and proof["frozenPackageUnchanged"]
    assert all(stat.S_IMODE(path.stat().st_mode) == 0o700 for path in (home, runtime))
