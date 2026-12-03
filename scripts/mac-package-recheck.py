"""Repackage frozen unsigned bytes on a disposable Mac; no Rust build or release."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys

os.umask(0o077)
temporary = Path(os.environ["RUNNER_TEMP"])
control = temporary / "source-package"
evidence = temporary / "mac-recheck-evidence"
evidence.mkdir(mode=0o700)
output = temporary / "mac-recheck-package"
output.mkdir(mode=0o700)
source = json.loads((control / "source.json").read_text())
assert source["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
assert source["base_commit"] == 'f10bd6532f0af5eeabdad260107baf6073a6d00e' and not source["dirty"]
shutil.copy2(control / "source.json", evidence / "repackage-source.json")
product = Path.cwd() / "product"
subprocess.run(["git", "clone", "--quiet", "--no-hardlinks", str(control / "source.git"), str(product)], check=True)
for revision, field in [("HEAD", "build_commit"), ("HEAD^{tree}", "tree")]:
    assert subprocess.check_output(["git", "-C", str(product), "rev-parse", revision], text=True).strip() == source[field]
os.chdir(product)
sys.path.insert(0, str(product / "scripts"))
import mac_installer

home = temporary / "mac-recheck-home"
home.mkdir(mode=0o700)
runtime = home / "runtime"
runtime.mkdir(mode=0o700)
os.environ.update(HOME=str(home), KHOR_HOME=str(home / "store"), KHOR_RUNTIME_DIR=str(runtime),
                  KHOR_BUILD_SOURCE=source["build_commit"], KHOR_STARTUP_TRACE=str(evidence / "startup.tsv"))
for key in ["RUST_MIN_STACK", "TOKIO_WORKER_THREADS", "KHOR_SESSION", "KHOR_AGENT_BUNDLE"]:
    os.environ.pop(key, None)
(evidence / "private-modes.json").write_text(json.dumps({str(p): oct(stat.S_IMODE(p.stat().st_mode)) for p in [home, runtime]}, indent=2) + "\n")

def command(label, args, expected=0):
    result = subprocess.run(args, capture_output=True, timeout=600)
    (evidence / (label + ".stdout.log")).write_bytes(result.stdout)
    (evidence / (label + ".stderr.log")).write_bytes(result.stderr)
    (evidence / (label + ".json")).write_text(json.dumps({"argv": list(map(str, args)), "exit": result.returncode}, indent=2) + "\n")
    assert result.returncode == expected, (label, result.returncode)
    return result

baseline = temporary / "baseline-scripts"
shutil.copytree(product / "scripts", baseline)
before = control / "mac-installer-before-permissions.py"
assert hashlib.sha256(before.read_bytes()).hexdigest() == "01df9e3b68e69f0a23c3843ec20852ff8dc715b5eee82d97bfe0ca697831baa3"
shutil.copy2(before, baseline / "mac_installer.py")
red = command("original-private-umask-control", [sys.executable, str(baseline / "check-mac-installer.py")], expected=1)
assert b'Payload/Applications' in red.stderr and b'AssertionError' in red.stderr
command("corrected-private-umask-control", [sys.executable, "scripts/check-mac-installer.py"])

original = temporary / "original-package"
receipt = json.loads((original / "receipt.json").read_text())
identity = json.loads((original / "source.json").read_text())
assert identity["base_commit"] == "21fda17f5e5135492cfa4c71c414bb917cdd62b8"
assert identity["build_commit"] == receipt["source_sha"] == "b65ed74b48cff162ee67faab4fd4beae4ddaba68"
assert (original / "signed.txt").read_text().strip() == "false"
package, = original.glob("*.pkg")
def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()
assert digest(package) == "a48dc8172f7ffe572affbd403dc050319e9a067c71a8055fb8ae60aab9542eac"
assert package.stat().st_size == 284090917
shutil.copy2(original / "receipt.json", evidence / "original-package.json")
shutil.copy2(original / "source.json", evidence / "original-source.json")
app = mac_installer.extract(package, temporary / "expanded-original")

def tree(app):
    rows = []
    for path in [app, *sorted(app.rglob("*"))]:
        mode = path.lstat().st_mode
        rows.append({"path": str(path.relative_to(app)), "mode": oct(stat.S_IMODE(mode)),
                     "kind": "link" if path.is_symlink() else "directory" if path.is_dir() else "file",
                     "content": str(path.readlink()) if path.is_symlink() else digest(path) if path.is_file() else None})
    return rows

old = tree(app)
assert all((app / "Contents/MacOS" / name).stat().st_mode & 0o777 == 0o700 for name in ["khor", "khor-gui", "khor-server", "khor-session-host"])
(evidence / "original-payload.json").write_text(json.dumps(old, indent=2) + "\n")
fixed = output / "Khor-corrected.pkg"
mac_installer.build(app, fixed, receipt["version"], signed=False)
assert tree(app) == old, "The source package copy must remain unchanged"
new_app = mac_installer.extract(fixed, temporary / "expanded-corrected")
new = tree(new_app)
assert [{k: v for k, v in row.items() if k != "mode"} for row in old] == [{k: v for k, v in row.items() if k != "mode"} for row in new]
for row in new:
    if row["kind"] == "link":
        continue
    old_row, = [v for v in old if v["path"] == row["path"]]
    expected = 0o755 if row["kind"] == "directory" or int(old_row["mode"], 8) & 0o111 else 0o644
    assert int(row["mode"], 8) == expected, row
(evidence / "corrected-payload.json").write_text(json.dumps(new, indent=2) + "\n")
proof = {"originalRun": 46953920808, "originalPackageSHA256": digest(package),
         "originalBinarySource": receipt["source_sha"], "repackageSource": source,
         "originalFixtureExit": 1, "correctedFixtureExit": 0, "binaryAndResourceBytesUnchanged": True,
         "originalPayloadUnchanged": True, "correctedPackageSHA256": digest(fixed),
         "correctedPackageBytes": fixed.stat().st_size, "rustBuildPerformed": False,
         "signed": False, "baselineModuleSHA256": digest(before)}
(evidence / "package-comparison.json").write_text(json.dumps(proof, indent=2) + "\n")
command("installed", [sys.executable, "scripts/check-desktop-installer.py", "--package", str(fixed),
                      "--expected-source", receipt["source_sha"], "--output", str(evidence / "installation.json")])
assert all(stat.S_IMODE(p.stat().st_mode) == 0o700 for p in [home, runtime])
shutil.copy2(evidence / "package-comparison.json", output / "comparison.json")
