"""Install the pinned upstream universal XcodeGen in this disposable builder only."""
import hashlib
import io
import json
from pathlib import Path
import platform
import stat
import subprocess
import sys
import urllib.request
import zipfile

url = "https://github.com/yonaskolb/XcodeGen/releases/download/2.49.0/xcodegen.zip"
archive_sha = "ae5598b33a19ad1e23e775d6648f97375c3529c970905f489358a21055b65e53"
binary_sha = "a255b417def6b7104c3f2e4322d618388ddb05102a6130abbcedd46230249045"
root = Path(sys.argv[1]).resolve()
receipt = Path(sys.argv[2]).resolve()
assert platform.system() == "Darwin" and platform.machine() in ("x86_64", "arm64")
assert root.name == "ios-tools" and root.parent.name == "khor-builder"
root.mkdir(mode=0o700, exist_ok=False)
with urllib.request.urlopen(url, timeout=90) as response:
    payload = response.read(16 * 1024 ** 2 + 1)
assert len(payload) < 16 * 1024 ** 2 and hashlib.sha256(payload).hexdigest() == archive_sha
with zipfile.ZipFile(io.BytesIO(payload)) as archive:
    assert archive.testzip() is None
    assert sum(row.file_size for row in archive.infolist()) < 64 * 1024 ** 2
    assert len(archive.namelist()) == len(set(archive.namelist()))
    for row in archive.infolist():
        path = Path(row.filename)
        assert not path.is_absolute() and ".." not in path.parts and path.parts[0] == "xcodegen"
        assert not stat.S_ISLNK(row.external_attr >> 16)
    archive.extractall(root)
binary = root / "xcodegen/bin/xcodegen"
assert hashlib.sha256(binary.read_bytes()).hexdigest() == binary_sha
binary.chmod(0o755)
architectures = subprocess.check_output(["xcrun", "lipo", "-archs", str(binary)], text=True, timeout=30).strip()
assert set(architectures.split()) == {"x86_64", "arm64"}
version = subprocess.check_output([str(binary), "--version"], text=True, timeout=30).strip()
assert "2.49.0" in version
result = dict(url=url, archiveSHA256=archive_sha, archiveBytes=len(payload),
              binarySHA256=binary_sha, binaryBytes=binary.stat().st_size,
              architectures=architectures, version=version, privateToolPath=str(binary),
              noProductSourceOrProbeChange=True, wholeGoalComplete=False)
receipt.write_text(json.dumps(result, indent=2) + "\n")
print(json.dumps(result), flush=True)
