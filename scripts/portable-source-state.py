"""Record actual tracked bytes around portable checks without modifying source."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("source", type=Path)
parser.add_argument("metadata", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--require-unchanged", action="store_true")
args = parser.parse_args()
root = args.source.resolve(strict=True)
metadata = json.loads(args.metadata.read_text())


def git(*argv):
    return subprocess.check_output(["git", "-C", str(root), *argv])


tree = git("rev-parse", "HEAD^{tree}").decode().strip()
assert tree == metadata["tree"]
files = {}
unchanged = True
for entry in git("ls-files", "--stage", "-z").split(b"\0"):
    if not entry:
        continue
    header, relative = entry.split(b"\t", 1)
    mode, blob, stage = header.decode().split()
    assert stage == "0"
    relative = os.fsdecode(relative)
    path = root / relative
    status = path.lstat()
    if mode == "120000":
        assert stat.S_ISLNK(status.st_mode)
        data = os.fsencode(os.readlink(path))
        mode_matches = True
    else:
        assert mode in ("100644", "100755")
        assert stat.S_ISREG(status.st_mode) and path.resolve().is_relative_to(root)
        data = path.read_bytes()
        mode_matches = bool(status.st_mode & 0o111) == (mode == "100755")
    actual_blob = hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()
    same = actual_blob == blob and mode_matches
    unchanged = unchanged and same
    files[relative] = dict(mode=mode, blob=blob, actualBlob=actual_blob,
                           sha256=hashlib.sha256(data).hexdigest(), bytes=len(data),
                           sourceAndModeMatch=same)
status = git("status", "--porcelain").decode()
result = dict(source=metadata["base_commit"], tree=tree,
              snapshot=metadata["snapshot_commit"], actualBuildCommit=git("rev-parse", "HEAD").decode().strip(),
              trackedFiles=len(files), allTrackedBytesAndModesUnchanged=unchanged,
              gitStatus=status, files=files)
args.output.parent.mkdir(parents=True, exist_ok=True)
args.output.write_text(json.dumps(result, indent=2) + "\n")
if args.require_unchanged or os.environ.get("REQUIRE_UNCHANGED") == "true":
    assert unchanged and not status, "portable source changed; inspect the recorded byte mapping"
print(json.dumps({key: value for key, value in result.items() if key != "files"}))
