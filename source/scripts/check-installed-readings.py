"""Install exactly one Windows candidate and drive the private GUI test profile."""
import argparse
from hashlib import file_digest
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

from release_manifest import executable_info

HERE = Path(__file__).resolve().parent
installer = runpy.run_path(str(HERE / "check-desktop-installer.py"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package", required=True, type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--suite", required=True, choices=["read", "smoke", "rail", "rail-focus", "tool-wire", "reading", "missing", "scroll-control", "navigation", "glisse"])
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--legacy", type=Path)
    args = parser.parse_args()
    if (os.name != "nt" or os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"):
        parser.error("requires an isolated GitHub-hosted Windows runner")
    if args.suite in ("rail", "rail-focus", "tool-wire", "reading", "missing", "scroll-control") and not args.legacy:
        parser.error("history suites require both previous executables")
    if args.suite in ("read", "smoke") and not args.helper:
        parser.error("read and smoke require a matching fixture helper")
    package = args.package.resolve(strict=True)
    if package.suffix.lower() != ".msi":
        parser.error("expected MSI package")
    with package.open("rb") as source:
        digest = file_digest(source, "sha256").hexdigest()
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="isolated-read-") as run:
        directory = Path(run).resolve() / "Installed Khor"
        invoke = installer["invoke_msi"]
        result = invoke("/i", package, directory)
        if result.returncode not in (0, 3010):
            raise RuntimeError(f"isolated install failed with code {result.returncode}")
        try:
            reports = [executable_info(directory / exe) for exe in ("khor.exe", "khor-gui.exe")]
            if any(report["build"]["source"] != args.source for report in reports):
                raise ValueError("installed candidate does not match requested source")
            command = ["node", HERE.parent / "apps/gui/scripts/installed-gui/windows.mjs",
                       args.suite, directory, args.source, digest, args.output.resolve(), sys.executable,
                       args.helper.resolve(strict=True) if args.helper else "-"]
            if args.legacy:
                command.extend((args.legacy / exe).resolve(strict=True) for exe in ("khor.exe", "bridge.exe"))
            subprocess.run(command, check=True, timeout=90 * 60)
        finally:
            result = invoke("/x", package)
            if result.returncode not in (0, 3010):
                raise RuntimeError(f"isolated uninstall failed with code {result.returncode}")


if __name__ == "__main__":
    main()
