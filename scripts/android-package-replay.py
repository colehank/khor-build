"""Restore the exact diagnostic APK and native controls without compiling."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path

root = Path(os.environ["RUNNER_TEMP"])
package = root / "android-test-package"
report = root / "android-evidence"
report.mkdir(mode=0o700)
manifest = json.loads((package / "manifest.json").read_text())
source = manifest["source"]
assert os.environ["REPLAY_RUN_ID"] == "46946274726"
assert os.environ["EXPECTED_SNAPSHOT"] == "049b3c56fb5fb2fc682449d9c5d26a75fb3141e3"
assert source["snapshot_commit"] == os.environ["EXPECTED_SNAPSHOT"]
assert source["base_commit"] == "9cc6cce52dbacdade680a655ac52e0c039fc159d"
assert source["tree"] == "ac0d68f1d67de6e362b99a349c735c4227c6b980"
assert source["build_commit"] == "397f09f44135b2ec074d23439dac437c86c8eed2"
assert source["dirty"] is False
expected = {
    "khor-debug.apk": "04a7c3690d0dd8b281021a4833417db97e4227d0c89057cd6e6c42009d8cedc7",
    "file-lock": "3705ad85cc429395f8dc36227a9bc3e7ec851c6a405df4a0aff233669102bd42",
    "identity": "92528d9cf1292a061c1cbcf8959e87128829382a7eb62e1f49c61a1e862b52d4",
    "node-client": "c205f432e68c81ed5f0b8502c35442697970fde0fe361fad171525f75416f30d",
}
assert set(manifest["files"]) == set(expected)
assert {p.name for p in package.iterdir()} == set(expected) | {"manifest.json"}
for name, sha in expected.items():
    file = package / name
    assert file.is_file() and not file.is_symlink()
    with file.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    assert actual == sha == manifest["files"][name]["sha256"]
    assert file.stat().st_size == manifest["files"][name]["bytes"]
    if name != "khor-debug.apk":
        file.chmod(0o700)
        (report / (name + "-binary.json")).write_text(json.dumps({
            "path": str(file), "sha256": sha, "bytes": file.stat().st_size,
        }, indent=2) + "\n")
(report / "source.json").write_text(json.dumps(source, indent=2) + "\n")
(report / "replay.json").write_text(json.dumps({
    "run": os.environ["REPLAY_RUN_ID"], "source": source,
    "artifact": "android-runtime-test-package", "files": manifest["files"],
    "productCompiled": False, "originalAssertionsPreserved": True,
}, indent=2) + "\n")
apk = package / "khor-debug.apk"
(root / "khor-debug-apk.path").write_text(str(apk) + "\n")
spec = importlib.util.spec_from_file_location("android_check", Path(__file__).with_name("check-android-runtime.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)
checker.package_check(apk, report)
