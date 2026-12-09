"""Package an exact source snapshot without forwarding repository credentials."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys


def git(directory, *args):
    return subprocess.check_output(["git", "-C", str(directory), *args], text=True).strip()


source, output = map(Path, sys.argv[1:])
sha = os.environ["SNAPSHOT_SHA"]
assert re.fullmatch(r"[0-9a-f]{40}", sha)
assert git(source, "rev-parse", "HEAD") == sha
assert len(git(source, "cat-file", "-p", sha).split("\n\n", 1)[0].splitlines()) >= 3
parents = [line for line in git(source, "cat-file", "-p", sha).splitlines() if line.startswith("parent ")]
assert not parents, "Only a parentless source snapshot is accepted"
message = git(source, "show", "-s", "--format=%B", sha)
assert message.startswith("Khor developer snapshot\n\n")
info = json.loads(message.split("\n\n", 1)[1])
assert info["schema"] == 1
assert re.fullmatch(r"[0-9a-f]{40}", info["base_commit"])
assert git(source, "ls-tree", "--name-only", "HEAD") == "source", "Snapshot workflows must not exist at the repository root"
assert info["tree"] == git(source, "rev-parse", "HEAD:source")
info["snapshot_commit"] = sha
output.mkdir(parents=True, exist_ok=False)
subprocess.run(["git", "clone", "--bare", "--no-hardlinks", str(source.resolve()), str(output / "source.git")], check=True)
environment = dict(os.environ, GIT_AUTHOR_NAME="Khor development materialization", GIT_AUTHOR_EMAIL="snapshot@localhost",
                   GIT_COMMITTER_NAME="Khor development materialization", GIT_COMMITTER_EMAIL="snapshot@localhost")
build_commit = subprocess.check_output(["git", "--git-dir=" + str(output / "source.git"), "commit-tree", info["tree"],
                                        "-m", "Khor source from private snapshot " + sha], env=environment, text=True).strip()
info["build_commit"] = build_commit
subprocess.run(["git", "--git-dir=" + str(output / "source.git"), "update-ref", "refs/heads/source", build_commit], check=True)
subprocess.run(["git", "--git-dir=" + str(output / "source.git"), "symbolic-ref", "HEAD", "refs/heads/source"], check=True)
# checkout's auth header belongs to its working repository; clone --bare does not copy it.
subprocess.run(["git", "--git-dir=" + str(output / "source.git"), "remote", "remove", "origin"], check=True)
for name in ["native.sh", "development.sh", "package-lab.py", "update-lab.py", "cli-update-lab.py", "worker-storage.py", "mac-installed.sh", "mac-package-recheck.py", "mac-installer-before-permissions.py", "mac-resource-observer.py", "mac-resource-probe.py", "mac-resource-api.json", "mac-resource-sample.py", "mac-resource-matrix.py", "mac-resource-matrix.json", "mac-resource-matrix-admission.json", "mac-resource-sampler-check.py", "runtime-mac-transition.py", "runtime-mac-live-transition.py", "runtime-mac-live-transition-origin.json", "runtime-mac-transition.json", "runtime-task-census-unit.py", "runtime-task-census-unit.json", "runtime-windows-msi-upgrade.py", "runtime-windows-msi-upgrade.json", "runtime-windows-msi-live-upgrade.py", "runtime-windows-msi-live-upgrade.json", "runtime-windows-live-fixture.py", "runtime-windows-activation-coherence.py", "runtime-mac-transition-replay.py", "runtime-mac-transition-replay.json", "runtime-mac-live-transition-v2.py"]:
    shutil.copyfile(Path(__file__).with_name(name), output / name)
(output / "source.json").write_text(json.dumps(info, indent=2) + "\n")
